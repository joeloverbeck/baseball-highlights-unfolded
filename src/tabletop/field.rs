mod extra;
pub(super) mod glove;
pub(super) mod hand;
pub(super) mod opening;
pub(super) mod pinch_hit;
pub(super) mod runner_targets;

use super::{
    Prints,
    controls::{
        Board, CREAM, DARK, FIELD_LABEL, GOLD, INK, Interface, PAPER, Selection, col, picture, row,
        text,
    },
    play_motion, revenue, score_ribbon, shelves, shuffle,
};
use baseball_highlights_unfolded::{
    Action, Card, Decision, Diamond, Event, FieldView, GameOneEnd, GameResult, Hit, Observation,
    OnDeckDestination, Player, ResponseSource, Seat, Standing, current_game_events,
};
use bevy::{a11y::AccessibilityNode, picking::prelude::Pickable, prelude::*};

const BACKGROUND: Color = Color::srgb_u8(21, 40, 47);
const DIVIDER: Color = Color::srgb_u8(61, 84, 87);
const DESIGN: Vec2 = Vec2::new(1920., 1080.);
const OPENING_DESIGN: Vec2 = Vec2::new(1080., 720.);
const PANEL: Color = Color::srgb_u8(32, 56, 62);
const HELP_TOP: f32 = 235.;

#[derive(Clone, Copy, Component)]
pub(super) struct Layout {
    size: Vec2,
    design: Vec2,
    origin: Vec2,
    scale: f32,
    /// The opening desk is drawn: on the game-one opening, and for the read-only
    /// Buy Row, Dugout and On Deck readings opened during pinch hit, the game-one end,
    /// extra commitments, runner choice and the extra pair (`for_view`).
    pub(super) opening: bool,
    extra: bool,
    buy_row: bool,
    desk: Desk,
}

/// The opening desk's horizontal plan in opening design units (#92, selected D).
/// `OpeningDesk` in tools/src/game_one.rs reads the same plan independently
/// for the native smokes; update it when these rules change.
/// Spare width goes to the park column. Once the client is wide enough, the
/// symbol help and club readings pair beneath the park so it can grow taller.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Desk {
    /// Design width spanned by the header and footer.
    span: f32,
    column: f32,
    park_height: f32,
    face: f32,
    gap: f32,
    paired: bool,
}

/// The opening pinch-hit rail in design units: three columns 10 units apart.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rail {
    pub(super) left: f32,
    pub(super) column: f32,
    /// Face width; the height keeps the printed 174 : 242 proportion.
    pub(super) face: f32,
}

const PARK_ASPECT: f32 = 290. / 168.;
/// Left edge of the read-only Buy Row's deck and readings rail at 1080 x 720.
const BUY_ROW_RAIL: f32 = 818.;
const HAND_HELP_WIDTH: f32 = 294.;
const READINGS_HEIGHT: f32 = 153.;
const PAIRED_READINGS_WIDTH: f32 = 280.;
const PAIRED_COLUMN: f32 = HAND_HELP_WIDTH + 10. + PAIRED_READINGS_WIDTH;
/// Pairing may shrink the faces by at most this fraction.
const SMALLEST_PAIRED_FACE: f32 = 0.95;

impl Desk {
    fn new(span: f32) -> Self {
        // Left margin, gap to the faces, right margin as the footer, paired column.
        let face = (span - 19. - 40. - 18. - PAIRED_COLUMN) / 640.;
        if face >= SMALLEST_PAIRED_FACE {
            let face = face.min(1.);
            let column = span - 19. - 40. - 18. - 640. * face;
            // The paired row sits below the park and above the 630 content edge.
            let room = 630. - 108. - READINGS_HEIGHT - 14.;
            return Self {
                span,
                column,
                park_height: (column / PARK_ASPECT).min(room),
                face,
                gap: 40.,
                paired: true,
            };
        }
        let column = 290. + (span - OPENING_DESIGN.x);
        Self {
            span,
            column,
            // Leave the approved help reserve and the readings panel below.
            park_height: (column / PARK_ASPECT).min(199.),
            face: 1.,
            gap: 46.,
            paired: false,
        }
    }

    fn cards_x(self) -> f32 {
        19. + self.column + self.gap
    }

    fn park_bottom(self) -> f32 {
        108. + self.park_height
    }
}

impl Layout {
    pub(super) fn new(size: Vec2, opening: bool) -> Self {
        let design = if opening { OPENING_DESIGN } else { DESIGN };
        let fitted = Self::fit(size, design);
        if !opening {
            return fitted;
        }
        // The opening desk spans the client and gives spare width to the park.
        let span = (size.x / fitted.scale).max(OPENING_DESIGN.x);
        Self {
            opening,
            origin: Vec2::new(0., fitted.origin.y),
            desk: Desk::new(span),
            ..fitted
        }
    }

    fn fit(size: Vec2, design: Vec2) -> Self {
        let ratio = size / design;
        let scale = ratio.min_element();
        Self {
            size,
            design,
            origin: (size - design * scale) / 2.,
            scale,
            opening: false,
            extra: false,
            buy_row: false,
            desk: Desk::new(OPENING_DESIGN.x),
        }
    }

    pub(super) fn for_view(size: Vec2, view: &Observation, ui: &Interface) -> Self {
        let reading = (ui.pinch_card.is_some()
            || view.game_one_end.is_some()
            || view.extra_commitments.is_some()
            || view
                .field
                .as_ref()
                .is_some_and(|field| field.runner_choice.is_some() || field.extra_pair.is_some()))
            && matches!(
                ui.selection,
                Some(Selection::BuyRow | Selection::OnDeck | Selection::Dugout(_))
            );
        let opening = opening::on_opening_screen(view) || reading;
        let layout = Self {
            extra: !opening && view.extra_commitments.is_some(),
            ..Self::new(size, opening)
        };
        if opening && ui.selection == Some(Selection::BuyRow) {
            layout.buy_row()
        } else {
            layout
        }
    }

    pub(super) fn resized(self, size: Vec2) -> Self {
        let layout = Self {
            extra: self.extra,
            ..Self::new(size, self.opening)
        };
        if self.buy_row {
            layout.buy_row()
        } else {
            layout
        }
    }

    /// The read-only Buy Row keeps its approved Full desk centred on the
    /// 1080-unit canvas; the header and footer still span the client.
    pub(super) fn buy_row(self) -> Self {
        Self {
            buy_row: true,
            origin: (self.size - OPENING_DESIGN * self.scale) / 2.,
            ..self
        }
    }

    /// The read-only Buy Row's deck, readings and help rail: 244 units wide, its
    /// right edge shared with the footer's trailing actions.
    pub(super) fn buy_row_rail(self, y: f32, height: f32) -> Rect {
        self.chrome().rect(self.buy_row_rail_x(), y, 244., height)
    }

    /// Symbol help on the Buy Row rail for the offer in `slot`. Each symbol keeps
    /// at least its approved 68 units and grows when its explanation wraps
    /// further (#98). Upper-row help opens from y 151 and grows downward;
    /// lower-row help keeps the bottom edge of its approved place, from y 333,
    /// and grows upward, clear of the club readings. Returns the frame and its
    /// minimum height.
    pub(super) fn buy_row_help(self, slot: u8, rows: u8) -> (Node, f32) {
        let lower = slot > 3;
        let rect = self.buy_row_rail(if lower { 333. } else { 151. }, 68. * f32::from(rows));
        let minimum = rect.height();
        let node = Node {
            height: Val::Auto,
            min_height: px(minimum),
            ..position(rect)
        };
        let node = if lower {
            Node {
                top: Val::Auto,
                bottom: px(self.size.y - rect.max.y),
                ..node
            }
        } else {
            node
        };
        (node, minimum)
    }

    /// The rail's left edge from the client's left. The approved rail ends one
    /// unit short of Back to hand at 1080 x 720; wider clients align the two.
    fn buy_row_rail_x(self) -> f32 {
        let extra = self.span() - OPENING_DESIGN.x;
        BUY_ROW_RAIL + extra + extra.min(1.)
    }

    /// The price badge beside the Buy Row offer in `column` and `row`. Badges
    /// widen toward 43 units while the third column keeps 12 units from the rail.
    pub(super) fn price_badge(self, column: usize, row: usize) -> Rect {
        // The rail's left edge on the centred 1080-unit Buy Row canvas.
        let rail = self.buy_row_rail_x() - (self.span() - OPENING_DESIGN.x) / 2.;
        let width = (rail - 12. - 774.).min(43.);
        let y = if row == 0 { 106. } else { 381. };
        self.rect(258. + column as f32 * 258., y, width, 26.)
    }

    /// The same layout anchored at the client's left edge, for the header and footer.
    pub(super) fn chrome(self) -> Self {
        Self {
            origin: Vec2::new(0., self.origin.y),
            ..self
        }
    }

    /// Design width spanned by the header and footer.
    pub(super) fn span(self) -> f32 {
        if self.opening {
            self.desk.span
        } else {
            self.design.x
        }
    }

    /// Moves an x position on the 1080-unit opening canvas to keep its distance
    /// from the right edge of the header or footer.
    pub(super) fn trailing(self, x: f32) -> f32 {
        x + self.span() - OPENING_DESIGN.x
    }

    pub(super) fn shows_stadium(self, ui: &Interface) -> bool {
        !(self.opening && ui.selection == Some(Selection::BuyRow))
    }

    pub(super) fn stadium(self) -> Rect {
        if self.extra {
            extra::Desk::new(self.size).stadium()
        } else if self.opening {
            self.rect(19., 108., self.desk.column, self.desk.park_height)
        } else {
            self.rect(39., 155., 1034., 603.)
        }
    }

    /// Dedicated field-edge score ribbon space below the stadium (match and
    /// compact extra-inning layouts).
    pub(super) fn score_ribbon(self) -> Option<Rect> {
        if self.extra {
            Some(extra::Desk::new(self.size).score_ribbon())
        } else if self.opening {
            None
        } else {
            Some(self.rect(313.5, 764., 485., 52.))
        }
    }

    /// Left edge of the opening content beside the park column: titles,
    /// inspected faces and the pinch-hit rail.
    pub(super) fn content_x(self) -> f32 {
        self.desk.cards_x() - 16.
    }

    /// Width from the content edge to the right margin.
    pub(super) fn content_width(self) -> f32 {
        self.span() - 18. - self.content_x()
    }

    pub(super) fn park_column(self) -> f32 {
        self.desk.column
    }

    /// Hand faces are full size unless pairing needed up to 5% of their width.
    pub(super) fn face_scale(self) -> f32 {
        self.desk.face
    }

    pub(super) fn divider_x(self) -> f32 {
        19. + self.desk.column + if self.desk.paired { 20. } else { 13. }
    }

    /// The pinch-hit rail beside the park. Its three columns narrow to fit the
    /// content while its faces keep the hand's size.
    pub(super) fn rail(self) -> Rail {
        Rail {
            left: self.content_x(),
            column: ((self.content_width() + 10.) / 3. - 10.).min(232.),
            face: 174. * self.desk.face,
        }
    }

