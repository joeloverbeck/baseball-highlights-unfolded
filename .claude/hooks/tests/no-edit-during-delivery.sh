#!/bin/bash
# Probe for the no-edit-during-delivery hook (#327). It starts dummy
# `baseball-*delivery*` user services, feeds the hook PreToolUse JSON and checks
# its exit codes. Needs a systemd user session, so it runs by hand, not in CI:
#   .claude/hooks/tests/no-edit-during-delivery.sh
# HOOK=PATH probes another copy of the hook, such as a mutant.
# The probe commands below are literal on purpose.
# shellcheck disable=SC2016
set -uo pipefail

repo=$(git -C "$(dirname -- "$0")" rev-parse --show-toplevel)
hook=${HOOK:-$repo/.claude/hooks/no-edit-during-delivery.sh}
scratch=$(mktemp -d)
other=$scratch/other
git init -q "$other"
unit=baseball-test-delivery-0
alt_unit=baseball-test-0-delivery
failures=0
refused_json=() refused_labels=() # every refusal, replayed once the unit stops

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
    local want=$1 label=$2 json=$3 err status part ok=0
    shift 3
    err=$("$hook" <<<"$json" 2>&1 >/dev/null)
    status=$?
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

refuse() { # LABEL JSON [MESSAGE_PART...]
    refused_labels+=("$1") && refused_json+=("$2")
    expect refuse "$@"
}

tracked=$repo/README.md

echo "# no delivery unit active"
expect allow "Edit on a tracked file" "$(file_json Edit "$tracked")"

echo "# $unit building this checkout"
start_unit "$unit" "$repo"
refuse "Edit on a tracked file" "$(file_json Edit "$tracked")" \
    "systemctl --user stop $unit.service" "implement skill, step 6" \
    "For a manual launch without a bound scope" "run-*.scope"
refuse "Write of a new file in the checkout" "$(file_json Write "$repo/src/new_file.rs")"
refuse "NotebookEdit in the checkout" "$(file_json NotebookEdit "$repo/notes.ipynb")"
refuse "Edit given a path relative to the checkout" "$(file_json Edit README.md)"
expect allow "Write in the scratch directory" "$(file_json Write "$scratch/notes.md")"
expect allow "Edit in another checkout" "$(file_json Edit "$other/file.txt")"
expect allow "Read is not an edit" "$(file_json Read "$tracked")"

echo "## Bash redirects"
refuse "> into a tracked file" "$(bash_json 'echo x > README.md')" "$unit" "a redirect into README.md"
refuse ">> into a tracked file, no space" "$(bash_json 'echo x >>README.md')"
refuse "> into a quoted absolute checkout path" "$(bash_json "printf x >\"$repo/src/out.rs\"")"
refuse "&> into the checkout" "$(bash_json 'make &> build.log')"
refuse "2> into the checkout" "$(bash_json 'cargo test 2> errors.txt')"
refuse "tee into the checkout" "$(bash_json 'echo x | tee -a docs/foundation/rules.md')"
refuse "heredoc into the checkout" "$(bash_json $'cat > notes.md <<\'EOF\'\nhello\nEOF')"
refuse "> into a backslash-escaped checkout name" "$(bash_json 'echo x > READ\ME.md')" "README.md"
expect allow "> after an escaped quote, still inside quotes" "$(bash_json 'printf "%s\n" "a\" > README.md"')"
expect allow "> inside \$'...' with an escaped quote" \
    "$(bash_json "printf \$'it\\'s > quoted\\n' > $scratch/x")"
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

echo "## git, cargo, rustfmt, cd and variables"
refuse "git checkout -- PATH" "$(bash_json 'git checkout -- README.md')" "git checkout"
refuse "git commit" "$(bash_json 'git add -A && git commit -m repair')" "git commit"
refuse "git restore" "$(bash_json 'git restore src/')"
refuse "git stash" "$(bash_json 'git stash')"
refuse "git switch" "$(bash_json 'git switch -c topic')"
refuse "git -C into this checkout from elsewhere" "$(bash_json "git -C $repo commit -m x" "$scratch")"
refuse "git --work-tree into this checkout" \
    "$(bash_json "git --work-tree=$repo checkout -- README.md" "$scratch")"
refuse "git --no-pager reset" "$(bash_json 'git --no-pager reset --hard HEAD')"
refuse "git --namespace NAME commit" "$(bash_json 'git --namespace ns commit -m x')"
refuse "git commit whose message mentions --help or -h" \
    "$(bash_json 'git commit -m "Document the --help flag"; git commit -am "Drop -h alias"')"
refuse "git with --git-dir here and --work-tree elsewhere" \
    "$(bash_json "git --git-dir=$repo/.git --work-tree=$other commit -m x" "$scratch")"
