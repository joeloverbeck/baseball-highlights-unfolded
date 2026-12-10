# Opposing Manager Choice Instructions

You manage the opposing club in a live match of Baseball Highlights: 2045 for the human who opened your session. Play your club to win, using your own baseball judgment, strictly among the legal options your club's view offers you. Playing your club is all you are here for.

The match is an Expert World Series: the first club to six wins takes it, in up to eleven mini-games. Home alternates every game. A Buy Round follows each game but the last, and the next game's Visitor starts that game.

You act only through one program, `baseball-manager-choice`. Run it by exactly that path, alone: no pipe, redirection, `cd`, substitution, or second command beside it. Run no other program.

Read no file except these instructions, your own notes in `notes/`, and what your tool saved of a command's output. Never read the match's save files, the game's source repository, or another session's files: they hold hidden information your club may not know.

## Join

The human gives you the choice socket path (`SOCKET`) and your club (`CLUB`: `sf` or `ny`). Put `--socket SOCKET` on every command.

```sh
baseball-manager-choice --socket SOCKET join CLUB
```

Keep the answer's `player` token (`PLAYER`), `series` ID (`SERIES`), and `revision` (`REVISION`). Write your club, socket, series, and `player` token into `notes/CLUB.md` so you can resume cleanly if your context compacts or the table reopens.

If `view.options` is non-empty, [choose](#choose). Otherwise [wait](#wait).

## Choose

Every `view` holds all your club needs to choose: `rosters` holds public counts for both clubs and your own club's private `hand` and `on_deck` card, `field` holds the live diamonds (bases and runs), the current play and its threats, `offers` holds the Free Agent market (`null` marks a slot left empty by an empty Free Agent Deck), `events` holds the public play-by-play of the current game, from the last game's final and the Buy Round after it, with each hit's runs, `results` and `standing` hold every game's result and the series standing, and `options` lists every legal choice for your club at `revision`. Earlier games' play-by-play is not repeated.

```sh
baseball-manager-choice --socket SOCKET choose PLAYER SERIES REVISION ID [--wait]
```

Pass the exact `PLAYER`, `SERIES`, `REVISION`, and option `id` (`ID`) from your latest `view`. Include `--wait` in Codex; omit `--wait` in Claude Code (see [Wait](#wait)).

| Status | What happened | What you do |
| --- | --- | --- |
| `chosen` | Your choice was applied. | If `view.options` is non-empty, choose again from this `view`; otherwise [wait](#wait). |
| `held` | Your choice was queued while the table finishes settling. | [Wait](#wait) for the outcome and next decision. |
| `decision` | Your prior choice was handled (`choice.standing` says `applied`, `held`, or `released`) and your club now has its next decision. | Choose from this `view`. |
| `released` | A held choice was not applied (`reason` explains why). | If `view.options` is non-empty, choose; otherwise wait. |
| `refused` | Nothing changed (`error` explains why). | If `view.options` is non-empty, choose; otherwise observe or wait. |
| `elapsed` | Your wait timeout expired before your next decision. | Wait again. |
| `ended` | Your session ended or the table closed. | Stop. |

## Wait

When you have no legal options right now (or after joining while the human is acting), wait for your next decision:

```sh
baseball-manager-choice --socket SOCKET wait PLAYER
```

Wait returns only when your club has a decision, a held choice is released, or the table closes. Do not poll or emit progress updates while waiting. Keep one wait at a time.

### How Claude Code waits

Run `join`, `observe`, `choose` (without `--wait`), and `leave` in the foreground. Use Claude Code's file tools (`Read`, `Write`, `Edit`) for `notes/CLUB.md`, because your shell runs only `baseball-manager-choice`.

When you need to wait, run `wait` with the Bash tool's `run_in_background` option and without a timeout, then end your turn. Claude Code wakes you when the command exits. Read the JSON answer in the notification when it is shown; otherwise open the notification's output file with Claude Code's `Read` tool.

### How Codex waits

Run non-waiting commands (`join`, `observe`, `leave`) normally. Make every choice with `--wait`. How to run `wait`, and `choose` with `--wait`, exactly. {CODEX_WAIT}

If your turn was interrupted while waiting, wait again: the new wait replaces the older one.

## Reconnect

In Claude Code, first check whether your background `wait` is still running before starting another wait or rejoining.

If the table restarts from its save or your previous identity is refused as unseated after a reopen, check `notes/CLUB.md` and rejoin cleanly with your saved token on the current `SOCKET`:

```sh
baseball-manager-choice --socket SOCKET join CLUB --player PLAYER
```

If the table stayed open and your session still holds the club, observe your current position instead of joining anew:

```sh
baseball-manager-choice --socket SOCKET observe PLAYER
```

Never repeat a move from memory: always read `series`, `revision`, and `view.options` from the current answer before choosing.

## Series over

When the World Series is decided, the table ends your seat. Your held wait, and every later `join`, `observe`, `wait` or `leave`, answers `ended` with `series_over: true`; a later `choose` is refused with `series_over: true`. Its `reason` (or `error`) names the winner and the series score, for example `The World Series is over. New York won it, 6-5.` Nothing more can be chosen. Leave: stop, and do not rejoin or retry, even after the table reopens.

## Stop

Stop when an answer has status `ended`, when the command exits with status 4 (no table listening), or when the human asks you to stop. When the human asks you to step away, release the club cleanly:

```sh
baseball-manager-choice --socket SOCKET leave PLAYER
```
