#!/bin/bash
# PreToolUse: refuse edits to a checkout while a detached delivery run builds it.
# The run (docs/agents/verification.md, Delivery verification) is a user service
# named `baseball-*delivery*` that builds its WorkingDirectory's live tree, so an
# edit made during it lands in the run and invalidates its record (#322, #327).
# Probe: .claude/hooks/tests/no-edit-during-delivery.sh
#
# For Bash it is best effort, refusing only a path it can resolve into the
# checkout. It follows quoting, heredocs, cd and pushd, variables the command
# sets, and wrappers (sudo, env, nice, timeout, xargs, find -exec, bash -c).
# Known limits, allowed: file names arriving on stdin (`git ls-files | xargs
# sed -i`), paths behind expansions it cannot resolve, writers it does not list
# (dd, patch, ln, git checkout-index, scripts and builds that write), and other
# agents and editors, which Claude Code hooks do not see.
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
        "Stop the run in a call of its own, before editing (implement skill, step 6): systemctl --user stop $2.service" \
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
# cmd_kinds[] from its caller into words[] and word_kinds[], and runs at
# directory cmd_cwd, which a cd or pushd changes for the commands after it.
# The helpers below read words[] and word_kinds[] through dynamic scoping, and
# return results in the caller's `resolved`, `operands` and `target_dir`.

drop_words() { # COUNT
    words=("${words[@]:$1}") word_kinds=("${word_kinds[@]:$1}")
}