    /// Card-motion status in the park column, clear of the symbol help. When a
    /// taller stacked park leaves no room above the readings, it joins the
    /// footer beside Skip and short of the trailing actions.
    pub(super) fn shuffle_status(self) -> Rect {
        let desk = self.desk;
        let below_help = desk.park_bottom() + 151.;
        if desk.paired {
            self.rect(19., desk.park_bottom() + 136., HAND_HELP_WIDTH, 33.)
        } else if below_help + 33. <= 464. - 4. {
            self.rect(19., below_help, desk.column, 33.)
        } else {
            self.chrome()
                .rect(202., 661., self.trailing(688.) - 202., 42.)
        }
    }

    /// A face in the opening hand's three-by-two grid, in window pixels.
    pub(super) fn hand_face(self, index: usize) -> Rect {
        let desk = self.desk;
        self.rect(
            desk.cards_x() + (index % 3) as f32 * 233. * desk.face,
            109. + (index / 3) as f32 * 268. * desk.face,
            174. * desk.face,
            242. * desk.face,
        )
    }

    /// Symbol help for the hand card at `index`, with one row per symbol.
    pub(super) fn hand_help(self, index: u8, rows: u8) -> Rect {
        let desk = self.desk;
        let height = 60. * f32::from(rows);
        let y = if desk.paired {
            desk.park_bottom() + 14.
        } else if index < 3 {
            desk.park_bottom() + 19.
        } else {
            desk.park_bottom() + 145. - height
        };
        self.rect(18., y, HAND_HELP_WIDTH, height)
    }

    /// The club readings panel holding the hand counts and inspections.
    pub(super) fn readings(self) -> Rect {
        let desk = self.desk;
        if desk.paired {
            self.rect(
                19. + desk.column - PAIRED_READINGS_WIDTH,
                desk.park_bottom() + 14.,
                PAIRED_READINGS_WIDTH,
                READINGS_HEIGHT,
            )
        } else {
            self.rect(18., 464., desk.column + 4., READINGS_HEIGHT)
        }
    }

    pub(super) fn rect(self, x: f32, y: f32, width: f32, height: f32) -> Rect {
        let top = self.origin + Vec2::new(x, y) * self.scale;
        Rect::from_corners(top, top + Vec2::new(width, height) * self.scale)
    }

    fn place(self, x: f32, y: f32, width: f32, height: f32) -> Node {
        position(self.rect(x, y, width, height))
    }
}

fn position(rect: Rect) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(rect.min.x),
        top: px(rect.min.y),
        width: px(rect.width()),
        height: px(rect.height()),
        ..default()
    }
}

fn area(root: &mut ChildSpawnerCommands, min: Vec2, max: Vec2, color: Color) {
    root.spawn((
        position(Rect::from_corners(min, max)),
        BackgroundColor(color),
        Pickable::IGNORE,
    ));
}

pub(super) fn club_name(seat: Seat) -> &'static str {
    match seat {
        Seat::SanFrancisco => "San Francisco",
        Seat::NewYork => "New York",
    }
}
const BASES: [&str; 3] = ["First", "Second", "Third"];

fn index(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

fn runners(diamond: &Diamond) -> Vec<String> {
    BASES
        .iter()
        .zip(diamond.bases)
        .filter_map(|(base, runner)| {
            let runner = runner?;
            let name = Player::describe(runner.card).map_or("Runner", |player| player.name);
            Some(format!("{base} / {name} ({})", runner.speed.label()))
        })
        .collect()
}

fn hits(labels: impl IntoIterator<Item = &'static str>) -> String {
    labels
        .into_iter()
        .map(|label| format!("a {}", label.to_lowercase()))
        .collect::<Vec<_>>()
        .join(" and ")
}

fn play_text(seat: Seat, card: Card) -> Option<String> {
    Some(format!(
        "{} played {}",
        club_name(seat),
        Player::describe(card)?.name
    ))
}

fn resolved_hit(name: &str, hit: &str, runs: u16) -> String {
    let made = if hit == "Walk" {
        format!("{name} walked")
    } else {
        format!("{name} hit a {}", hit.to_lowercase())
    };
    match runs {
        0 => format!("{made}."),
        1 => format!("{made}, scoring one run."),
        _ => format!("{made}, scoring {runs} runs."),
    }
}

fn field_event(event: Event) -> Option<String> {
    match event {
        Event::CardPlayed { seat, card } => Some(format!("{}.", play_text(seat, card)?)),
        Event::GloveCancelled { seat, threat, .. } => Some(format!(
            "{} used Glove to cancel {}'s {} (box {}).",
            club_name(seat),
            Player::describe(threat.target.card)?.name,
            threat.hit.label().to_lowercase(),
            threat.target.number,
        )),
        Event::RunnersChosen {
            seat,
            effect,
            removed,
        } => {
            let bases: Vec<_> = BASES
                .into_iter()
                .zip(removed)
                .filter_map(|(base, runner)| runner.map(|_| base))
                .collect();
            let outcome = if bases.is_empty() {
                "kept all runners".into()
            } else {
                format!("removed from {}", bases.join(" and "))
            };
            Some(format!(
                "{} used {} and {outcome}.",
                seat.abbreviation(),
                effect.label()
            ))
        }
        Event::FastballCancelled { seat } => Some(format!(
            "{} canceled the opposing threats with Fastball.",
            club_name(seat)
        )),
        Event::CurveCancelled { seat } => Some(format!(
            "{} canceled the opposing threats with Curve.",
            club_name(seat)
        )),
        Event::SpitBallCancelled { seat } => Some(format!(
            "{} canceled the opposing threats with Spit Ball.",
            club_name(seat)
        )),
        Event::KnuckleballApplied {
            seat,
            cancelled,
            reduced,
        } => {
            let singles = if cancelled == 1 { "single" } else { "singles" };
            let hits = if reduced == 1 { "hit" } else { "hits" };
            let effect = match (cancelled, reduced) {
                (0, 0) => return None,
                (c, 0) => format!("cancel {c} opposing {singles}"),
                (0, r) => format!("reduce {r} opposing {hits}"),
                (c, r) => format!("cancel {c} {singles} and reduce {r} {hits}"),
            };
            Some(format!(
                "{} used Knuckle Ball to {effect}.",
                club_name(seat)
            ))
        }
        Event::PinchHit {
            seat,
            outgoing,
            source,
            ..
        } => {
            let source = match source {
                baseball_highlights_unfolded::ResponseSource::OnDeck => "On Deck",
                baseball_highlights_unfolded::ResponseSource::Lineup => "the Lineup",
            };
            Some(format!(
                "{} sent {} to the Dugout and pinch hit from {source}.",
                seat.abbreviation(),
                Player::describe(outgoing)?.name
            ))
        }
        Event::VisitorSaveDeclined { seat } => {
            Some(format!("{} declined the Save.", seat.abbreviation()))
        }
        Event::VisitorSavePlayed { seat, card, source } => {
            let player = Player::describe(card)?;
            let from = match source {
                ResponseSource::OnDeck => "On Deck",
                ResponseSource::Lineup => "the Lineup",
            };
            Some(format!(
                "{} used {} from {from} for the Save.",
                seat.abbreviation(),
                player.name
            ))
        }
        Event::ImmediateHit {
            card, hit, runs, ..
        } => Some(resolved_hit(
            Player::describe(card)?.name,
            hit.label(),
            runs,
        )),
        Event::StolenBase {
            card,
            advanced,
            runs,
            ..
        } => {
            let name = Player::describe(card)?.name;
            let count = if advanced == 1 {
                "1 runner".to_string()
            } else {
                format!("{advanced} runners")
            };
            let tail = match runs {
                0 => ".".into(),
                1 => ", scoring one run.".into(),
                runs => format!(", scoring {runs} runs."),
            };
            Some(format!("{name} used Stolen Base to advance {count}{tail}"))
        }
        Event::HitResolved { threat, runs, .. } => Some(resolved_hit(
            Player::describe(threat.target.card)?.name,
            threat.hit.label(),
            runs,
        )),
        _ => None,
    }
}

pub(super) fn recent_plays(view: &Observation) -> Vec<String> {
    recent_plays_before(view, view.events.len())
}

const CHIP_RIM: Color = Color::srgb_u8(213, 200, 158);
const CHIP_INK: Color = Color::srgb_u8(255, 247, 226);

fn hit_badge(
    parent: &mut ChildSpawnerCommands,
    hit: Hit,
    node: Node,
    glyph_font_size: f32,
    fallback_font_size: f32,
    fallback_color: Color,
) {
    let Some((glyph, fill)) = shelves::hit_glyph(hit) else {
        text(parent, hit.label(), fallback_font_size, fallback_color);
        return;
    };
    parent
        .spawn((
            node,
            BackgroundColor(fill),
            BorderColor::all(CHIP_RIM),
            Pickable::IGNORE,
        ))
        .with_children(|badge| text(badge, glyph, glyph_font_size, CHIP_INK));
}

/// Compact Score disc badge (`1B`/`2B`/`3B`/`HR`) matching the 3D shelf discs.
/// Non-hit outcomes such as `Hit::Walk` keep their word instead of a hit disc.
pub(super) fn hit_chip(
    parent: &mut ChildSpawnerCommands,
    hit: Hit,
    font_size: f32,
    text_color: Color,
) {
    hit_badge(
        parent,
        hit,
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            padding: UiRect::axes(px(font_size * 0.36), px(font_size * 0.08)),
            border: UiRect::all(px((font_size * 0.09).max(1.))),
            border_radius: BorderRadius::all(px(font_size * 0.7)),
            ..default()
        },
        font_size * 0.82,
        font_size,
        text_color,
    );
}

