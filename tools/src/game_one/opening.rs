//! The opening desk's independent reading, [`OpeningDesk`], and its frame checks.
use super::*;

/// An independent reading of the selected opening desk (#92, D) in window pixels:
/// Python's `OpeningDesk`, which re-derives D's rules from
/// `art/manager-review/wide-layout/REVIEW.md`, not from the game.
///
/// Arguments are positions on the approved 1080 × 720 opening design. Each helper
/// keeps a point in its own region as spare width goes to the park column. At
/// 1080 × 720 every helper returns the approved position.
pub struct OpeningDesk {
    pub scale: f64,
    pub top: f64,
    pub left: f64,
    pub span: f64,
    pub face: f64,
    pub column: f64,
    /// The club readings' left, top and width.
    pub readings_at: (f64, f64, f64),
    pub help_top: f64,
    pub cards_x: f64,
    pub rail_left: f64,
    pub rail_column: f64,
}

/// The Buy Row rail between the Free Agent Deck panel and the club readings.
const BUY_HELP_SPAN: (i64, i64) = (132, 477);

impl OpeningDesk {
    pub fn new(size: (u32, u32)) -> Self {
        let scale = crate::checks::scale(size);
        let (width, height) = (f64::from(size.0), f64::from(size.1));
        let span = f64::max(width / scale, 1080.0);
        let face = (span - 19.0 - 40.0 - 18.0 - 584.0) / 640.0;
        let (face, column, readings_at, help_top, gap) = if face >= 0.95 {
            let face = face.min(1.0);
            let column = span - 77.0 - 640.0 * face;
            let park = f64::min(column * 168.0 / 290.0, 630.0 - 108.0 - 153.0 - 14.0);
            let readings_at = (19.0 + column - 280.0, 108.0 + park + 14.0, 280.0);
            (face, column, readings_at, 108.0 + park + 14.0, 40.0)
        } else {
            let column = 290.0 + span - 1080.0;
            let help_top = 108.0 + f64::min(column * 168.0 / 290.0, 199.0) + 19.0;
            (1.0, column, (18.0, 464.0, column + 4.0), help_top, 46.0)
        };
        let cards_x = 19.0 + column + gap;
        let rail_left = cards_x - 16.0;
        Self {
            scale,
            top: (height - 720.0 * scale) / 2.0,
            left: (width - 1080.0 * scale) / 2.0,
            span,
            face,
            column,
            readings_at,
            help_top,
            cards_x,
            rail_left,
            // Rail columns narrow beside a wide park; their faces keep the hand's size.
            rail_column: f64::min(232.0, (span - 18.0 - rail_left + 10.0) / 3.0 - 10.0),
        }
    }

    pub(super) fn at(&self, x: f64, y: f64) -> (i64, i64) {
        (round(x * self.scale), round(self.top + y * self.scale))
    }

    /// A point on top-row symbol help, `below_top` units under its upper edge.
    pub fn symbol_help(&self, x: i64, below_top: i64) -> (i64, i64) {
        self.at(x as f64, self.help_top + below_top as f64)
    }

    /// Footer actions right of 680 keep their distance from the right edge.
    pub fn footer(&self, x: i64, y: i64) -> (i64, i64) {
        let x = x as f64;
        self.at(
            if x >= 680.0 {
                x + self.span - 1080.0
            } else {
                x
            },
            y as f64,
        )
    }

    /// A point on the three-by-two hand grid, or on an inspected face beside the park.
    pub fn hand(&self, x: i64, y: i64) -> (i64, i64) {
        self.at(
            self.cards_x + (x - 355) as f64 * self.face,
            109.0 + (y - 109) as f64 * self.face,
        )
    }

    /// A point in the club readings panel and its four inspection buttons.
    pub fn readings(&self, x: i64, y: i64) -> (i64, i64) {
        let (left, top, width) = self.readings_at;
        let button = (width - 34.0) / 2.0;
        let (column, offset) = if x >= 163 {
            (1.0, x - 167)
        } else {
            (0.0, x - 29)
        };
        self.at(
            left + 11.0 + column * (button + 8.0) + offset as f64 * button / 130.0,
            top + y as f64 - 464.0,
        )
    }

