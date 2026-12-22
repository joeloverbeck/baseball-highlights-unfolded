# Repository verification

Run commands from the checkout unless a recipe says otherwise. Use a clean, committed checkout for delivery evidence. Record the command, candidate revision and result in the issue or PR. For failures, keep the full log and include the failing check and relevant excerpt.

## Repository checks

Use `scripts/check` for the display-independent suite. It checks the Git index for tracked Python, lints `scripts/`, `tools/tests/delivery-detached.sh`, and `.githooks/pre-commit` via `scripts/lint-shell` (requires `shellcheck` on `PATH`, preinstalled on GitHub Ubuntu runners), checks formatting, verifies all `unfolded-tabletop` pins across `Cargo.toml` and `tools/Cargo.toml`, checks that `Cargo.lock` holds one Bevy version and one wgpu version with `wgpu-hal` from `unfolded-tabletop`'s patch ([its ADR 0001](https://github.com/joeloverbeck/unfolded-tabletop/blob/c0a41fd1823465196852102811e16917beb7f81e/docs/adr/0001-keep-every-game-on-the-newest-bevy.md)), runs rules, save, repository path and card-ledger tests, runs Clippy, verifies bare `cargo run --locked --quiet -- --help` via `default-run`, and tests tabletop input, motion and the native harness without a display or card artwork. Before opening or merging a pull request, run `scripts/check-pr-base` to verify `HEAD` contains live `origin/main`. Use `git config core.hooksPath .githooks` once per clone to enable the Python and formatting checks before commit. When running Cargo from a scratch checkout or worktree, see [scratch-cargo.md](scratch-cargo.md). Prefer `git grep` or `rg` over `grep -rn` across sibling checkouts so `target/` and `.git/` are skipped, and pass `-q` to routine `cargo test` runs when per-test lines are not needed.

For focused iteration, use `scripts/check --changed-since REV` or `scripts/check --select SELECTOR...` (`--exact` selects exact test names). `--list` previews a plan. The runner reports the selected tests, why they were included, and any uncertain or non-test changes. A focused result covers those tests. `--changed-since` also runs the workspace Clippy when a Rust source or Cargo manifest changed, and, for any change, every test of a target that runs `git ls-files` (`tests/named_paths.rs`, `tools/tests/delivery.rs`). Run `cargo test --locked --bin baseball-highlights-unfolded runner_tests` for the focused headless Scorebook keyboard checks. Tabletop tests under `src/tabletop` build into that binary, so filter them with `--bin baseball-highlights-unfolded`; `--lib` runs the rules, assets and manager tests without them.

Hosted CI also checks X11 resize redraw under Xvfb. To run that regression locally:

```bash
xvfb-run -a cargo test --locked -p baseball-tools --lib resize_waits_for_the_client_to_paint_the_bottom_strip -- --ignored
```

The geometry report regression checks root-relative client coordinates after reparenting and resizing on a second X11 screen:

```bash
xvfb-run -a -s '-screen 0 640x480x24 -screen 1 640x480x24 -nolisten tcp' \
  cargo test --locked -p baseball-tools --lib geometry_report_tracks_the_client_inside_its_frame_on_screen_one -- --ignored
```

## Delivery verification

```sh
scripts/check --delivery --base REV --list
scripts/check --delivery --base REV --record-evidence PATH
```

Use the live comparison base. The runner inspects native build and runtime inputs, including embedded documents. It reports hosted CI obligations, equipped-machine routes (`buy-round`, `glove`, `stadium`), and the reason for every skip. Unrelated docs and agent client configuration (`.claude/`, `.agents/`, `.codex/`, `.mcp.json`) still undergo hosted checks. An uncertain change or an unresolved base requires the full delivery suite. `scripts/native-routes --list` lists optional routes. `--full` (alias `--fresh-full`) bypasses comparison skips and prior evidence, `--assets DIRECTORY` selects the audited collection, and `--verbose` includes the full pre-execution plan, per-binary test output, and individual passing test lines. Run `scripts/check --help` for the supported check forms.

Pass repeatable `--reuse-evidence PATH` with files or directories of earlier run, detached job, or shard records. Reuse requires completed, successful evidence from a clean tree and the expected input fingerprints. Native results also require matching asset and renderer fingerprints. A narrow, audited trial lets clean revisions carry forward qualifying native results after modifying only the README or the implementation skill instructions. The executable and harness build-input audit and current route commands must still agree. Hosted evidence requires whole-tree fingerprint equality. The report lists each result as executed, reused, unrelated, or incomplete. An incomplete obligation makes delivery fail.

