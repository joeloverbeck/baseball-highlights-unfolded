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

# Set `resolved` to PATH made absolute against BASE, or empty when BASE is
# unknown (a command changed directory to somewhere this hook cannot follow).
resolve() { # PATH BASE
    if [[ $1 == /* ]]; then
        resolved=$1
    elif [[ -n $2 ]]; then
        resolved=$2/$1
    else
        resolved=""
    fi
}

# Refuse when PATH (relative to BASE) lies in a checkout a delivery run builds.
guard_path() { # PATH BASE WHAT
    local resolved root
    resolve "$1" "$2"
    [[ -n $resolved ]] || return 0
    root=$(checkout_of "$resolved") || return 0
    [[ -n ${guarded[$root]+set} ]] || return 0
    refuse "$root" "${guarded[$root]}" "$3"
}

# --- Bash: split the command into words and operators, enough to see what it
# writes. Quotes are removed, heredoc bodies and arithmetic are skipped, and only
# $HOME and variables the command itself sets are expanded. A word holding any
# other expansion has kind `unknown` and is never refused: a missed write costs a
# delivery run, but a refusal must name a path that is really in the checkout.
#
# The tokenizer's helpers share its state through Bash's dynamic scoping: the
# text `s` and its length `n`, the position `i`, and the word being built.
declare -A vars=() # variables the command sets: NAME -> value

emit_op() {
    toks+=("$1") && kinds+=(op)
    [[ $1 == '&&' || $1 == ';' || $1 == '&' ]] && at_command_start=1
    return 0
}

end_word() {
    ((in_word)) || return 0
    if ((heredoc_next)); then
        heredocs+=("$word") && strips+=("$strip_tabs")
        heredoc_next=0
    else
        toks+=("$word")
        if ((word_unknown)); then kinds+=(unknown); else kinds+=(word); fi
        # Leading NAME=value words set variables for the words after them.
        if ((at_command_start)) && [[ $word =~ ^([A-Za-z_][A-Za-z0-9_]*)= ]]; then
            if ((word_unknown)); then
                unset "vars[${BASH_REMATCH[1]}]"
            else
                vars[${BASH_REMATCH[1]}]=${word#*=}
            fi
        elif [[ ! $word =~ ^(export|env|command|then|do|else|if|while|until|'!'|'{')$ ]]; then
            at_command_start=0
        fi
    fi
    word="" in_word=0 word_unknown=0
}

# Move i just past the first TEXT at or after position FROM, or to the end.
skip_through() { # TEXT FROM
    local rest=${s:$2}
    if [[ $rest == *"$1"* ]]; then
        rest=${rest%%"$1"*}
        i=$(($2 + ${#rest} + ${#1}))
    else
        i=$n
    fi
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
    local rest=${s:i+1} depth c
    in_word=1
    if [[ $rest == "'"* ]]; then # $'...', with backslash escapes
        i=$((i + 2))
        while ((i < n)); do
            c=${s:i:1}
            if [[ $c == "'" ]]; then
                i=$((i + 1))
                break
            elif [[ $c == "\\" ]]; then
                case ${s:i+1:1} in
                n) word+=$'\n' ;;
                t) word+=$'\t' ;;
                *) word+=${s:i+1:1} ;;
                esac
                i=$((i + 2))
            else
                word+=$c i=$((i + 1))
            fi
        done
    elif [[ $rest == '(('* ]]; then
        skip_through '))' $((i + 3))
        word_unknown=1
    elif [[ $rest == '('* ]]; then
        depth=0
        i=$((i + 1))
        while ((i < n)); do
            c=${s:i:1}
            i=$((i + 1))
            if [[ $c == '(' ]]; then
                depth=$((depth + 1))
            elif [[ $c == ')' ]]; then
                depth=$((depth - 1))
                ((depth == 0)) && break
            fi
        done
        word_unknown=1
    elif [[ $rest =~ ^\{([A-Za-z_][A-Za-z0-9_]*)\} || $rest =~ ^([A-Za-z_][A-Za-z0-9_]*) ]]; then
        local name=${BASH_REMATCH[1]}
        i=$((i + 1 + ${#BASH_REMATCH[0]}))
        if [[ $name == HOME ]]; then
            word+=$HOME
        elif [[ -n ${vars[$name]+set} ]]; then
            word+=${vars[$name]}
        else
            word_unknown=1
        fi
    elif [[ $rest == '{'* ]]; then
        skip_through '}' $((i + 2))
        word_unknown=1
    elif [[ $rest =~ ^[0-9?#\$!@*-] ]]; then
        i=$((i + 2)) word_unknown=1
    else
        word+='$' i=$((i + 1))
    fi
}

# Split S into toks[] with their kinds[] (word, unknown or op), in the caller's scope.
tokenize() { # S
    local s=$1 n=${#1} i=0 c next word="" in_word=0 word_unknown=0
    local heredoc_next=0 strip_tabs=0 at_command_start=1 rest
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
            [[ $next == $'\n' ]] || { word+=$next && in_word=1; }
            i=$((i + 2))
            ;;
        "'")
            rest=${s:i+1}
            rest=${rest%%"'"*}
            word+=$rest in_word=1 i=$((i + ${#rest} + 2))
            ;;
        '"')
            in_word=1 i=$((i + 1))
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
                    skip_through '`' $((i + 1))
                    word_unknown=1
                else
                    word+=$c i=$((i + 1))
                fi
            done
            ;;
        '$') parse_dollar ;;
        '`')
            skip_through '`' $((i + 1))
            word_unknown=1 in_word=1
            ;;
        '#')
            if ((in_word)); then
                word+=$c i=$((i + 1))
            else # a comment runs to the newline, which still ends the command
                rest=${s:i}
                rest=${rest%%$'\n'*}
                i=$((i + ${#rest}))
            fi
            ;;
        '~')
            if ((!in_word)) && [[ $next == / || -z $next || $next == [[:space:]] ]]; then
                word=$HOME
            else
                word+=$c
            fi
            in_word=1 i=$((i + 1))
            ;;
        '>' | '<')
            # A run of digits right before the operator is a file descriptor.
            if ((in_word && !word_unknown)) && [[ $word =~ ^[0-9]+$ ]]; then
                word="" in_word=0
            else
                end_word
            fi
            case ${s:i:3} in
            '<<<'*) emit_op '<<<' && i=$((i + 3)) ;;
            '<<-'*) heredoc_next=1 strip_tabs=1 i=$((i + 3)) ;;
            '<<'*) heredoc_next=1 strip_tabs=0 i=$((i + 2)) ;;
            '>>'* | '>|'* | '>&'* | '<&'*) emit_op "${s:i:2}" && i=$((i + 2)) ;;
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
            if ((!in_word)) && [[ $next == '(' ]]; then # (( arithmetic ))
                skip_through '))' $((i + 2))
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
            word+=$c in_word=1 i=$((i + 1))
            ;;
        esac
    done
    end_word
}

# --- Checking one simple command. check_command copies cmd_words[] and
# cmd_kinds[] from its caller into w[] and wk[], and runs at directory cmd_cwd,
# which a cd or pushd changes for the commands after it.

# Drop leading options from w[]; VALUE_OPTIONS lists the letters of the short
# options that read the next word.
drop_options() { # VALUE_OPTIONS
    while ((${#w[@]})) && [[ ${w[0]} == -?* ]]; do
        if [[ ${w[0]} == -- ]]; then
            drop_words 1
            return
        fi
        if [[ -n $1 && ${w[0]} == -[$1] ]]; then drop_words 2; else drop_words 1; fi
    done
}

drop_words() { # COUNT
    w=("${w[@]:$1}") wk=("${wk[@]:$1}")
}

# Set `operands` to the indices of w[]'s operands, and `target_dir` to a
# -t/--target-directory value. VALUE_OPTIONS as for drop_options.
find_operands() { # VALUE_OPTIONS
    local j options_done=0
    operands=() target_dir=""
    for ((j = 1; j < ${#w[@]}; j++)); do
        if ((options_done)) || [[ ${w[j]} != -?* ]]; then
            operands+=("$j")
        elif [[ ${w[j]} == -- ]]; then
            options_done=1
        elif [[ ${w[j]} == --target-directory=* ]]; then
            [[ ${wk[j]} == word ]] && target_dir=${w[j]#*=}
        elif [[ ${w[j]} == -t || ${w[j]} == --target-directory ]]; then
            j=$((j + 1))
            [[ ${wk[j]:-unknown} == word ]] && target_dir=${w[j]}
        elif [[ ${w[j]} != --* && -n $1 && ${w[j]: -1} == ["$1"] ]]; then
            j=$((j + 1))
        fi
    done
}

guard_operand() { # INDEX WHAT
    [[ ${wk[$1]} == word ]] && guard_path "${w[$1]}" "$cmd_cwd" "$2 ${w[$1]}"
    return 0
}

# For sed and perl: set `in_place`, and `operands` to the indices of the files,
# dropping the script when no -e (or sed -f) gave it.
find_in_place_operands() { # sed|perl
    local j opt c p script_given=0
    in_place=0 operands=()
    for ((j = 1; j < ${#w[@]}; j++)); do
        opt=${w[j]}
        if [[ $opt != -?* ]]; then
            operands+=("$j")
        elif [[ $opt == --in-place* ]]; then
            in_place=1
        elif [[ $opt == --expression=* || $opt == --file=* ]]; then
            script_given=1
        elif [[ $opt == --expression || $opt == --file ]]; then
            script_given=1 j=$((j + 1))
        elif [[ $opt != --* && ! ($1 == perl && $opt == -[MmIx]*) ]]; then
            # A cluster such as -ni, -0pi.bak or -ne: i takes the rest as a
            # suffix; e (and sed's f) takes the rest or the next word.
            for ((p = 1; p < ${#opt}; p++)); do
                c=${opt:p:1}
                if [[ $c == i ]]; then
                    in_place=1
                    break
                elif [[ $c == e || $c == E && $1 == perl || $c == f && $1 == sed ]]; then
                    script_given=1
                    ((p == ${#opt} - 1)) && j=$((j + 1))
                    break
                fi
            done
        fi
    done
    ((script_given)) || operands=("${operands[@]:1}")
}

# Change cmd_cwd as `cd DIR` or `pushd DIR` would.
change_directory() {
    local resolved
    if [[ ${wk[1]:-word} == unknown || ${w[1]:-} == - ]]; then
        cmd_cwd=""
    else
        resolve "${w[1]:-$HOME}" "$cmd_cwd"
        [[ -z $resolved ]] || resolved=$(realpath -m -- "$resolved")
        cmd_cwd=$resolved
    fi
}

check_git() {
    local dir=$cmd_cwd sub="" j resolved value
    for ((j = 1; j < ${#w[@]}; j++)); do
        case ${w[j]} in
        -C | --work-tree | --git-dir | --work-tree=* | --git-dir=*)
            if [[ ${w[j]} == *=* ]]; then
                value=${w[j]#*=}
            else
                j=$((j + 1))
                value=${w[j]:-}
            fi
            if [[ ${wk[j]:-unknown} == unknown ]]; then
                dir=""
                continue
            fi
            resolve "$value" "$dir"
            dir=$resolved
            # A git directory's working tree is the directory holding it.
            [[ ${w[j]} == --git-dir* || ${w[j - 1]} == --git-dir ]] && dir=${dir%/*}
            ;;
        -c) j=$((j + 1)) ;;
        -*) ;;
        *)
            sub=${w[j]}
            break
            ;;
        esac
    done
    # Subcommands that change the working tree, the index or HEAD.
    case $sub in
    checkout | restore | commit | switch | reset | merge | rebase | cherry-pick | revert | \
        pull | am | clean | mv | rm) ;;
    apply) [[ " ${w[*]:j+1} " =~ \ --(check|stat|numstat|summary)\  ]] && return 0 ;;
    stash) [[ ${w[j + 1]:-} == list || ${w[j + 1]:-} == show ]] && return 0 ;;
    *) return 0 ;;
    esac
    [[ " ${w[*]:j+1} " =~ \ (--dry-run|--help|-h)\  ]] && return 0
    [[ -n $dir ]] && guard_path "$dir" "" "git $sub"
    return 0
}

check_cargo() {
    local j sub what=""
    for ((j = 1; j < ${#w[@]}; j++)); do
        [[ ${w[j]} == [+-]* ]] || break
    done
    sub=${w[j]:-}
    case $sub in
    fmt) [[ " ${w[*]:j+1} " == *" --check "* ]] || what="cargo fmt" ;;
    fix) what="cargo fix" ;;
    clippy) [[ " ${w[*]:j+1} " == *" --fix "* ]] && what="cargo clippy --fix" ;;
    esac
    [[ -n $what && -n $cmd_cwd ]] && guard_path "$cmd_cwd" "" "$what"
    return 0
}

# Check the words after find's -exec (or -execdir, -ok) as a command of their
# own, with {} standing for find's first starting point.
check_find_exec() {
    local start=. j in_exec=0
    local -a cmd_words=() cmd_kinds=()
    [[ ${w[1]:-} == [!-\(\!]* && ${wk[1]} == word ]] && start=${w[1]}
    for ((j = 1; j < ${#w[@]}; j++)); do
        if ((in_exec)); then
            if [[ ${w[j]} == ';' || ${w[j]} == + ]]; then
                check_command
                cmd_words=() cmd_kinds=() in_exec=0
            elif [[ ${w[j]} == '{}' ]]; then
                cmd_words+=("$start") && cmd_kinds+=(word)
            else
                cmd_words+=("${w[j]}") && cmd_kinds+=("${wk[j]}")
            fi
        elif [[ ${w[j]} =~ ^-(exec|execdir|ok|okdir)$ ]]; then
            in_exec=1
        fi
    done
}

check_command() {
    local -a w=("${cmd_words[@]}") wk=("${cmd_kinds[@]}") operands
    local cmd j in_place target_dir
    # Keywords, assignments and wrappers that run the command after them.
    while ((${#w[@]})); do
        case ${w[0]} in
        if | then | else | elif | do | while | until | '!' | '{' | '}' | time | command | \
            builtin | exec | nohup | export)
            drop_words 1
            ;;
        sudo)
            drop_words 1
            drop_options ugCDprtUT
            ;;
        env)
            drop_words 1
            drop_options uCS
            ;;
        nice)
            drop_words 1
            drop_options n
            ;;
        timeout)
            drop_words 1
            drop_options ks
            drop_words 1 # the duration
            ;;
        xargs)
            # The files come on stdin, so they are taken to be in cmd_cwd.
            drop_words 1
            drop_options IadELnPs
            ((${#w[@]})) && w+=(.) && wk+=(word)
            ;;
        [A-Za-z_]*=*) # recorded by the tokenizer
            [[ ${w[0]%%=*} =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] || break
            drop_words 1
            ;;
        *) break ;;
        esac
    done
    ((${#w[@]})) || return 0

    cmd=${w[0]##*/}
    case $cmd in
    cd | pushd) change_directory ;;
    popd) cmd_cwd="" ;;
    git) check_git ;;
    cargo) check_cargo ;;
    find) check_find_exec ;;
    bash | sh | dash | zsh)
        for ((j = 1; j < ${#w[@]}; j++)); do
            if [[ ${w[j]} == -*c ]]; then
                [[ ${wk[j + 1]:-unknown} == word ]] && check_bash "${w[j + 1]}" "$cmd_cwd"
                break
            fi
            [[ ${w[j]} == -* ]] || break
        done
        ;;
    rustfmt)
        [[ " ${w[*]} " == *" --check "* ]] && return 0
        find_operands ""
        for j in "${operands[@]}"; do guard_operand "$j" "rustfmt on"; done
        ;;
    sed | perl)
        find_in_place_operands "$cmd"
        ((in_place)) || return 0
        for j in "${operands[@]}"; do guard_operand "$j" "$cmd -i on"; done
        ;;
    tee | cp | mv | rm | touch)
        case $cmd in
        touch) find_operands dtr ;;
        cp | mv) find_operands S ;;
        *) find_operands "" ;;
        esac
        [[ -n $target_dir ]] && guard_path "$target_dir" "$cmd_cwd" "$cmd into $target_dir"
        if [[ $cmd == cp ]]; then
            [[ -z $target_dir && ${#operands[@]} -gt 0 ]] && guard_operand "${operands[-1]}" "cp into"
        else
            for j in "${operands[@]}"; do guard_operand "$j" "$cmd on"; done
        fi
        ;;
    esac
    return 0
}

# Check a Bash command run at directory CWD: redirects as they come, and each
# simple command at its end.
check_bash() { # COMMAND CWD
    local cmd_cwd=$2 k tok
    local -a toks kinds cmd_words=() cmd_kinds=()
    tokenize "$1"
    for ((k = 0; k < ${#toks[@]}; k++)); do
        tok=${toks[k]}
        if [[ ${kinds[k]} != op ]]; then
            cmd_words+=("$tok") && cmd_kinds+=("${kinds[k]}")
            continue
        fi
        # Inside [[ ]], < and > compare strings.
        if [[ ${cmd_words[0]:-} == '[[' && $tok == [\<\>] ]]; then
            cmd_words+=("$tok") && cmd_kinds+=(word)
            continue
        fi
        case $tok in
        '>' | '>>' | '>|' | '&>' | '>&')
            if [[ ${kinds[k + 1]:-op} == word ]]; then
                k=$((k + 1))
                [[ $tok == '>&' && ${toks[k]} =~ ^([0-9]+|-)$ ]] ||
                    guard_path "${toks[k]}" "$cmd_cwd" "a redirect into ${toks[k]}"
            elif [[ ${kinds[k + 1]:-op} == unknown ]]; then
                k=$((k + 1))
            fi
            ;;
        '<' | '<<<' | '<&')
            [[ ${kinds[k + 1]:-op} == op ]] || k=$((k + 1))
            ;;
        *)
            check_command
            cmd_words=() cmd_kinds=()
            ;;
        esac
    done
    check_command
}

cwd=$(jq -r '.cwd // empty' <<<"$input")
[[ -n $cwd ]] || cwd=$PWD

case $tool in
Edit | Write | NotebookEdit)
    path=$(jq -r '.tool_input.file_path // .tool_input.notebook_path // empty' <<<"$input")
    [[ -n $path ]] && guard_path "$path" "$cwd" "$tool on $path"
    ;;
Bash)
    check_bash "$(jq -r '.tool_input.command // empty' <<<"$input")" "$cwd"
    ;;
esac
exit 0
