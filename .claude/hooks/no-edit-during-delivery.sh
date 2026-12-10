#!/bin/bash
# PreToolUse: refuse edits to a checkout while a detached delivery run builds it.
# The run (docs/agents/verification.md, Delivery verification) is a user service
# named `baseball-*delivery*` that builds its WorkingDirectory's live tree, so an
# edit made during it lands in the run and invalidates its record (#322, #327).
# Probe: .claude/hooks/tests/no-edit-during-delivery.sh
set -uo pipefail
export LC_ALL=C

input=$(cat)
tool=$(jq -r '.tool_name // empty' <<<"$input")
case $tool in
Edit | Write | NotebookEdit | Bash) ;;
*) exit 0 ;;
esac

units=$(systemctl --user list-units --type=service --state=active --plain --no-legend \
    'baseball-*delivery*' 2>/dev/null | awk '{print $1}')
[[ -n $units ]] || exit 0

# The canonical root of the Git checkout holding PATH, which need not exist yet.
checkout_of() {
    local path dir root
    path=$(realpath -m -- "$1") || return 1
    dir=$path
    while [[ ! -d $dir ]]; do
        dir=${dir%/*}
        [[ -n $dir ]] || dir=/
    done
    root=$(git -C "$dir" rev-parse --show-toplevel 2>/dev/null) || return 1
    realpath -m -- "$root"
}

declare -A guarded=() # checkout root -> unit building it
while IFS= read -r unit; do
    wd=$(systemctl --user show -p WorkingDirectory --value -- "$unit" 2>/dev/null)
    [[ -n $wd ]] || continue
    root=$(checkout_of "$wd") || root=$(realpath -m -- "$wd")
    guarded[$root]=${unit%.service}
done <<<"$units"

refuse() { # ROOT UNIT WHAT
    printf '%s\n' \
        "Refused $3: the delivery run $2 is building $1 from its live working tree, so an edit there now lands in the run and invalidates its record." \
        "Stop the run before editing (implement skill, step 6): systemctl --user stop $2.service" \
        "Then stop its nested build scope as well, which keeps baseball-tools and Xvfb running after the service stops: find it with systemctl --user list-units 'run-p*.scope'." \
        "Commit the repair and start a fresh run on the clean tree." >&2
    exit 2
}

cwd=$(jq -r '.cwd // empty' <<<"$input")
[[ -n $cwd ]] || cwd=$PWD

# Refuse when PATH (relative to BASE) lies in a checkout a delivery run builds.
guard_path() { # PATH BASE WHAT
    local path=$1 root
    if [[ $path != /* ]]; then
        [[ -n $2 ]] || return 0 # relative to a directory the command left unknown
        path=$2/$path
    fi
    root=$(checkout_of "$path") || return 0
    [[ -n ${guarded[$root]+set} ]] || return 0
    refuse "$root" "${guarded[$root]}" "$3"
}

# --- Bash: split the command into words and operators, enough to see what it
# writes. Quotes are removed, heredoc bodies and arithmetic are skipped, and only
# $HOME and variables the command itself sets are expanded. A word holding any
# other expansion is marked D (unknown) and never refused: a missed write costs
# a delivery run, but a refusal must name a path that is really in the checkout.
declare -A vars=()
toks=() kinds=() # kinds: W word, D word with an unknown expansion, O operator

emit_op() {
    toks+=("$1") && kinds+=(O)
    [[ $1 == '&&' || $1 == ';' || $1 == '&' ]] && cmd_start=1
    return 0
}

end_word() {
    ((inword)) || return 0
    if ((heredoc_next)); then
        heredocs+=("$word") && strips+=("$strip")
        heredoc_next=0
    else
        toks+=("$word")
        if ((dyn)); then kinds+=(D); else kinds+=(W); fi
        # Leading NAME=value words set variables for the words after them.
        if ((cmd_start)) && [[ $word =~ ^([A-Za-z_][A-Za-z0-9_]*)= ]]; then
            if ((dyn)); then
                unset "vars[${BASH_REMATCH[1]}]"
            else
                vars[${BASH_REMATCH[1]}]=${word#*=}
            fi
        elif [[ ! $word =~ ^(export|env|command|then|do|else|if|while|until|'!'|'{')$ ]]; then
            cmd_start=0
        fi
    fi
    word="" inword=0 dyn=0
}

# After a newline, skip the bodies of the heredocs opened on that line.
skip_heredocs() {
    local k line
    for k in "${!heredocs[@]}"; do
        while ((i < n)); do
            line=${s:i}
            line=${line%%$'\n'*}
            i=$((i + ${#line} + 1))
            if ((strips[k])); then
                while [[ $line == $'\t'* ]]; do line=${line#$'\t'}; done
            fi
            [[ $line == "${heredocs[k]}" ]] && break
        done
    done
    heredocs=() strips=()
}

# At s[i] == '$': append the expansion to the word, or mark the word unknown.
parse_dollar() {
    local rest=${s:i+1} body depth ch j
    inword=1
    if [[ $rest == "'"* ]]; then # $'...': the quote case reads it next
        i=$((i + 1))
    elif [[ $rest == '(('* ]]; then
        body=${rest%%'))'*}
        i=$((i + 1 + ${#body} + 2)) dyn=1
    elif [[ $rest == '('* ]]; then
        depth=0 j=$((i + 1))
        while ((j < n)); do
            ch=${s:j:1}
            if [[ $ch == '(' ]]; then
                depth=$((depth + 1))
            elif [[ $ch == ')' ]]; then
                depth=$((depth - 1))
                ((depth == 0)) && break
            fi
            j=$((j + 1))
        done
        i=$((j + 1)) dyn=1
    elif [[ $rest =~ ^\{([A-Za-z_][A-Za-z0-9_]*)\} || $rest =~ ^([A-Za-z_][A-Za-z0-9_]*) ]]; then
        local name=${BASH_REMATCH[1]}
        i=$((i + 1 + ${#BASH_REMATCH[0]}))
        if [[ $name == HOME ]]; then
            word+=$HOME
        elif [[ -n ${vars[$name]+set} ]]; then
            word+=${vars[$name]}
        else
            dyn=1
        fi
    elif [[ $rest == '{'* ]]; then
        body=${rest%%'}'*}
        i=$((i + 1 + ${#body} + 1)) dyn=1
    elif [[ $rest =~ ^[0-9?#\$!@*-] ]]; then
        i=$((i + 2)) dyn=1
    else
        word+='$' i=$((i + 1))
    fi
}

tokenize() {
    local s=$1 n=${#1} i=0 c next word="" inword=0 dyn=0 heredoc_next=0 strip=0 rest body cmd_start=1
    local -a heredocs=() strips=()
    toks=() kinds=()
    while ((i < n)); do
        c=${s:i:1} next=${s:i+1:1}
        case $c in
        ' ' | $'\t')
            end_word
            i=$((i + 1))
            ;;
        $'\n')
            end_word
            emit_op ';'
            i=$((i + 1))
            ((${#heredocs[@]})) && skip_heredocs
            ;;
        "\\")
            [[ $next == $'\n' ]] || { word+=$next && inword=1; }
            i=$((i + 2))
            ;;
        "'")
            rest=${s:i+1}
            body=${rest%%"'"*}
            word+=$body inword=1 i=$((i + ${#body} + 2))
            ;;
        '"')
            inword=1 i=$((i + 1))
            while ((i < n)); do
                c=${s:i:1} next=${s:i+1:1}
                if [[ $c == '"' ]]; then
                    i=$((i + 1))
                    break
                elif [[ $c == "\\" ]]; then
                    case $next in
                    '$' | '`' | '"' | "\\") word+=$next ;;
                    $'\n') ;;
                    *) word+="\\$next" ;;
                    esac
                    i=$((i + 2))
                elif [[ $c == '$' ]]; then
                    parse_dollar
                elif [[ $c == '`' ]]; then
                    rest=${s:i+1}
                    body=${rest%%'`'*}
                    i=$((i + ${#body} + 2)) dyn=1
                else
                    word+=$c i=$((i + 1))
                fi
            done
            ;;
        '$') parse_dollar ;;
        '`')
            rest=${s:i+1}
            body=${rest%%'`'*}
            i=$((i + ${#body} + 2)) dyn=1 inword=1
            ;;
        '#')
            if ((inword)); then
                word+=$c i=$((i + 1))
            else
                rest=${s:i}
                body=${rest%%$'\n'*}
                i=$((i + ${#body}))
            fi
            ;;
        '~')
            if ((!inword)) && [[ $next == / || -z $next || $next == [[:space:]] ]]; then
                word=$HOME
            else
                word+=$c
            fi
            inword=1 i=$((i + 1))
            ;;
        '>' | '<')
            # A run of digits right before the operator is a file descriptor.
            if ((inword && !dyn)) && [[ $word =~ ^[0-9]+$ ]]; then
                word="" inword=0
            else
                end_word
            fi
            rest=${s:i:3}
            case $rest in
            '<<<'*) emit_op '<<<' && i=$((i + 3)) ;;
            '<<-'*) heredoc_next=1 strip=1 i=$((i + 3)) ;;
            '<<'*) heredoc_next=1 strip=0 i=$((i + 2)) ;;
            '>>'* | '>|'* | '>&'* | '<&'* | '<>'*) emit_op "${rest:0:2}" && i=$((i + 2)) ;;
            *) emit_op "$c" && i=$((i + 1)) ;;
            esac
            ;;
        '&')
            end_word
            case ${s:i:3} in
            '&>>'*) emit_op '&>' && i=$((i + 3)) ;;
            '&&'* | '&>'*) emit_op "${s:i:2}" && i=$((i + 2)) ;;
            *) emit_op '&' && i=$((i + 1)) ;;
            esac
            ;;
        '|' | ';')
            end_word
            emit_op ';'
            [[ $next == "$c" || ($c == '|' && $next == '&') ]] && i=$((i + 1))
            i=$((i + 1))
            ;;
        '(')
            if ((!inword)) && [[ $next == '(' ]]; then # (( arithmetic ))
                rest=${s:i}
                body=${rest%%'))'*}
                i=$((i + ${#body} + 2))
            else
                end_word
                i=$((i + 1))
            fi
            emit_op ';'
            ;;
        ')')
            end_word
            emit_op ';'
            i=$((i + 1))
            ;;
        *)
            word+=$c inword=1 i=$((i + 1))
            ;;
        esac
    done
    end_word
}

# The indices of a[]'s operands in ops[], and a -t/--target-directory value in
# tdir. TAKES lists the short options that read the next word.
operands() { # TAKES
    local takes=$1 k done=0
    ops=() tdir=""
    for ((k = 1; k < ${#a[@]}; k++)); do
        if ((done)) || [[ ${a[k]} != -?* ]]; then
            ops+=("$k")
        elif [[ ${a[k]} == -- ]]; then
            done=1
        elif [[ ${a[k]} == --target-directory=* ]]; then
            [[ ${ak[k]} == W ]] && tdir=${a[k]#*=}
        elif [[ ${a[k]} == -t || ${a[k]} == --target-directory ]]; then
            k=$((k + 1))
            [[ ${ak[k]:-D} == W ]] && tdir=${a[k]}
        elif [[ ${a[k]} != --* && -n $takes && ${a[k]: -1} == ["$takes"] ]]; then
            k=$((k + 1))
        fi
    done
}

guard_operand() { # INDEX WHAT
    [[ ${ak[$1]} == W ]] && guard_path "${a[$1]}" "$ecwd" "$2 ${a[$1]}"
    return 0
}

# sed -i and perl -i: set inplace, and the operand indices in ops[], dropping the
# script when no -e (or sed -f) gave it.
inplace_operands() { # sed|perl
    local k opt c j script=0
    inplace=0 ops=()
    for ((k = 1; k < ${#a[@]}; k++)); do
        opt=${a[k]}
        if [[ $opt != -?* ]]; then
            ops+=("$k")
        elif [[ $opt == --in-place* ]]; then
            inplace=1
        elif [[ $opt == --expression=* || $opt == --file=* ]]; then
            script=1
        elif [[ $opt == --expression || $opt == --file ]]; then
            script=1 k=$((k + 1))
        elif [[ $opt != --* && ! ($1 == perl && $opt == -[MmIx]*) ]]; then
            # A cluster such as -ni, -0pi.bak or -ne: i takes the rest as a
            # suffix; e (and sed's f) takes the rest or the next word.
            for ((j = 1; j < ${#opt}; j++)); do
                c=${opt:j:1}
                if [[ $c == i ]]; then
                    inplace=1
                    break
                elif [[ $c == e || $c == E && $1 == perl || $c == f && $1 == sed ]]; then
                    script=1
                    ((j == ${#opt} - 1)) && k=$((k + 1))
                    break
                fi
            done
        fi
    done
    ((script)) || ops=("${ops[@]:1}")
}

# Check the simple command in a[] (words) and ak[] (their kinds) at cwd $ecwd.
check_command() {
    local -a a=("${args[@]}") ak=("${akinds[@]}")
    local k
    args=() akinds=()
    while ((${#a[@]})); do
        case ${a[0]} in
        if | then | else | elif | do | while | until | '!' | '{' | '}' | time | command | \
            builtin | exec | nohup | export | env) ;;
        [A-Za-z_]*=*) # recorded by the tokenizer
            [[ ${a[0]%%=*} =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] || break
            ;;
        *) break ;;
        esac
        a=("${a[@]:1}") ak=("${ak[@]:1}")
    done
    ((${#a[@]})) || return 0

    case ${a[0]##*/} in
    cd)
        local target=${a[1]:-$HOME}
        if [[ ${ak[1]:-W} == D || $target == - ]]; then
            ecwd=""
        elif [[ $target == /* ]]; then
            ecwd=$(realpath -m -- "$target")
        elif [[ -n $ecwd ]]; then
            ecwd=$(realpath -m -- "$ecwd/$target")
        fi
        ;;
    git)
        local dir=$ecwd sub=""
        for ((k = 1; k < ${#a[@]}; k++)); do
            case ${a[k]} in
            -C)
                k=$((k + 1))
                if [[ ${ak[k]:-D} == D ]]; then
                    dir=""
                elif [[ ${a[k]} == /* ]]; then
                    dir=${a[k]}
                elif [[ -n $dir ]]; then
                    dir=$dir/${a[k]}
                fi
                ;;
            -c | --git-dir | --work-tree | --namespace) k=$((k + 1)) ;;
            -*) ;;
            *)
                sub=${a[k]}
                break
                ;;
            esac
        done
        # Subcommands that change the working tree, the index or HEAD.
        case $sub in
        checkout | restore | commit | switch | reset | merge | rebase | cherry-pick | revert | \
            pull | am | clean | mv | rm) ;;
        apply) [[ " ${a[*]:k+1} " =~ \ --(check|stat|numstat|summary)\  ]] && return 0 ;;
        stash) [[ ${a[k + 1]:-} == list || ${a[k + 1]:-} == show ]] && return 0 ;;
        *) return 0 ;;
        esac
        [[ -n $dir ]] && guard_path "$dir" "" "git $sub"
        ;;
    cargo)
        for ((k = 1; k < ${#a[@]}; k++)); do
            [[ ${a[k]} == [+-]* ]] || break
        done
        [[ ${a[k]:-} == fmt ]] || return 0
        for ((; k < ${#a[@]}; k++)); do
            [[ ${a[k]} == --check ]] && return 0
        done
        [[ -n $ecwd ]] && guard_path "$ecwd" "" "cargo fmt"
        ;;
    sed | perl)
        local inplace
        local -a ops
        inplace_operands "${a[0]##*/}"
        ((inplace)) || return 0
        for k in "${ops[@]}"; do guard_operand "$k" "${a[0]##*/} -i on"; done
        ;;
    tee | cp | install | mv | rm | touch | truncate)
        local tdir
        local -a ops
        case ${a[0]##*/} in
        touch) operands dtr ;;
        truncate) operands sr ;;
        cp | install | mv) operands S ;;
        *) operands "" ;;
        esac
        [[ -n $tdir ]] && guard_path "$tdir" "$ecwd" "${a[0]##*/} into $tdir"
        case ${a[0]##*/} in
        cp | install)
            [[ -z $tdir && ${#ops[@]} -gt 0 ]] && guard_operand "${ops[-1]}" "${a[0]##*/} into"
            ;;
        *)
            for k in "${ops[@]}"; do guard_operand "$k" "${a[0]##*/} on"; done
            ;;
        esac
        ;;
    esac
}

# Walk the tokens: check redirects as they come and each simple command at its end.
check_bash() {
    local ecwd=$cwd k tok
    local -a args=() akinds=()
    for ((k = 0; k < ${#toks[@]}; k++)); do
        tok=${toks[k]}
        if [[ ${kinds[k]} != O ]]; then
            args+=("$tok") && akinds+=("${kinds[k]}")
            continue
        fi
        # Inside [[ ]], < and > compare strings.
        if [[ ${args[0]:-} == '[[' && $tok == [\<\>] ]]; then
            args+=("$tok") && akinds+=(W)
            continue
        fi
        case $tok in
        '>' | '>>' | '>|' | '&>' | '>&')
            if [[ ${kinds[k + 1]:-O} == W ]]; then
                k=$((k + 1))
                [[ $tok == '>&' && ${toks[k]} =~ ^([0-9]+|-)$ ]] ||
                    guard_path "${toks[k]}" "$ecwd" "a redirect into ${toks[k]}"
            elif [[ ${kinds[k + 1]:-O} == D ]]; then
                k=$((k + 1))
            fi
            ;;
        '<' | '<<<' | '<&' | '<>')
            [[ ${kinds[k + 1]:-O} == O ]] || k=$((k + 1))
            ;;
        *) check_command ;;
        esac
    done
    check_command
}

case $tool in
Edit | Write | NotebookEdit)
    path=$(jq -r '.tool_input.file_path // .tool_input.notebook_path // empty' <<<"$input")
    [[ -n $path ]] && guard_path "$path" "$cwd" "$tool on $path"
    ;;
Bash)
    tokenize "$(jq -r '.tool_input.command // empty' <<<"$input")"
    check_bash
    ;;
esac
exit 0