/// Circular Score disc badge (`1B`/`2B`/`3B`/`HR`) for Glove outcome tickets.
pub(super) fn hit_disc(
    parent: &mut ChildSpawnerCommands,
    hit: Hit,
    diameter: f32,
    font_size: f32,
    fallback_color: Color,
) {
    hit_badge(
        parent,
        hit,
        Node {
            width: px(diameter),
            height: px(diameter),
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(px((diameter * 0.065).max(1.5))),
            border_radius: BorderRadius::all(px(diameter * 0.5)),
            flex_shrink: 0.,
            ..default()
        },
        font_size,
        font_size,
        fallback_color,
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PlayEntry {
    Plain(String),
    WithHit {
        before: String,
        hit_player: &'static str,
        hit: Hit,
        after: String,
    },
}

impl PlayEntry {
    fn into_plain(self) -> String {
        match self {
            Self::Plain(line) => line,
            Self::WithHit {
                before, hit, after, ..
            } => {
                let word = hit.label().to_lowercase();
                if after.starts_with('.') || after.starts_with(',') {
                    format!("{before} a {word}{after}")
                } else {
                    format!("{before} {word} {after}")
                }
            }
        }
    }
}

fn resolved_hit_entry(name: &'static str, hit: Hit, runs: u16) -> PlayEntry {
    if hit == Hit::Walk {
        return PlayEntry::Plain(resolved_hit(name, hit.label(), runs));
    }
    let after = match runs {
        0 => ".".into(),
        1 => ", scoring one run.".into(),
        _ => format!(", scoring {runs} runs."),
    };
    PlayEntry::WithHit {
        before: format!("{name} hit"),
        hit_player: name,
        hit,
        after,
    }
}

fn collect_recent_plays(
    view: &Observation,
    limit: usize,
    hide_threats_for: impl Fn(Card) -> bool,
    standalone_threat_verb: &str,
) -> Vec<PlayEntry> {
    let mut recent = Vec::new();
    let mut previous = None;
    for &event in current_game_events(&view.events[..limit]) {
        match event {
            Event::ThreatsPlaced { seat, card, count } if count > 0 => {
                if !hide_threats_for(card)
                    && let Some(player) = Player::describe(card)
                {
                    let threats = hits(player.threatened_hits.iter().copied());
                    if previous == Some(Event::CardPlayed { seat, card })
                        && let Some(PlayEntry::Plain(last)) = recent.last_mut()
                        && let Some(play) = play_text(seat, card)
                    {
                        *last = format!("{play}, threatening {threats}.");
                    } else {
                        recent.push(PlayEntry::Plain(format!(
                            "{} {standalone_threat_verb} {threats}.",
                            player.name
                        )));
                    }
                }
            }
            Event::GloveCancelled {
                seat,
                threat,
                chosen,
            } => {
                if !chosen
                    && let Some(Event::CardPlayed { seat: actor, card }) = previous
                    && actor == seat
                    && recent.last().is_some()
                    && let Some(play) = play_text(seat, card)
                    && let Some(batter) = Player::describe(threat.target.card)
                {
                    *recent.last_mut().unwrap() = PlayEntry::WithHit {
                        before: format!("{play} and canceled {}'s", batter.name),
                        hit_player: batter.name,
                        hit: threat.hit,
                        after: "with Glove.".into(),
                    };
                } else if let Some(batter) = Player::describe(threat.target.card) {
                    recent.push(PlayEntry::WithHit {
                        before: format!(
                            "{} used Glove to cancel {}'s",
                            club_name(seat),
                            batter.name
                        ),
                        hit_player: batter.name,
                        hit: threat.hit,
                        after: format!("(box {}).", threat.target.number),
                    });
                }
            }
            Event::ImmediateHit {
                card, hit, runs, ..
            } => {
                if let Some(player) = Player::describe(card) {
                    recent.push(resolved_hit_entry(player.name, hit, runs));
                }
            }
            Event::HitResolved { threat, runs, .. } => {
                if let Some(player) = Player::describe(threat.target.card) {
                    recent.push(resolved_hit_entry(player.name, threat.hit, runs));
                }
            }
            _ => {
                if let Some(line) = field_event(event) {
                    recent.push(PlayEntry::Plain(line));
                }
            }
        }
        previous = Some(event);
    }
    let start = recent.len().saturating_sub(4);
    recent.into_iter().skip(start).collect()
}

/// Live-UI play entries: omits duplicated current-state `ThreatsPlaced` narration
/// for cards currently shown on the home-gate shelves while retaining causal events
/// (cancellations, scoring plays, removals) and past history.
fn visible_recent_plays_before(
    view: &Observation,
    game: &FieldView,
    limit: usize,
) -> Vec<PlayEntry> {
    collect_recent_plays(
        view,
        limit,
        |card| {
            game.threatened
                .iter()
                .any(|threat| threat.target.card == card)
        },
        "threatened",
    )
}

fn draw_play_entry(
    parent: &mut ChildSpawnerCommands,
    entry: &PlayEntry,
    font_size: f32,
    color: Color,
) {
    match entry {
        PlayEntry::Plain(line) => text(parent, line.as_str(), font_size, color),
        PlayEntry::WithHit {
            before,
            hit_player,
            hit,
            after,
        } => {
            let mut accessible = accesskit::Node::new(accesskit::Role::Label);
            accessible.set_label(entry.clone().into_plain());
            let before = before.replace(*hit_player, &hit_player.replace(' ', "\u{a0}"));
            parent
                .spawn((
                    Node {
                        align_items: AlignItems::Center,
                        flex_wrap: FlexWrap::Wrap,
                        flex_shrink: 0.,
                        column_gap: px(font_size * 0.6),
                        row_gap: px(font_size * 0.15),
                        ..default()
                    },
                    AccessibilityNode::from(accessible),
                    Pickable::IGNORE,
                ))
                .with_children(|line| {
                    for word in before.split_ascii_whitespace() {
                        play_word(line, word, font_size, color);
                    }
                    let tail = if after.starts_with(['.', ',']) {
                        let (punctuation, tail) = after.split_at(1);
                        line.spawn((
                            Node {
                                align_items: AlignItems::Center,
                                flex_shrink: 0.,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ))
                        .with_children(|badge| {
                            hit_chip(badge, *hit, font_size, color);
                            play_word(badge, punctuation, font_size, color);
                        });
                        tail
                    } else {
                        hit_chip(line, *hit, font_size, color);
                        after.as_str()
                    };
                    for word in tail.split_whitespace() {
                        play_word(line, word, font_size, color);
                    }
                });
        }
    }
}

fn play_word(parent: &mut ChildSpawnerCommands, word: &str, font_size: f32, color: Color) {
    parent.spawn((
        Node {
            flex_shrink: 0.,
            ..default()
        },
        Text::new(word),
        TextLayout::no_wrap(),
        TextFont::from_font_size(FontSize::Px(font_size)),
        TextColor(color),
        Pickable::IGNORE,
    ));
}

fn recent_plays_before(view: &Observation, limit: usize) -> Vec<String> {
    let displayed_threat = view
        .field
        .as_ref()
        .filter(|field| field.glove_pending)
        .and_then(|field| field.threatened.first())
        .map(|threat| threat.target.card);
    collect_recent_plays(
        view,
        limit,
        |card| Some(card) == displayed_threat,
        "now threatens",
    )
    .into_iter()
    .map(PlayEntry::into_plain)
    .collect()
}

pub(super) fn visible_event_limit(
    view: &Observation,
    playback: Option<&shuffle::Playback>,
    runners: Option<&play_motion::Playback>,
) -> usize {
    let draw_limit = playback
        .and_then(shuffle::Playback::pending_draw)
        .map_or(view.events.len(), |draw| draw.history_len);
    let play_limit = runners.map_or(view.events.len(), |pb| pb.visible_event_limit(&view.events));
    draw_limit.min(play_limit).min(view.events.len())
}

fn visible_standing(view: &Observation, outcome_held: bool) -> Option<Standing> {
    let mut standing = view.standing?;
    if outcome_held
        && matches!(view.game_one_end, Some(GameOneEnd::Decided { .. }))
        && let Some(current) = view.current_result()
    {
        let side = index(current.winner);
        standing.wins[side] = standing.wins[side].saturating_sub(1);
    }
    Some(standing)
}

/// Playback-gated tabletop view derived once per draw pass so header scores,
/// standings, event summaries, faces, and outcome panels never diverge.
pub(super) struct VisiblePlayback<'a> {
    pub(super) draw: Option<&'a shuffle::PendingDraw>,
    pub(super) field: &'a FieldView,
    pub(super) scores: [u16; 2],
    pub(super) standing: Option<Standing>,
    pub(super) outcome_held: bool,
    pub(super) event_limit: usize,
    pub(super) score_cue: Option<score_ribbon::ScoreCue>,
}

impl<'a> VisiblePlayback<'a> {
    pub(super) fn from_playback(
        view: &Observation,
        field: &'a FieldView,
        playback: Option<&'a shuffle::Playback>,
        runners: Option<&play_motion::Playback>,
    ) -> Self {
        let draw = playback.and_then(shuffle::Playback::pending_draw);
        let visible_field = draw.map_or(field, |draw| &draw.field);
        let outcome_held = score_ribbon::outcome_held(runners, playback);
        let scores = score_ribbon::visible_scores(visible_field, runners);
        let standing = visible_standing(view, outcome_held);
        let event_limit = visible_event_limit(view, playback, runners);
        let score_cue = runners.and_then(play_motion::Playback::score_cue);
        Self {
            draw,
            field: visible_field,
            scores,
            standing,
            outcome_held,
            event_limit,
            score_cue,
        }
    }
}

fn game_header(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    visible: &VisiblePlayback<'_>,
    prints: &Prints,
) {
    let s = layout.scale;
    let title = match visible.standing {
        Some(standing) => format!("Expert / Game {}", standing.game),
        None => "Glove practice".into(),
    };
    root.spawn((
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            border: UiRect::bottom(px(2. * s)),
            padding: UiRect::horizontal(px(34. * s)),
            ..layout.place(0., 0., layout.design.x, 96.)
        },
        BackgroundColor(DARK),
        BorderColor::all(GOLD),
        Pickable::IGNORE,
    ))
    .with_children(|header| {
        text(header, title, 37. * s, CREAM);
        header.spawn(col(1. * s)).with_children(|scoreboard| {
            text(scoreboard, "RUNS", 19. * s, FIELD_LABEL);
            scoreboard
                .spawn(Node {
                    align_items: AlignItems::Center,
                    ..row(19. * s)
                })
                .with_children(|scores| {
                    for team in [Seat::SanFrancisco, Seat::NewYork] {
                        let runs = visible.scores[index(team)];
                        let host = team == visible.field.home;
                        scores.spawn((
                            score_ribbon::HeaderRuns(team),
                            Text::new(score_ribbon::header_runs_text(team, runs)),
                            TextFont::from_font_size(FontSize::Px(38. * s)),
                            TextColor(CREAM),
                            Pickable::IGNORE,
                        ));
                        scores
                            .spawn((
                                Node {
                                    align_items: AlignItems::Center,
                                    padding: UiRect::axes(px(10. * s), px(4. * s)),
                                    border_radius: BorderRadius::all(px(6. * s)),
                                    ..row(5. * s)
                                },
                                BackgroundColor(if host { CREAM } else { DARK }),
                            ))
                            .with_children(|role| {
                                if host {
                                    picture(role, prints.pennant.clone(), 34. * s, 34. * s);
                                }
                                text(
                                    role,
                                    if host { "Home" } else { "Visitor" },
                                    25. * s,
                                    if host { INK } else { FIELD_LABEL },
                                );
                            });
                    }
                });
        });
        if let Some(standing) = visible.standing {
            header.spawn(col(2. * s)).with_children(|series| {
                text(series, "SERIES WINS", 19. * s, FIELD_LABEL);
                text(
                    series,
                    format!("SF  {}     NY  {}", standing.wins[0], standing.wins[1]),
                    29. * s,
                    CREAM,
                );
            });
        }
        header.spawn(col(2. * s)).with_children(|viewer| {
            text(viewer, "VIEWING", 19. * s, FIELD_LABEL);
            text(viewer, club_name(view.seat), 29. * s, CREAM);
        });
    });
}

pub(super) fn threat_summary(game: &FieldView) -> Option<String> {
    if let Some(cards) = game.extra_pair {
        let rows: Vec<_> = [Seat::SanFrancisco, Seat::NewYork]
            .into_iter()
            .filter_map(|seat| {
                let hits: Vec<_> = game
                    .threatened
                    .iter()
                    .filter(|threat| threat.target.card == cards[index(seat)])
                    .map(|threat| threat.hit.label())
                    .collect();
                (!hits.is_empty()).then(|| format!("{} {}", seat.abbreviation(), self::hits(hits)))
            })
            .collect();
        return (!rows.is_empty()).then(|| rows.join(" / "));
    }
    let first = game.threatened.first()?;
    let who = Player::describe(first.target.card)?.name;
    let hits = hits(game.threatened.iter().map(|threat| threat.hit.label()));
    Some(format!(
        "{}'s {who} threatens {hits}.",
        club_name(game.batting)
    ))
}

fn opening(view: &Observation) -> bool {
    view.standing.is_some() && view.rosters.iter().all(|roster| roster.in_play.is_empty())
}

fn ballpark(root: &mut ChildSpawnerCommands, layout: Layout) {
    if layout.extra {
        extra::Desk::new(layout.size).ballpark_title(root);
        return;
    }
    root.spawn((layout.place(39., 109., 1034., 43.), Pickable::IGNORE))
        .with_children(|title| {
            text(title, super::harbor::NAME, 33. * layout.scale, CREAM);
        });
}

pub(super) fn game_number_word(game: u8) -> String {
    match game {
        1 => "one".into(),
        2 => "two".into(),
        _ => game.to_string(),
    }
}

pub(super) fn prompt(view: &Observation, game: &FieldView) -> String {
    if view.extra_commitments.is_some() {
        return if view.decision.is_some() {
            "Commit an extra-inning card".into()
        } else {
            format!("Waiting for {}", club_name(view.seat.opponent()))
        };
    }

    if opening::on_opening_screen(view) {
        opening::prompt(view, game)
    } else if let Some(effect) = game.runner_choice {
        if view.acting_manager == Some(view.seat) {
            format!("{} / Choose runners", effect.label())
        } else {
            format!(
                "{} is choosing {} targets",
                game.acting.abbreviation(),
                effect.label()
            )
        }
    } else if game.glove_pending {
        if view.acting_manager == Some(view.seat) {
            "Which hit will you cancel?".into()
        } else {
            format!(
                "Waiting for {} to choose a Glove target",
                club_name(game.acting)
            )
        }
    } else if let Some(end) = view.game_one_end {
        match end {
            GameOneEnd::VisitorSave if view.acting_manager == Some(view.seat) => {
                "Visitor Save".into()
            }
            GameOneEnd::VisitorSave => "Waiting for the Visitor Save".into(),
            GameOneEnd::Decided { .. } => {
                let game = view
                    .current_result()
                    .expect("decided mini-game has a recorded final")
                    .game;
                format!("Game {} final", game_number_word(game))
            }
        }
    } else if view.acting_manager.is_none() {
        match view.standing {
            Some(_) => "Game 2 opening complete".into(),
            None => "Glove resolved".into(),
        }
    } else if opening(view) {
        if view.acting_manager == Some(view.seat) {
            "Play your first player".into()
        } else {
            format!("Waiting for {} to open", club_name(game.home.opponent()))
        }
    } else {
        let response = !game.threatened.is_empty();
        match (view.acting_manager, response) {
            (Some(manager), true) if manager != view.seat => {
                format!("Waiting for {} to respond", club_name(manager))
            }
            (Some(manager), false) if manager != view.seat => {
                format!("Waiting for {} to play", club_name(manager))
            }
            (_, true) => "Choose a response to the threat".into(),
            (_, false) => "Choose the next player".into(),
        }
    }
}

fn final_scorebook(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    current: GameResult,
    prints: &Prints,
) {
    let s = layout.scale;
    let standings = view.standing.expect("completed game has a series standing");
    for (index, seat) in [Seat::SanFrancisco, Seat::NewYork].into_iter().enumerate() {
        let score = current.runs[index];
        let wins = standings.wins[index];
        root.spawn((
            Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(22. * s)),
                ..layout.place(1130., 352. + index as f32 * 89., 744., 77.)
            },
            BackgroundColor(PAPER),
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            text(row, club_name(seat), 28. * s, INK);
            text(
                row,
                format!("{score} {}", if score == 1 { "run" } else { "runs" }),
                28. * s,
                INK,
            );
            text(
                row,
                format!("{wins} series {}", if wins == 1 { "win" } else { "wins" }),
                24. * s,
                INK,
            );
        });
    }
    if let Some(headline) = super::world_series::desk_headline(view) {
        // The deciding game: the World Series result replaces the Buy Round that would
        // follow, so there is no revenue, buy order or earlier final to read.
        deciding_headline(root, layout, current.winner, headline);
        opening::button(
            root,
            view,
            6,
            unfolded_tabletop::seat::Name::Component("open-world-series-result".into()),
            "Open World Series result",
            Some(super::controls::Input::OpenSeriesResult),
            layout.place(1130., 892., 744., 64.),
            1.4 * s,
        );
        return;
    }
    let outcome = format!(
        "{} wins game {}.",
        club_name(current.winner),
        game_number_word(current.game)
    );
    root.spawn((layout.place(1130., 535., 744., 45.), Pickable::IGNORE))
        .with_children(|row| text(row, outcome, 24. * s, CREAM));

    if !matches!(view.decision, Some(Decision::PlaceOnDeck { .. })) {
        root.spawn((
            Node {
                padding: UiRect::all(px(20. * s)),
                ..layout.place(1130., 590., 744., 269.)
            },
            BackgroundColor(PAPER),
            Pickable::IGNORE,
        ))
        .with_children(|panel| {
            panel.spawn(col(12. * s)).with_children(|lines| {
                text(lines, "In Play revenue", 25. * s, INK);
                for team in &view.revenue {
                    let amounts = team
                        .contributions
                        .iter()
                        .map(|entry| format!("${}", entry.amount))
                        .collect::<Vec<_>>()
                        .join(" + ");
                    text(
                        lines,
                        format!("{}   {amounts} = ${}", team.seat.abbreviation(), team.total),
                        23. * s,
                        INK,
                    );
                }
                text(lines, revenue::order_reason(view), 21. * s, INK);
            });
        });
    }
    if let Some(prior) = view.prior_results().last() {
        root.spawn((
            Node {
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(px(22. * s)),
                border: UiRect::all(px(1.5 * s)),
                border_radius: BorderRadius::all(px(7. * s)),
                ..layout.place(1130., 880., 744., 72.)
            },
            BackgroundColor(PANEL),
            BorderColor::all(DIVIDER),
            Pickable::IGNORE,
        ))
        .with_children(|row| {
            text(row, format!("Game {} final", prior.game), 22. * s, GOLD);
            text(
                row,
                format!("SF {} | NY {}", prior.runs[0], prior.runs[1]),
                24. * s,
                CREAM,
            );
            text(
                row,
                format!("{} won", club_name(prior.winner)),
                22. * s,
                FIELD_LABEL,
            );
        });
    }
    match view.decision {
        Some(Decision::PlaceOnDeck { card }) => {
            unused_on_deck(root, layout, view, card, prints);
        }
        Some(Decision::OpenBuyRound) => opening::button(
            root,
            view,
            6,
            unfolded_tabletop::seat::Name::Choice("open-buy-round".into()),
            "Open Buy Round",
            Some(super::controls::Input::Submit(
                view.submission(Action::OpenBuyRound),
            )),
            layout.place(1130., 892., 744., 64.),
            1.4 * s,
        ),
        _ => {
            if let Some(waiting) = view.acting_manager {
                let label = if waiting == current.winner
                    && view.rosters[index(waiting)].on_deck_count == 0
                {
                    format!("Waiting for {} to open the Buy Round", club_name(waiting))
                } else {
                    format!("Waiting for {} to place On Deck", club_name(waiting))
                };
                root.spawn((layout.place(1130., 892., 744., 64.), Pickable::IGNORE))
                    .with_children(|row| text(row, label, 22. * s, FIELD_LABEL));
            }
        }
    }
}

