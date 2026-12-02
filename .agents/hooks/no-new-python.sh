#!/bin/bash
# Antigravity PreToolUse adapter for .claude/hooks/no-new-python.sh.
set -euo pipefail

hook_dir=$(cd -- "$(dirname -- "$0")" && pwd)
target="$hook_dir/../../.claude/hooks/no-new-python.sh"
input=$(cat)

tool_name=$(jq -r '.toolCall.name // empty' <<<"$input")
case "$tool_name" in
write_file)
    claude_input=$(jq '{cwd: (.cwd // "."), tool_name: "Write", tool_input: {file_path: (.toolCall.args.Path // "")}}' <<<"$input")
    ;;
run_command)
    claude_input=$(jq '{cwd: (.cwd // "."), tool_name: "Bash", tool_input: {command: (.toolCall.args.CommandLine // "")}}' <<<"$input")
    ;;
*)
    printf '{"decision":"allow"}\n'
    exit 0
    ;;
esac

if err=$("$target" <<<"$claude_input" 2>&1 >/dev/null); then
    printf '{"decision":"allow"}\n'
else
    rc=$?
    if [ "$rc" -eq 2 ]; then
        jq -cn --arg reason "$err" '{"decision":"deny","reason":$reason}'
    else
        printf '%s\n' "$err" >&2
        exit "$rc"
    fi
fi
