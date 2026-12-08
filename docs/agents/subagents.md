# Subagent launches and standing choices

## Codex

Before launching, relaunching or resuming any subagent, present each job, recommended GPT-6.2 Sol model and effort, and explain effects on evidence. Ask for both settings for each agent together and wait. Recommend Astra only when warranted. For Astra, list named agents and efforts, then request the entire reply `Confirm Astra for this batch` without punctuation in its own code block. Wait for it. Explicitly pass the chosen model and effort. Start fresh with a concise brief if settings differ or a fork would inherit them. Continue inline if the client cannot set both. Report a launch only after success. Each later Astra batch needs fresh confirmation.

## Claude Code

- Jon's standing choice for `/code-review` (2026-11-30): the Standards reviewer runs on Opus 5.5 at its usual effort, and the Spec reviewer on Opus 5.5 at high effort.

## Antigravity

- Jon's standing choice for `/code-review` (2026-12-02): both the Standards reviewer and the Spec reviewer run on `inherit`.
- Jon's standing choice for `/implement-spec` (2026-12-03): read-only exploration and clean merges run on `flash`; ticket implementers, conflict merges and review fixes run on `inherit`.
- In `Workspace: "share"` worktrees, commit directly on Antigravity's pre-created `subagent-*` branch instead of running `git checkout -b` (which hits a read-only `.git/refs` sandbox denial at startup), and serialize Cargo-building implementers so sibling builds do not collide on `one-build.sh`.
- Run host-privileged interactive live probes (`claude`, `Xvfb`, `screen`, `xdotool`) directly from the coordinator via one scratch Bash helper script (`bash <scratch>/ops.sh <subcmd>`) rather than a background subagent, so `BypassSandbox` prompts stay visible and prefix-matchable; reserve isolated `Workspace: "share"` subagents for code-editing tickets and reviews.
