---
name: implement-spec
description: "Implement the result of /to-spec and /to-tickets in code."
disable-model-invocation: true
---

You have been provided a spec. This spec should have tickets associated with it, describing how to implement the spec.

The issue tracker should have been provided to you. If not, tell the user to run `/setup-matt-pocock-skills`.

The goal is the entire spec implemented on a single **integration branch**, with every ticket resolved the way the issue tracker closes work.

The tickets are not a list of steps. They are a **task graph** with blocking relationships between them. This means there is always a **frontier** of tickets which are ready to be grabbed.

Start every subagent with a fresh context window.

Communication to and from subagents should be sparse. Communicate primarily through **context pointers** (absolute paths): to the spec, tickets, research notes, and previous commits. Don't duplicate information already available via pointers.

**Implementer subagents** should be run in the background where possible for maximum concurrency.

## Steps

1. Read the spec and tickets to understand the task graph. If the spec will use a draft PR, check [draft publication authority](../../../docs/agents/issue-tracker.md#draft-publication) at activation.

2. (optional) Use an **exploration subagent** to conduct any exploration required by the tickets - relevant codebase files or external documentation. Ensure the exploration subagent can save files - it should save its markdown notes in a directory outside the repo, accessible by all future subagents. This lets **implementer subagents** focus on implementation rather than exploration. Save the exact `rule` output (including its `**Constitution revision:**` line) for the spec's shared activation and evidence rules alongside those notes so implementers read it in one `read_file` call and run `rule` only for newly triggered rule families.

3. Create the integration branch. With draft publication authorized, push the branch and open the draft after the first ticket is integrated. Link the spec and tickets through the [tracker workflow](../../../docs/agents/issue-tracker.md#draft-publication).

4. Use a fresh **implementer subagent** for each ticket, each in its own worktree on its own branch. Each implementer subagent:
   - confirms its worktree is based on the integration branch before starting, and resets onto it if not;
   - builds only on merged work, never on another implementer's unmerged branch;
   - writes its logs and evidence in its own scratch directory, never a shared one;
   - calls the Skill tool with `tdd` to build the ticket (placing reusable multi-ticket integration drivers under `tests/support/` and shared `#[cfg(test)]` tabletop helpers under `src/tabletop/` on the first slice, extending `src/tabletop/controls/seat_tests.rs` for checked-in JSON-lines seat tests, and using `scripts/native-capture` for ad-hoc X11 visual checks);
   - merges the integration branch tip into its own branch before reporting done

5. Once an **implementer subagent** completes, merge its work to the integration branch with a **merger subagent**, then retire the completed implementer's worktree right away so Bevy `target/` directories do not accumulate on disk. In this repository, serialize Cargo-building Bevy implementers under the 8 GB scope cap (one active Cargo builder at normal parallelism when a session hook enforces single-build serialization; overlap a second subagent only for read-only or pre-build authoring work). Before merging a review repair that changes code earlier tickets share, review the repair's delta and rerun the merged behaviour it touches (in this repository, `scripts/native-routes` with those routes).

6. If this changes the **frontier** of available tickets, kick off more **implementer subagents** to work on the new tickets. This allows for maximum concurrency.

7. Once all tickets are complete, call the Skill tool with `code-review` on the integration branch. Fix all issues raised by the code review in a single fresh **implementer subagent**.

8. Mark an authorized draft ready after verification. When the graph holds a `ready-for-human` ticket, hold the merge and every ticket closure until the owner records that ticket, and finish and verify everything else meanwhile. Reconcile the accepted scope and close completed tickets through the [tracker workflow](../../../docs/agents/issue-tracker.md#draft-publication). If publication awaits a decision, report the integration branch and record the decision needed in the handoff.

9. Clean up all **implementer subagent** worktrees.
