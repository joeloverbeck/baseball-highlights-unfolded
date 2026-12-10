# Baseball Highlights: 2045 Unfolded

An Ubuntu-first tabletop baseball game built in Rust. Play the San Francisco–New York Expert World Series in a 3D ballpark: the first club to six wins takes it, in up to eleven mini-games, with an earned Buy Round between games and the resulting rosters carrying into the next. Play both clubs in two local windows, or play one club in a single window against a talking Codex or Claude Code opposing manager in the Press Box. See the [product plan](docs/foundation/product.md) for the broader roadmap.

## Play on Ubuntu

You need Rust 1.100, a Vulkan-capable graphics adapter, X11 access, and `xdotool` (for the two-window launcher). You also need an authorized copy of the [complete audited card collection](docs/foundation/content.md#set-up-the-card-collection-for-ordinary-play). Card artwork is kept outside Git. Without the pack, the game stops before opening a save.

### Two-window local match

From the checkout, replace the path with the folder containing the collection's `SHA256SUMS` file and run:

```sh
scripts/play-two-seats --game-one --assets "/path/to/audited/cards"
```

Keep the terminal open. Switch between **Baseball Highlights / SF** and **Baseball Highlights / NY** as each club acts. In each window, choose **Keep six** or select a player and choose **Set On Deck**. The Visitor makes the first play.

The launcher prints the shared scratch save path and a `Resume:` command. Use that command while the save is available to reopen both windows on the same position with the current build. Run the launch command above again for a fresh series.

### Single-window match against a talking manager (Claude Code or Codex)

Build the helper binaries and install the isolated opposing-manager folders once, then launch your seat (`sf` or `ny`) with `--opponent claude-code` or `--opponent codex`:

```sh
cargo build --locked --bins
cargo run --locked -- --install-manager-folders
cargo run --locked -- --assets "/path/to/audited/cards" --seat sf --opponent claude-code
```

Use `--opponent codex` in place of `--opponent claude-code` to play against Codex. Pass `--save FILE` with an unused path to start a separate series (paths with spaces are supported).

The startup banner prints the exact Guided Join 1 (Choice) and Guided Join 2 (Public Talk) folders and commands for the selected provider, plus the exact reopen command (`--save FILE --seat sf --opponent claude-code|codex`) to resume the same save and Press Box transcript after a restart.

See [playtest instructions](docs/playtesting.md) for controls, save recovery, Press Box usage, the guided Claude Code and Codex checkpoints, and staged saves that start late in a series. The [seed-61 walkthrough](docs/specs/two-expert-games.md#play-the-earned-two-game-seed-61-route) goes through the first two mini-games.

### Finish a World Series

The game that gives a club its sixth win ends the series. Its final Scorebook offers **Open World Series result** in place of the Buy Round. The result page shows every game on the series ticket and both clubs' wins. **Back to the final play** returns to that Scorebook, and **Leave the ballpark** closes the window. The opposing manager makes no more choices, but it still talks in the Press Box.

Reopening a finished series, with the `Resume:` or reopen command, lands on the result page. To play another series, launch again with `--save FILE` at an unused path. The two-window launch command above always starts a fresh series.

## Repository checks

Run `scripts/check` for the display-independent checks. See the [verification guide](docs/agents/verification.md) for delivery and native tests, the [competitive rules](docs/foundation/rules.md) for gameplay, and [GitHub Issues](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues) for active work.

Original project code is [MIT licensed](LICENSE). Matt Pocock’s skills carry their [upstream license](.claude/skills/LICENSE).
