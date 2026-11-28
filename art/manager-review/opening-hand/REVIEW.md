# Opening hand and Buy Row design review

Open [the interactive comparison](review.html) maximized. Click a hand card, move away, then hover a different card. Switch to **Buy Row** and hover Bucky Tulo to see the two-row example. Tab reaches the same help, and Escape dismisses it.

The printed faces carry player names, actions and hit boxes. A gold outline identifies the selected hand card. **Set On Deck** stays to the left of **Keep six** and enables once a card is selected. Speed and PH explanations use the existing alternating paper rows, symbol wells and approved print-style icons. They appear on hover or keyboard focus. All six faces and footer actions stay visible during help.

| Direction | Printed face at 1080 × 720 | Help placement |
| --- | --- | --- |
| Field and cards | 174 × 242 px | Beside the spread, below the compact live field. |
| Full desk | 195 × 270 px | To the right of the largest faces, aligned to the hovered row. |
| Help between rows | 158 × 219 px | In the gap between rows, aligned to the hovered card's column. |

The Full desk price badges leave 12 px between the rightmost badge and both the Free Agent Deck panel and the lower-row tooltip at 1080 × 720. The audited original market tops out at $11.

The owner selected **Field and cards** for the native opening hand and **Full desk** for the read-only Buy Row. The comparison retains all three studies.

The comparison uses San Francisco's real opening hand and six offers from seed 0, with NY Home. The highlighted hand card is ST-009, whose approved art donor is ST-010. The Buy Row remains an inspection of the same six offers and prices. The comparison exercises selection and symbol help before the replacement draw.

## Editable sources

- FigCraft 0.18.1. [Opening hand and Buy Row study](private/revised/opening-symbol-help.figcraft). Each alternative has five editable board states plus the tooltip exports. The HTML comparison adds pointer and keyboard interaction to the rendered boards.
- VectorCraft 0.24.1. [Field and cards](private/revised/field.vectorcraft), [Full desk](private/revised/desk.vectorcraft), [Help between rows](private/revised/gap.vectorcraft) and the original [print-style symbol artwork](../symbols/print.vectorcraft).
- Owner-local [authoring recipe](private/revise.py). It calls both authoring tools, uses the audited #43 collection and #44 seat trace, and takes symbol wording and colors from the native [card-help component](../../../src/tabletop/card_help.rs). The exports are at 1080 × 720 and 2160 × 1440.
- Fixed point `ee111fb0756529960b1c7775e1513d4f7b48bedc`. The owner approved the pairing after reviewing the narrowed price badges. The native view uses the existing symbol-help component.

The four approved icon PNGs, the three VectorCraft interface plates and the Full desk Buy Row hover example reproduced byte for byte from their editable sources.

The browser check exercised all three directions in both views at 1080 × 720 and 1600 × 1000. It checked that moving hover to another face and leaving the spread preserve the selection, that Buy Row inspection preserves it on return, and that Tab and Escape open and dismiss help. All thirty board exports decoded at their declared sizes.

Consulted PURP-3, WORK-1/2/3/5, EVID-3/4/5/6, REP-2, AGENT-3/5, OPS-1/3/4/7, and the baseball design foundation.

## Native verification

The approved pairing ran on both JSON-lines manager seats and X11 at 1080 × 720, 1280 × 800 and 3840 × 2160. Hover left the reserve action disabled. Mouse or keyboard selection enabled it, and the selection persisted while reading another card or opening public inspections. The market price badges cleared the deck panel, tooltip and hover outline at all three sizes. The native and manager-seat saves matched byte for byte through reopen and the Visitor opener. The named game-two replay also matched at both of its review sizes.

See the owner-local [opening capture](../../../local/issue-44/approved-layout/evidence/opening-selection.png), [two-row symbol tooltip](../../../local/issue-44/approved-layout/evidence/buy-row-symbol-help.png) and [$11 clearance capture](../../../local/issue-44/approved-layout/evidence/buy-row-price-clearance.png). The executable and staged artwork identities are recorded in [the evidence manifest](../../../local/issue-44/approved-layout/evidence/game-one/inputs.sha256).