    /// The read-only Buy Row keeps its approved offers centred on the 1080 canvas.
    pub fn buy_row(&self, x: i64, y: i64) -> (i64, i64) {
        (
            round(self.left + x as f64 * self.scale),
            round(self.top + y as f64 * self.scale),
        )
    }

    /// The Buy Row's deck, readings and help rail ends with Back to hand once wider
    /// than 1080.
    pub fn buy_rail(&self, x: i64, y: i64) -> (i64, i64) {
        let extra = self.span - 1080.0;
        self.at(x as f64 + extra + extra.min(1.0), y as f64)
    }

    /// The window box of the Buy Row rail between the deck panel and the readings.
    pub fn buy_help_rail(&self) -> Bounds {
        let (left, top) = self.buy_rail(818, BUY_HELP_SPAN.0);
        let (right, bottom) = self.buy_rail(1062, BUY_HELP_SPAN.1);
        (left as u32, top as u32, right as u32, bottom as u32)
    }

    /// A point on the pinch-hit rail beside the park.
    ///
    /// Approved columns are 232 units wide, 242 apart, with a 174-unit face 29 units
    /// in. Points keep their offset from the face's left edge; points on the face
    /// scale with it. Symbol help from y 510 starts two units in from the rail.
    pub fn pinch_rail(&self, x: i64, y: i64) -> (i64, i64) {
        let f = self.face;
        if y >= 510 {
            return self.at(self.rail_left + (x - 339) as f64, y as f64);
        }
        let column = (x - 339).div_euclid(242).clamp(0, 2);
        let mut offset = (x - (339 + 242 * column + 29)) as f64;
        if offset >= 0.0 {
            offset *= f;
        }
        let face_left = self.rail_left
            + column as f64 * (self.rail_column + 10.0)
            + (self.rail_column - 174.0 * f) / 2.0;
        let y = y as f64;
        let y = if y > 394.0 {
            y - 242.0 * (1.0 - f)
        } else if y > 152.0 {
            152.0 + (y - 152.0) * f
        } else {
            y
        };
        self.at(face_left + offset, y)
    }

    /// The header's runs row box: 340 units from x 288, spread with the client (#97).
    pub fn runs_row(&self) -> (i64, i64, i64, i64) {
        let left = 288.0 * self.span / 1080.0;
        (
            round(left * self.scale),
            round(self.top + 19.0 * self.scale),
            round((left + 340.0) * self.scale),
            round(self.top + 47.0 * self.scale),
        )
    }
}

/// The columns `xs` of row `y` whose colour `matches`.
fn columns(
    image: &RgbImage,
    xs: Range<i64>,
    y: i64,
    matches: impl Fn([u8; 3]) -> bool,
) -> Result<Vec<i64>> {
    let mut found = Vec::new();
    for x in xs {
        if matches(getpixel(image, (x, y))?) {
            found.push(x);
        }
    }
    Ok(found)
}

/// A desk point, placed for whatever client size a frame has.
type Place = fn(&OpeningDesk) -> (i64, i64);

/// Whether the frame shows `colour` at `place`. A predicate has no error to give, so
/// a point off the frame never matches: a wait times out and a reading fails.
pub(super) fn shows(image: &RgbImage, place: Place, colour: [u8; 3]) -> bool {
    let point = place(&OpeningDesk::new(image.dimensions()));
    pillow::shows(image, point, colour).is_ok_and(|shown| shown)
}

pub(super) const SET_ON_DECK: Place = |desk| desk.footer(713, 669);
/// Hand help, read on the hand grid.
const HELP_PAPER: Place = |desk| desk.symbol_help(305, 10);
/// The first face's hover outline, on the hand grid.
const FIRST_FACE: Place = |desk| desk.hand(349, 230);
/// The chosen face's outline, on the hand grid.
const CHOSEN_FACE: Place = |desk| desk.hand(815, 230);

/// What `replay_desktop` requires of a frame it already captured, named by the
/// message the route fails with.
pub const HOVER_DISABLED: Part = ("Hover must leave Set On Deck disabled", |image| {
    shows(image, SET_ON_DECK, DISABLED)
});
pub const CHOSEN_OUTLINE: Part = ("The chosen face needs a visible outline", |image| {
    shows(image, CHOSEN_FACE, DESK_GOLD)
});
pub const SELECTION_KEPT: Part = (
    "Reading another card must leave the selection and footer action visible",
    |image| shows(image, CHOSEN_FACE, DESK_GOLD) && shows(image, SET_ON_DECK, DESK_GOLD),
);
pub const ON_DECK_PRIVATE: Part = ("An opponent's On Deck face must stay private", |image| {
    shows(image, |desk| desk.hand(470, 260), BACKGROUND)
});

