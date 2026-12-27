# Verification

## The check

Run `scripts/check` before publishing. Hosted CI runs the same script on every pull request. It needs no display and no card artwork. It refuses tracked Python, checks formatting, the shared `unfolded-tabletop` pins and the one Bevy and wgpu version, runs Clippy, and tests the rules, saves, manager roles, tabletop input, layout and playback, and the launcher.

While iterating, run only what the change touches:

```sh
cargo test --locked --no-default-features --test game_two    # rules, saves and managers; builds no Bevy
cargo test --locked --bin baseball-highlights-unfolded field # the headless tabletop tests under src/tabletop
```

Give a second checkout or worktree its own `CARGO_TARGET_DIR`. A shared one can overwrite this checkout's test executables.

## Look at the game

An agent seat plays through the same table as the window and can write a picture of it at 1280 × 800. It needs Vulkan and the [card collection](../foundation/content.md#set-up-the-card-collection-for-ordinary-play), and opens no window. Use a scratch save.

```sh
printf '%s\n' '{"op":"observe"}' '{"op":"capture","path":"/tmp/sf.png"}' '{"op":"quit"}' |
    cargo run --locked --quiet -- --assets local/issue-43/assets --agent-seat sf --seed 61 --save /tmp/seat.json
```

To act, send `{"op":"activate","revision":N,"choice":"..."}` with the revision and a choice from the last reply. To start late in a World Series, pass a save from `scripts/stage-world-series` ([playtest instructions](../playtesting.md#start-late-in-a-world-series)). Add checked-in seat tests to `src/tabletop/controls/seat_tests.rs`.

## Tests that draw the game

There are none, and no route drives the real window. Jon judges the window in play. Add such a test only to fix a fault that Jon or an agent has found (Jon, 2026-12-27, [#361](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/361)). The harness that drove the window before then is readable at commit `df3ed8b`.
