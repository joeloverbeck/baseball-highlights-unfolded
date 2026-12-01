# On Deck width comparison (#92, first slice)

Open [the comparison](review.html) in a browser. It shows the existing native On Deck screen, three alternatives and D, a merge prepared after the owner preferred B, at 3756 × 2074 and 1080 × 720. Every board shows San Francisco's seed-0 opening hand with Rookie Robot selected and Rookie Cyborg hovered. The two-row speed and PH help is open, and **Set On Deck** and **Keep six** are enabled. The licensed faces stay in owner-local custody under `private/` and `local/issue-92/`.

| Direction at 3756 × 2074 | Park pane | Park silhouette | Printed face | Side gutters | Right of faces |
| --- | --- | --- | --- | --- | --- |
| Existing | 836 × 484 | 570 × 368 | 501 × 697 | 645 px | 245 px |
| A · Wider field column | 1480 × 573 | 676 × 437 | 501 × 697 | 0 | 245 px |
| B · Field over a paired desk | 1728 × 1002 | 1182 × 764 | 482 × 670 | 0 | 69 px |
| C · Docked inspections | 1656 × 960 | 1133 × 732 | 501 × 697 | 0 | 69 px |
| D · Full-size paired desk | 1691 × 980 | 1157 × 747 | 501 × 697 | 0 | 52 px |

The park silhouette is the visible stadium inside the pane. The live regulation field measures 1986 × 1158 px at the same client size. At 1080 × 720, A, B and D equal the approved Field and cards layout. C moves the four inspection buttons to the footer and the club counts to the bottom of the column.

- **A** gives the spare width to the existing column. The help and club panel still stack below the park, so the stadium grows by 19%. A meets the pane's two-dimensional growth but falls short of a visibly larger park, and a 245 px margin remains right of the cards.
- **B** places the help and club panel side by side below the park once the client is at least 1.76:1. The stadium grows 2.1× and the faces shrink 4%. The switch is a step: crossing 1.76:1 makes the faces 10% smaller at once. Wider clients recover toward full size. Below that aspect, including 1280 × 800, it behaves as A. At 3840 × 2160 the park pane is 1800 × 1043 px and faces are 482 × 670 px.
- **C** keeps full-size faces and grows the park at any aspect: 470 × 272 px at 1280 × 800 and 1653 × 958 px at 3840 × 2160. It changes the approved minimum layout and puts inspections beside **Set On Deck**, with 145 px between them at 1080 × 720.

- **D** keeps B's paired desk but tightens it. The help stays 294 wide, the club panel narrows to 280, and the gaps match the footer's 18-unit margin. Card shrinkage is capped at 5%. At 3756 × 2074 the cards stay full size and the park loses 2% against B. At 3840 × 2160 the cards shrink 3%, and the step at the switch (1.76:1) is at most 5%. Below the switch it behaves as A, so 16:10 windows still gain little. Adding C's docking would fix that only by changing the approved minimum layout.

**The owner selected D on 2026-11-30.** The native implementation follows. The owner preferred B in the first review and asked whether a stronger merge exists. **Recommendation: D.** It keeps B's field and the approved minimum layout, and gives back full-size cards. Choose C only if 16:10 windows matter. A falls short. No hybrid is shown: B and C serve the same decision, and combining them below 1.76:1 means docking the inspections at minimum size, which is C's main cost.

Every candidate keeps the park pane at or wider than the native 1.73:1, so the verified orbit clearance is not narrowed. The layout rectangles recorded in `private/measurements.json` show no overlap among help, park, club panel, faces and footer actions at 1080 × 720, 1280 × 800, 3756 × 2074 and 3840 × 2160. Boards are rendered only at the two compared sizes. As in the native view, the last line of the PH help touches its lower border. Native acceptance for the selected direction follows the selection: resize agreement between viewport and pointer region, orbit limits, keyboard travel and save preservation.

## Evidence and editable sources

