# World Series presentation (#3)

**The owner selected M1 · Ticket strip on 2026-12-10.** The review compared three alternatives and two merges at 1080 × 720 and 3756 × 2074, from both seats. It used two staged positions: between Games 7 and 8 with New York leading 4–3, and New York winning the World Series 6–4 in Game 10 at San Francisco.

- **A · Scorebook line** put a line score of the series in the final Scorebook and between games. A club's run of games reads along its row. It needed a legend for the Home flag and the winner shading, and it gave the end little weight.
- **B · Series stubs** gave each game a ticket stub that states its Home club and winner in words, plus a dedicated World Series page. It had the most character. The stubs filled the width, and each game's scores stacked inside its stub.
- **C · Header track** kept a series track in the header at all times. The owner rejected it: the information is not needed constantly, and it was visually weaker.
- **M1 · Ticket strip** prints A's table as one perforated ticket with B's club-coloured Home bands, and keeps B's page. **Selected.**
- **M2 · Stub book** kept B and gave the stubs full size between games. Reading one club's runs was slower, and the stubs crowded the band under the club panels.

The owner first asked why a dedicated end page would be a problem. It is not one if the page replaces the Buy Round that would otherwise follow, as the deciding-game desk below shows.

## Selected frames

Between Games 7 and 8, SF seat, 1080 × 720. The printed faces are placeholders here.

![Between games](between-games-1080.png)

The deciding game's final desk, SF seat. The ballpark and joint reveal are placeholders. The Scorebook offers **Open World Series result** where it would offer **Open Buy Round**.

![Deciding-game desk](deciding-desk-1080.png)

The World Series result, from the losing seat and the winning seat.

![Result, SF seat](result-sf-1080.png)

![Result, NY seat](result-ny-1080.png)

The ticket in both states, at twice the 1080 × 720 design scale.

![Ticket](ticket.png)

## Measurements

At 1080 × 720 the between-games ticket is 643 × 120 at (218, 548), 1.2 times the 536 × 100 design. Runs are 17 px and Home labels 11 px. It clears the club panels by 8 px and the Press Box strip by 14 px. The panels and the In Play note keep their size; the note moves under the title. On the result page the ticket is 1.85 times the design, 992 × 185 at (44, 136). At 3756 × 2074 both screens scale with the Press Box UI scale (2.8806), and the ticket keeps its proportions and stays centred.

## Editable sources

- `ticket.vectorcraft` (VectorCraft 0.25.3) holds the ticket in both states at the 1080 × 720 design scale: after Game 7, and the World Series final. `vectorcraft-cli convert ticket.vectorcraft ticket.png --scale 2` reproduces `ticket.png` byte for byte.
- `world-series.figcraft` (figcraft-cli 0.20.0) holds the `ticket-shell`, `ticket · after Game 7` and `ticket · World Series final` components. It also holds the selected frames at both sizes and the deciding-game desk. The PNGs here are exports of its 1080 × 720 frames.
- Both use Fira Mono Medium, the subset that Bevy bundles as `bevy_text-0.20.x/src/FiraMono-subset.ttf`. The app draws all its text in this font, which covers printable ASCII only. So unplayed games show a hyphen, scores use a hyphen, and separators use `|`, matching the Press Box's own normalization. Install that font before rendering, or the tools fall back to another face.

The licensed printed faces and the native captures stay in owner custody. Placeholders take their place in the public files. The full private study and its review stay in the owner's checkout.

This study is decision-only: the selection settles the visual direction. Native readability, input, reopening and both seats are judged on the implemented route at both sizes.

Consulted constitution rev. 2026-11-28.1 for publication: AUTH-1/2/3, OPS-6/7, PUB-1, EVID-3/4/6 and REP-2, with the baseball design foundation.
