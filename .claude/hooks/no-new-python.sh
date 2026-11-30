#!/bin/bash
# PreToolUse: refuse creating a Python file. docs/foundation/engineering.md,
# "Implementation languages", allows no new Python files, scratch helpers included.
set -euo pipefail

input=$(cat)
cd -- "$(jq -r '.cwd // "."' <<<"$input")" 2>/dev/null || true

refuse() {
    printf '%s Write it in Rust or Bash: docs/foundation/engineering.md, "Implementation languages", adds no new Python files, including one-off evidence scripts. Existing Python files may still be edited.\n' "$1" >&2
    exit 2
}

case $(jq -r '.tool_name' <<<"$input") in
Write)
    path=$(jq -r '.tool_input.file_path // empty' <<<"$input")
    if [[ $path == *.py && ! -e $path ]]; then
        refuse "Refused the new Python file $path."
    fi
    ;;
Bash)
    command=$(jq -r '.tool_input.command // empty' <<<"$input")
    # Redirection or tee into a .py path that does not exist yet.
    targets=$(command grep -oE "(>>?|tee( -a)?)[[:space:]]*[\"']?[^[:space:]\"'|;&<>]+\.py([[:space:]\"';|&)]|$)" <<<"$command" |
        sed -E "s/^(>>?|tee( -a)?)[[:space:]]*[\"']?//; s/[[:space:]\"';|&)]$//" || true)
    while IFS= read -r path; do
        if [[ -n $path && ! -e $path ]]; then
            refuse "Refused a command that creates the Python file $path."
        fi
    done <<<"$targets"
    ;;
esac
exit 0