/// Require `reading` of `image`.
pub fn check_reading(image: &RgbImage, (message, holds): Part) -> Result<()> {
    ensure!(holds(image), "{message}");
    Ok(())
}

/// The columns of the hovered lower-row face's outline left of its price badge:
/// the route's `outline_pixels`.
fn outline_pixels(image: &RgbImage) -> Result<Vec<i64>> {
    let desk = OpeningDesk::new(image.dimensions());
    let (start, y) = desk.buy_row(767, 386);
    let (price_left, _) = desk.buy_row(774, 386);
    columns(image, start..price_left, y, |colour| colour == POINTED)
}

/// `lower-row-buy-help`: both price badges clear the deck panel and the lower-row
/// tooltip, and the lower badge the hovered face's outline.
pub fn check_price_badges(market: &RgbImage) -> Result<()> {
    let desk = OpeningDesk::new(market.dimensions());
    for badge_y in [111, 386] {
        let (start, row) = desk.buy_row(774, badge_y);
        let (end, _) = desk.buy_rail(818, badge_y);
        let last = columns(market, start..end, row, |colour| colour == PRICE)?;
        ensure!(
            last.last()
                .is_some_and(|last| end - last > round(12.0 * desk.scale) - 1),
            "The price badge must clear the deck panel and the lower-row tooltip"
        );
    }
    let (price_left, _) = desk.buy_row(774, 386);
    let outline = outline_pixels(market)?;
    let outline = outline
        .last()
        .context("The hovered face shows no outline")?;
    ensure!(
        price_left - outline > round(2.0 * desk.scale) - 1,
        "The price badge must also clear the hovered face's outline"
    );
    Ok(())
}

/// How many Buy Row help rows the frame shows, if its probe column is on the frame.
fn help_count(image: &RgbImage) -> Option<usize> {
    let rows = buy_help_rows(image, &OpeningDesk::new(image.dimensions()));
    rows.ok().map(|rows| rows.len())
}

/// The captures of `replay_desktop` that wait on Set On Deck disabled.
pub const ON_DECK_DISABLED: &[Part] = &[("Set On Deck disabled", |image| {
    shows(image, SET_ON_DECK, DISABLED)
})];
/// The captures that wait on Set On Deck lit.
pub const ON_DECK_LIT: &[Part] = &[("Set On Deck lit", |image| {
    shows(image, SET_ON_DECK, DESK_GOLD)
})];
/// The captures that wait on hand help for the first card (#197: require the first
/// face's hover outline so an already-selected card's help cannot pass before hover).
pub const HAND_HELP: &[Part] = &[
    ("hand help", |image| shows(image, HELP_PAPER, PAPER)),
    ("hovered face outline", |image| {
        shows(image, FIRST_FACE, POINTED)
    }),
];
/// `selection-without-hover`: hand help gone.
pub const HAND_HELP_CLOSED: &[Part] = &[("hand help closed", |image| {
    shows(image, HELP_PAPER, BACKGROUND)
})];
/// `buy-row`: the Buy Row's deck panel.
pub const BUY_ROW: &[Part] = &[("Buy Row", |image| {
    shows(image, |desk| desk.buy_rail(829, 95), PANEL)
})];
/// `lower-row-buy-help`: its one lambda split at its `and`.
pub const LOWER_ROW_HELP: &[Part] = &[
    ("help paper", |image| {
        shows(image, |desk| desk.buy_rail(1052, 342), PAPER)
    }),
    ("hovered outline", |image| {
        outline_pixels(image).is_ok_and(|outline| !outline.is_empty())
    }),
];
/// A public inspection over the hand: Dugouts and On Deck (#197: require the footer's
/// opening action spot to be bare header so Keep six on the hand desk cannot pass).
pub const INSPECTION: &[Part] = &[
    ("inspection", |image| {
        shows(image, |desk| desk.footer(888, 669), PANEL)
    }),
    ("no opening action", |image| {
        shows(image, SET_ON_DECK, OPENING_HEADER)
    }),
];
/// The club readings beside the hand.
pub const READINGS: &[Part] = &[("readings", |image| {
    shows(image, |desk| desk.readings(42, 537), PANEL)
})];
/// `settled_buy_help(…, lambda rows: not rows)`.
pub const BUY_HELP_CLEARED: &[Part] = &[("no help", |image| help_count(image) == Some(0))];
/// Escape closed an offer's help and left the Buy Row open (#104).
pub const BUY_HELP_ESCAPED: &[Part] = &[BUY_ROW[0], BUY_HELP_CLEARED[0]];
/// Escape with no help shown returned to the hand, the same card still chosen (#104).
pub const HAND_AFTER_ESCAPE: &[Part] = &[ON_DECK_LIT[0], CHOSEN_OUTLINE];
/// `settled_buy_help(…, len(rows) == 1)`, an offer without PH.
pub const BUY_HELP_ONE_ROW: &[Part] = &[("one row", |image| help_count(image) == Some(1))];
/// `settled_buy_help(…, len(rows) == 2)`, a pinch hitter.
pub const BUY_HELP_TWO_ROWS: &[Part] = &[("two rows", |image| help_count(image) == Some(2))];
/// `settled_buy_help(…, bool)`, the keyboard's help.
pub const BUY_HELP_SHOWN: &[Part] = &[("help", |image| {
    help_count(image).is_some_and(|rows| rows > 0)
})];

