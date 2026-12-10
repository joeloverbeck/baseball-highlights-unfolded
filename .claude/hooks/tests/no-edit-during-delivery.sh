#!/bin/bash
# Probe for the no-edit-during-delivery hook (#327). It starts dummy
# `baseball-*delivery*` user services, feeds the hook PreToolUse JSON and checks
# its exit codes. Needs a systemd user session, so it runs by hand, not in CI:
#   .claude/hooks/tests/no-edit-during-delivery.sh
# The probe commands below are literal on purpose.
# shellcheck disable=SC2016
set -uo pipefail

repo=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
hook=$repo/.claude/hooks/no-edit-during-delivery.sh
scratch=$(mktemp -d)
other=$scratch/other
git init -q "$other"
unit=baseball-test-delivery-0
alt_unit=baseball-test-0-delivery
failures=0

cleanup() {
    systemctl --user stop "$unit.service" "$alt_unit.service" 2>/dev/null
    rm -rf -- "$scratch"
}
trap cleanup EXIT

start_unit() { # NAME DIRECTORY
    if systemctl --user is-active -q -- "$1.service"; then
        echo "$1 is already active; stop it before probing" >&2
        exit 1
    fi
    systemd-run --user -q --collect --unit="$1" --working-directory="$2" sleep 600
}
stop_unit() { systemctl --user stop -- "$1.service"; }

file_json() { # TOOL PATH [CWD]
    jq -nc --arg t "$1" --arg p "$2" --arg c "${3:-$repo}" \
        '{tool_name: $t, tool_input: {file_path: $p, notebook_path: $p}, cwd: $c}'
}
bash_json() { # COMMAND [CWD]
    jq -nc --arg cmd "$1" --arg c "${2:-$repo}" \
        '{tool_name: "Bash", tool_input: {command: $cmd}, cwd: $c}'
}

expect() { # allow|refuse LABEL JSON [MESSAGE_PART...]
    local want=$1 label=$2 json=$3 err status part
    shift 3
    err=$("$hook" <<<"$json" 2>&1 >/dev/null)
    status=$?
    local ok=0
    case $want in
    allow) [[ $status == 0 ]] && ok=1 ;;
    refuse) [[ $status == 2 ]] && ok=1 ;;
    esac
    for part in "$@"; do
        [[ $err == *"$part"* ]] || { ok=0; err="message lacks '$part': $err"; }
    done
    if ((ok)); then
        printf 'ok    %-6s %s\n' "$want" "$label"
    else
        printf 'FAIL  %-6s %s (exit %s)\n      %s\n' "$want" "$label" "$status" "$err"
        failures=$((failures + 1))
    fi
}

tracked=$repo/README.md

echo "# no delivery unit active"
expect allow "Edit on a tracked file" "$(file_json Edit "$tracked")"

echo "# $unit building this checkout"
start_unit "$unit" "$repo"
expect refuse "Edit on a tracked file" "$(file_json Edit "$tracked")" \
    "$unit" "implement skill, step 6" "run-p"
expect refuse "Write of a new file in the checkout" "$(file_json Write "$repo/src/new_file.rs")"
expect refuse "NotebookEdit in the checkout" "$(file_json NotebookEdit "$repo/notes.ipynb")"
expect refuse "Edit given a path relative to the checkout" "$(file_json Edit README.md)"
expect allow "Write in the scratch directory" "$(file_json Write "$scratch/notes.md")"
expect allow "Edit in another checkout" "$(file_json Edit "$other/file.txt")"
expect allow "Read is not an edit" "$(file_json Read "$tracked")"

echo "## Bash redirects"
expect refuse "> into a tracked file" "$(bash_json 'echo x > README.md')" "$unit"
expect refuse ">> into a tracked file, no space" "$(bash_json 'echo x >>README.md')"
expect refuse "> into a quoted absolute checkout path" "$(bash_json "printf x >\"$repo/src/out.rs\"")"
expect refuse "&> into the checkout" "$(bash_json 'make &> build.log')"
expect refuse "2> into the checkout" "$(bash_json 'cargo test 2> errors.txt')"
expect refuse "tee into the checkout" "$(bash_json 'echo x | tee -a docs/notes.md')"
expect refuse "heredoc into the checkout" "$(bash_json $'cat > notes.md <<\'EOF\'\nhello\nEOF')"
expect refuse "> into a backslash-escaped checkout name" "$(bash_json 'echo x > READ\ME.md')" "README.md"
expect allow "> after an escaped quote, still inside quotes" "$(bash_json 'printf "%s\n" "a\" > README.md"')"
expect allow "2>/dev/null and &>/dev/null" "$(bash_json 'cat README.md 2>/dev/null; ls &>/dev/null')"
expect allow "2>&1 and >&2" "$(bash_json 'cargo check 2>&1 | tail -3; echo hi >&2')"
expect allow "> into the scratch directory" "$(bash_json "echo x > $scratch/out.txt")"
expect allow "tee into the scratch directory" "$(bash_json "echo x | tee $scratch/out.txt")"
expect allow "> inside quotes" "$(bash_json $'grep -E "a > b" README.md; gh pr view --jq \'.n > 3\'')"
expect allow "> lines inside a heredoc body" \
    "$(bash_json $'cat > '"$scratch"$'/brief.md <<\'EOF\'\n> *quoted*\n> README.md\nEOF\nwc -l README.md')"