/// The deciding game's headline on paper, edged in the winner's colour.
fn deciding_headline(root: &mut ChildSpawnerCommands, layout: Layout, winner: Seat, words: String) {
    let s = layout.scale;
    root.spawn((
        Node {
            align_items: AlignItems::Center,
            padding: UiRect::left(px(28. * s)),
            border: UiRect::left(px(11. * s)),
            ..layout.place(1130., 215., 744., 58.)
        },
        BackgroundColor(PAPER),
        BorderColor::all(super::ticket::band_color(winner)),
        Pickable::IGNORE,
    ))
    .with_children(|paper| text(paper, words, 27. * s, INK));
}

fn unused_on_deck(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    card: Card,
    prints: &Prints,
) {
    use super::{
        card_focus::{RailFace, Source, Target},
        controls::Input,
    };
    use unfolded_tabletop::seat::Name;

    let s = layout.scale;
    let player = Player::describe(card).expect("the manager's reserved player");
    root.spawn((
        layout.place(1130., 583., 744., 394.),
        BackgroundColor(PAPER),
        Pickable::IGNORE,
    ));
    hand::draw_face(
        root,
        s,
        layout.rect(1154., 609., 233., 324.),
        player,
        prints,
        Target::new(view, Source::RailFace(RailFace::CleanupOnDeck, card)),
        RailFace::CleanupOnDeck.component(),
        format!("Inspect {}", player.name),
        false,
    );
    root.spawn((layout.place(1416., 610., 435., 67.), Pickable::IGNORE))
        .with_children(|label| {
            text(
                label,
                format!("Unused On Deck / {}", player.name),
                26. * s,
                INK,
            );
        });
    for (index, (key, label, destination)) in [
        (
            "on-deck-to-lineup",
            "Put atop Lineup",
            OnDeckDestination::Lineup,
        ),
        (
            "on-deck-to-dugout",
            "Send to Dugout",
            OnDeckDestination::Dugout,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        opening::button(
            root,
            view,
            6 + index as u8,
            Name::Choice(key.into()),
            label,
            Some(Input::Submit(
                view.submission(Action::PlaceOnDeck { destination }),
            )),
            layout.place(1416., 681. + 70. * index as f32, 435., 58.),
            1.4 * s,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn adjacent(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    images: Option<&mut Assets<Image>>,
    glove_textures: &mut glove::Textures,
    ui: &Interface,
    visible: &VisiblePlayback<'_>,
) {
    let s = layout.scale;
    if layout.extra && ui.pinch_card.is_none() {
        extra::draw(root, layout, view, game, prints, ui);
        return;
    }
    let recent = visible_recent_plays_before(view, visible.field, visible.event_limit);
    let decided_visible =
        matches!(view.game_one_end, Some(GameOneEnd::Decided { .. })) && !visible.outcome_held;
    root.spawn((
        Node {
            border: UiRect::all(px(2. * s)),
            border_radius: BorderRadius::all(px(10. * s)),
            ..layout.place(1109., 130., 789., 910.)
        },
        BackgroundColor(PANEL),
        BorderColor::all(DIVIDER),
        Pickable::IGNORE,
    ));
    if view.extra_commitments.is_some() {
        extra::draw(root, layout, view, game, prints, ui);
        return;
    }
    let hand = match (&view.decision, ui.pinch_card) {
        (Some(Decision::PlayCard { hand, .. }), None) => Some(hand.as_slice()),
        _ => None,
    };
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(8. * s),
            height: Val::Auto,
            ..layout.place(1130., 147., 744., 0.)
        },
        Pickable::IGNORE,
    ))
    .with_children(|column| {
        column
            .spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    row_gap: px(3. * s),
                    min_height: px(103. * s),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|heading| {
                if view.acting_manager == Some(view.seat)
                    && !matches!(view.game_one_end, Some(GameOneEnd::Decided { .. }))
                {
                    text(
                        heading,
                        format!(
                            "{} to {}",
                            club_name(view.seat),
                            if game.runner_choice.is_some() {
                                "choose runners"
                            } else if game.glove_pending {
                                "choose a Glove target"
                            } else if view.game_one_end == Some(GameOneEnd::VisitorSave) {
                                "choose the Save"
                            } else {
                                "play"
                            },
                        ),
                        19. * s,
                        GOLD,
                    );
                }
                text(
                    heading,
                    if ui.pinch_card.is_some() {
                        "Pinch hit".into()
                    } else if visible.outcome_held
                        && matches!(view.game_one_end, Some(GameOneEnd::Decided { .. }))
                    {
                        "Play in progress".into()
                    } else {
                        prompt(view, game)
                    },
                    34. * s,
                    CREAM,
                );
                if visible.draw.is_none()
                    && view.game_one_end == Some(GameOneEnd::VisitorSave)
                    && game.threatened.is_empty()
                {
                    text(
                        heading,
                        "Home has no threatened hits.",
                        22. * s,
                        FIELD_LABEL,
                    );
                } else if !game.glove_pending
                    && game.runner_choice.is_none()
                    && view.game_one_end != Some(GameOneEnd::VisitorSave)
                    && hand.is_some()
                    && let Some(line) = recent.last()
                {
                    draw_play_entry(heading, line, 19. * s, FIELD_LABEL);
                }
            });
        if let Some(hand) = hand {
            hand::draw(column, s, view, hand, prints);
        }
    });
    if let Some(effect) = game.runner_choice {
        runner_targets::draw(root, layout, view, game, effect, prints, ui);
    } else if view.game_one_end.is_some() || game.extra_pair.is_some() {
        opening::nav(root, layout, view);
    }
    match &view.decision {
        Some(Decision::PlayCard { .. }) if let Some(target) = ui.pinch_card => {
            opening::nav(root, layout, view);
            pinch_hit::draw(root, layout, view, prints, target);
        }
        Some(Decision::Glove { targets }) => {
            glove::draw_outcomes(
                root,
                layout,
                view,
                game,
                targets,
                ui.glove_target,
                images,
                glove_textures,
            );
        }
        Some(Decision::VisitorSave { sources }) => {
            pinch_hit::draw_save(root, layout, view, prints, *sources);
        }
        _ => {}
    }
    if decided_visible {
        let current = view
            .current_result()
            .expect("decided mini-game has a recorded final");
        final_scorebook(root, layout, view, current, prints);
    }
    if game.runner_choice.is_none()
        && !matches!(view.decision, Some(Decision::PlayCard { .. }))
        && !matches!(view.decision, Some(Decision::VisitorSave { .. }))
        && !decided_visible
        && !recent.is_empty()
    {
        let top = if matches!(view.decision, Some(Decision::Glove { .. })) {
            glove::RECENT_TOP
        } else if view.game_one_end.is_some() || game.extra_pair.is_some() {
            350.
        } else if game.glove_pending {
            325.
        } else {
            253.
        };
        let recent = if game.extra_pair.is_some() && game.glove_pending {
            &recent[recent.len().saturating_sub(2)..]
        } else {
            &recent[..]
        };
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(7. * s),
                padding: UiRect::all(px(16. * s)),
                border: UiRect::all(px(1.5 * s)),
                border_radius: BorderRadius::all(px(7. * s)),
                ..layout.place(1130., top, 744., (1039. - top).min(248.))
            },
            BorderColor::all(DIVIDER),
            Pickable::IGNORE,
        ))
        .with_children(|history| {
            text(
                history,
                if recent.len() == 1 {
                    "Last play"
                } else {
                    "Recent plays"
                },
                20. * s,
                FIELD_LABEL,
            );
            for entry in recent {
                draw_play_entry(history, entry, 21. * s, CREAM);
            }
        });
    }
    if let Some(error) = ui.error.as_deref() {
        root.spawn((layout.place(1130., 1000., 744., 35.), Pickable::IGNORE))
            .with_children(|status| text(status, error, 19. * s, GOLD));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    commands: &mut Commands,
    layout: Layout,
    view: &Observation,
    field: &FieldView,
    prints: &Prints,
    images: Option<&mut Assets<Image>>,
    glove_textures: &mut glove::Textures,
    ui: &Interface,
    playback: Option<&shuffle::Playback>,
    runners: Option<&play_motion::Playback>,
) {
    commands
        .spawn((
            Board {
                revision: view.revision,
                stage_size: layout.size,
            },
            layout,
            Node {
                width: px(layout.size.x),
                height: px(layout.size.y),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            let visible = VisiblePlayback::from_playback(view, field, playback, runners);
            if layout.opening {
                if ui.selection == Some(Selection::BuyRow) {
                    area(root, Vec2::ZERO, layout.size, opening::BACKGROUND);
                } else {
                    surround_stadium(root, layout, opening::BACKGROUND);
                }
                opening::draw(root, layout, view, &visible, prints, ui);
            } else {
                surround_stadium(root, layout, BACKGROUND);
                let header = if layout.extra {
                    extra::Desk::new(layout.size).header()
                } else {
                    layout
                };
                game_header(root, header, view, &visible, prints);
                ballpark(root, layout);
                if let Some(ribbon_rect) = layout.score_ribbon() {
                    score_ribbon::draw(root, ribbon_rect, prints, visible.score_cue);
                }
                glove::draw_faces(root, layout, view, field, prints, &visible);
                adjacent(
                    root,
                    layout,
                    view,
                    field,
                    prints,
                    images,
                    glove_textures,
                    ui,
                    &visible,
                );
            }
            if let Some(title) = playback.and_then(shuffle::Playback::title) {
                shuffle_status(root, layout, title);
            } else if let Some(title) = runners.and_then(play_motion::Playback::title) {
                play_motion_status(
                    root,
                    layout,
                    title,
                    runners.and_then(play_motion::Playback::beat_label),
                );
            }
        });
}

fn play_motion_status(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    title: &str,
    detail: Option<String>,
) {
    let s = layout.scale;
    let (status, button, font) = if layout.extra {
        extra::Desk::new(layout.size).shuffle_controls()
    } else if layout.opening {
        (
            position(layout.shuffle_status()),
            layout.chrome().place(19., 661., 171., 42.),
            13. * s,
        )
    } else {
        (
            layout.place(505., 111., 359., 40.),
            layout.place(882., 112., 191., 36.),
            18. * s,
        )
    };
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            ..status
        },
        Pickable::IGNORE,
    ))
    .with_children(|status| {
        text(status, title, font, CREAM);
        status.spawn((
            play_motion::Status,
            Text::new(detail.unwrap_or_default()),
            TextFont::from_font_size(font),
            TextColor(FIELD_LABEL),
            Pickable::IGNORE,
        ));
    });
    let mut accessible = accesskit::Node::new(accesskit::Role::Button);
    accessible.set_label("Finish base running");
    accessible.add_action(accesskit::Action::Click);
    root.spawn((
        play_motion::Skip,
        AccessibilityNode::from(accessible),
        Name::new("Finish base running"),
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..button
        },
        BackgroundColor(GOLD),
    ))
    .observe(play_motion::click_skip)
    .with_children(|button| text(button, "Skip / Space", font, INK));
}