/// One ink run of the runs row: its columns and how many bright pixels it holds.
struct Ink {
    left: i64,
    right: i64,
    pale: u32,
    gold: u32,
}

/// The opening header's Home marker follows its club's runs, clear of both scores
/// (#97).
///
/// The runs row reads as ink runs: two per score ("SF", "0"), then the pennant and
/// **Home** label. Bright score ink is pale (blue 160 or more); bright marker ink is
/// gold. A run holding both means a score and the marker overlap.
pub fn check_home_marker(image: &RgbImage, home: Team, name: &str) -> Result<()> {
    let desk = OpeningDesk::new(image.dimensions());
    let (left, top, right, bottom) = desk.runs_row();
    let unit = desk.scale;
    let mut runs: Vec<Ink> = Vec::new();
    for x in left..right {
        let (mut ink, mut pale, mut gold) = (false, 0, 0);
        for y in top..bottom {
            let colour = getpixel(image, (x, y))?;
            let distance: i32 = (0..3)
                .map(|i| (i32::from(colour[i]) - i32::from(OPENING_HEADER[i])).abs())
                .sum();
            ink |= distance > 60;
            if colour.iter().max() > Some(&200) {
                if colour[2] >= 160 {
                    pale += 1;
                } else {
                    gold += 1;
                }
            }
        }
        if !ink {
            continue;
        }
        match runs.last_mut() {
            Some(run) if ((x - run.right) as f64) < 5.0 * unit => {
                run.right = x;
                run.pale += pale;
                run.gold += gold;
            }
            _ => runs.push(Ink {
                left: x,
                right: x,
                pale,
                gold,
            }),
        }
    }
    let shown: Vec<String> = runs
        .iter()
        .map(|run| {
            let units = |x: i64| round((x - left) as f64 / unit);
            let kind = if run.gold > 0 { "gold" } else { "pale" };
            format!("({}, {}, '{kind}')", units(run.left), units(run.right))
        })
        .collect();
    let place = format!(
        "{name}: runs row ink [{}] (units from the row's left edge)",
        shown.join(", ")
    );
    ensure!(
        runs.iter().all(|run| run.pale == 0 || run.gold == 0),
        "A score overlaps the Home marker. {place}"
    );
    let marker: Vec<usize> = (0..runs.len()).filter(|&i| runs[i].gold > 0).collect();
    ensure!(
        marker.len() == 2 && marker[1] == marker[0] + 1 && runs.len() == 6,
        "Expected both scores and one pennant and Home label. {place}"
    );
    let (pennant, label) = (marker[0], marker[1]);
    ensure!(
        pennant == if home == Team::Sf { 2 } else { 4 },
        "The Home marker must follow {}'s runs. {place}",
        home.name().to_uppercase()
    );
    ensure!(
        (runs[pennant].left - runs[pennant - 1].right) as f64 >= 6.0 * unit,
        "The pennant must clear its club's runs. {place}"
    );
    if label + 1 < runs.len() {
        ensure!(
            (runs[label + 1].left - runs[label].right) as f64 >= 12.0 * unit,
            "A visible gap must separate Home from the next score. {place}"
        );
    }
    Ok(())
}

