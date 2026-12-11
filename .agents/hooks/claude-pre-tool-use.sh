#!/bin/bash
# Antigravity PreToolUse adapter for .claude/hooks/<name>.sh.
# Invoke via a same-named symlink in .agents/hooks/ or pass <name>.sh as $1.
set -euo pipefail

hook_dir=$(cd -- "$(dirname -- "$0")" && pwd)
hook_name=${1:-$(basename -- "$0")}
if [[ $hook_name == "claude-pre-tool-use.sh" ]]; then
    echo "usage: claude-pre-tool-use.sh <claude-hook-script>" >&2
    exit 1
fi
target=${CLAUDE_HOOK_TARGET:-"$hook_dir/../../.claude/hooks/$hook_name"}
input=$(cat)

tool_name=$(jq -r '.toolCall.name // empty' <<<"$input")
case "$tool_name" in
edit_file)
    claude_input=$(jq '{cwd: (.cwd // "."), tool_name: "Edit", tool_input: {file_path: (.toolCall.args.Path // "")}}' <<<"$input")
    ;;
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
