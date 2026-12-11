---
name: implement
description: "Implement a piece of work based on a spec or set of tickets."
disable-model-invocation: true
---

Implement the work described by the user in the spec or tickets.

1. If the user passes a ticket reference, fetch it from the issue tracker and state its title before starting. If the reference is ambiguous, ask.

2. Choose the commit destination at activation. Use a topic branch for authorized PR work and follow the [issue tracker workflow](../../../docs/agents/issue-tracker.md). For a ticket the owner selected for the [early CI draft pilot](../../../docs/agents/issue-tracker.md#early-ci-draft-pilot), record the draft authority at activation. For local work, identify the intended branch and confirm authority for any direct commit to the default branch before editing. Before editing, record two activation facts in a comment on the active issue, and carry them into the PR body:
   - **Displaced direct work** (`WORK-1`), for enabling, research, governance, migration, substrate or adjacent work: what the owner's activation names, or "not named by the owner".
   - **`WORK-3` count**: the issues closed since the last acceptance-bearing primary-path increment, by number. At the limit (three by default), ask the owner to continue with a renewed allocation bound.

3. Load only the branch references that apply:
   - Work changing `unfolded-tabletop`: read the [shared compatibility instructions](https://github.com/joeloverbeck/unfolded-tabletop/blob/main/docs/agents/consumers.md#compatibility-checks) at activation to select consumer checks, preflight inputs, and plan verification.
   - Desktop visuals, animated transitions, native decision transitions or layouts, `frame-check` loops, one-off native replays, or visual handoffs: read [`native-visual.md`](native-visual.md) before editing.
   - Testing modified Rust code in a scratch checkout: [isolate Cargo's output](../../../docs/agents/scratch-cargo.md).

4. Call the Skill tool with `tdd` where possible. Run typechecking, focused tests (`cargo test --locked ...` or `scripts/check --changed-since`), and `cargo fmt --all` regularly while iterating.

5. Before the first native smoke:
   - When changing system registration or resources shared by desktop and headless seats, run the [headless tabletop tests](../../../docs/agents/verification.md#repository-checks).
   - When changing seeded series setup or save replay, run `cargo test --locked --no-default-features --test game_two` (opens the documented Expert scratch save through replay admission).

6. Once formatting and focused tests pass, commit your candidate to the branch selected at activation. Verify and review that exact commit in this order:
   - Preview obligations with `scripts/check --delivery --list --base main`.
   - Verify the changed acceptance behavior at its normal entry point. When it needs native proof, use the smallest applicable replay or route at the required sizes with `BASEBALL_NATIVE_TIMINGS=1`. Record the verdict and evidence path. Resolve failures in this focused proof before starting delivery or exact review.
   - If the commit is classified `NATIVE-IMPACTING` or `UNCERTAIN`, run `scripts/delivery-detached RECORD_DIR --base main` using the [delivery verification guide](../../../docs/agents/verification.md#delivery-verification). For changes to the launcher, recorder route, delivery checkout guard, or their probes, finish the relevant host probes and exact review before starting full delivery. For other changes, run exact review and delivery in parallel. If review requires edits while delivery is active, stop the printed service and wait for its scope to exit before editing.
   - Otherwise run `scripts/check`, then call the Skill tool with `code-review` on the committed candidate.

7. Finish verification and `code-review` on the final committed SHA before handing off or publishing. Follow any early CI draft boundary recorded at activation. If review repairs change code, commit the repair, re-verify, and run any delta review required by `code-review`. For a wording-only repair, compare the final head to the focused evidence's SHA with `scripts/check --delivery --list --base SHA`. If the plan confirms the native inputs are unchanged, carry forward the focused replay and record its tested SHA. Run delivery against the live base for the final head.