expect allow "comparison in (( ))" "$(bash_json 'if (( 3 > 2 )); then echo y; fi')"
expect allow "comparison in [[ ]]" "$(bash_json '[[ b > a ]] && echo y')"
expect allow "comparison in \$(( ))" "$(bash_json 'echo $(( 3 > 2 ))')"
expect allow "> into a path from an unknown variable" "$(bash_json 'echo x > "$out"')"
expect allow "read-only git and systemctl stop" \
    "$(bash_json "git status; git diff; git log -1; systemctl --user stop $unit.service")"

echo "## git, cargo fmt, cd and variables"
expect refuse "git checkout -- PATH" "$(bash_json 'git checkout -- README.md')" "git checkout"
expect refuse "git commit" "$(bash_json 'git add -A && git commit -m repair')" "git commit"
expect refuse "git restore" "$(bash_json 'git restore src/')"
expect refuse "git stash" "$(bash_json 'git stash')"
expect refuse "git switch" "$(bash_json 'git switch -c topic')"
expect refuse "git -C into this checkout from elsewhere" "$(bash_json "git -C $repo commit -m x" "$scratch")"
expect refuse "git --no-pager reset" "$(bash_json 'git --no-pager reset --hard HEAD')"
expect refuse "cargo fmt" "$(bash_json 'cargo fmt --all')" "cargo fmt"
expect refuse "cargo +toolchain fmt" "$(bash_json 'cargo +stable fmt')"
expect refuse "> into a path the command set in a variable" "$(bash_json 'f=README.md; echo x > "$f"')"
expect refuse "cd into the checkout, then >" "$(bash_json "cd $repo && echo x > out.txt" "$scratch")"
expect allow "git stash list, git apply --check" "$(bash_json 'git stash list; git apply --check fix.patch')"
expect allow "git commit in another checkout via -C" "$(bash_json "git -C $other commit -m x")"
expect allow "git commit after cd into another checkout" "$(bash_json "cd $other && git commit -m x")"
expect allow "cd to scratch, then > a relative path" "$(bash_json "cd $scratch && echo x > README.md")"
expect allow "cargo fmt --check" "$(bash_json 'cargo fmt --all --check; cargo fmt --all -- --check')"
expect allow "cargo build is not a write to tracked files" "$(bash_json 'cargo build --locked')"

echo "## in-place edits and file utilities"
expect refuse "sed -i on a tracked file" "$(bash_json "sed -i 's/a/b/' README.md")" "sed -i"
expect refuse "sed -i -e on a tracked file" "$(bash_json "sed -i.bak -e 's/a/b/' -e 's/c/d/' README.md")"
expect refuse "perl -0pi on a checkout file" "$(bash_json "perl -0pi -e 's/a/b/' src/lib.rs")" "perl -i"
expect refuse "cp into the checkout" "$(bash_json "cp $scratch/x.rs src/x.rs")" "cp"
expect refuse "mv a tracked file" "$(bash_json 'mv README.md README.old')"
expect refuse "rm a checkout file" "$(bash_json 'rm -f src/old.rs')"
expect refuse "touch a checkout file" "$(bash_json 'touch src/new.rs')"
expect allow "sed -i in the scratch directory" "$(bash_json "sed -i 's/README.md/x/' $scratch/f.txt")"
expect allow "sed -n and perl -ne read" "$(bash_json "sed -n '1,5p' README.md; perl -MList::Util -ne 'print' README.md")"
expect allow "cp from the checkout to scratch" "$(bash_json "cp README.md $scratch/")"
expect allow "rm in the scratch directory" "$(bash_json "rm -rf $scratch/old")"
stop_unit "$unit"

echo "# $unit stopped"
expect allow "Edit on a tracked file" "$(file_json Edit "$tracked")"

echo "# $alt_unit (the <issue>-<sha>-delivery naming) building this checkout"
start_unit "$alt_unit" "$repo"
expect refuse "Edit on a tracked file" "$(file_json Edit "$tracked")" "$alt_unit"
stop_unit "$alt_unit"

echo "# $unit building another checkout"
start_unit "$unit" "$other"
expect allow "Edit on a tracked file here" "$(file_json Edit "$tracked")"
expect refuse "Edit in the checkout it builds" "$(file_json Edit "$other/file.txt")" "$other"
stop_unit "$unit"

if ((failures)); then
    echo "$failures probe(s) failed"
    exit 1
fi
echo "all probes passed"
