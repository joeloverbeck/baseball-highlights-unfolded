# On Deck width comparison (#92, first slice)

Open [the comparison](review.html) in a browser. It shows the existing native On Deck screen and three alternatives at 3756 × 2074 and 1080 × 720. Every board shows San Francisco's seed-0 opening hand with Rookie Robot selected and Rookie Cyborg hovered. The two-row speed and PH help is open, and **Set On Deck** and **Keep six** are enabled. The licensed faces stay in owner-local custody under `private/` and `local/issue-92/`.

| Direction at 3756 × 2074 | Park pane | Park silhouette | Printed face | Unused width |
| --- | --- | --- | --- | --- |
| Existing | 836 × 484 | 570 × 368 | 501 × 697 | 645 px |
| A · Wider field column | 1480 × 573 | 676 × 437 | 501 × 697 | 0 |
| B · Field over a paired desk | 1728 × 1002 | 1182 × 764 | 482 × 670 | 0 |
| C · Docked inspections | 1656 × 960 | 1133 × 732 | 501 × 697 | 0 |

The park silhouette is the visible stadium inside the pane. The live regulation field measures 1986 × 1158 px at the same client size. At 1080 × 720, A and B equal the approved Field and cards layout. C moves the four inspection buttons to the footer and the club counts to the bottom of the column.

- **A** gives the spare width to the existing column. The help and club panel still stack below the park, so the stadium grows by 19%. A meets the pane's two-dimensional growth but falls short of a visibly larger park, and a 245 px margin remains right of the cards.
- **B** places the help and club panel side by side below the park once the client is at least 1.76:1. The stadium grows 2.1× and the faces shrink 4%. Below that aspect, including 1280 × 800, it behaves as A. At 3840 × 2160 the park pane is 1800 × 1043 px and faces are 482 × 670 px.
- **C** keeps full-size faces and grows the park at any aspect: 470 × 272 px at 1280 × 800 and 1653 × 958 px at 3840 × 2160. It changes the approved minimum layout and puts inspections beside **Set On Deck**, with 145 px between them at 1080 × 720.

**Recommendation: B.** It gives the park the most room, keeps the inspections beside the field and leaves the approved minimum-size layout unchanged. Choose C if 16:10 desktops matter equally or full-size faces outweigh docking the inspections. A falls short.

Every candidate keeps the park pane at or wider than the native 1.73:1, so the verified orbit clearance is not narrowed. No board overlaps the help, park, club panel, faces or footer actions at 1080 × 720, 1280 × 800, 3756 × 2074 or 3840 × 2160. Native acceptance for the selected direction follows the selection: resize agreement between viewport and pointer region, orbit limits, keyboard travel and save preservation.

## Evidence and editable sources

- Existing: native captures at `5b786f3` on an isolated X11 display with the RTX 2080 Ti, using `local/issue-92/park/capture_existing.py`. Selecting and inspecting left the save bytes unchanged at both sizes.
- Park: native seed-0 opening at a 7200 × 4400 client, with a 1772 × 1027 pane, using `local/issue-92/park/capture.py`. The field camera has a fixed pose and a 38° vertical field of view, so the recipe scales the render to each pane height and pads it to the pane width. Scaled to 836 × 484, the render matches the native 3756 × 2074 pane within 3 px at the silhouette bounds, with a mean channel difference of about 1/255.
- Recipe: `private/wide_layout.py` reuses the opening-hand helpers in `../opening-hand/private/author.py`. Symbol text comes from `src/tabletop/card_help.rs`, and help geometry from `src/tabletop/field/opening.rs`. It writes VectorCraft 0.24.1 chrome plates (`private/<direction>-<size>.vectorcraft`), the FigCraft 0.18.1 study `private/on-deck-width.figcraft` with six editable boards, and `private/measurements.json`. Boards export at the opening design scale, `min(width / 1080, height / 720)`. DejaVu Sans Mono stands in for Bevy's default font.
- Reproduction: rerunning `python3 -B wide_layout.py` from `private/` reproduced all 18 PNG exports byte for byte. The saved `.vectorcraft` and `.figcraft` documents differ only in embedded save timestamps.

Reuse checked on 2026-11-30: unfolded-tabletop `80ef36a0823a` (Baseball pins `67784c9971cf`), Arkham `310607d119e6`, Cuba Libre `3d51edf2b825` (docs-only change since the brief's `5d9af48c9ded`), Netrunner `5727b703b2ef`, and Mudsong `9630c8c0bd45`. The comparison needs no shared extraction.

Consulted constitution rev. 2026-11-28.1: PURP-3, WORK-1/2/5, EVID-3/4/5/6, REP-2, AGENT-3/5, OPS-1/4, and the baseball design and engineering foundations.
