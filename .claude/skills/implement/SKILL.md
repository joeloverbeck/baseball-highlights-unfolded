---
name: implement
description: "Implement a piece of work based on a spec or set of tickets."
disable-model-invocation: true
---

Implement the work described by the user in the spec or tickets.

If the user passes a ticket reference, fetch it from the issue tracker and state its title before starting. If the reference is ambiguous, ask.

For visual work, start with filenames, diff stats, and targeted excerpts. Reserve tool output for the captures needed to verify the affected behavior.

Before editing a native decision transition, record the choices and inspections available to each affected seat at the fixed point. Replay that position on the candidate before the full smoke. When returning from a read-only inspection, verify the pending decision, any selected card, and the save bytes match their state before inspection.

Before changing a native decision layout, identify what each approved component contributes. For card decisions, keep printed information on the face, mark selection on the card, reuse the approved symbol tooltip for explanations, and give the primary action a stable control. For new layouts, follow the alternatives and selection workflow in `docs/foundation/design.md`. Compare the same real position at the minimum window size, including the widest relevant label or price and pointer travel from inspection to action.

Call the Skill tool with "tdd" where possible, at pre-agreed seams.

Run typechecking regularly, single test files regularly, and the full test suite once at the end. For desktop control changes, use the README smoke command as soon as the path works. Check the changed controls and labels at the default and minimum supported window sizes before review.

For a rule probe in a modified scratch checkout, set `CARGO_TARGET_DIR` to a scratch-only path and isolate any separately configured Cargo build directory. Run the normal suite from the owning checkout with its own build output.

For changes to seeded series setup or save replay, run `cargo test --locked --no-default-features --test game_two` before the first native smoke. It opens the current documented Expert scratch save through replay admission.

Once done, call the Skill tool with "code-review" to review the work.

Commit your work to the current branch.