For a run that may outlast the shell, run `scripts/delivery-detached [--follow] RECORD_DIR --base REV` from the clean checkout. Use a fresh record directory with an existing parent, outside the checkout or ignored by Git. The launcher defaults to `--base main` and accepts `--reuse-evidence`, `--assets`, `--full` and `--verbose`. Pass `--follow` before `RECORD_DIR` to wait in one command until `run.json` reaches a terminal status (printing the exit code, delivery verdict, and `check.log` tail, and exiting with the recorded status), or pass `scripts/delivery-detached --wait RECORD_DIR` later to attach to an existing run (`jq` is required for `--follow`/`--wait`). It builds the pinned harness (`baseball-tools`) and runs its `record-check` and `build-slot` subcommands with no sibling `unfolded-tabletop` checkout required. `build-slot` enforces a minimum free-disk guard (`BUILD_SLOT_MIN_FREE_GIB`, default 20 GiB; invalid values exit 2) and waits for a quiet window (`baseball-tools build-slot --status` prints one read of slot state and free disk). Run the launcher and subsequent `systemctl --user` commands on the equipped host with a user systemd session (in Antigravity, use `BypassSandbox: true`).

Follow the printed `check.log` command, then read `run.json` for the terminal exit and `delivery.json` for the delivery verdict. After an interruption, check the same service and record. Retain that record and use a fresh directory for a failed or incomplete retry.

For work that requires delivery, merge after the reviewed head has a complete passing delivery result and passing hosted CI. For a detached run, check for `finished` and exit 0 in `run.json` and `passed` in `delivery.json`. If proposing an exception to the local delivery result, record the exact head, receipts, outstanding failures, and supporting evidence in the PR and obtain the owner's approval before merging.

The run builds the live working tree. While its service is active, the Claude Code and Antigravity `PreToolUse` hooks refuse edits in that checkout. To repair, use the printed `systemctl --user stop` command, which also stops the launcher's bound build scope. For a manual launch without a bound scope, identify and stop that run's scope separately. Commit the repair and start a fresh run. Run `.claude/hooks/tests/no-edit-during-delivery.sh` after changing the hook and `tools/tests/delivery-detached.sh` after changing the launcher.

### Diagnose a failed native route

For a window startup or redraw timeout, retain the failed receipt and route log. Retry the affected catalog command on the same clean head with the same suite inputs, assets, and renderer. Enable `BASEBALL_NATIVE_TIMINGS=1` for the retry and record which attempt used timings. Compare the failure stage with the retry and report both outcomes. Use the focused result to diagnose the failure and apply the merge rule above to the original delivery verdict.

## Native setup and routes

