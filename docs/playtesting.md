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

The game reads `original.json.previous` and keeps the original files. A finished World Series keeps its final position there too, so recovering it opens on the World Series result. Keep any review flag when recovering or reopening a review save. To reopen the recovered position, use `--save /path/to/recovered.json` on its own with the same collection and mode.

## Play against a talking manager (Claude Code or Codex)

Play one club in a single tabletop window while two isolated Claude Code (`claude`) or Codex (`gpt-6.2-sol`) sessions run the opposing club's **Choice** role and **Public Talk** role. Both roles stay outside the checkout and never read save files or hidden cards.

### 1. Install folders and launch one seat

Build the helper binaries and install the isolated role folders once under `${XDG_DATA_HOME:-$HOME/.local/share}/baseball-highlights-unfolded/manager` (or a custom `--manager-dir DIRECTORY`):

```sh
cargo build --locked --bins
cargo run --locked -- --install-manager-folders
```

Launch your seat (`sf` or `ny`) against Claude Code (`--opponent claude-code`) or Codex (`--opponent codex`). Pass `--save FILE` with an unused path to start a separate series (and optionally `--seed N` or `--manager-name NAME`); asset and save paths with spaces are supported, and launching with `--opponent claude-code` automatically adds read-deny scoping for custom save locations to both Claude Code role folders:

```sh
cargo run --locked -- --assets "/path/to/audited/cards" --seat sf --opponent claude-code --save "/path/to/series.json"
```

Replace `--opponent claude-code` with `--opponent codex` to launch against Codex.

### 2. Guided Join 1 (Choice), Guided Join 2 (Public Talk), and Press Box controls

Keep the game window open and follow the two blocks printed in the startup banner in two separate sessions of the chosen provider:

- **Guided Join 1 (Choice role):** Open Claude Code in the printed `choice/claude-code` folder (or Codex in `choice/codex`, started as `codex -m gpt-6.2-sol -c model_reasoning_effort=high` for both roles) and paste the printed `baseball-manager-choice --socket ... join <club>` command. This session sees only the opposing club's legal choices and private hand/On Deck card.
- **Guided Join 2 (Public Talk role):** Open a second session in the printed `talk/claude-code` folder (or `talk/codex`) and paste the printed `baseball-manager-talk --socket ... join` command. This session sees only public game facts and the Press Box transcript; it has zero authority over plays or purchases.

In Claude Code, each role runs `join`, `choose`, `reply`, `remark`, and `observe` in the foreground (without `--wait`) and runs `wait` in the background (`run_in_background`) so Claude Code wakes when the next decision or message arrives. In Codex, each role uses `--wait` with the long-poll instructions installed in `AGENTS.md`.

