# Playtesting Baseball Highlights

Start with the [ordinary two-window launch](../README.md#play-on-ubuntu). For a complete guided series, follow the [earned two-game walkthrough](specs/two-expert-games.md#play-the-earned-two-game-seed-61-route). Use the same build and collection when continuing a saved position.

## Controls and save recovery

Hover or focus a card to read its symbols. Click it or press Enter while it has focus to select it. Use Tab and Shift+Tab to move between controls and Escape to dismiss card help. **Skip** or Space ends a shuffle or deal animation. Right-drag on the field or use arrow keys to orbit. Use the wheel or `=` and `-` to zoom, and Home to reset the camera. See the [stadium source and export instructions](../art/stadium/README.md).

The two-window launcher creates its save in the system temporary directory or `$TMPDIR`. Before cleaning that directory, copy the save and its `.previous` sibling, if present, to a directory you keep. Replace the `--save` value in the printed resume command with the copy's absolute path. Resume uses an existing file.

To launch a single desktop seat, use `cargo run --locked -- --assets DIRECTORY`. Its ordinary default save is `baseball-highlights-unfolded/expert-game-one.json` under `$XDG_STATE_HOME` or `~/.local/state`. Add `--seat ny` to open NY instead of SF, or `--save FILE` with an unused path to start a separate series. `--agent-seat sf` and `--agent-seat ny` expose the corresponding views and choices over JSON lines.

If a save is missing or damaged, recover its previous decision into an unused path:

```sh
cargo run --locked -- --assets DIRECTORY --recover-from /path/to/original.json --save /path/to/recovered.json
```

The game reads `original.json.previous` and keeps the original files. Keep any review flag when recovering or reopening a review save. To reopen the recovered position, use `--save /path/to/recovered.json` on its own with the same collection and mode.

## Play seed 53 to an earned Buy Round

Start from the checkout with the complete card collection. Use the same `--assets` path as for the ordinary launch.

```sh
scripts/play-two-seats --game-one --seed 53 --assets "/path/to/audited/cards"
```

1. Choose **Keep six** in both windows. Starting with NY, alternate turns and **Play** the top-left remaining card until both hands are empty.
2. In NY, choose **Decline Save**. SF wins **4–3**. In SF, choose **Open Buy Round**, then **NY buys first**.
3. In NY, sign **Mini Motor CX** and then **Frankie Foxx**, both from slot 5. After each signing, choose the last **In Play** card and **Send to Minors**. Choose **Finish buying** in NY and then in SF to reach **Buy Round complete**.

## Follow the signings into game two

The no-argument two-window launcher opens a copy of the reviewed Buy Round fixture. Give it the [recovered review collection](foundation/content.md#restore-the-default-collection) or another compatible audited pack.

```sh
scripts/play-two-seats --assets "/path/to/audited/review-cards"
```

1. In SF, choose **SF buys first**. Inspect **Peewee Rizzuto** in slot 2 and **Frankie Foxx** in slot 5. Both cost $4. Sign Foxx. **Mickey Maris** fills slot 5 and SF has $2 left. Inspect **Rookie Natural** in the second In Play slot, choose **Send to Minors**, and finish buying.
2. In NY, sign **Mickey Maris**, check that **Babe Bench** fills the slot, demote **Veteran Natural** in the second In Play slot, and finish buying. Both clubs should have 10 in the Lineup and 5 in the Dugout.
3. In SF, open both public Dugouts, then choose **Start Game 2**. NY hosts and leads 1–0. Play **Veteran Natural** from the top middle of SF's hand. In NY, play **Mickey Maris** from the top left. Maris cancels SF's single and threatens a single and a home run. In SF, play **Frankie Foxx** from the top left.
4. **Cancel single** previews one run for NY and empty bases. **Cancel home run** previews a 0–0 game with Maris on first. Confirm **Cancel home run** with **Use Glove**. Both windows should show Maris on first and Foxx's double waiting at home.

To open only the Buy Round, use `cargo run --locked -- --review-buy-round --assets DIRECTORY`. Its default state filename is `expert-buy-round.json` in the same directory as the ordinary save. For an independent replay, add `--save FILE` with an unused path. Retain `--review-buy-round` when reopening either seat.

## Review the Glove decision

Run `cargo run --locked -- --review-glove --assets DIRECTORY` with the review collection. NY leads 2–1 with an Average runner on second. Select either outcome to preview it while the live field holds. Commit **Cancel single** for NY 4–SF 1 and empty bases, or **Cancel home run** for NY 3–SF 1 with Mickey Maris on first. SF's single waits at home, and the Scorebook records the committed events. The review ends after this play.

Use the same mode and save to reopen. Add `--seat ny` in a second window to follow the public field. The default save is `glove-review.json` in the same directory as the ordinary save. Use `--save FILE` with an unused path to try the other outcome.