Use Ubuntu with Vulkan, Xvfb, xauth, xdotool, and the [complete audited collection](../foundation/content.md#set-up-the-card-collection-for-ordinary-play). Use `--assets DIRECTORY` to pick a collection and `WGPU_ADAPTER_NAME` when you need to select a Vulkan adapter. If the sandbox hides Xvfb or denies its isolated X11 socket, rerun the same authorized command on the host as your normal user. For ad hoc isolated runs use `scripts/with-xvfb DEADLINE WIDTHxHEIGHT COMMAND...`, which closes stdin and enforces a deadline.

If the inherited compiler wrapper fails with a permission error such as `sccache: error: Operation not permitted`, prefix the affected command with `RUSTC_WRAPPER=` to bypass the wrapper for that invocation.

Before handing off a two-window playtest, run the exact launcher via its absolute path from outside the checkout. Verify the reported executable, distinct SF and NY windows, and the shared save's starting position. For a launch or resume change, commit a choice using the desktop and reopen that position with the printed command. When changing a CLI startup banner, read the exact printed block as a fresh user copying lines into bash vs. Codex/Claude Code and verify every printed launch, reopen, or conflict-correction command runs verbatim via `/bin/sh -c` from `/tmp` with `PATH=/usr/bin:/bin` (never stripping `argv[0]`).

Choose the smallest route covering the affected input. `scripts/native-routes --list` lists the catalog. Each `scripts/native-*` script except `native-routes`, which runs the catalog routes, passes a harness subcommand to `run_xvfb DEADLINE SIZE SUBCOMMAND`; flags such as `native-buy-round --market` or `native-stadium --camera` choose another subcommand. [`tools/src/cli.rs`](../../tools/src/cli.rs) maps each subcommand to the module that implements it (`world-series` → `tools/src/world_series.rs`, `buy-round` → `tools/src/default_round.rs`). Synthetic frame tests are in `tools/tests/`, named for their route (`world_series.rs`, `glove_frames.rs`). Running named routes gives a verdict and evidence directory for each. `--all` runs the whole catalog, which can take about two hours. Check the owning checkout and pass an explicit collection if using a linked worktree.

| Command | What it exercises |
| --- | --- |
| `scripts/native-buy-round` | Both signings, refills, pending demotion reopen, cleanup, and Round history. |
| `scripts/native-buy-round --order` | Both buyer orders, read-only offers and itemized revenue. `--seats-only` checks only the manager seats. |
| `scripts/native-buy-round --game-one` | Both seeded Home assignments, private opening setup, regulation, Visitor Save and a tied extra-inning commitment. |
| `scripts/native-buy-round --game-one --opening --size 3756x2074` | On Deck, inspection, keyboard help, header clearance and the Visitor opener at the selected size. |
| `scripts/native-buy-round --game-one --save-case on-deck --size 1080x720` | A single Visitor Save case. Available cases are `decline`, `lineup`, `on-deck`, and `tie`. `--size` and `--save-case` can be repeated. |
| `scripts/native-buy-round --game-one --extra-inning` | Seed-61 first pair, sealed commitment sources, Home Glove and the 3–2 result. |
| `scripts/native-buy-round --game-one --long-extra-inning recycle` | The 7–7 refill and a click during motion. Use `pinch-hit` for a later blind draw and Space during recycling, or `finish` for the 16–14 final. |
| `scripts/native-buy-round --game-one --earned-buy-round --size 1080x720` | Seed-53 regulation, two signings, two demotions and both clubs finishing. |
| `scripts/native-buy-round --game-one --earned-buy-round-after-extras --size 1080x720` | Seed-61 16–14, both buyers, wrapped In Play rows, recovery and reopened Dugouts. |
| `scripts/native-buy-round --pinch-hit` | All three PH choices, both seats, saved commitments and the reopened NY rail. |
| `scripts/native-buy-round --runner-targets` | Pick Off, Double Play, and the one-target limit. Use `--keyboard-only` for the quick 1280 × 800 Double Play replay. |
| `scripts/native-buy-round --market` | Stable offers, symbol help, keyboard and pointer input, and unaffordable offers. |
| `scripts/native-buy-round --signing` | Transfers, both demotions, save recovery and the restored confirmation. |
| `scripts/native-buy-round --names` | Both SF Rookie Natural starters by name, and reopening the same physical card. |
| `scripts/native-buy-round --start-game` | Both public Dugouts, resulting opening hands and starting Game 2. Use `--seats-only` for the manager seats. |
| `scripts/native-buy-round --game-two` | The [Foxx and Maris replay](../playtesting.md#follow-the-signings-into-game-two), both Glove previews and save parity. |
| `scripts/native-stadium` | The Visitor opener at three sizes, private hands, slow pointer travel, keyboard inspection and anchored stadium. |
| `scripts/native-stadium --camera` | Close zoom, centering, orbit clearance, pitch and Home at the On Deck desk and in live play. |
| `scripts/native-glove` | Both Glove commitments, both client sizes, the NY observer, and recovery of the pending SF choice. |
| `scripts/native-world-series` | From staged saves, both seats at 1080 × 720, 1280 × 800 and 3756 × 2074: between Games 7 and 8, the result page on reopening, **Back to the final play** and **Open World Series result**, a reopen after going back, and the emptied Free Agent slot. On every screen with the Press Box, its closed strip must hold its Play and Talk chips (#313). |

For the [complete Free Agent review](../foundation/content.md#complete-original-free-agent-market), use `scripts/native-buy-round --full-market --assets local/issue-43/assets --printed-audit local/issue-43/printed-market.csv --provenance local/issue-43/provenance.json`. Add `--smoke` for the focused page-2 signing, refill and reopen. When comparing the market and full-market runs, pass the same executable and check its digest in their `inputs.sha256` records.

## Native evidence and replay

The wrappers build the harness through `scripts/harness.sh` and run the Cargo-reported binary outside `cargo run`, so Cargo's library path does not alter game startup. The run deadline starts after the build. Evidence directories contain captures, logs and scratch saves. `source.txt` identifies the compiled revision or supplied executable. Use `--executable PATH` where supported (`--binary PATH` for stadium) to reuse a verified build. Inspect each command's help for its options.

Game-one evidence retains the executable and collection manifest. Run its `open.sh` for the same binary and collection on a fresh save, or pass `--save FILE` to reopen. Focused game-one and pinch-hit routes can take `--replay-from EVIDENCE` to reuse a manager checkpoint. Supply the original `--executable` as needed, or run without `--replay-from` to record evidence for a changed build. The long extra-inning `finish` route retains the earned result in `long-extra-finish/managers.json`. The game-two route keeps `sf-hand-position.json` for additional inspections. Inspect scratch copies.

### Native wait timings

Set `BASEBALL_NATIVE_TIMINGS=1` to report elapsed time for manager readiness, windows, frames and save checks. Start with the first failed check in a frame timeout. For a frame following input in a named route, use `capture_after` in [the desktop harness](../../tools/src/desktop.rs) or give `capture_when` the before frame in [the wait helpers](../../tools/src/wait.rs). The before frame must reject a check intended to show the input's effect. Use `found_after` or `checked_after` for a local pixel wait. If the settled result can match the pre-input frame, bound the time from the motion's actual beats and use a mutation probe that removes the input's effect, as in [the late-game routes](../../tools/src/game_one/late.rs).

For an input that should preserve part of the view, first verify a visible effect of the input, then compare the region that should stay in place. In the Press Box, verify the focus border changes on Escape and refocus before comparing the draft's reading position.

If the save wait times out after a click on a live board, check that the retained frame shows the intended control at the click point and that the save is still at the preceding commitment. In that case, try [`Desktop::press_directly`](../../tools/src/desktop.rs#L718) to wait for the pointer arrival to render before pressing. Wait for the expected save before moving the pointer again, as in the [Game 1 regulation replay](../../tools/src/game_one/save.rs#L511).

### Frame checks

Use earlier captures before rerunning a changed frame check. Include accepted and rejected neighbors. `--with-before` adds matching before frames as rejected cases. A capture matching both accept and reject globs is an error. `--verbose` shows individual verdicts and the first failed part. `--since COMMIT` skips older evidence, and `--list-skipped` explains skipped captures. Inspect stale or black captures before interpreting a changed verdict. Mark a known stale capture with a `.stale` sidecar and a reason.

```sh
scripts/frame-check game_one.extra_commitment_opened \
  --accept '~/.cache/agent-tmp/baseball-native-game-one-*/tie/*/*-extra-commitment.png' \
  --reject '~/.cache/agent-tmp/baseball-native-game-one-*/decline/*/*final.png'
scripts/frame-check CHECK --baseline COMMIT --captures '~/.cache/agent-tmp/baseball-*/**/*.png'
scripts/pixels --at 1506,363 --at 1140,803 GLOB
scripts/pixels --space raw --line 0,758:1279,758 CAPTURE
```

`scripts/pixels` reads 1920 × 1080 match-study coordinates unless you pass `--space raw` for window pixels on a capture at its own size. `--at` counts colours per capture name. `--line` lists each capture's runs of one colour along a horizontal or vertical line.

The baseline comparison grades the same captures with the old and new checks. For a fixed regression set, keep visually verified `accept.txt` and `reject.txt` beside the captures. Use absolute or `~/` paths, one per line. Record the evidence directory in the issue and use `--require-all`, which fails on an unmatched or skipped input.

```bash
(
    set -e
    frame_args=()
    for verdict in accept reject; do
        test -s "$evidence/$verdict.txt"
        while IFS= read -r path || [[ -n "$path" ]]; do
            frame_args+=("--$verdict" "$path")
        done < "$evidence/$verdict.txt"
    done
    scripts/frame-check game_two.ny_buy_row --require-all "${frame_args[@]}"
)
```

For changes to grader output, check the [baseline reader](../../tools/src/frame_check/baseline.rs) and [frame-check CLI tests](../../tools/tests/frame_check.rs), then run `cargo test --locked -p baseball-tools`. The native harness keeps its own independent study coordinates ([tools/Cargo.toml](../../tools/Cargo.toml)) rather than importing `src/tabletop/` layout; when shifting match or extra-inning desk geometry, update all matching constants in `tools/src/stadium.rs`, `tools/src/glove.rs`, `tools/src/game_one/save.rs`, `tools/src/game_one/late.rs`, and `tools/tests/` together.

### One-off native replay

Use `scripts/native-capture --seed N` or `--save FILE`, with `--size` for each client size. It writes captures to the printed evidence directory and uses a scratch copy of any supplied save. For a click, pass `--click X,Y` in client pixels and a single `--size`. `--allow-change` permits a save change. A review save reopens only in its own review: pass its option with `--launch-option`, for example `--launch-option --review-last-free-agent`. Use `--crop header` for strips without card faces, `--seat ny` for NY, `--opponent claude-code` to add the Press Box (its Talk chip reads Not joined, since no manager runs), and `--assets DIRECTORY` or `--executable PATH` to select the inputs. To capture late in a World Series, write its saves with `scripts/stage-world-series DIRECTORY` ([playtest instructions](../playtesting.md#start-late-in-a-world-series)) and pass one with `--save`.

For each click, `native-capture` takes a fresh pre-click frame and waits for a different rendered frame to settle. If the frame stays unchanged for 12 seconds, the command saves the numbered PNG, reports which step stayed unchanged, and continues.

For timed typing, keys, or wheel input, start with the closest named route's launcher. Pass its window title pattern without anchors to `Launch::new`. The launcher anchors it on the isolated display and checks the process. Use `Desktop::resize_sync` and wait for the intended control to render before acting. Verify each input with the [native wait guidance](#native-wait-timings).

Run the [Press Box replay example](examples/press-box-replay.rs) from an equipped checkout. It opens Game 1 at 1280 × 800, types a long scratch draft, scrolls up, and compares the reading position through Escape and refocus. Cargo builds the example in a disposable copy using the repository lockfile. The example creates a short socket directory under `/tmp` and keeps the captures and scratch save with the run.

```bash
(
    set -euo pipefail
    cd "$(git rev-parse --show-toplevel)"
    replay_dir=$(mktemp -d "${TMPDIR:-/tmp}/baseball-replay.XXXXXXXX")
    printf 'Replay evidence in %s\n' "$replay_dir"
    mkdir -p "$replay_dir/checkout"
    git archive HEAD | tar -x -C "$replay_dir/checkout"
    mkdir -p "$replay_dir/checkout/tools/examples"
    cp docs/agents/examples/press-box-replay.rs \
        "$replay_dir/checkout/tools/examples/press_box_replay.rs"

    game=$(cargo build --locked --quiet --bin baseball-highlights-unfolded \
        --message-format=json-render-diagnostics |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    replay=$(CARGO_BUILD_BUILD_DIR="$replay_dir/build" cargo build --locked --quiet \
        --manifest-path "$replay_dir/checkout/Cargo.toml" --target-dir "$replay_dir/target" \
        -p baseball-tools --example press_box_replay --message-format=json-render-diagnostics |
        sed -n 's/.*"executable":"\([^"]*\)".*/\1/p')
    test -x "$game"
    test -x "$replay"
    git rev-parse HEAD > "$replay_dir/source.txt"
    git status --porcelain --untracked-files=no > "$replay_dir/source-status.txt"
    sha256sum "$game" > "$replay_dir/executable.sha256"
    BASEBALL_NATIVE_TIMINGS=1 scripts/with-xvfb 75s 1280x800 "$replay" \
        "$game" "$PWD/local/issue-43/assets" "$replay_dir"
)
```

### Live provider probes

- **Reuse the main checkout's built binaries:** Run `cargo build --locked --bins` once in the main checkout and record SHA-256 digests instead of rebuilding Bevy in a throwaway worktree; owner checkpoint reopen commands must also point to that persistent binary rather than a retired worktree path.
- **Interactive Claude Code PTYs (`screen`):** Set `SCREENDIR` to a short path under `/tmp/...` (Linux limits Unix socket paths to 108 bytes; paths under `~/.gemini/antigravity-cli/brain/<uuid>/...` exceed the limit and fail silently). On first launch in a newly installed folder, Claude Code displays a one-time workspace-trust dialog because `.claude/settings.json` pre-approves `Bash(<client>:*)`; subsequent launches and `claude --resume` skip it automatically.
- **Driving the human seat alongside a live desktop window:** Poll `baseball-table-talk --socket <dir>/human-talk.sock status` (`~0.01s`) for revision changes instead of invoking `--agent-seat` (`~6s` Vulkan init). When driving the human seat via `--agent-seat sf --save FILE`, send JSON-lines ops `{"op":"observe"}` and `{"op":"activate","revision":N,"choice":"..."}` (or `"component":"..."`), then nudge the Xvfb window with `xdotool mousemove` so `controls::refresh` wakes the opponent socket immediately.
- **Stopping `scripts/with-xvfb` cleanly:** Match the grandchild `baseball-highlights-unfolded` process by its unique `--socket-dir` argument rather than killing only direct children of `scripts/with-xvfb`, so stale sockets are released before reopening.
