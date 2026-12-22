# Work tracking

Use GitHub Issues and PRs in `joeloverbeck/baseball-highlights-unfolded`. Publish specs and tickets as issues. Link each spec, its source audit, blockers, evidence, owner decisions and merged revisions. Keep per-card coverage in [the card ledger](../foundation/card-content.csv). Keep private artwork outside issue and PR attachments. The owner separately activates implementation after readiness.

When pausing work in a local checkout, record its path, branch, base and current commit SHAs, and whether it has uncommitted edits in the existing handoff. Include the owning clone when the worktree belongs to another clone. If a subagent choice is pending, repeat the proposed job, recommended model and effort, and the decision needed. Check the location and Git status when resuming.

For a checkpoint bundle, add its path, SHA-256 digest, and inventory of modified and untracked files to the same handoff. Account for ignored files separately. Before removing a source checkout, compare its current changes and local-only files with the retained bundle or backup.

## Draft publication

When a spec will use a draft PR, check publication authority at activation. If it is missing, ask for permission to push the named integration branch and open a draft in the target GitHub repository. Local implementation can continue while permission is pending. Before merging, check that the owner's authorization covers the reviewed commit, evidence, and target branch. Use existing authorization when it covers the action.

Link the spec and tickets in the draft with plain references. Before closing them, reconcile the merged scope with the owner's acceptance, including any criteria the owner revised. Follow the issue comment and closure steps below.

Before pushing the reviewed head, reconcile the tracked walkthrough with the tested launcher and starting position. Keep owner walkthroughs for mid- or late-series changes scoped to a short checkpoint slice (such as a saved pre-transition position), while automated tests in `tests/` and `src/tabletop/controls/seat_tests.rs` carry the full start-to-finish sequence. Record the owner's acceptance or any remaining evaluation in the issue or handoff. Verify checks against that exact head before merge.

When another PR that changes delivery inputs is close to merge, coordinate the merge order before starting the native delivery run. If `main` advances during verification, compare the new base and use `--reuse-evidence` to see which checks still qualify. Run the remaining checks on the updated PR head. [Delivery verification](verification.md#delivery-verification)

### Early CI draft pilot

Use this pilot for one standalone implementation ticket selected by the owner at activation. Record the draft publication authority in the ticket. Once the ticket's focused checks, required native replay, and exact review pass, open a draft for that reviewed commit while full local delivery is queued or running. Mark local delivery pending in the PR and confirm the hosted checks start on that head.

Keep the PR in draft until local delivery and hosted CI pass on the final reviewed head. Apply the usual base freshness and owner acceptance gates before marking it ready or merging. If the head changes, update the draft's verification status and apply the same gates to the replacement. Use the delivery record and CI run times to report the overlap and any rework in the PR. The pilot ends after this one ticket. Bring the observed result to the owner before adopting it for routine work.

## GitHub CLI

- Use authenticated `gh` for authorized writes to this repository. The current GitHub connector integration has read access. Check the target with `gh repo view --json nameWithOwner` and verify each write by reading back the resulting state. For PRs, pass `--repo` and use `--body-file` for the description. Before opening or merging a pull request, run `scripts/check-pr-base` to verify `HEAD` contains live `origin/main`.
- After opening a PR, read `headRefOid` and `statusCheckRollup` with `gh pr view`. While the reviewed head has an empty rollup, report that GitHub has yet to create its checks and poll the same read. If the rollup stays empty after two polls (~1 minute), check `https://www.githubstatus.com/api/v2/components.json` for a GitHub Actions outage before retrying or reopening, and report an active outage to the owner. Once checks appear for that head, watch them with `gh pr checks <pr> --watch --interval 60 --fail-fast`.
- In Antigravity's no-network, no-D-Bus sandbox, run `gh` GitHub API commands and `systemd-run --user` / `systemctl --user` directly on the host (`BypassSandbox: true`); run local file preparation, `git` reads, and Cargo checks sandboxed first. In any sandboxed agent session, `error connecting to api.github.com`, `gh auth login` prompts, missing session D-Bus variables, a read-only Git `index.lock`, or `Xvfb`/`xvfb-run` missing from `PATH` ([Native setup](verification.md#native-setup-and-routes)) indicate sandbox limits rather than missing host tools. Request host permission for that single authorized command instead of concluding the tool is absent. If the outcome of a GitHub write is unclear, read back its effect and retry only if the change is absent.
- Refer to issues in PR titles, bodies and commits with plain references such as `Refs #104`. A closing keyword (`Fixes`, `Closes`, `Resolves`) makes GitHub close the issue on merge, before the acceptance comment and the closure steps below.
- Read a ticket and its discussion with `gh issue view <number> --json number,title,body,labels,comments`. Find work with `gh issue list --state open` and the relevant label filters. In a batch of tool calls, select the fields needed for the decision and limit the displayed output of each call so every result is visible.
- When a brief or acceptance moves scope into or out of another open issue, comment on that issue naming what moved, so its own record stays current.
- Before filing a bug found while verifying other work, search open issues for the failing check's name, such as `visitor-final`. If one matches, add the new reproduction to it as a comment. Cite retained evidence by its evidence directory and capture name, such as `baseball-native-game-one-xs53zzyx/3756x2074/03-buy-row.png` (#163), so a search for it finds it.
- Publish with `gh issue create --title "..." --body-file <file>`. Use a body file for multiline comments with `gh issue comment <number> --body-file <file>`.
- Use native sub-issues and dependencies. Create with `--parent <parent>` and `--blocked-by <blocker>` as applicable. Link existing issues with `gh issue edit <parent> --add-sub-issue <child>` or `gh issue edit <child> --add-blocked-by <blocker>`. Use `gh issue view <child> --json blockedBy` to inspect blockers and check their state.
- Change labels with `gh issue edit <number> --add-label <label>` or `--remove-label <label>`. To close an issue, record the reason in a comment, then run `gh issue close <number>`.

**PRs as a request surface: no.**

Wayfinder uses a GitHub map issue and native child issues. Follow its map and ticket label conventions. Use native dependencies for the frontier and `gh issue edit <number> --add-assignee @me` for a claim within authorized scope.
