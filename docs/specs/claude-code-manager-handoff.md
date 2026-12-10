# A Claude Code manager for two SF–NY Expert games

The owner selected this increment for the next child spec of [the talking-manager milestone, #3](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/3). On invocation, `.agents/skills/to-spec` can use the decisions and acceptance evidence below. Implementation and live provider use each require separate activation.

## Why this match comes next

A human can already manage San Francisco or New York against a talking Codex manager, spend Game 1 revenue in the Buy Round, and see the resulting roster play Game 2. A real Codex manager signed Babe Bench and Wiffle, returned after a disconnect, and won both games 6–3. The owner played a live game and accepted the two-session workflow. Someone wanting Claude Code for that same match currently reaches a launcher that accepts only Codex. Keeping the same clubs, rules and desk makes the new provider's ability to play, converse and return directly observable. [Codex delivery and owner acceptance](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/264#issuecomment-7469690641)

The other near-term milestone is admitting Los Angeles and Boston. Their recovered faces and approved starter proxies are available, but the live seats and opening rosters currently identify SF and NY. The content ledger distinguishes artwork, market inspection and field behavior. Admitting Los Angeles and Boston, and choosing any two original teams, is [#298](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/298); remaining original-card coverage stays with [the collection tracker](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/2). Later formats and expansion rules have their own setup and timing obligations. The ultra-wide layout and input probe have specific triggers in [#100](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/100) and [#194](https://github.com/joeloverbeck/baseball-highlights-unfolded/issues/194).

## Owner decisions

- **Start.** Offer `--opponent claude-code` on the ordinary Ubuntu launch for either human club. Use one game window and at most two guided Claude Code joins. The banner gives copyable commands for each role and for returning to this series, including where paths contain spaces.
- **Play and talk.** The Choice session sees its club’s private cards and current legal options. The Public Talk session can discuss a visible play or purchase through the Combined Press Box. It sees public information and has no move authority. A human can commit a play while a reply is pending. Exercise waiting, mute and return with the actual Claude sessions. Preserve the same visibility boundary when using a custom save location.
- **Presentation.** Reuse the accepted Combined Press Box and its existing controls. Show “Claude Code” in the provider label. Inspect its fit, keyboard focus and access to the cards at 1080 × 720 and 3756 × 2074. The owner selected the existing composition for this increment.
- **Return.** Bind the provider and opposing club to the series. Reopen with the same manager, conversation and outstanding decision. A conflicting provider option must explain the mismatch and print the correct reopen command while preserving the game and companion files. Exercise both directions and check that a retry cannot duplicate a reply or play.
- **Finish.** Play both Expert mini-games and their earned Buy Round through the second final Scorebook. The live manager chooses among legal options and owns the resulting purchases, runs and standing.

## What will count as evidence

1. **Repeatable play.** Use the existing manager-seat clients, persisted game and windowless table. Exercise both human club assignments. Seed 61 supplies independent expected outcomes through the sealed pair, spending, demotions, changed Game 2 hand and second final (NY 6–4, then SF 3–2, standing 1–1). Use the existing Codex route as a regression comparison. Exercise launcher selection, conflicting-provider reopen, and the full copyable return command at the ordinary entry point. [Two-game tests](../../tests/two_games_manager.rs) · [Press Box tests](../../src/tabletop/controls/two_games_press_box_tests.rs)
2. **Live feasibility first.** With explicit runtime approval, use the installed Claude Code in each role’s folder. Observe one legal choice, its committed public consequence, one relevant public exchange and a return to a pending decision. Check that the selected wait wakes for real work. Record the model, CLI version, build, setup burden and observed access by role. Stop for a decision if this requires more than the agreed joins, the contexts disclose private play, or return cannot recover the manager.
3. **One live two-game run.** After the probe succeeds and within the approved runtime allowance, start the ordinary match, reach the earned Buy Round, and finish Game 2. Compare the observed actions to the actual Scorebook and restored series. Keep detailed provider evidence under owner custody and publish a redacted result. Give the owner a short native checkpoint to make a choice while a reply is pending, read the reply, mute and reopen. The owner judges conversation and controls.

## Engineering trace for to-spec

Baseball was inspected at `3b516238d3ee`. The [launcher](../../src/main.rs) selects the provider and prints guided joins. The [installer](../../src/manager/folders.rs) already writes Claude Code folders for both roles. The installed role guides describe Codex waiting. The [conversation store](../../src/manager/talk.rs) reads the saved manager and checks the series and club. The [Press Box](../../src/tabletop/press_box.rs) formats the provider label. These are the boundaries to exercise before introducing another interface.

| Inspected repository and local revision | Bearing on this decision |
| --- | --- |
| unfolded-tabletop `fb6a6d0a7763`, Baseball pin `1da6ae3be514` | At the pin, agent-players supplies the folder writer, client installation and per-tool permissions. Its folder writer installs a role’s guide for both tools. Check whether a Claude-specific wait section in the same guide suffices. |
| Arkham Unfolded `4877918407f6` | The partner client and ordinary play instructions show a guided Claude join and a background wait that wakes a partner. Arkham’s cooperative information policy differs from competitive Baseball. |
| Cuba Libre Unfolded `be6c8238d2b2` | Faction seats and the player-folder installer support both providers. Its Claude instructions combine a foreground choice with a background wait. Qualify the wait on Baseball’s own pending decision and exchange. |
| Netrunner Unfolded `47bbb870b0e5` | The tabletop seat observes renderer-backed choices, a comparison for testing the visible result of a committed decision. |
| Mudsong `094624072120` | The app seat and its seat tests exercise a windowless application boundary. Baseball already has that boundary for the manager path. |

Refresh this trace at implementation. Current evidence supports starting with the pinned shared mechanisms and Baseball’s existing seats. If a necessary common behavior is found in a sibling, follow the producer and consumer order in the [engineering foundation](../foundation/engineering.md).

Selection consulted constitution revision 2026-11-28.1, PURP-1–4, WORK-1–3/5, EVID-1–7, OPS-1/3–7, AGENT-3–5, GOV-1, AUTH-1–3, SEM-1/2, REP-2, PUB-1 and the adopted fidelity, agency, integration and longitudinal modules.
