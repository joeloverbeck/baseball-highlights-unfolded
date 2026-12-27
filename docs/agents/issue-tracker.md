# Work tracking

Use GitHub Issues and PRs in `joeloverbeck/baseball-highlights-unfolded`, through `gh`. Publish specs and tickets as issues. Link each spec, its source audit, blockers, evidence and owner decisions. Keep per-card coverage in [the card ledger](../foundation/card-content.csv). This repository is public: keep private artwork and private siblings' details out of issues and PRs. The owner separately activates implementation after readiness.

## Pull requests

- Publication follows Jon's standing choice in `CLAUDE.md`.
- Refer to issues in PR titles, bodies and commits with plain references such as `Refs #104`. A closing keyword (`Fixes`, `Closes`, `Resolves`) closes the issue on merge, before its acceptance comment.
- Watch hosted checks with `gh pr checks <pr> --watch --fail-fast`, and merge the reviewed head with `gh pr merge <pr> --merge --match-head-commit <sha>`.

## Issues

- Read a ticket and its discussion with `gh issue view <number> --json number,title,body,labels,comments`. Find work with `gh issue list --state open` and label filters.
- Publish with `gh issue create --title "..." --body-file <file>`, and comment with `gh issue comment <number> --body-file <file>`.
- Use native sub-issues and dependencies: `--parent <parent>` and `--blocked-by <blocker>` when creating, `gh issue edit <parent> --add-sub-issue <child>` or `gh issue edit <child> --add-blocked-by <blocker>` afterwards. `gh issue view <child> --json blockedBy` lists blockers with their state.
- Change labels with `gh issue edit <number> --add-label <label>` or `--remove-label <label>`. To close an issue, record the reason in a comment, then run `gh issue close <number>`.
- When accepted scope moves to another open issue, say so on that issue.

**PRs as a request surface: no.**

Wayfinder uses a GitHub map issue and native child issues. Follow its map and ticket label conventions. Use native dependencies for the frontier and `gh issue edit <number> --add-assignee @me` for a claim within authorized scope.