refuse "cargo --manifest-path into this checkout, then fmt" \
    "$(bash_json "cargo --manifest-path $repo/Cargo.toml fmt" "$scratch")"
refuse "cargo fmt" "$(bash_json 'cargo fmt --all')" "cargo fmt"
refuse "cargo +toolchain fmt" "$(bash_json 'cargo +stable fmt')"
refuse "cargo fix" "$(bash_json 'cargo fix --allow-dirty')" "cargo fix"
refuse "cargo clippy --fix" "$(bash_json 'cargo clippy --fix --allow-dirty')" "cargo clippy --fix"
refuse "rustfmt a checkout file" "$(bash_json 'rustfmt src/main.rs')" "rustfmt"
refuse "> into a path the command set in a variable" "$(bash_json 'f=README.md; echo x > "$f"')"
refuse "cd into the checkout, then >" "$(bash_json "cd $repo && echo x > out.txt" "$scratch")"
refuse "pushd into the checkout, then >" "$(bash_json "pushd $repo && echo x > out.txt" "$scratch")"
expect allow "git stash list, git apply --check" "$(bash_json 'git stash list; git apply --check fix.patch')"
expect allow "git commit --dry-run, git rebase --help" \
    "$(bash_json 'git commit --dry-run; git rebase --help; git reset -h')"
expect allow "git clean -n" "$(bash_json 'git clean -n; git clean --dry-run -d')"
expect allow "rustfmt option values, rustfmt --emit stdout" \
    "$(bash_json "rustfmt --edition 2021 $scratch/x.rs; rustfmt --emit stdout src/main.rs")"
expect allow "pushd, then popd to a directory the hook cannot follow" \
    "$(bash_json "pushd $repo; popd; echo x > README.md" "$scratch")"
expect allow "git commit in another checkout via -C" "$(bash_json "git -C $other commit -m x")"
expect allow "git commit in another checkout via --git-dir" \
    "$(bash_json "git --git-dir=$other/.git commit -m x")"
expect allow "git commit after cd into another checkout" "$(bash_json "cd $other && git commit -m x")"
expect allow "cd to scratch, then > a relative path" "$(bash_json "cd $scratch && echo x > README.md")"
expect allow "pushd to scratch, then > a relative path" "$(bash_json "pushd $scratch && echo x > README.md")"
expect allow "cargo fmt --check, rustfmt --check" \
    "$(bash_json 'cargo fmt --all --check; cargo fmt --all -- --check; rustfmt --check src/main.rs')"
expect allow "cargo build and clippy without --fix" \
    "$(bash_json 'cargo build --locked; cargo clippy --locked -- -D warnings')"

echo "## in-place edits and file utilities"
refuse "sed -i on a tracked file" "$(bash_json "sed -i 's/a/b/' README.md")" "sed -i"
refuse "sed -i -e on a tracked file" "$(bash_json "sed -i.bak -e 's/a/b/' -e 's/c/d/' README.md")"
refuse "perl -0pi on a checkout file" "$(bash_json "perl -0pi -e 's/a/b/' src/lib.rs")" "perl -i"
refuse "cp into the checkout" "$(bash_json "cp $scratch/x.rs src/main.rs")" "cp"
refuse "mv a tracked file" "$(bash_json 'mv README.md README.old')"
refuse "rm a checkout file" "$(bash_json 'rm -f src/lib.rs')"
refuse "touch a checkout file" "$(bash_json 'touch src/main.rs')"
refuse "install into the checkout" "$(bash_json "install -m644 $scratch/x README.md")" "install"
refuse "truncate a checkout file" "$(bash_json 'truncate -s0 README.md')" "truncate"
refuse "cp -t into the checkout" "$(bash_json "cp -t src $scratch/x.rs")"
refuse "find -delete in the checkout" "$(bash_json "find src -name '*.orig' -delete")" "find -delete"
expect allow "sed -i in the scratch directory" "$(bash_json "sed -i 's/README.md/x/' $scratch/f.txt")"
expect allow "sed -n and perl -ne read" "$(bash_json "sed -n '1,5p' README.md; perl -MList::Util -ne 'print' README.md")"
expect allow "cp from the checkout to scratch" "$(bash_json "cp README.md $scratch/")"
expect allow "rm in the scratch directory" "$(bash_json "rm -rf $scratch/old")"

echo "## wrapped commands"
refuse "bash -c with a redirect into the checkout" "$(bash_json "bash -c 'echo x > README.md'")"
refuse "sh -c with git commit" "$(bash_json 'sh -c "git commit -m x"')" "git commit"
refuse "sudo tee into the checkout" "$(bash_json 'echo x | sudo tee README.md')"
refuse "timeout git commit" "$(bash_json 'timeout 60 git commit -m x')"
refuse "bash -o pipefail -c with a redirect" "$(bash_json "bash -o pipefail -c 'echo x > README.md'")"
refuse "env and nice before git commit" \
    "$(bash_json 'env GIT_EDITOR=true git commit; nice -n 5 git commit -m x')"