Inside the tabletop window, use the **Combined Press Box** dock (which labels the manager's provider as **Claude Code** or **Codex**):

- **Open Press Box / Close:** Toggle between the compact bottom strip and the docked right-hand Press Box without dropping your typed draft or your selected card on the stage.
- **Composer:** Click the composer box to focus it, type a public message, press **Enter** (or click **Send**) to send, and press **Escape** to blur back to tabletop keys.
- **Transcript:** Messages wrap cleanly and scroll with the wheel or Up/Down controls while keeping unread counts visible when collapsed.
- **Mute / Unmute:** Pause or resume Press Box replies at any time; muting persists across restarts and never blocks baseball play.
- **Retry / Dismiss:** If a message's delivery becomes uncertain across a restart or disconnect, click **Retry** to re-deliver the pending exchange or **Dismiss** to clear it cleanly.

### 3. Reopen, provider binding, and previous-boundary recovery

Each series binds its provider (`claude-code` or `codex`), opposing club, and manager name in `<save>.manager.json`. To reopen the same series and Press Box conversation after closing the window (preserving the transcript, mute state, and manager binding), use the POSIX-quoted command printed in the startup banner:

```sh
cargo run --locked -- --assets "/path/to/audited/cards" --save "/path/to/series.json" --seat sf --opponent claude-code
```

If you pass the wrong `--opponent` flag when reopening or recovering a series (for example `--opponent codex` on a Claude Code save, or `--opponent claude-code` on a Codex save), the launcher stops before modifying any game or companion files, names the stored manager, and prints the corrected reopen command.

After reopening, reconnect the Choice and Public Talk sessions using the newly printed socket paths in the startup banner. In Claude Code, check first whether a previous background `wait` is still running; if the table restarted, rejoin Choice with `--player <saved>` and rejoin Public Talk with `join`.

To recover the previous committed decision into a fresh unused save path (rolling back both `original.json.previous` and its companion `original.json.manager.json` to the recovered revision while leaving all original files untouched):

```sh
cargo run --locked -- --assets "/path/to/audited/cards" --recover-from "/path/to/original.json" --save "/path/to/recovered.json" --seat sf --opponent claude-code
```

### 4. Owner checkpoint

To verify the live single-window Press Box loop on a saved pre-transition position:

1. Reopen the saved position with `--save FILE --seat sf|ny --opponent claude-code` (or `--opponent codex`) and reconnect Guided Join 1 (Choice) and Guided Join 2 (Public Talk).
2. Click **Open Press Box**, click the composer, and send a public message while a baseball decision is waiting for you.
3. Commit your baseball choice on the stage **before** the Press Box reply arrives, confirming talk never blocks play and never alters game state.
4. Read the opposing manager's grounded public reply in the Press Box transcript, then click **Mute** and **Unmute** to confirm the status pill updates cleanly.
5. Quit the window and reopen the exact same `--save` command to confirm the table position, Press Box transcript, and manager identity reload intact.

## Start late in a World Series

A deterministic series writes staged saves, so you can reach the end of a World Series without replaying ten games. Stage them from the checkout you launch, in a directory that holds none of them yet:

```sh
scripts/stage-world-series "/path/to/world-series"
```

The command prints each save's absolute path:

| Save | Position |
| --- | --- |
| `between-games-7-8.json` | Between Games 7 and 8, NY leading 4–3. |
| `game-10-final.json` | Game 10's final Scorebook, tied 5–5. The owner checkpoint below starts here. |
| `codex-late-series.json` | The same Game 10 final, in its own file for the live Codex checkpoint. |
| `game-11-start.json` | The deciding Game 11, just started at 5–5. |
| `series-over.json` | NY won the World Series 6–5 in Game 11. It opens on the result page. |

Open one through the ordinary launch with either seat and either provider, for example:

```sh
cargo run --locked -- --assets "/path/to/audited/cards" --save "/path/to/world-series/game-10-final.json" --seat sf --opponent claude-code
```

Playing changes the save, so stage again into another directory for a fresh copy. Saves from another build may be refused; stage them again with the build you play.

### Owner checkpoint: the last Buy Round and Game 11

1. Open `game-10-final.json` as above, with the seat and provider you want to judge. Join both manager roles from the banner.
2. Finish Game 10's final Scorebook and play its Buy Round. Between games, the series ticket shows ten games at 5–5 with Game 11 outlined. Start Game 11.
3. Play Game 11 to the end. Its final Scorebook names the World Series winner and offers **Open World Series result** instead of a Buy Round.
4. Open the result page. Check the ticket's eleven games, Home bands and runs, and both clubs' wins. Choose **Back to the final play**, then **Open World Series result** again.
5. Talk with the manager in the Press Box. Its Choice role has been told the series is over and has left; its Public Talk role still answers.
6. Choose **Leave the ballpark**. Reopen with the printed command and check that you land on the result page.
7. Record your judgement of readability, the ticket and the ending, including anything to change, in the checkpoint issue.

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

## Review an empty Free Agent Deck

Run `cargo run --locked -- --review-last-free-agent --assets DIRECTORY --save FILE` with an unused save path. Only **Mickey Maris** is left in the Free Agent Deck. In SF, choose **NY buys first**. In NY, sign **Peewee Rizzuto** from slot 2: Maris fills the slot and the deck reads **Empty**. Demote, then sign **Frankie Foxx** from slot 5. Following the owner's ruling, slot 5 stays empty, with no face, price or **Sign**. Demote and finish buying. In SF, **Maury Aparicio** in slot 6 can still be signed, and slot 6 then stays empty too. The review ends after buying. Retain `--review-last-free-agent` when reopening or recovering its save.

## Review the Glove decision

Run `cargo run --locked -- --review-glove --assets DIRECTORY` with the review collection. NY leads 2–1 with an Average runner on second. Select either outcome to preview it while the live field holds. Commit **Cancel single** for NY 4–SF 1 and empty bases, or **Cancel home run** for NY 3–SF 1 with Mickey Maris on first. SF's single waits at home, and the Scorebook records the committed events. The review ends after this play.

Use the same mode and save to reopen. Add `--seat ny` in a second window to follow the public field. The default save is `glove-review.json` in the same directory as the ordinary save. Use `--save FILE` with an unused path to try the other outcome.