fn shuffle_status(root: &mut ChildSpawnerCommands, layout: Layout, title: &str) {
    let s = layout.scale;
    let (status, button, font) = if layout.extra {
        extra::Desk::new(layout.size).shuffle_controls()
    } else if layout.opening {
        (
            position(layout.shuffle_status()),
            layout.chrome().place(19., 661., 171., 42.),
            13. * s,
        )
    } else {
        (
            layout.place(505., 111., 359., 40.),
            layout.place(882., 112., 191., 36.),
            18. * s,
        )
    };
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            ..status
        },
        Pickable::IGNORE,
    ))
    .with_children(|status| {
        text(status, title, font, CREAM);
        status.spawn((
            shuffle::Status,
            Text::default(),
            TextFont::from_font_size(font),
            TextColor(FIELD_LABEL),
            Pickable::IGNORE,
        ));
    });
    let mut accessible = accesskit::Node::new(accesskit::Role::Button);
    accessible.set_label("Finish card motion");
    accessible.add_action(accesskit::Action::Click);
    root.spawn((
        shuffle::Skip,
        AccessibilityNode::from(accessible),
        Name::new("Finish card motion"),
        Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..button
        },
        BackgroundColor(GOLD),
    ))
    .observe(shuffle::click_skip)
    .with_children(|button| text(button, "Skip / Space", font, INK));
}

fn surround_stadium(root: &mut ChildSpawnerCommands, layout: Layout, color: Color) {
    let park = layout.stadium();
    for (min, max) in [
        (Vec2::ZERO, Vec2::new(layout.size.x, park.min.y)),
        (Vec2::new(0., park.min.y), Vec2::new(park.min.x, park.max.y)),
        (
            Vec2::new(park.max.x, park.min.y),
            Vec2::new(layout.size.x, park.max.y),
        ),
        (Vec2::new(0., park.max.y), layout.size),
    ] {
        area(root, min, max, color);
    }
}

#[cfg(test)]
mod opening_desk_tests {
    use super::Layout;
    use bevy::prelude::{Rect, Val, Vec2, px};

    /// Rectangles in window pixels, compared to within a pixel.
    fn assert_near(actual: Rect, x: f32, y: f32, width: f32, height: f32) {
        let expected = Rect::new(x, y, x + width, y + height);
        assert!(
            (actual.min - expected.min).abs().max_element() <= 1.
                && (actual.max - expected.max).abs().max_element() <= 1.,
            "expected {expected:?}, found {actual:?}"
        );
    }

    #[test]
    fn the_minimum_opening_desk_keeps_the_approved_composition() {
        let desk = Layout::new(Vec2::new(1080., 720.), true);
        assert_near(desk.stadium(), 19., 108., 290., 168.);
        assert_near(desk.hand_face(0), 355., 109., 174., 242.);
        assert_near(desk.hand_face(5), 821., 377., 174., 242.);
        assert_near(desk.hand_help(2, 2), 18., 295., 294., 120.);
        assert_near(desk.hand_help(4, 1), 18., 361., 294., 60.);
        assert_near(desk.readings(), 18., 464., 294., 153.);
    }

    #[test]
    fn the_owners_maximized_desk_pairs_help_and_readings_below_a_taller_park() {
        // 3756 x 2074: 1303.92 design units wide at 2.8806 px per unit, so the
        // full-size grid fits beside a 586.92-unit park column.
        let desk = Layout::new(Vec2::new(3756., 2074.), true);
        assert_near(desk.stadium(), 54.73, 311.10, 1690.66, 979.42);
        assert_near(desk.hand_face(0), 1860.6, 313.98, 501.22, 697.09);
        assert_near(desk.hand_face(5), 3202.97, 1085.97, 501.22, 697.09);
        assert_near(desk.hand_help(2, 2), 51.85, 1330.84, 846.88, 345.67);
        assert_near(desk.hand_help(4, 1), 51.85, 1330.84, 846.88, 172.83);
        assert_near(desk.readings(), 938.83, 1330.84, 806.56, 440.73);
    }

    #[test]
    fn pairing_starts_at_1_76_to_1_and_never_shrinks_faces_more_than_five_percent() {
        // 1269 design units: the paired column fits beside faces at 95%.
        let paired = Layout::new(Vec2::new(2538., 1440.), true);
        assert_near(paired.hand_face(0), 1286., 218., 330.6, 459.8);
        assert_eq!(paired.hand_help(0, 1).min.y, paired.readings().min.y);
        // One unit narrower keeps full-size faces and stacks help above readings.
        let stacked = Layout::new(Vec2::new(2536., 1440.), true);
        assert_near(stacked.hand_face(0), 1086., 218., 348., 484.);
        assert_near(stacked.stadium(), 38., 216., 956., 398.);
        assert_near(stacked.readings(), 36., 928., 964., 306.);
        // 16:9 at 3840 x 2160: 1280 units leaves faces at 96.7%.
        let wide = Layout::new(Vec2::new(3840., 2160.), true);
        assert_near(wide.hand_face(0), 1929., 327., 504.9, 702.2);
    }