# Drop leading options from words[]; VALUE_OPTIONS lists the letters of the
# short options that read the next word.
drop_options() { # VALUE_OPTIONS
    while ((${#words[@]})) && [[ ${words[0]} == -?* ]]; do
        if [[ ${words[0]} == -- ]]; then
            drop_words 1
            return
        fi
        if [[ -n $1 && ${words[0]} == -[$1] ]]; then drop_words 2; else drop_words 1; fi
    done
}

# Succeed when OPTION is one of words[FROM...], before any `--` unless PAST_DASHES
# is given (cargo fmt hands the words after `--` to rustfmt). Whole words only,
# so a commit message that mentions --help is not the --help option.
has_option() { # OPTION FROM [PAST_DASHES]
    local j
    for ((j = $2; j < ${#words[@]}; j++)); do
        [[ ${words[j]} == -- && -z ${3:-} ]] && return 1
        [[ ${words[j]} == "$1" ]] && return 0
    done
    return 1
}

# Set `operands` to the indices of words[]'s operands, and `target_dir` to a
# -t/--target-directory value. VALUE_OPTIONS as for drop_options.
find_operands() { # VALUE_OPTIONS
    local j options_done=0
    operands=() target_dir=""
    for ((j = 1; j < ${#words[@]}; j++)); do
        if ((options_done)) || [[ ${words[j]} != -?* ]]; then
            operands+=("$j")
        elif [[ ${words[j]} == -- ]]; then
            options_done=1
        elif [[ ${words[j]} == --target-directory=* ]]; then
            [[ ${word_kinds[j]} == word ]] && target_dir=${words[j]#*=}
        elif [[ ${words[j]} == -t || ${words[j]} == --target-directory ]]; then
            j=$((j + 1))
            [[ ${word_kinds[j]:-unknown} == word ]] && target_dir=${words[j]}
        elif [[ ${words[j]} != --* && -n $1 && ${words[j]: -1} == ["$1"] ]]; then
            j=$((j + 1))
        fi
    done
}

guard_operand() { # INDEX WHAT
    [[ ${word_kinds[$1]} == word ]] && guard_path "${words[$1]}" "$cmd_cwd" "$2 ${words[$1]}"
    return 0
}

# For sed and perl: set `in_place`, and `operands` to the indices of the files,
# dropping the script when no -e (or sed -f) gave it.
find_in_place_operands() { # sed|perl
    local j opt c p script_given=0
    in_place=0 operands=()
    for ((j = 1; j < ${#words[@]}; j++)); do
        opt=${words[j]}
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
    if [[ ${word_kinds[1]:-word} == unknown || ${words[1]:-} == - ]]; then
        cmd_cwd=""
    else
        resolve "${words[1]:-$HOME}" "$cmd_cwd"
        [[ -z $resolved ]] || resolved=$(realpath -m -- "$resolved")
        cmd_cwd=$resolved
    fi
}

check_git() {
    local base=$cmd_cwd git_dir="" work_tree="" explicit=0 sub="" j option value resolved
    for ((j = 1; j < ${#words[@]}; j++)); do
        option=${words[j]}
        case $option in
        -C | --work-tree | --git-dir | --work-tree=* | --git-dir=*)
            if [[ $option == *=* ]]; then
                value=${option#*=} option=${option%%=*}
            else
                j=$((j + 1))
                value=${words[j]:-}
            fi
            resolved=""
            [[ ${word_kinds[j]:-unknown} == word ]] && resolve "$value" "$base"
            case $option in
            -C) base=$resolved ;;
            --work-tree) work_tree=$resolved explicit=1 ;;
            # A git directory's working tree is the directory holding it.
            --git-dir) git_dir=${resolved%/*} explicit=1 ;;
            esac
            ;;
        -c | --namespace | --exec-path | --config-env) j=$((j + 1)) ;;
        -*) ;;
        *)
            sub=$option
            break
            ;;
        esac
    done
    # Subcommands that change the working tree, the index or HEAD.
    case $sub in
    checkout | restore | commit | switch | reset | merge | rebase | cherry-pick | revert | \
        pull | am | mv | rm) ;;
    clean)
        for ((j = j + 1; j < ${#words[@]}; j++)); do
            [[ ${words[j]} == -- ]] && break
            [[ ${words[j]} == --dry-run || (${words[j]} == -[!-]* && ${words[j]} == *n*) ]] && return 0
        done
        ;;
    apply)
        for option in --check --stat --numstat --summary; do
            has_option "$option" $((j + 1)) && return 0
        done
        ;;
    stash) [[ ${words[j + 1]:-} == list || ${words[j + 1]:-} == show ]] && return 0 ;;
    *) return 0 ;;
    esac
    for option in --dry-run --help -h; do
        has_option "$option" $((j + 1)) && return 0
    done
    if ((explicit)); then
        [[ -n $git_dir ]] && guard_path "$git_dir" "" "git $sub"
        [[ -n $work_tree ]] && guard_path "$work_tree" "" "git $sub"
    else
        [[ -n $base ]] && guard_path "$base" "" "git $sub"
    fi
    return 0
}

check_cargo() {
    local j sub="" dir=$cmd_cwd what="" resolved
    for ((j = 1; j < ${#words[@]}; j++)); do
        case ${words[j]} in
        --manifest-path=* | --manifest-path)
            if [[ ${words[j]} == *=* ]]; then
                resolved=${words[j]#*=}
            else
                j=$((j + 1))
                resolved=${words[j]:-}
            fi
            if [[ ${word_kinds[j]:-unknown} == word ]]; then
                resolve "$resolved" "$cmd_cwd"
                dir=${resolved%/*}
            else
                dir=""
            fi
            ;;
        --config | --color | -Z | --target-dir) j=$((j + 1)) ;;
        --) break ;;
        [+-]*) ;;
        *) [[ -n $sub ]] || sub=${words[j]} ;;
        esac
    done
    case $sub in
    fmt) has_option --check 1 past-dashes || what="cargo fmt" ;;
    fix) what="cargo fix" ;;
    clippy) has_option --fix 1 && what="cargo clippy --fix" ;;
    esac
    [[ -n $what && -n $dir ]] && guard_path "$dir" "" "$what"
    return 0
}

check_rustfmt() {
    local j
    has_option --check 1 && return 0
    for ((j = 1; j < ${#words[@]}; j++)); do
        case ${words[j]} in
        --emit=stdout) return 0 ;;
        --emit)
            [[ ${words[j + 1]:-} == stdout ]] && return 0
            j=$((j + 1))
            ;;
        --edition | --style-edition | --config | --config-path | --color) j=$((j + 1)) ;;
        -*) ;;
        *) guard_operand "$j" "rustfmt on" ;;
        esac
    done
}

# find -delete deletes under its starting points; find -exec (or -execdir, -ok)
# runs the words after it as a command of their own, once for each starting
# point standing in for {}.
check_find() {
    local j k start in_exec=0
    local -a starts=() template=() template_kinds=() cmd_words cmd_kinds
    for ((j = 1; j < ${#words[@]}; j++)); do
        [[ ${words[j]} == [-\(\)\!]* ]] && break
        [[ ${word_kinds[j]} == word ]] && starts+=("${words[j]}")
    done
    ((${#starts[@]})) || starts=(.)
    for (( ; j < ${#words[@]}; j++)); do
        if ((in_exec)); then
            if [[ ${words[j]} == ';' || ${words[j]} == + ]]; then
                for start in "${starts[@]}"; do
                    cmd_words=() cmd_kinds=()
                    for k in "${!template[@]}"; do
                        if [[ ${template[k]} == '{}' ]]; then
                            cmd_words+=("$start") && cmd_kinds+=(word)
                        else
                            cmd_words+=("${template[k]}") && cmd_kinds+=("${template_kinds[k]}")
                        fi
                    done
                    check_command
                done
                template=() template_kinds=() in_exec=0
            else
                template+=("${words[j]}") && template_kinds+=("${word_kinds[j]}")
            fi
        elif [[ ${words[j]} =~ ^-(exec|execdir|ok|okdir)$ ]]; then
            in_exec=1
        elif [[ ${words[j]} == -delete ]]; then
            for start in "${starts[@]}"; do
                guard_path "$start" "$cmd_cwd" "find -delete in $start"
            done
        fi
    done
}

# bash -c SCRIPT and the like: check SCRIPT as a command of its own.
check_shell() {
    local j
    for ((j = 1; j < ${#words[@]}; j++)); do
        case ${words[j]} in
        -o | +o | -O | +O) j=$((j + 1)) ;;
        -*c)
            [[ ${word_kinds[j + 1]:-unknown} == word ]] && check_bash "${words[j + 1]}" "$cmd_cwd"
            return 0
            ;;
        [-+]*) ;;
        *) return 0 ;; # a script file
        esac
    done
}

check_command() {
    local -a words=("${cmd_words[@]}") word_kinds=("${cmd_kinds[@]}") operands
    local cmd j in_place target_dir
    # Keywords, assignments and wrappers that run the command after them.
    while ((${#words[@]})); do
        case ${words[0]} in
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
        xargs) # file names arriving on stdin are not seen
            drop_words 1
            drop_options IadELnPs
            ;;
        [A-Za-z_]*=*) # recorded by the tokenizer
            [[ ${words[0]%%=*} =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]] || break
            drop_words 1
            ;;
        *) break ;;
        esac
    done
    ((${#words[@]})) || return 0

    cmd=${words[0]##*/}
    case $cmd in
    cd | pushd) change_directory ;;
    popd) cmd_cwd="" ;;
    git) check_git ;;
    cargo) check_cargo ;;
    rustfmt) check_rustfmt ;;
    find) check_find ;;
    bash | sh | dash | zsh) check_shell ;;
    sed | perl)
        find_in_place_operands "$cmd"
        ((in_place)) || return 0
        for j in "${operands[@]}"; do guard_operand "$j" "$cmd -i on"; done
        ;;
    cp | install) # the destination is -t DIR or the last operand
        if [[ $cmd == cp ]]; then find_operands S; else find_operands mogS; fi
        if [[ -n $target_dir ]]; then
            guard_path "$target_dir" "$cmd_cwd" "$cmd into $target_dir"
        elif ((${#operands[@]})); then
            guard_operand "${operands[-1]}" "$cmd into"
        fi
        ;;
    tee | mv | rm | touch | truncate) # every operand is written or removed
        case $cmd in
        touch) find_operands dtr ;;
        truncate) find_operands sr ;;
        mv) find_operands S ;;
        *) find_operands "" ;;
        esac
        [[ -n $target_dir ]] && guard_path "$target_dir" "$cmd_cwd" "$cmd into $target_dir"
        for j in "${operands[@]}"; do guard_operand "$j" "$cmd on"; done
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
