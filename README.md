# Baseball Highlights: 2045 Unfolded

An Ubuntu-first native Rust tabletop game in development. Manage a team through a competitive series against Codex or Claude Code. Make the lineup, tactical and buying decisions, talk baseball with the opposing manager, and watch the consequences unfold in a 3D ballpark.

The ordinary launch opens a fresh SF–NY Expert series or resumes its current save. A named review follows Expert Buy Round purchases into the opening of game two. See the [first playable specification](docs/specs/two-expert-games.md) for the full series work and the [original-card audit](docs/foundation/content.md#starter-card-proxies) for the eight approved starter equivalents.

## Deal game one

On Ubuntu with Rust 1.100 and a Vulkan adapter, run `cargo run --locked` from the checkout. Game one uses the [complete audited collection](docs/foundation/content.md#complete-original-free-agent-market) staged at `local/issue-43/assets` in the checkout that built the executable. Use `-- --assets DIRECTORY` to point at another copy. The game checks all required fronts and the common back before opening the save.

A fresh game shows the two Lineups and Free Agent Deck shuffling and dealing face down in the ballpark. When a blind pinch hit needs an empty Lineup, the table shows the Dugout returning to the Lineup, shuffling, and supplying the draw. Choose **Skip** or press Space to end either animation immediately. The manager controls are available during playback. Reopening a save goes straight to its committed decision.

Open the same save as NY with `cargo run --locked -- --seat ny`. Hover or focus any card in your six to read its symbols. Click a card or focus it and press Enter to select it, then choose **Set On Deck** to draw one replacement. **Keep six** leaves the hand as dealt. Through the Visitor opener, **My On Deck** shows only your own reserved face. Either manager can inspect the two-row **Buy Row** and both Dugouts, then choose **Back to hand** to return to their selection.

Both managers see Harbor Arcade from behind home plate. Right-drag inside the field or hold the arrow keys to orbit. Use the wheel over the field or press `=` and `-` to zoom. Lower the tilt for a closer view. At close zoom, tilting steeper eases the camera back to keep the park in frame. Press Home to restore the opening view. See the [editable stadium and export steps](art/stadium/README.md).

When both hands are ready, the Visitor selects an exact card and chooses **Play** in the opening desk’s footer. On subsequent turns, inspect the card you want and choose **Play** below its face. When Glove offers several targets, select a hit box to preview and choose **Use Glove** to commit. Close and reopen the save to resume a pending choice. For Pick Off or Double Play, select opposing runners by base in the Scorebook. Select a row again to clear it. Choose **Remove one runner**, **Remove 2 runners**, or **Keep all runners** to settle the pending hits. Both managers can inspect the Buy Row, their own On Deck card and both Dugouts during this decision.

After Home’s sixth card, the Visitor can **Use On Deck**, **Draw from Lineup**, or **Decline Save**. Resolve any eligible defense, including a Glove or runner choice, before Home’s remaining hits. A Save card goes to the Dugout and earns $0. Both seats see the same final runs and series win. On a tie, both teams keep their runners and draw three private cards. Read all your card faces beside the field. Hover or focus a face for symbol help below the hand. Select a card to enable **Commit from hand** in the footer, or choose **Pinch hit** when the selected card has an available source. Either manager may commit first. The Scorebook holds that choice face down while the other manager chooses, including after reopening the shared save. When both commit, the Dugout rail reveals the pair. Resolve any Home choice before Visitor's, then compare the runs after both clubs' hits settle. If the score stays tied, choose again from the remaining hand. When both hands run out, deal three more per club. A club fills its hand from the Lineup, then shuffles its Dugout if needed. If that supply also runs out, shuffle that club’s previously played extra-inning cards. The native recycle deals face down while your private hand stays available. Choose **Skip** or press Space to end the motion immediately.

For a PH-marked card, open **Pinch hit** on the opening desk or **PH** below its face on later turns. The Dugout rail shows the selected player, your On Deck face if available, and the back of the unseen Lineup top. Choose **Play normally**, **Use On Deck**, or **Draw from Lineup**. A substitution sends the selected player to the Dugout and resolves the incoming player. **Back to hand** returns to the selected card.

On the final Scorebook, each manager with an unused On Deck player chooses **Put atop Lineup** or **Send to Dugout**. Both clubs' revenue is itemized before the winner selects **Open Buy Round**. Hover over or focus a contribution to inspect the player's face. The club with less revenue chooses who buys first, and the losing club chooses when revenue is tied. Inspect an offer and choose **Sign**, then inspect an eligible In Play player and choose **Send to Minors**. The replacement offer is available in the same slot when buying resumes. Choose **Finish buying** to end your turn and expire any remaining budget. Reopen the same save to resume a demotion or inspect the completed rosters, public Dugouts, and next host.

The ordinary save is `baseball-highlights-unfolded/expert-game-one.json` under `$XDG_STATE_HOME` or `~/.local/state`. Use `--save FILE` with a new path for another series. Home is random on a fresh launch. For a reproducible opening, add `--seed 0` for NY Home or `--seed 2` for SF Home. Reopen the save without specifying its seed. Add `--agent-seat sf` or `--agent-seat ny` for the same private views and choices over JSON lines.

The [seed-61 owner walkthrough](docs/specs/two-expert-games.md#play-the-seed-61-finish) follows a real refill, sealed commitments, the winning pair and the earned Buy Round through reopening.

## Open the reviewed Buy Round

Run `cargo run --locked -- --review-buy-round` from the checkout. This review reads the private collection from `~/Pictures/Baseball Highlights: 2045 Recovered`, including the approved PhotoCraft fronts, shared back and the licensed iPad face for ST-055. See [restore the recovered collection](docs/foundation/content.md#restore-the-default-collection) to install that pack or use `--assets DIRECTORY` to select another audited collection.

SF earns $6 and NY earns $7. In the SF manager seat, choose **SF buys first** or **NY buys first**. To replay the reviewed round, choose SF. Hover over **Frankie Foxx** or move keyboard focus to his face. The help beside the face shows his printed symbols, $4 price and $2 remaining after signing. Select **Sign** below Foxx to commit. Mickey Maris takes the same slot. Inspect an eligible In Play player and select **Send to Minors** to return SF to 15 active players. Select **Finish buying** to pass the turn and expire the $2.

Open the same save with `--seat ny`, inspect **Mickey Maris**, then select **Sign** to spend $7. Babe Bench takes the slot. Choose NY’s demotion and select **Finish buying**. On **Buy Round complete**, open either team’s Dugout to inspect its five public faces. **Round history** shows both managers’ choices. Press Space to finish card motion. Use Tab and Shift+Tab to move between faces, help and actions, Enter to activate a focused action, and Escape to dismiss card help.

The review save is `baseball-highlights-unfolded/expert-buy-round.json` under `$XDG_STATE_HOME` or `~/.local/state`. Use `--review-buy-round --save FILE` with a fresh path to start at the purchase-order choice. Two desktop windows using the same save can follow each other’s turns. Retain `--review-buy-round` when reopening either seat, including an agent seat.

This development build reopens saves it can reproduce with its current rules and save format. A refused save stays in place. To start a fresh series, use `--save FILE` with a new path.

## Recover the previous decision

If the active save is missing or damaged, open its previous committed decision in a fresh save.

```sh
cargo run --locked -- --recover-from /path/to/original.json --save /path/to/recovered.json
```

The game checks `original.json.previous` against the current rules and launch mode before creating `recovered.json`. Use a destination with neither an active nor a previous record. Add the corresponding review flag for a review save. The original files stay available to you. For later launches and the other seat, open `--save /path/to/recovered.json` directly with the same launch mode.

Each new decision rotates the active save into its `.previous` record. If the existing `.previous` record is unusable, the game reports the failed write and keeps the last committed position and both files.

## Follow the signings into game two

Use the recorded starting position to repeat the same deals in two Ubuntu windows. With `xdotool` installed, run this from the checkout.

```sh
scripts/play-two-seats
```

You can also invoke the script by its absolute path from any directory. It builds from the checkout that owns the script and prints the executable, shared scratch save, and seat logs. The windows are titled **Baseball Highlights / SF** and **Baseball Highlights / NY**. On a wide display they open side by side. Use your desktop's window switcher if they overlap or you maximize one. Keep the terminal open while you play. Pass `--save PATH` to resume an existing series, `--executable PATH` to reuse a reviewed binary, or `--assets DIRECTORY` to use another audited card collection.

In SF choose **SF buys first**. Inspect **Peewee Rizzuto** in slot 2 and **Frankie Foxx** in slot 5. Both cost $4. Sign Foxx and check that Mickey Maris fills slot 5 and SF has $2 left. Inspect **Rookie Natural** in the second In Play slot from the left. Select **Send to Minors**, then **Finish buying**. In NY sign **Mickey Maris**, check that **Babe Bench** fills the slot, demote **Veteran Natural** in the second In Play slot, and finish buying. The completed round shows **10 in Lineup + 5 in Dugout = 15 active** for both clubs.

In SF open both public Dugouts, then select the pennant **Start Game 2** control. NY hosts and leads the series 1–0. Inspect **Veteran Natural** in the top middle of SF’s hand and select **Play** below its face. In NY inspect **Mickey Maris** at the top left and select **Play**. Maris cancels SF’s single and threatens a single and a home run. In SF inspect **Frankie Foxx** at the top left and select **Play** again.

Compare both Glove outcomes beside the live field. **Cancel single** previews one run for NY and empty bases. **Cancel home run** previews a 0–0 game with Maris on first. Select **Cancel home run**, then **Use Glove / Cancel home run**. Both windows show Maris on first with Foxx’s double waiting at home.

## Review the Glove decision

Run `cargo run --locked -- --review-glove` to open the high field camera as SF. NY leads 2–1 with an Average runner on second. Select either outcome to preview it while the live field holds. Select **Cancel single**, then **Use Glove / Cancel single**, for NY 4–SF 1 with empty bases. Select **Cancel home run**, then **Use Glove / Cancel home run**, for NY 3–SF 1 with Mickey Maris on first. In either case SF’s single then waits at home, and the scorecard lists the committed events in order.

Close and reopen the same save to resume. Add `--seat ny` in a second window to follow the public field as NY. The review has its own `glove-review.json` in the same state directory as the Buy Round. Use `--review-glove --save FILE` with a fresh path for the other outcome. The review ends after this play.

## Repository checks

Run `scripts/check` for the checks CI runs. It first refuses any tracked Python, naming each file: a `.py`, `.pyw` or `.pyi` file in any case, or any other file whose first line is a shebang naming python. It reads names and contents from Git's index, not the working tree. Then it checks formatting, then tests the game rules, saves, original-card ledger and game-two fixture checksum. It then typechecks the Ubuntu app and runs the headless Scorebook input and extra-inning playback tests. Last, it tests the native smoke harness in `tools/` without a display, cards or a GPU. It finishes by naming the commit it checked and whether that commit had uncommitted edits.

Every wrapper that runs the native smoke harness in `tools/` (`scripts/native-buy-round` with no flag, `--order`, `--game-two`, `--game-one` with or without a case, `--pinch-hit`, `--runner-targets`, `--market`, `--full-market`, `--signing`, `--names` and `--start-game`, `scripts/native-stadium` with and without `--camera`, `scripts/native-glove`, `scripts/native-capture`, `scripts/play-two-seats` and `scripts/frame-check`) launches it the same way, through `scripts/harness.sh`. It builds `baseball-tools`, then runs the binary at the path Cargo reports, never under `cargo run`: Cargo's `LD_LIBRARY_PATH` would reach the game and delay its first frame, which changes what a settled capture shows. The build finishes before the wrapper's `timeout` starts, so each route's deadline measures only the run. Cargo builds the harness, its capture crate and the PNG encoder crates optimised (`opt-level = 3`) even in the dev profile: the smokes grade every 3840 × 2160 frame they wait for, their frame grabs must stay as fast as the retired Python harness's (#123) for a settled capture to land where its did, and saving each waited-for capture must not carry a long route past its deadline.

Before handing off a two-seat playtest, run the exact launcher command from outside the checkout. Verify the reported executable, two distinct seat windows, and a shared save seeded from the recorded starting position.

Run `scripts/native-buy-round` on Ubuntu with Xvfb, xauth, xdotool, and the audited owner-local card collection. It uses the normal desktop binary on an isolated display in the ordinary 1280 × 800 window to exercise primary and secondary clicks, both signings and refills, close and resume on the pending demotion, both demotions, the Dugout and Minor Leagues cleanup in the save, and Round history. It prints the adapter and the temporary directory containing captures, logs, and the scratch save. Its `source.txt` names the commit it built, or the executable passed with `--executable PATH`. Use `--assets DIRECTORY` for another copy of the collection or set `WGPU_ADAPTER_NAME` to select an available Vulkan adapter.

If Xvfb reports `failed to bind listener` or `Cannot establish any listening sockets` inside an agent sandbox, retry the same smoke launcher with permission to access its isolated local X11 socket. Run it as your normal user. The sandbox can restrict socket access even when Xvfb is installed and available on PATH.

Set `BASEBALL_NATIVE_TIMINGS=1` when investigating a slow native replay. The smoke output reports elapsed wall-clock time for manager readiness, windows, expected frames, and save checks, including waits that time out. A frame timeout names the first check the last frame failed, such as the regulation `lower board` that every Glove desk capture requires (`review!` in `tools/src/glove.rs`).

Each smoke keeps its captures in the printed evidence directory. Before rerunning a smoke for a changed frame check, grade the check on those captures. For example, `scripts/frame-check order.chooser_ready --accept '~/.cache/agent-tmp/baseball-purchase-order.*/*/order.png'`. It must accept the frames it targets and reject neighboring frames, such as the observer's purchase-order page. The command names the first part of the check each rejected frame failed. `scripts/frame-check` grades the checks of the Rust harness in `tools/`; `tools/src/checks.rs` lists them. The retired Python checks, readable at commit `ca9a65f`, defined them. For example, `scripts/frame-check game_one.extra_commitment_opened --accept '~/.cache/agent-tmp/baseball-native-game-one-*/tie/*/*-extra-commitment.png' --reject '~/.cache/agent-tmp/baseball-native-game-one-*/decline/*/*final.png'`. Pass `--since COMMIT` to skip captures built before the last desk-layout change. A capture from an older layout, or from evidence without a `source.txt`, can mislead the check.

When a check follows an input, pass `capture_when` in `tools/src/wait.rs` the frame grabbed before that input as `before`. It fails at once if the checks already held on that frame, because a stale frame could then pass without showing the input.

Run `scripts/native-buy-round --game-one` for both seeded Home assignments, private setup, read-only inspections, regulation and the Visitor Save. It captures a rendered seed-0 opening, reopens NY’s pending Glove, and reaches the actual Save decision. It compares both manager seats with desktop clicks at 1080 × 720, 1280 × 800 and 3840 × 2160 for declining, drawing blind, using an On Deck Glove, and cycling a card in a 2–2 tie. Each case's expected outcome comes from one table, `SAVE_CASES` in `tools/src/game_one/save.rs`, which the manager seats, the desktop and `--replay-from` all read. The tie case checks that both seats reach **Commit an extra-inning card** with their own three faces and **Commit from hand** and **Pinch hit** disabled. It then selects each card: **Commit from hand** turns on, and **Pinch hit** turns on only for the PH-marked cards in NY's seed-61 hand. The save stays unchanged. The other three cases check the final Scorebook. The Glove check detects projection text spilling below the hit boxes.

For a single Visitor Save route, run `scripts/native-buy-round --game-one --save-case on-deck --size 1080x720`. The available cases are `decline`, `lineup`, `on-deck`, and `tie`.

After an opening layout change, run `scripts/native-buy-round --game-one --opening --size 3756x2074` for the On Deck selection and help, the Buy Row, both Dugouts, My On Deck, the reserve and the Visitor opener in both seats. It deals seed 2 and hovers each of the six offers. It fails when symbol-help text touches a row edge or is clipped by the frame. Derek Belanger's Average and PH help in slot 6 is the longest. Keyboard focus must show the same help for him. Every opening run also checks the header: the Home marker must follow its club's runs, clear of both scores. `--size` also accepts `1080x720`, `1280x800`, `3840x2160` and `3440x1440`. Repeat `--size` to check several sizes on one build; `--save-case` accepts repeats too. The full route, the opening and the Save cases run in the Rust harness, so grade their `game_one.*` checks with `scripts/frame-check`.

Run `scripts/native-buy-round --game-one --extra-inning` for the seed-61 first pair. It compares SF’s complete seat replies across NY’s three sealed commitment sources and checks reopening. The desktop replay captures both seats during Home’s pending Glove, checks the two projections for text spill, and matches the settled 3–2 save. Use `--size 1280x800` or `--size 3840x2160` for another client size. Add `--replay-from EVIDENCE` to replay the desktop from an earlier run's manager checkpoint. The case runs in the Rust harness, so grade its `game_one.extra_*` checks with `scripts/frame-check`.

Run `scripts/native-buy-round --game-one --long-extra-inning recycle` to select a private card while the 7–7 refill is in motion. Use `pinch-hit` to verify a later blind draw from the reshuffled Dugout or `finish` to drive both seats from 10–10 to SF 16–14. Repeat the same case with `--replay-from EVIDENCE --size 3840x2160` to reuse the manager checkpoint at maximized size. The `finish` case keeps the earned result in `long-extra-finish/managers.json` within the printed evidence directory. Open a scratch copy to continue from that result. The `finish` replay also checks that each previous-pair thumbnail opens its own symbol help after the private hand disclosure clears. Before the first pair it opens SF's Dugout at 10–10 and checks the header's two-digit runs against the Home marker. The cases run in the Rust harness, so grade their checks, such as `game_one.extra_ticket_ready`, with `scripts/frame-check`.

Game-one runs retain the executable and collection manifest in the printed evidence directory. `source.txt` there names the commit a fresh build compiled and whether that commit had uncommitted edits. For a supplied or retained executable, it names that file instead. A focused case writes its manager checkpoint before opening the desktop. To resume, repeat the case with `--replay-from EVIDENCE` and the same collection. Older evidence directories can supply their original binary with `--executable PATH`. Run without `--replay-from` to record fresh manager evidence for a changed build.

Run `scripts/native-buy-round --game-one --earned-buy-round --size 1080x720` for the seed-53 regulation result, two signings from slot five, the last eligible demotion after each signing, and both managers finishing. Repeat the command with `--replay-from EVIDENCE` to resume that size after its last verified choice. Use another size to replay the same manager choices from the final Scorebook. Each attempt writes a fresh evidence directory with its own scratch save.

Use `scripts/native-buy-round --game-one --earned-buy-round-after-extras --size 1080x720` for the seed-61 16–14 Scorebook, both buyers, wrapped In Play rows, fresh-destination recovery, and both reopened Dugouts. Reuse its evidence with `--replay-from EVIDENCE` to resume that size or verify at 3840 × 2160. The smoke checks the upper confirmation's clearance from the lower card and keeps all six offers visible. Grade the earned Buy Round's `game_one.earned_*`, `game_one.eligible_and_six_offers_*`, `game_one.completed_*` and `game_one.*_dugout_page` checks with `scripts/frame-check`.

Run `scripts/native-buy-round --pinch-hit` to compare all three PH choices through the two manager seats. It exercises the SF On Deck substitution and NY blind Lineup substitution at 1080 × 720, 1280 × 800 and 3840 × 2160, and checks each desktop save against the manager-seat result. Grade its `pinch_hit.*` checks with `scripts/frame-check`. The rules tests cover the empty-Lineup recycle and the six plays from Bases Loaded v5 RB 10–11.

Run `scripts/native-buy-round --pinch-hit --replay-from EVIDENCE` to repeat only NY’s 1080 × 720 rail from a full PH run’s evidence directory. It builds this checkout, or uses `--executable PATH`, and refuses evidence recorded with another executable or card collection; pass the run’s retained `baseball-highlights-unfolded` as `--executable` to replay an older build. The check returns to the selected hand card, verifies that the On Deck face owns the hover help, and compares the blind draw with the recorded manager save.

Run `cargo test --locked --bin baseball-highlights-unfolded runner_tests` for the Scorebook checks used in CI. They queue selection, focus movement and commitment in one UI update and check the Pick Off limit label. They run without a display or card art.

For a quick desktop replay of a keyboard change, run `scripts/native-buy-round --runner-targets --keyboard-only`. It opens the seed-7 Double Play at 1280 × 800 and compares the keyboard commitment with the manager-seat save. Then run `scripts/native-buy-round --runner-targets` for the full route. It exercises SF’s Pick Off and NY’s Double Play at all three client sizes and adds seed 11 at 1080 × 720, where selecting one Pick Off target disables the other until the selection is cleared. Both run in the Rust harness, so grade their `runner_targets.*` checks with `scripts/frame-check`.

Run `scripts/native-buy-round --order` to verify the offers and itemized revenue stay read-only and choose either first buyer. The check uses an isolated X11 display for the 1080 × 720 and 3840 × 2160 client sizes, then records the screenshots and seat transcript in the printed evidence directory. Its `source.txt` names the commit it built, or the executable passed with `--executable PATH`. Add `--seats-only` to check only the two manager seats.

Run `scripts/native-buy-round --market` for six stable offers, beside-card help, pointer and keyboard input, and an unaffordable offer. Run `scripts/native-buy-round --signing` for signings, transfers, both demotions and recovery. It also reads each seat's face-down piles. The restored SF demotion checks both Scorecard rows, the action and all six unobscured offers. Both routes exercise the manager seats and native X11 clients at 1080 × 720 and 3840 × 2160.

The [complete Free Agent review](docs/foundation/content.md#complete-original-free-agent-market) uses an owner-local staged collection and private print audit. Run `scripts/native-buy-round --full-market --assets local/issue-43/assets --printed-audit local/issue-43/printed-market.csv --provenance local/issue-43/provenance.json` to inspect all sixty offers, sign and refill slot 4, and exercise refusals for missing or changed artwork.

Add `--smoke` to check the page-2 signing and refill at the minimum and default client sizes, then reopen the completed Buy Round at the default size. For a review, pass the same `--executable` path to `--market` and `--full-market` and compare the binary digests in their `inputs.sha256` files.

Run `scripts/native-buy-round --names` to choose each of SF's two Rookie Natural starters by name through the manager seat, replay the same presses in the 1280 × 800 window, and reopen the save as the same physical card. Seat labels must name the player without a collector number.

Run `scripts/native-buy-round --game-two` for the full Foxx and Maris replay from buy order through Glove. Both JSON-lines seats and normal X11 clients at 1080 × 720 and 3840 × 2160 exercise the route. The test checks both Glove previews, the save digest after each replayed click and the final saves byte for byte. The printed evidence directory contains the control trace, captures, scratch saves and SHA-256 digests for the executable and starting position. Open a scratch copy of its `sf-hand-position.json` for additional card inspections.

Run `scripts/native-buy-round --start-game` to inspect both public Dugouts from both seats and start game two. It verifies the modified opening hands and exercises the ordinary X11 window at 1080 × 720 and 3840 × 2160. Add `--seats-only` to check the manager seats without the window.

Run `scripts/native-stadium` to replay the Visitor opener through both manager seats and the ordinary X11 app at 1080 × 720, 1280 × 800 and 3840 × 2160. The route checks the exact physical card, private hands, keyboard inspection, slow pointer travel across all six card gaps and the anchored stadium. It compares the base regions before and during hand help. It saves captures, the measured geometry, the manager transcript and the executable digest in the printed evidence directory. Add `--binary PATH` to use an existing desktop build or `--assets DIRECTORY` for another audited collection.

Run `scripts/native-stadium --camera` for close zoom, centering, clearance at both orbit limits, pitch changes, and Home in the ordinary Expert app. It reopens a seed-0 On Deck decision and a live match, each at 1080 × 720 and 3756 × 2074. Add `--binary PATH` to use an existing desktop build or `--assets DIRECTORY` for another audited collection. The command prints the local directory with captures and does its work on scratch saves.

Run `scripts/native-glove` with the same prerequisites to exercise both Glove commitments from the game-two and practice positions at both client sizes. It checks preview switching, the NY observer and reopening and recovering the pending SF choice. Its `source.txt` names the commit it built, or the executable passed with `--executable PATH`, and `scripts/frame-check` grades its desk captures with the `glove.*` checks.

For a position no route reaches, run `scripts/native-capture --seed N` or `--save FILE` with `--size` for each client size. It captures the settled window in a printed evidence directory, on a scratch copy of the save. Add `--click X,Y` in client pixels with a single `--size`, and `--crop header` for header strips without card faces. A click that changes the save fails the capture unless you add `--allow-change`. Add `--seat ny` to open NY's window instead of SF's, `--assets DIRECTORY` for another audited collection, and `--executable PATH` to reuse a tested build.

## Project documents

- [Game and opponent](docs/foundation/product.md)
- [Competitive rules and verification](docs/foundation/rules.md)
- [Expansions, coaches, parks and promos](docs/foundation/expansions.md)
- [Components, card custody and coverage](docs/foundation/content.md) and [per-card implementation ledger](docs/foundation/card-content.csv)
- [Design and native authoring](docs/foundation/design.md)
- [Shared code, source inspection and migration order](docs/foundation/engineering.md)
- [Rules sources and rulings](docs/foundation/sources.md)
- [Repository constitution](docs/principles/principles-for-repos.md)

See [the starter-card decision](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/1), [ongoing card coverage](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/2), and [the first playable](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/3). Original project code is MIT licensed. See [LICENSE](LICENSE). Game assets, publisher PDFs and Workshop source stay in owner-local storage. Matt Pocock’s skills carry their [upstream license](.claude/skills/LICENSE).