    #[test]
    fn park_help_readings_and_faces_stay_apart_inside_the_window() {
        for size in [
            (1080., 720.),
            (1080., 900.),
            (1280., 800.),
            (1920., 1200.),
            (3756., 2074.),
            (3840., 2160.),
            (3440., 1440.),
            (5120., 1440.),
        ] {
            let desk = Layout::new(Vec2::from(size), true);
            let window = Rect::new(0., 0., size.0, size.1);
            let mut parts = vec![
                ("park", desk.stadium()),
                ("top-row help", desk.hand_help(0, 2)),
                ("bottom-row help", desk.hand_help(3, 2)),
                ("readings", desk.readings()),
                ("card-motion status", desk.shuffle_status()),
            ];
            parts.extend((0..6).map(|i| ("face", desk.hand_face(i).inflate(4. * desk.scale))));
            for (i, (name, rect)) in parts.iter().enumerate() {
                assert_eq!(window.union(*rect), window, "{name} leaves {size:?}");
                for (other, next) in &parts[i + 1..] {
                    let both_help = name.ends_with("help") && other.ends_with("help");
                    assert!(
                        both_help || rect.intersect(*next).is_empty(),
                        "{name} overlaps {other} at {size:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_pinch_hit_rail_keeps_hand_size_faces_beside_a_wide_park() {
        for size in [(1080., 720.), (3756., 2074.), (3840., 2160.)] {
            let desk = Layout::new(Vec2::from(size), true);
            let rail = desk.rail();
            // The rail narrows its columns, not its faces.
            assert_eq!(rail.face, 174. * desk.face_scale(), "{size:?}");
            assert!(rail.face + 16. <= rail.column, "{size:?}");
            let right = rail.left + 3. * rail.column + 20.;
            assert!(
                right <= desk.span() - 18. + 0.01,
                "rail leaves the content at {size:?}"
            );
        }
        // At 1080 x 720 the approved 232-unit columns are unchanged.
        assert_eq!(
            Layout::new(Vec2::new(1080., 720.), true).rail().column,
            232.
        );
    }

    #[test]
    fn the_buy_row_rail_shares_the_footer_right_edge_and_widens_its_prices() {
        // 1080 x 720 keeps the approved rail and 32-unit badges 12 units from it.
        let compact = Layout::new(Vec2::new(1080., 720.), true).buy_row();
        assert_near(compact.buy_row_rail(70., 62.), 818., 70., 244., 62.);
        assert_near(compact.price_badge(2, 0), 774., 106., 32., 26.);
        assert_near(compact.price_badge(0, 1), 258., 381., 32., 26.);
        // Wider clients move the rail to Back to hand's right edge; badges return to 43.
        let row = Layout::new(Vec2::new(3756., 2074.), true).buy_row();
        let back = row.chrome().rect(row.trailing(879.), 661., 184., 42.);
        let rail = row.buy_row_rail(477., 153.);
        assert!((rail.max.x - back.max.x).abs() <= 1., "{rail:?} {back:?}");
        let badge = row.price_badge(2, 1);
        assert!((badge.width() - 43. * row.scale).abs() < 0.5, "{badge:?}");
        assert!(rail.min.x - badge.max.x >= 12. * row.scale - 0.5);
        // The faces keep their approved centred places.
        assert_near(row.price_badge(0, 0), 1065.68, 305.34, 123.86, 74.89);
    }

    #[test]
    fn buy_row_help_keeps_its_approved_place_and_grows_away_from_its_neighbours() {
        for size in [Vec2::new(1080., 720.), Vec2::new(3840., 2160.)] {
            let row = Layout::new(size, true).buy_row();
            let s = row.scale;
            // Upper-row help keeps the 151 top below the Free Agent Deck and grows down.
            let (upper, minimum) = row.buy_row_help(2, 2);
            assert!((minimum - 136. * s).abs() < 0.01);
            let rail = row.buy_row_rail(151., 136.);
            assert_eq!(upper.top, px(rail.min.y));
            assert_eq!(upper.left, px(rail.min.x));
            assert_eq!(upper.width, px(rail.width()));
            assert_eq!((upper.height, upper.min_height), (Val::Auto, px(136. * s)));
            assert_eq!(upper.bottom, Val::Auto);
            // Lower-row help keeps its approved bottom edge and grows upward, so
            // the club readings from y 477 stay clear.
            for (rows, bottom) in [(1, 401.), (2, 469.)] {
                let (lower, _) = row.buy_row_help(6, rows);
                assert_eq!(lower.top, Val::Auto);
                let Val::Px(gap) = lower.bottom else {
                    panic!("{:?}", lower.bottom)
                };
                let edge = row.buy_row_rail(bottom, 0.).min.y;
                assert!((size.y - gap - edge).abs() < 0.01, "{gap} {edge}");
                assert_eq!(lower.min_height, px(68. * f32::from(rows) * s));
                assert!(bottom < 477.);
            }
        }
    }

    #[test]
    fn the_buy_row_keeps_its_centred_desk_under_a_full_width_header_and_footer() {
        let size = Vec2::new(3756., 2074.);
        let row = Layout::new(size, true).buy_row();
        // The approved Full desk stays on the 1080-unit canvas, centred.
        assert_near(
            row.rect(58., 97., 195., 270.),
            489.57,
            279.41,
            561.71,
            777.75,
        );
        // Header and footer bars span the client; trailing actions keep the right edge.
        let chrome = row.chrome();
        assert_near(
            chrome.rect(0., 647., row.span(), 73.),
            0.,
            1863.72,
            3756.,
            210.28,
        );
        let back = chrome.rect(row.trailing(879.), 661., 184., 42.);
        assert_near(back, 3177.0, 1904.05, 530.02, 120.98);
        // Resizing keeps the Buy Row composition.
        assert_near(
            row.resized(size).rect(58., 97., 195., 270.),
            489.57,
            279.41,
            561.71,
            777.75,
        );
    }
}

#[cfg(test)]
mod threat_copy_tests {
    use super::*;
    use crate::tabletop::{controls, test_support};
    use baseball_highlights_unfolded::{Game, GloveReview, PinchHitSource};

    fn seed_53_layout(pairs: usize, seat: Seat) -> App {
        use bevy::{
            a11y::AccessibilityPlugin,
            asset::AssetPlugin,
            camera::{ComputedCameraValues, RenderTargetInfo},
            image::TextureAtlasPlugin,
            input::InputPlugin,
            input_focus::InputFocusPlugin,
            picking::DefaultPickingPlugins,
            text::TextPlugin,
            ui::UiPlugin,
            window::WindowPlugin,
        };

        let dir = tempfile::tempdir().unwrap();
        let mut game = Game::open_game_one(dir.path().join("series.json"), Some(53)).unwrap();
        let [sf, ny] = [Seat::SanFrancisco, Seat::NewYork];
        for seat in [sf, ny] {
            game.submit(game.observe(seat).submission(Action::KeepSix))
                .unwrap();
        }
        for seat in [ny, sf].into_iter().cycle().take(pairs * 2) {
            let view = game.observe(seat);
            let Some(Decision::PlayCard { ref hand, .. }) = view.decision else {
                panic!("expected the seed-53 regulation hand for {seat:?}");
            };
            game.submit(view.submission(Action::PlayCard { card: hand[0].card }))
                .unwrap();
        }
        let view = game.observe(seat);
        let faces = view.rosters.iter().flat_map(|roster| {
            roster
                .hand
                .iter()
                .flatten()
                .copied()
                .chain(roster.in_play.iter().map(|player| player.card))
                .map(|card| card.identity)
        });
        let (mut app, window) = test_support::tabletop(game, seat, faces);
        let size = UVec2::new(1280, 800);
        app.world_mut()
            .get_mut::<Window>(window)
            .unwrap()
            .resolution
            .set_physical_resolution(size.x, size.y);
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin::default(),
            ImagePlugin::default(),
            TextureAtlasPlugin,
            InputPlugin,
            InputFocusPlugin,
            WindowPlugin {
                primary_window: None,
                ..default()
            },
            AccessibilityPlugin,
            DefaultPickingPlugins,
            TextPlugin,
            UiPlugin,
        ));
        app.world_mut().spawn((
            Camera2d,
            Camera {
                computed: ComputedCameraValues {
                    target_info: Some(RenderTargetInfo {
                        physical_size: size,
                        scale_factor: 1.,
                    }),
                    ..default()
                },
                ..default()
            },
        ));
        app.add_systems(Update, controls::draw);
        app.finish();
        app.cleanup();
        app.update();
        app
    }

    fn text_bounds(app: &mut App, matches: impl Fn(&str) -> bool) -> Rect {
        let world = app.world_mut();
        let (_, node, transform) = world
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .find(|(text, _, _)| matches(&text.0))
            .expect("expected text in seed-53 table");
        assert!(!node.is_empty());
        Rect::from_center_size(transform.translation, node.size())
    }

    #[test]
    fn recent_plays_wraps_the_glove_badge_on_the_same_line_as_the_remaining_words() {
        let mut app = seed_53_layout(1, Seat::SanFrancisco);
        let word = text_bounds(&mut app, |text| text == "Veteran\u{a0}Natural's");
        let badge = text_bounds(&mut app, |text| text == "HR");
        assert!(
            badge.min.x >= word.max.x && (badge.center().y - word.center().y).abs() <= 2.,
            "expected the hit badge immediately after the final word: {word:?} and {badge:?}"
        );
    }

    #[test]
    fn regulation_hand_clears_the_wrapped_glove_heading() {
        let mut app = seed_53_layout(5, Seat::NewYork);
        let suffix = text_bounds(&mut app, |text| text.starts_with("with"));
        let world = app.world_mut();
        let (_, card, transform) = world
            .query::<(&controls::Control, &ComputedNode, &UiGlobalTransform)>()
            .iter(world)
            .find(|(control, _, _)| control.label() == "Inspect Rookie Robot, position 1")
            .expect("NY's last card");
        let card = Rect::from_center_size(transform.translation, card.size());
        let max_top = Layout::fit(Vec2::new(1280., 800.), DESIGN)
            .rect(1130., 258. + 70., 222., 309.)
            .min
            .y;
        assert!(
            card.min.y >= suffix.max.y + 3.,
            "heading and hand need a visible gap: {suffix:?} and {card:?}"
        );
        assert!(
            card.min.y <= max_top,
            "wrapped heading shift must stay within the harness clearance band (<= {max_top}): {card:?}"
        );
    }

    fn board_texts(game: Game, seat: Seat) -> Vec<String> {
        let view = game.observe(seat);
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| {
                r.in_play
                    .iter()
                    .map(|p| p.card.identity)
                    .chain(r.hand.iter().flatten().map(|c| c.identity))
                    .chain(r.on_deck.iter().map(|c| c.identity))
                    .chain(r.dugout.iter().map(|p| p.card.identity))
            })
            .chain(
                view.offers
                    .iter()
                    .flatten()
                    .map(|offer| offer.player.card.identity),
            )
            .chain(
                view.revenue
                    .iter()
                    .flat_map(|team| team.contributions.iter().map(|entry| entry.card.identity)),
            )
            .collect::<Vec<_>>();
        let (mut app, _) = test_support::tabletop(game, seat, faces);
        app.add_systems(Update, controls::draw);
        app.update();
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .map(|t| t.0.clone())
            .collect()
    }

    #[test]
    fn glove_heading_removes_live_threat_summary_while_keeping_agent_observation_and_chips() {
        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("maris.json"), GloveReview::Maris).unwrap();
        let obs = game.observe(Seat::SanFrancisco);
        let field = obs.field.as_ref().unwrap();
        // AgentTable's threat_summary stays intact for diagnostics & agent observations.
        assert_eq!(
            threat_summary(field).as_deref(),
            Some("New York's Mickey Maris threatens a single and a home run.")
        );

        let (texts, a11y_labels) = {
            let view = game.observe(Seat::SanFrancisco);
            let faces = view
                .rosters
                .iter()
                .flat_map(|r| r.in_play.iter().map(|p| p.card.identity))
                .collect::<Vec<_>>();
            let (mut app, _) = test_support::tabletop(game, Seat::SanFrancisco, faces);
            app.add_systems(Update, controls::draw);
            app.update();
            let world = app.world_mut();
            let texts: Vec<_> = world
                .query::<&Text>()
                .iter(world)
                .map(|t| t.0.clone())
                .collect();
            let labels: Vec<_> = world
                .query::<&AccessibilityNode>()
                .iter(world)
                .filter_map(|node| node.label().map(str::to_owned))
                .collect();
            (texts, labels)
        };
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("threatens a single and a home run")),
            "Visible heading must not duplicate live threats shown on the shelves: {texts:?}"
        );
        // Score disc glyphs reused inside Glove choices alongside shared headings,
        // while accessible base destinations keep base words ("First", "first") distinct from 1B hit chips.
        assert!(texts.iter().any(|t| t == "Cancel"));
        assert!(texts.iter().any(|t| t == "Survives"));
        assert!(texts.iter().any(|t| t == "Bases"));
        assert!(texts.iter().any(|t| t == "1B"));
        assert!(texts.iter().any(|t| t == "HR"));
        assert!(
            a11y_labels
                .iter()
                .any(|l| l.contains("First / Mickey Maris") && l.contains("reaches first.")),
            "Accessible base destinations must keep base words distinct from 1B hit chips"
        );
    }

    #[test]
    fn live_recent_plays_filter_current_shelf_threats_while_preserving_causal_verbs_and_agent_json()
    {
        let dir = tempfile::tempdir().unwrap();
        let mut game =
            Game::open_glove_review(dir.path().join("maris.json"), GloveReview::Maris).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let Some(Decision::Glove { targets }) = &view.decision else {
            panic!("expected Glove decision");
        };
        game.submit(view.submission(Action::CancelHit {
            target: targets[0].target,
        }))
        .unwrap();

        let after = game.observe(Seat::SanFrancisco);
        let field = after.field.as_ref().unwrap();

        // AgentTable recent_plays preserves the full narration including "now threatens".
        let agent_lines = recent_plays(&after);
        assert!(
            agent_lines
                .iter()
                .any(|l| l.contains("used Glove to cancel Mickey Maris's"))
        );
        assert!(
            agent_lines
                .iter()
                .any(|l| l.starts_with("Mickey Maris hit"))
        );
        assert!(agent_lines.iter().any(|l| l.contains("now threatens")));

        // Visible recent plays filter the live shelf threat ("Rookie Natural now threatens")
        // while keeping causal cancellation and scoring hit entries with Score disc chips.
        let visible = visible_recent_plays_before(&after, field, after.events.len());
        assert!(visible.iter().any(|e| matches!(
            e,
            PlayEntry::WithHit { before, hit: Hit::Single, .. }
            if before.contains("used Glove to cancel Mickey Maris's")
        )));
        assert!(visible.iter().any(|e| matches!(
            e,
            PlayEntry::WithHit { before, hit: Hit::HomeRun, after, .. }
            if before == "Mickey Maris hit" && after == ", scoring 2 runs."
        )));
        assert!(
            !visible
                .iter()
                .any(|e| matches!(e, PlayEntry::Plain(s) if s.contains("threatens"))),
            "Live threats shown on the shelf must not be narrated again in Recent plays: {visible:?}"
        );
    }

    #[test]
    fn zero_threat_visitor_save_keeps_explanation_and_joint_reveal_drops_threat_face_captions() {
        let dir = tempfile::tempdir().unwrap();
        let mut game = Game::open_game_one(dir.path().join("extras.json"), Some(61)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[index(seat)]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .copied()
                .find(|c| c.identity.serial() == serial)
                .unwrap()
        };
        let sf_reserve = held(&game, Seat::SanFrancisco, 11);
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::SetOnDeck { card: sf_reserve }),
        )
        .unwrap();
        let ny_reserve = held(&game, Seat::NewYork, 50);
        game.submit(
            game.observe(Seat::NewYork)
                .submission(Action::SetOnDeck { card: ny_reserve }),
        )
        .unwrap();
        for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 51)] {
            for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
                let card = held(&game, seat, serial);
                game.submit(game.observe(seat).submission(Action::PlayCard { card }))
                    .unwrap();
                let view = game.observe(seat);
                let action = match &view.decision {
                    Some(Decision::Glove { targets }) => Action::CancelHit {
                        target: targets[0].target,
                    },
                    Some(Decision::RemoveRunners { .. }) => {
                        Action::RemoveRunners { bases: [false; 3] }
                    }
                    _ => continue,
                };
                game.submit(view.submission(action)).unwrap();
            }
        }

        // Zero-threat Visitor Save keeps contextual explanation.
        let save_texts = board_texts(
            Game::open_game_one(dir.path().join("extras.json"), None).unwrap(),
            Seat::SanFrancisco,
        );
        assert!(
            save_texts
                .iter()
                .any(|t| t == "Home has no threatened hits."),
            "Contextual zero-threat Save explanation must be kept"
        );

        // Advance to joint reveal.
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::DeclineVisitorSave),
        )
        .unwrap();
        let ny_card = held(&game, Seat::NewYork, 59);
        game.submit(game.observe(Seat::NewYork).submission(Action::PinchHit {
            card: ny_card,
            source: PinchHitSource::OnDeck,
        }))
        .unwrap();
        let sf_card = held(&game, Seat::SanFrancisco, 9);
        game.submit(
            game.observe(Seat::SanFrancisco)
                .submission(Action::PlayCard { card: sf_card }),
        )
        .unwrap();

        let reveal_texts = board_texts(game, Seat::NewYork);
        assert!(
            !reveal_texts.iter().any(|t| t.starts_with("Threats /")
                || t == "No surviving threats"
                || t.starts_with("At reveal /")
                || t == "No threats at reveal"),
            "Joint reveal faces must not repeat live threat captions once shelves show them: {reveal_texts:?}"
        );
    }

    #[test]
    fn game_two_final_scorebook_renders_game_two_labels_and_on_deck_cleanup_while_preserving_game_one()
     {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seed-53-scorebooks.json");
        let mut game = Game::open_game_one(&path, Some(53)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[index(seat)]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .copied()
                .find(|c| c.identity.serial() == serial)
                .unwrap()
        };
        let submit = |game: &mut Game, seat: Seat, action: Action| {
            game.submit(game.observe(seat).submission(action)).unwrap();
        };
        let play = |game: &mut Game, seat: Seat, serial: u8| {
            let card = held(game, seat, serial);
            submit(game, seat, Action::PlayCard { card });
            let view = game.observe(seat);
            match &view.decision {
                Some(Decision::Glove { targets }) => submit(
                    game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                ),
                Some(Decision::RemoveRunners { .. }) => {
                    submit(game, seat, Action::RemoveRunners { bases: [false; 3] })
                }
                _ => {}
            }
        };

        // Finish Game 1 on Seed 53 (SF 4-3 NY).
        submit(&mut game, Seat::SanFrancisco, Action::KeepSix);
        submit(&mut game, Seat::NewYork, Action::KeepSix);
        for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
            play(&mut game, Seat::NewYork, ny);
            play(&mut game, Seat::SanFrancisco, sf);
        }
        submit(&mut game, Seat::NewYork, Action::DeclineVisitorSave);

        // Game 1 final Scorebook preserves its existing labels and Open Buy Round button.
        let g1_texts = board_texts(
            Game::open_game_one(&path, None).unwrap(),
            Seat::SanFrancisco,
        );
        assert!(g1_texts.iter().any(|t| t == "Expert / Game 1"));
        assert!(g1_texts.iter().any(|t| t == "Game one final"));
        assert!(g1_texts.iter().any(|t| t == "4 runs"));
        assert!(g1_texts.iter().any(|t| t == "3 runs"));
        assert!(g1_texts.iter().any(|t| t == "1 series win"));
        assert!(g1_texts.iter().any(|t| t == "0 series wins"));
        assert!(g1_texts.iter().any(|t| t == "San Francisco wins game one."));
        assert!(g1_texts.iter().any(|t| t == "Open Buy Round"));
        assert!(!g1_texts.iter().any(|t| t == "Game 1 final"));

        // Finish Buy Round (NY signs FA-114 then FA-065 Frankie Foxx) and start Game 2.
        submit(&mut game, Seat::SanFrancisco, Action::OpenBuyRound);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::ChooseOrder {
                first: Seat::NewYork,
            },
        );
        for _ in 0..2 {
            let card = game.observe(Seat::NewYork).offers[4]
                .as_ref()
                .unwrap()
                .player
                .card;
            submit(&mut game, Seat::NewYork, Action::Sign { slot: 5, card });
            let Some(Decision::Demote { eligible }) = game.observe(Seat::NewYork).decision else {
                panic!("demotion pending");
            };
            submit(
                &mut game,
                Seat::NewYork,
                Action::Demote {
                    card: *eligible.last().unwrap(),
                },
            );
        }
        submit(&mut game, Seat::NewYork, Action::Pass);
        submit(&mut game, Seat::SanFrancisco, Action::Pass);
        submit(&mut game, Seat::SanFrancisco, Action::StartGame);

        // Play Game 2 regulation through NY's 4-1 win (1-1 split).
        submit(&mut game, Seat::SanFrancisco, Action::KeepSix);
        let mini_motor = held(&game, Seat::NewYork, 114);
        submit(
            &mut game,
            Seat::NewYork,
            Action::SetOnDeck { card: mini_motor },
        );
        play(&mut game, Seat::SanFrancisco, 15);
        play(&mut game, Seat::NewYork, 65);
        play(&mut game, Seat::SanFrancisco, 10);
        play(&mut game, Seat::NewYork, 46);
        let pick = held(&game, Seat::SanFrancisco, 2);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlayCard { card: pick },
        );
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::RemoveRunners {
                bases: [false, true, false],
            },
        );
        let dp = held(&game, Seat::NewYork, 56);
        submit(&mut game, Seat::NewYork, Action::PlayCard { card: dp });
        submit(
            &mut game,
            Seat::NewYork,
            Action::RemoveRunners {
                bases: [true, true, false],
            },
        );
        play(&mut game, Seat::SanFrancisco, 8);
        play(&mut game, Seat::NewYork, 54);
        play(&mut game, Seat::SanFrancisco, 9);
        let ph = held(&game, Seat::NewYork, 51);
        submit(
            &mut game,
            Seat::NewYork,
            Action::PinchHit {
                card: ph,
                source: PinchHitSource::Lineup,
            },
        );
        play(&mut game, Seat::SanFrancisco, 13);
        play(&mut game, Seat::NewYork, 60);
        submit(&mut game, Seat::SanFrancisco, Action::DeclineVisitorSave);

        // Both seats render the Game 2 final Scorebook with both Game 1 and Game 2 results,
        // cumulative standings. The series continues like an ordinary final: NY, the winner,
        // first places its unused On Deck card, so its desk shows that choice in place of the
        // revenue panel, and no one may open the Buy Round yet.
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let reopened = Game::open_game_one(&path, None).unwrap();
            let placing = matches!(
                reopened.observe(seat).decision,
                Some(Decision::PlaceOnDeck { .. })
            );
            assert_eq!(placing, seat == Seat::NewYork);
            let g2_texts = board_texts(reopened, seat);
            assert!(g2_texts.iter().any(|t| t == "Expert / Game 2"));
            assert!(g2_texts.iter().any(|t| t == "Game two final"));
            assert!(g2_texts.iter().any(|t| t == "1 run"));
            assert!(g2_texts.iter().any(|t| t == "4 runs"));
            assert!(g2_texts.iter().any(|t| t == "New York wins game two."));
            assert!(g2_texts.iter().any(|t| t == "Game 1 final"));
            assert!(g2_texts.iter().any(|t| t == "SF 4 | NY 3"));
            assert!(g2_texts.iter().any(|t| t == "San Francisco won"));
            assert!(g2_texts.iter().any(|t| t == "SF  1     NY  1"));
            assert_eq!(g2_texts.iter().any(|t| t == "In Play revenue"), !placing);
            assert_eq!(
                g2_texts.iter().any(|t| t.contains("NY earned less")),
                !placing
            );
            assert!(!g2_texts.iter().any(|t| t == "Game one final"));
            assert!(!g2_texts.iter().any(|t| t.contains("game one")));
            assert!(!g2_texts.iter().any(|t| t == "Open Buy Round"));
        }

        // Game 2's Buy Round names Game 2, not Game 1.
        submit(
            &mut game,
            Seat::NewYork,
            Action::PlaceOnDeck {
                destination: baseball_highlights_unfolded::OnDeckDestination::Dugout,
            },
        );
        submit(&mut game, Seat::NewYork, Action::OpenBuyRound);
        let order_texts = board_texts(Game::open_game_one(&path, None).unwrap(), Seat::NewYork);
        assert!(
            order_texts
                .iter()
                .any(|t| t == "Game two final  SF 1 | NY 4"),
            "{order_texts:?}"
        );
        assert!(!order_texts.iter().any(|t| t.contains("Game one final")));
        let chooser = game.observe(Seat::NewYork).order_chooser.unwrap();
        submit(
            &mut game,
            chooser,
            Action::ChooseOrder {
                first: Seat::NewYork,
            },
        );
        let market_texts = board_texts(Game::open_game_one(&path, None).unwrap(), Seat::NewYork);
        assert!(
            market_texts
                .iter()
                .any(|t| t == "Expert / Game 2 Buy Round"),
            "{market_texts:?}"
        );
    }

    #[test]
    fn field_event_narrates_curve_spit_ball_and_knuckleball_consequences() {
        assert_eq!(
            field_event(Event::CurveCancelled {
                seat: Seat::SanFrancisco,
            })
            .as_deref(),
            Some("San Francisco canceled the opposing threats with Curve.")
        );
        assert_eq!(
            field_event(Event::SpitBallCancelled {
                seat: Seat::NewYork,
            })
            .as_deref(),
            Some("New York canceled the opposing threats with Spit Ball.")
        );
        assert_eq!(
            field_event(Event::KnuckleballApplied {
                seat: Seat::SanFrancisco,
                cancelled: 3,
                reduced: 0,
            })
            .as_deref(),
            Some("San Francisco used Knuckle Ball to cancel 3 opposing singles.")
        );
        assert_eq!(
            field_event(Event::KnuckleballApplied {
                seat: Seat::NewYork,
                cancelled: 0,
                reduced: 2,
            })
            .as_deref(),
            Some("New York used Knuckle Ball to reduce 2 opposing hits.")
        );
        assert_eq!(
            field_event(Event::KnuckleballApplied {
                seat: Seat::SanFrancisco,
                cancelled: 1,
                reduced: 2,
            })
            .as_deref(),
            Some("San Francisco used Knuckle Ball to cancel 1 single and reduce 2 hits.")
        );
        assert_eq!(
            field_event(Event::KnuckleballApplied {
                seat: Seat::SanFrancisco,
                cancelled: 0,
                reduced: 0,
            }),
            None
        );
        let speedo = Card {
            identity: "FA-104".parse().unwrap(),
            instance: 104,
        };
        assert_eq!(
            field_event(Event::StolenBase {
                seat: Seat::SanFrancisco,
                card: speedo,
                advanced: 1,
                runs: 1,
            })
            .as_deref(),
            Some("Speedo 42 used Stolen Base to advance 1 runner, scoring one run.")
        );
        assert_eq!(
            field_event(Event::StolenBase {
                seat: Seat::NewYork,
                card: speedo,
                advanced: 2,
                runs: 0,
            })
            .as_deref(),
            Some("Speedo 42 used Stolen Base to advance 2 runners.")
        );
    }

    #[test]
    fn game_two_extra_inning_desk_sealed_waiting_and_final_scorebook_render_game_two_labels() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seed-53-g2-extra-ui.json");
        let mut game = Game::open_game_one(&path, Some(53)).unwrap();
        let held = |game: &Game, seat: Seat, serial: u8| -> Card {
            game.observe(seat).rosters[index(seat)]
                .hand
                .as_ref()
                .unwrap()
                .iter()
                .copied()
                .find(|c| c.identity.serial() == serial)
                .unwrap()
        };
        let submit = |game: &mut Game, seat: Seat, action: Action| {
            game.submit(game.observe(seat).submission(action)).unwrap();
        };
        let play = |game: &mut Game, seat: Seat, serial: u8| {
            let card = held(game, seat, serial);
            submit(game, seat, Action::PlayCard { card });
            let view = game.observe(seat);
            if let Some(Decision::Glove { targets }) = &view.decision {
                submit(
                    game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                );
            }
        };

        // Finish Game 1 on Seed 53 (SF 4-3 NY).
        submit(&mut game, Seat::SanFrancisco, Action::KeepSix);
        submit(&mut game, Seat::NewYork, Action::KeepSix);
        for (ny, sf) in [(59, 1), (53, 4), (49, 3), (52, 12), (58, 5), (55, 14)] {
            play(&mut game, Seat::NewYork, ny);
            play(&mut game, Seat::SanFrancisco, sf);
        }
        submit(&mut game, Seat::NewYork, Action::DeclineVisitorSave);
        submit(&mut game, Seat::SanFrancisco, Action::OpenBuyRound);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::ChooseOrder {
                first: Seat::NewYork,
            },
        );
        for (seat, slot) in [(Seat::NewYork, 3u8), (Seat::SanFrancisco, 2u8)] {
            let card = game.observe(seat).offers[usize::from(slot - 1)]
                .as_ref()
                .unwrap()
                .player
                .card;
            submit(&mut game, seat, Action::Sign { slot, card });
            let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
                panic!("demotion pending");
            };
            submit(
                &mut game,
                seat,
                Action::Demote {
                    card: *eligible.last().unwrap(),
                },
            );
            submit(&mut game, seat, Action::Pass);
        }
        submit(&mut game, Seat::SanFrancisco, Action::StartGame);

        // Play Game 2 regulation to a 6-6 tie.
        submit(&mut game, Seat::SanFrancisco, Action::KeepSix);
        submit(&mut game, Seat::NewYork, Action::KeepSix);
        for (sf, ny) in [(2, 51), (13, 46), (9, 56), (10, 54), (15, 67), (64, 60)] {
            play(&mut game, Seat::SanFrancisco, sf);
            play(&mut game, Seat::NewYork, ny);
        }
        submit(&mut game, Seat::SanFrancisco, Action::DeclineVisitorSave);

        // Seal SF's extra-inning choice; verify waiting vs choosing desks both show Expert / Game 2.
        let sf_clutch = held(&game, Seat::SanFrancisco, 11);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlayCard { card: sf_clutch },
        );
        let sf_waiting = board_texts(
            Game::open_game_one(&path, None).unwrap(),
            Seat::SanFrancisco,
        );
        assert!(sf_waiting.iter().any(|t| t == "Expert / Game 2"));
        assert!(sf_waiting.iter().any(|t| t == "Waiting for New York"));
        assert!(
            sf_waiting
                .iter()
                .any(|t| t == "San Francisco / Committed face down")
        );
        assert!(sf_waiting.iter().any(|t| t == "New York / Choosing"));

        let ny_choosing = board_texts(Game::open_game_one(&path, None).unwrap(), Seat::NewYork);
        assert!(ny_choosing.iter().any(|t| t == "Expert / Game 2"));
        assert!(
            ny_choosing
                .iter()
                .any(|t| t == "Commit an extra-inning card")
        );
        assert!(
            ny_choosing
                .iter()
                .any(|t| t == "Your opponent has committed. The cards reveal together.")
        );

        // Finish extra innings (NY wins 8-7 -> 1-1 split) and check second final Scorebook.
        let ny_pick = held(&game, Seat::NewYork, 47);
        submit(&mut game, Seat::NewYork, Action::PlayCard { card: ny_pick });
        submit(
            &mut game,
            Seat::NewYork,
            Action::RemoveRunners {
                bases: [false, true, false],
            },
        );
        for (sf, ny) in [(6, 57), (8, 48), (12, 53)] {
            let sf_card = held(&game, Seat::SanFrancisco, sf);
            let ny_card = held(&game, Seat::NewYork, ny);
            submit(
                &mut game,
                Seat::SanFrancisco,
                Action::PlayCard { card: sf_card },
            );
            submit(&mut game, Seat::NewYork, Action::PlayCard { card: ny_card });
        }
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let final_texts = board_texts(Game::open_game_one(&path, None).unwrap(), seat);
            assert!(final_texts.iter().any(|t| t == "Expert / Game 2"));
            assert!(final_texts.iter().any(|t| t == "Game two final"));
            assert!(final_texts.iter().any(|t| t == "7 runs"));
            assert!(final_texts.iter().any(|t| t == "8 runs"));
            assert!(final_texts.iter().any(|t| t == "New York wins game two."));
            assert!(final_texts.iter().any(|t| t == "Game 1 final"));
            assert!(final_texts.iter().any(|t| t == "SF 4 | NY 3"));
            assert!(final_texts.iter().any(|t| t == "San Francisco won"));
            assert!(final_texts.iter().any(|t| t == "SF  1     NY  1"));
            assert!(final_texts.iter().any(|t| t == "In Play revenue"));
            assert!(!final_texts.iter().any(|t| t == "Game one final"));
            // The series continues; only Game 2's winner, NY, may open the next Buy Round.
            let opens = game.observe(seat).decision == Some(Decision::OpenBuyRound);
            assert!(!opens || seat == Seat::NewYork);
            assert_eq!(final_texts.iter().any(|t| t == "Open Buy Round"), opens);
        }
    }
}