- Existing: native captures at `5b786f3` on an isolated X11 display with the RTX 2080 Ti, using `local/issue-92/park/capture_existing.py`. Selecting and inspecting left the save bytes unchanged at both sizes.
- Park: native seed-0 opening at a 7200 × 4400 client, with a 1772 × 1027 pane, using `local/issue-92/park/capture.py`. The field camera has a fixed pose and a 38° vertical field of view, so the recipe scales the render to each pane height and pads it to the pane width. This is exact for B, C and D, whose panes keep the native aspect. A's 2.58:1 pane assumes nothing lies beside the stadium outside the native view, where the native frame shows clear colour on all four sides. Scaled to 836 × 484, the render matches the native 3756 × 2074 pane within 3 px at the silhouette bounds, with a mean channel difference of about 1/255.
- Recipe: `private/wide_layout.py` reuses the opening-hand helpers in `../opening-hand/private/author.py`. Symbol text comes from `src/tabletop/card_help.rs`, and help geometry from `src/tabletop/field/opening.rs`. It writes VectorCraft 0.24.1 chrome plates (`private/<direction>-<size>.vectorcraft`), the FigCraft 0.18.1 study `private/on-deck-width.figcraft` with six editable boards, and `private/measurements.json`. Boards export at the opening design scale, `min(width / 1080, height / 720)`. DejaVu Sans Mono stands in for Bevy's default font.
- Reproduction: rerunning `python3 -B wide_layout.py` from `private/` reproduced all 18 PNG exports byte for byte. The saved `.vectorcraft` and `.figcraft` documents differ only in embedded save timestamps. The reused exports also reproduce byte for byte with VectorCraft 0.24.1. `vectorcraft-cli convert ../symbols/print.vectorcraft OUT --artboard N --scale 3` gives S, A, F and PH for artboards 0–3. `vectorcraft-cli convert ../match/pennant.vectorcraft OUT --scale 3` gives the Home pennant.

Reuse checked on 2026-11-30: unfolded-tabletop `80ef36a0823a` (Baseball pins `67784c9971cf`), Arkham `310607d119e6`, Cuba Libre `3d51edf2b825` (docs-only change since the brief's `5d9af48c9ded`), Netrunner `5727b703b2ef`, and Mudsong `9630c8c0bd45`. The comparison needs no shared extraction. The three Python recipes are git-ignored, owner-local study and capture scripts. They extend the existing Python authoring and smoke helpers, which `docs/foundation/engineering.md` keeps available. They are not maintained repository tools.

Consulted constitution rev. 2026-11-28.1: PURP-3, WORK-1/2/5, EVID-3/4/5/6, REP-2, AGENT-3/5, OPS-1/4, and the baseball design and engineering foundations.

## Native implementation of D

Candidate `24d16fb` applies D to the whole opening family. The park column takes the spare width. From 1.76:1 the symbol help and club readings sit side by side below the park, and the printed faces keep full size or shrink by at most 5%. At 1080 × 720 the approved layout is unchanged. The Dugout, My On Deck and pinch-hit views share the desk, so the park stays anchored through inspections and preview. Unit tests in `src/tabletop/field.rs` (`opening_desk_tests`) cover the minimum layout and your maximized client, the switch and the cap, separation across eight client shapes, the rail and the Buy Row.

Native evidence on executable `0252e0649669ce2e…`, using the audited #43 collection:

- `local/issue-92/native/selected-help-3756x2074.png` and `-1080x720.png` show the seed-0 SF hand with a selection and PH help. The save bytes were unchanged.
- The game-one opening route passed at 1080 × 720, 1280 × 800, 3840 × 2160, 3756 × 2074 and 3440 × 1440. It covers selection, help, the Buy Row price clearance, both Dugouts, My On Deck privacy, the reserve and the Visitor opener, with save digests checked at each step. The driver is `local/issue-92/native/opening_routes.py`.
- `scripts/native-buy-round --pinch-hit` passed at all three smoke sizes. `scripts/native-stadium` passed with an anchored stadium. `scripts/native-stadium --camera` now frames the On Deck park at 3756 × 2074 as well, with clearance at every orbit limit.
- The full `--game-one` route stops in its Visitor Save tie case. That case also fails on `5b786f3` with a binary built from that clean checkout before any #92 change: the build now opens extra innings where the smoke expects a final Scorebook. It is a stale expectation, separate from #92.

Decisions for the owner to judge in the native app:

- The read-only Buy Row keeps its offers centred. After playtesting, the owner asked that its deck, readings and help rail end at **Back to hand**'s right edge on wider clients, with price badges widened from 32 to 43 units. The opening route passed again at all five sizes.
- The header's score and series groups spread across the width, as in the D board.
- The pinch-hit rail keeps hand-size faces and narrows its column padding: 205 units at 3840 × 2160 instead of 232.
- When a taller stacked park fills the column, the card-motion status moves into the footer beside **Skip**. Below 1.76:1, for example at 1280 × 800, this happens during card motion.

Existing issues seen during verification and unchanged by D: when SF is Home, the header's "Home" label overlaps "NY 0", and the Buy Row's two-row symbol help clips its last line at 3840 × 2160.

The smoke helper `OpeningDesk`, first in `scripts/native_game_one.py` and since #127 in `tools/src/game_one.rs`, re-derives D's rules from this review, not from the Rust code. The maximized test values match the selected board's measurements: a 1691 × 980 park and 501 × 697 faces.