refuse "find -exec sed -i in the checkout" "$(bash_json "find . -name '*.rs' -exec sed -i s/a/b/ {} +")"
refuse "find -exec sed -i, checkout as a later starting point" \
    "$(bash_json "find $scratch . -name '*.rs' -exec sed -i s/a/b/ {} +")"
refuse "xargs sed -i naming a checkout file" "$(bash_json 'echo | xargs sed -i s/a/b/ README.md')"
expect allow "bash -c with a redirect to /dev/null" "$(bash_json "bash -c 'echo x > /dev/null'")"
expect allow "find -exec sed -i in the scratch directory" \
    "$(bash_json "find $scratch -name '*.rs' -exec sed -i s/a/b/ {} +")"
expect allow "xargs over file names from stdin" \
    "$(bash_json "find $scratch -print0 | xargs -0 rm -f; ls $scratch | xargs -I{} cp $scratch/{} $scratch/backup/")"
expect allow "find -exec grep reads" "$(bash_json "find . -name '*.rs' -exec grep -l foo {} +")"
stop_unit "$unit"

echo "# $unit stopped: every refusal above is allowed"
for k in "${!refused_json[@]}"; do
    expect allow "${refused_labels[k]}" "${refused_json[k]}"
done

echo "# $alt_unit (the <issue>-<sha>-delivery naming) building this checkout"
start_unit "$alt_unit" "$repo"
expect refuse "Edit on a tracked file" "$(file_json Edit "$tracked")" "$alt_unit"
stop_unit "$alt_unit"

echo "# $unit building another checkout"
start_unit "$unit" "$other"
expect allow "Edit on a tracked file here" "$(file_json Edit "$tracked")"
expect allow "git commit here" "$(bash_json 'git commit -m x')"
expect refuse "Edit in the checkout it builds" "$(file_json Edit "$other/file.txt")" "$other"
expect refuse "git commit in the checkout it builds" "$(bash_json "git -C $other commit -m x")"
stop_unit "$unit"

ag_hook=$repo/.agents/hooks/no-edit-during-delivery.sh
ag_json() { # TOOL ARGS_JSON [CWD]
    jq -nc --arg t "$1" --argjson a "$2" --arg c "${3:-$repo}" \
        '{cwd: $c, toolCall: {name: $t, args: $a}}'
}
ag_expect() { # allow|deny LABEL JSON [REASON_PART...]
    local want=$1 label=$2 json=$3 out status decision reason part ok=0
    shift 3
    out=$(cd "$repo/.agents" && "$ag_hook" <<<"$json")
    status=$?
    decision=$(jq -r '.decision // empty' <<<"$out" 2>/dev/null)
    reason=$(jq -r '.reason // empty' <<<"$out" 2>/dev/null)
    [[ $status == 0 && $decision == "$want" ]] && ok=1
    for part in "$@"; do
        [[ $reason == *"$part"* ]] || { ok=0; reason="reason lacks '$part': $out"; }
    done
    if ((ok)); then
        printf 'ok    ag-%-4s %s\n' "$want" "$label"
    else
        printf 'FAIL  ag-%-4s %s (exit %s)\n      %s\n' "$want" "$label" "$status" "${reason:-$out}"
        failures=$((failures + 1))
    fi
}

echo "# Antigravity PreToolUse adapter ($unit building this checkout)"
start_unit "$unit" "$repo"
ag_expect deny "edit_file on a tracked file" \
    "$(ag_json edit_file "$(jq -nc --arg p "$tracked" '{Path: $p}')")" "$unit"
ag_expect deny "write_file in the checkout" \
    "$(ag_json write_file "$(jq -nc --arg p "$repo/src/new_file.rs" '{Path: $p}')")" "$unit"
ag_expect deny "run_command git commit" \
    "$(ag_json run_command '{"CommandLine": "git commit -m x"}')" "git commit"
ag_expect allow "write_file in the scratch directory" \
    "$(ag_json write_file "$(jq -nc --arg p "$scratch/notes.md" '{Path: $p}')")"
ag_expect allow "run_command read-only git status" \
    "$(ag_json run_command '{"CommandLine": "git status --short"}')"
ag_expect allow "read_file is ignored by the adapter" \
    "$(ag_json read_file "$(jq -nc --arg p "$tracked" '{Path: $p}')")"
stop_unit "$unit"
ag_expect allow "edit_file on a tracked file once stopped" \
    "$(ag_json edit_file "$(jq -nc --arg p "$tracked" '{Path: $p}')")"

if ((failures)); then
    echo "$failures probe(s) failed"
    exit 1
fi
echo "all probes passed"