/// One paper row of the Buy Row symbol help: its paper and window rows `top..bottom`.
type HelpRow = ([u8; 3], i64, i64);

/// The paper rows of the Buy Row symbol help.
///
/// The probe column lies in the frame's left padding, where only the frame's border
/// and the rule between rows interrupt the paper.
pub fn buy_help_rows(image: &RgbImage, desk: &OpeningDesk) -> Result<Vec<HelpRow>> {
    let (x, start) = desk.buy_rail(823, BUY_HELP_SPAN.0);
    let (_, end) = desk.buy_rail(823, BUY_HELP_SPAN.1);
    let mut rows: Vec<HelpRow> = Vec::new();
    for y in start..end {
        let paper = getpixel(image, (x, y))?;
        if !HELP_ROWS.contains(&paper) {
            continue;
        }
        match rows.last_mut() {
            Some(row) if row.0 == paper && row.2 == y => row.2 = y + 1,
            _ => rows.push((paper, y, y + 1)),
        }
    }
    Ok(rows)
}

/// Python's `repr` of [`buy_help_rows`]' list.
fn rows_repr(rows: &[HelpRow]) -> String {
    let rows: Vec<String> = rows
        .iter()
        .map(|([r, g, b], top, bottom)| format!("(({r}, {g}, {b}), {top}, {bottom})"))
        .collect();
    format!("[{}]", rows.join(", "))
}

/// Each symbol row keeps its text, descenders included, clear of the row's edges.
///
/// Upper-row offers open help from y 151 and lower-row offers from y 333, with 68
/// units per symbol (#44). Help for the lower row may grow upward to fit, so its
/// bottom edge stays put above the readings.
pub fn check_buy_help_fits(
    image: &RgbImage,
    desk: &OpeningDesk,
    slot: i64,
    player: &Value,
) -> Result<()> {
    let name = plain(at(player, "/name")?);
    let rows = buy_help_rows(image, desk)?;
    let count = if truthy(at(player, "/pinch_hitter")?) {
        2
    } else {
        1
    };
    ensure!(
        rows.iter()
            .map(|row| row.0)
            .eq(HELP_ROWS[..count].iter().copied()),
        "{name}'s help needs {count} alternating symbol rows, found {}",
        rows_repr(&rows)
    );
    let (_, start) = desk.buy_rail(0, BUY_HELP_SPAN.0);
    let (_, end) = desk.buy_rail(0, BUY_HELP_SPAN.1);
    let (first, last) = (rows[0], rows[rows.len() - 1]);
    ensure!(
        start < first.1 && last.2 < end,
        "{name}'s help must stay between the Free Agent Deck and the readings"
    );
    let tolerance = 3.0 * desk.scale + 1.0;
    if slot <= 3 {
        let (_, edge) = desk.buy_rail(0, 151);
        ensure!(
            ((first.1 - edge).abs() as f64) <= tolerance,
            "{name}'s help must open at the upper offer row"
        );
    } else {
        let (_, edge) = desk.buy_rail(0, 333 + 68 * count as i64);
        ensure!(
            ((last.2 - edge).abs() as f64) <= tolerance,
            "{name}'s help must end above the readings"
        );
    }
    let (left, _) = desk.buy_rail(870, 0);
    let (right, _) = desk.buy_rail(1059, 0);
    let band = round(desk.scale).max(1);
    for (paper, top, bottom) in rows {
        for y in (top..top + band).chain(bottom - band..bottom) {
            let ink = columns(image, left..right, y, |colour| colour != paper)?;
            let edge = |ink: Option<&i64>| ink.map_or("[]".to_owned(), |x| format!("[{x}]"));
            ensure!(
                ink.is_empty(),
                "{name}'s symbol text must clear its row edges; window row {y} of rows \
                 {top}..{bottom} has ink at x {}..{}",
                edge(ink.first()),
                edge(ink.last())
            );
        }
    }
    Ok(())
}
