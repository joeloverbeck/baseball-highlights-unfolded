# Native visual, animation, layout, and smoke-check work

Disclosed reference for [`implement`](SKILL.md). Read when a ticket changes desktop visuals, native decision layouts, animated transitions, native decision transitions, or `frame-check` smoke checks.

## Visual diff discipline

For visual work, start with filenames, diff stats, and targeted excerpts. Reserve tool output for the captures needed to verify the affected behavior.

## Rendered asset checks

When an asset change affects pixels used by a smoke check, identify the affected predicate and every route that uses it. Before full delivery, use [native capture](../../../docs/agents/verification.md#one-off-native-replay) to render the smallest relevant saved position on the candidate. Capture each affected seat and a nearby frame where the checked feature is absent. Use the [frame-check loop](#smoke-frame-check-redgreen-loop) to verify that the predicate accepts the intended appearance and rejects the nearby frame.

## Native decision transitions

Before editing a native decision transition, record the choices and inspections available to each affected seat at the fixed point. `--agent-seat` with `--seed` prints a seat's view of a seeded position as JSON. Replay that position on the candidate before the full smoke. When returning from a read-only inspection, verify the pending decision, any selected card, and the save bytes match their state before inspection.

## One-off native replay

For a one-off native replay, use the [capture command for clicks or the named route's launcher for timed keyboard input](../../../docs/agents/verification.md#one-off-native-replay). Start with [`ManagerSeat::observe`](../../../tools/src/seat.rs) to settle before reading controls, and [`Desktop::resize_sync` and `Desktop::click`](../../../tools/src/desktop.rs) to wait for redraw and deliver a press.

## Animated transitions

For animated transitions, read the [decision and motion rules](../../../docs/foundation/design.md). Before editing, record what each seat can see and do during each affected beat, the legal action you will exercise while motion is active, what **Skip** exposes, and the final position the spec or parent requires for this ticket. At minimum size, exercise the action during motion and check the widest affected label and reveal timing in both the in-progress and settled frames. A decision panel can appear before playback settles. Check a playback signal in both frames, such as **Skip** visible during motion and gone after Space. When checking **Skip**, compare the settled position and committed save bytes with reopening. Verify the specified final position at the approved sizes before exact review.

## Native decision layouts

Before changing a native decision layout, open the selected frame and any accompanying interactive study from the [design foundation](../../../docs/foundation/design.md). Record what each affected seat can see and do, including pointer and keyboard inspection, how it dismisses help, and which actions stay available. For card decisions, keep printed information on the face, mark selection on the card, reuse the approved symbol tooltip for explanations, and give the primary action a stable control. Follow the foundation's alternatives workflow for a new layout. Exercise the selected interactions in the same real position at minimum size, including the widest label or price and pointer travel from inspection to action, before replaying the other sizes.

## Smoke frame-check red/green loop

For a smoke frame check, the red/green loop is [`scripts/frame-check` on retained captures](../../../docs/agents/verification.md#frame-checks). Routes and the harness tests import a check's constant directly, so grep the constant across `tools/src` and `tools/tests`, then grade and rerun every route that uses it. Compare a shared check's verdicts on every retained capture with `scripts/frame-check --baseline`.

## Native sweeps

Run a native sweep from a committed tree, or pass a retained run's `--executable`, so `source.txt` names the tested commit (passing `target/debug/…` leaves `source.txt` without a commit, so `scripts/frame-check` skips its captures). For desktop changes, choose the native route before running the smoke. Start with the affected decision, the most demanding window sizes, and one neighboring decision the change could disturb. Expand to the broader matrix when the change reaches those behaviors or the approved spec calls for it. Use [native wait timings](../../../docs/agents/verification.md#native-wait-timings) to localize a stall. Before exact review, complete the affected routes at the sizes in the approved spec, including default and minimum, and include the most demanding rendered position in the review brief.

## Visual handoff

When handing off a visual decision, give one short copyable command for the exact tested executable, its assets and a fresh save: a game-one or pinch-hit run's `open.sh` in its evidence directory, with the game's arguments, such as `EVIDENCE/open.sh --seed 2`. State the shortest route from launch to the decision, naming the visible controls, the expected result, and any window size needed to judge it.
