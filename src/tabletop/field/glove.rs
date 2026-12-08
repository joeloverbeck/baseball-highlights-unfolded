//! Public In Play faces and the Glove decision beside the live stadium.
use super::{BACKGROUND, BASES, DIVIDER, HELP_TOP, Layout, PANEL, extra, hand, index, runners};
use crate::tabletop::{
    Prints, Session,
    card_focus::{self, Interaction, Part, Region, Source, Target},
    card_help,
    controls::{self, CREAM, DARK, FIELD_LABEL, GOLD, INK, Input, PAPER, Selection, picture, text},
    shuffle::PendingDraw,
};
use baseball_highlights_unfolded::{
    Action, Card, Event, FieldView, GameOneEnd, GlovePreview, Hit, Observation, Player,
    RunnerAdvance, RunnerSpeed, Seat, current_game_events,
};
use bevy::{
    asset::RenderAssetUsages,
    picking::prelude::Pickable,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
use serde_json::{Value, json};
use std::collections::HashMap;
use unfolded_tabletop::seat::Name;

const CARD_LEFT: [f32; 2] = [61., 897.];
const CARD_TOP: f32 = 840.;
const CARD_WIDTH: f32 = 154.;
const CARD_HEIGHT: f32 = 214.;
const FRAME: Color = Color::srgb_u8(81, 107, 101);
const FOCUS: Color = Color::srgb_u8(255, 242, 205);
const FACE_KEYS: [&str; 2] = ["inspect-glove-batter", "inspect-glove-defender"];
const HELP_KEYS: [&str; 2] = ["glove-batter-help", "glove-defender-help"];

pub(super) const OUTCOMES_TOP: f32 = 347.;
const HEADING_LEFT: f32 = 1124.;
const HEADING_WIDTH: f32 = 108.;
const TICKETS_LEFT: f32 = 1240.;
const TICKETS_RIGHT: f32 = 1884.;
const TICKET_HEIGHT: f32 = 336.;
const TICKET_BORDER: f32 = 3.;
const TICKET_TOP_PAD: f32 = 10.;
const ROW_CANCEL_H: f32 = 56.;
const ROW_SURVIVES_H: f32 = 48.;
const ROW_SCORE_H: f32 = 44.;
const ROW_BASES_H: f32 = 132.;
const ROW_RULE_H: f32 = 1.;
const DIAMOND_W: f32 = 128.;
const DIAMOND_H: f32 = 124.;
const DIAMOND_SUPERSAMPLE: u32 = 2;
const CHECKMARK_SIZE: f32 = 22.;
const CHECKMARK_PAD_X: f32 = 8.;
const CHECKMARK_PAD_Y: f32 = 7.;
const USE_GLOVE_LEFT: f32 = 1560.;
const USE_GLOVE_TOP: f32 = 699.;
const USE_GLOVE_WIDTH: f32 = 324.;
const USE_GLOVE_HEIGHT: f32 = 48.;
pub(super) const RECENT_TOP: f32 = 763.;
const DISABLED_BG: Color = Color::srgb_u8(54, 78, 82);
const DISABLED_INK: Color = Color::srgb_u8(144, 162, 160);
const RULE_TINT: Color = Color::srgba_u8(168, 152, 124, 130);
const TICKET_RULE: Color = Color::srgba_u8(146, 126, 92, 140);
const SELECTED_ACCENT: Color = Color::srgb_u8(153, 97, 34);

/// Painted miniature-diamond extents inside `[0..DIAMOND_W, 0..DIAMOND_H]` design units,
/// including all base circles, empty diamonds, and the stroked home-plate bottom tip.
#[cfg(test)]
const DIAMOND_PAINTED_MIN_X: f32 = 22.0;
#[cfg(test)]
const DIAMOND_PAINTED_MAX_X: f32 = 106.0;
#[cfg(test)]
const DIAMOND_PAINTED_MIN_Y: f32 = 12.0;
#[cfg(test)]
const DIAMOND_PAINTED_MAX_Y: f32 = 98.0;

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct TicketMetrics {
    outer: Rect,
    inner: Rect,
    diamond_painted: Rect,
    checkmark: Rect,
}

#[cfg(test)]
#[derive(Clone, Debug)]
struct OutcomeMetrics {
    headings: Rect,
    tickets: Vec<TicketMetrics>,
    use_glove: Rect,
}

fn ticket_span(count: usize) -> (f32, f32) {
    let count = count.max(1);
    let gap = if count >= 3 { 10. } else { 14. };
    let width = ((TICKETS_RIGHT - TICKETS_LEFT) - gap * (count - 1) as f32) / count as f32;
    (width, gap)
}

#[cfg(test)]
impl OutcomeMetrics {
    fn for_count(layout: Layout, count: usize) -> Self {
        let count = count.max(1);
        let (width, gap) = ticket_span(count);
        let bases_row_top = OUTCOMES_TOP
            + TICKET_BORDER
            + TICKET_TOP_PAD
            + ROW_CANCEL_H
            + ROW_RULE_H
            + ROW_SURVIVES_H
            + ROW_RULE_H
            + ROW_SCORE_H
            + ROW_RULE_H;
        let diamond_top = bases_row_top + (ROW_BASES_H - DIAMOND_H) / 2.;
        let tickets = (0..count)
            .map(|slot| {
                let left = TICKETS_LEFT + slot as f32 * (width + gap);
                let outer = layout.rect(left, OUTCOMES_TOP, width, TICKET_HEIGHT);
                let inner = layout.rect(
                    left + TICKET_BORDER,
                    OUTCOMES_TOP + TICKET_BORDER,
                    width - 2. * TICKET_BORDER,
                    TICKET_HEIGHT - 2. * TICKET_BORDER,
                );
                let diamond_left = left + (width - DIAMOND_W) / 2.;
                let diamond_painted = layout.rect(
                    diamond_left + DIAMOND_PAINTED_MIN_X,
                    diamond_top + DIAMOND_PAINTED_MIN_Y,
                    DIAMOND_PAINTED_MAX_X - DIAMOND_PAINTED_MIN_X,
                    DIAMOND_PAINTED_MAX_Y - DIAMOND_PAINTED_MIN_Y,
                );
                let checkmark = layout.rect(
                    left + width - TICKET_BORDER - CHECKMARK_PAD_X - CHECKMARK_SIZE,
                    OUTCOMES_TOP + TICKET_HEIGHT - TICKET_BORDER - CHECKMARK_PAD_Y - CHECKMARK_SIZE,
                    CHECKMARK_SIZE,
                    CHECKMARK_SIZE,
                );
                TicketMetrics {
                    outer,
                    inner,
                    diamond_painted,
                    checkmark,
                }
            })
            .collect();
        Self {
            headings: layout.rect(HEADING_LEFT, OUTCOMES_TOP, HEADING_WIDTH, TICKET_HEIGHT),
            tickets,
            use_glove: layout.rect(
                USE_GLOVE_LEFT,
                USE_GLOVE_TOP,
                USE_GLOVE_WIDTH,
                USE_GLOVE_HEIGHT,
            ),
        }
    }
}

#[derive(Default)]
pub(in crate::tabletop) struct Textures {
    diamonds: HashMap<[u8; 3], Handle<Image>>,
    checkmark: Option<Handle<Image>>,
}

fn bases_key(bases: [Option<RunnerSpeed>; 3]) -> [u8; 3] {
    bases.map(|speed| match speed {
        None => 0,
        Some(RunnerSpeed::Slow) => 1,
        Some(RunnerSpeed::Average) => 2,
        Some(RunnerSpeed::Fast) => 3,
    })
}

impl Textures {
    pub(super) fn diamond(
        &mut self,
        images: Option<&mut Assets<Image>>,
        bases: [Option<RunnerSpeed>; 3],
    ) -> Handle<Image> {
        let key = bases_key(bases);
        if let Some(handle) = self.diamonds.get(&key) {
            return handle.clone();
        }
        let Some(images) = images else {
            return Handle::default();
        };
        let (width, height, data) = render_mini_diamond_rgba(bases);
        let handle = images.add(Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        ));
        self.diamonds.insert(key, handle.clone());
        handle
    }

    pub(super) fn checkmark(&mut self, images: Option<&mut Assets<Image>>) -> Handle<Image> {
        if let Some(handle) = &self.checkmark {
            return handle.clone();
        }
        let Some(images) = images else {
            return Handle::default();
        };
        let (width, height, data) = render_checkmark_rgba();
        let handle = images.add(Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        ));
        self.checkmark = Some(handle.clone());
        handle
    }
}

fn sd_segment(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = (pa.dot(ba) / ba.dot(ba)).clamp(0., 1.);
    (pa - ba * h).length()
}

fn sd_diamond(p: Vec2, center: Vec2, half_diag: f32) -> f32 {
    let d = (p - center).abs();
    (d.x + d.y - half_diag) * std::f32::consts::FRAC_1_SQRT_2
}

/// Signed distance to a counter-clockwise (in Y-down screen coordinates: clockwise)
/// convex polygon; negative inside, positive outside.
fn sd_convex_poly(p: Vec2, verts: &[Vec2]) -> f32 {
    let n = verts.len();
    let mut min_d2 = f32::INFINITY;
    let mut inside = true;
    for i in 0..n {
        let a = verts[i];
        let b = verts[(i + 1) % n];
        let e = b - a;
        let pa = p - a;
        let t = (pa.dot(e) / e.dot(e)).clamp(0., 1.);
        let d2 = (pa - e * t).length_squared();
        min_d2 = min_d2.min(d2);
        // For clockwise winding in Y-down coordinates, interior points satisfy cross(e, pa) >= 0.
        if e.x * pa.y - e.y * pa.x < 0. {
            inside = false;
        }
    }
    let d = min_d2.sqrt();
    if inside { -d } else { d }
}

fn blend_over(dst: &mut [u8; 4], src: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0., 1.);
    if a <= 0. {
        return;
    }
    let dst_a = f32::from(dst[3]) / 255.;
    let out_a = a + dst_a * (1. - a);
    if out_a <= 0. {
        return;
    }
    for i in 0..3 {
        let s = f32::from(src[i]) / 255.;
        let d = f32::from(dst[i]) / 255.;
        let out = (s * a + d * dst_a * (1. - a)) / out_a;
        dst[i] = (out * 255.).round().clamp(0., 255.) as u8;
    }
    dst[3] = (out_a * 255.).round().clamp(0., 255.) as u8;
}

/// Rasterize the projected Bases miniature diamond with crisp anti-aliased base paths,
/// empty base diamonds, speed-colored occupied runner markers (Slow white + 1 pip,
/// Average cyan-blue + 2 pips, Fast red + 3 pips), and a 5-sided stroked home plate.
pub(super) fn render_mini_diamond_rgba(bases: [Option<RunnerSpeed>; 3]) -> (u32, u32, Vec<u8>) {
    let ss = DIAMOND_SUPERSAMPLE as f32;
    let width = (DIAMOND_W as u32) * DIAMOND_SUPERSAMPLE;
    let height = (DIAMOND_H as u32) * DIAMOND_SUPERSAMPLE;
    let mut data = vec![0u8; (width * height * 4) as usize];

    let center = Vec2::new(64., 54.);
    let r = 29.;
    let b1 = center + Vec2::new(r, 0.);
    let b2 = center + Vec2::new(0., -r);
    let b3 = center + Vec2::new(-r, 0.);
    let home = center + Vec2::new(0., r);

    // 5-sided home plate pentagon (clockwise in Y-down coordinates), ending at sharp bottom tip.
    let home_poly = [
        home + Vec2::new(-7.5, -5.0),
        home + Vec2::new(7.5, -5.0),
        home + Vec2::new(7.5, 2.5),
        home + Vec2::new(0.0, 11.5),
        home + Vec2::new(-7.5, 2.5),
    ];

    let line_col = [70u8, 96, 94];
    let stroke_col = [30u8, 58, 59];
    let empty_fill = [250u8, 243, 227];
    let slow_fill = [244u8, 243, 236];
    let avg_fill = [11u8, 141, 183];
    let fast_fill = [200u8, 33, 44];
    let light_pip = [255u8, 249, 236];

    let base_coords = [b1, b2, b3];
    let aa = 1. / ss;

    for py in 0..height {
        for px in 0..width {
            let p = Vec2::new((px as f32 + 0.5) / ss, (py as f32 + 0.5) / ss);
            let mut out = [0u8, 0, 0, 0];

            // 1. Base paths
            let d_path = sd_segment(p, b2, b1)
                .min(sd_segment(p, b1, home))
                .min(sd_segment(p, home, b3))
                .min(sd_segment(p, b3, b2));
            let path_alpha = ((1.25 - d_path) / aa + 0.5).clamp(0., 1.);
            blend_over(&mut out, line_col, path_alpha);

            // 2. Home plate pentagon (fill + crisp dark stroke including bottom tip)
            let d_home = sd_convex_poly(p, &home_poly);
            let home_outer = ((1.35 - d_home) / aa + 0.5).clamp(0., 1.);
            let home_inner = ((-1.15 - d_home) / aa + 0.5).clamp(0., 1.);
            blend_over(&mut out, stroke_col, home_outer);
            blend_over(&mut out, empty_fill, home_inner);

            // 3. First, second, third bases (empty diamond or colored speed marker)
            for (coord, occupant) in base_coords.into_iter().zip(bases) {
                if let Some(speed) = occupant {
                    let d_circ = (p - coord).length() - 9.2;
                    let outer = ((1.35 - d_circ) / aa + 0.5).clamp(0., 1.);
                    let inner = ((-1.15 - d_circ) / aa + 0.5).clamp(0., 1.);
                    let fill = match speed {
                        RunnerSpeed::Slow => slow_fill,
                        RunnerSpeed::Average => avg_fill,
                        RunnerSpeed::Fast => fast_fill,
                    };
                    blend_over(&mut out, stroke_col, outer);
                    blend_over(&mut out, fill, inner);
                    // Distinct speed pip pattern matching Turned pin swatches
                    let (pip_col, d_pip) = match speed {
                        RunnerSpeed::Slow => (stroke_col, (p - coord).length() - 2.3),
                        RunnerSpeed::Average => (
                            light_pip,
                            ((p - (coord + Vec2::new(-3.0, 0.))).length() - 1.95)
                                .min((p - (coord + Vec2::new(3.0, 0.))).length() - 1.95),
                        ),
                        RunnerSpeed::Fast => (
                            light_pip,
                            ((p - (coord + Vec2::new(0., -2.7))).length() - 1.8)
                                .min((p - (coord + Vec2::new(-3.0, 2.3))).length() - 1.8)
                                .min((p - (coord + Vec2::new(3.0, 2.3))).length() - 1.8),
                        ),
                    };
                    let pip_alpha = ((0. - d_pip) / aa + 0.5).clamp(0., 1.);
                    blend_over(&mut out, pip_col, pip_alpha);
                } else {
                    let d_base = sd_diamond(p, coord, 6.4);
                    let outer = ((1.2 - d_base) / aa + 0.5).clamp(0., 1.);
                    let inner = ((-1.05 - d_base) / aa + 0.5).clamp(0., 1.);
                    blend_over(&mut out, stroke_col, outer);
                    blend_over(&mut out, empty_fill, inner);
                }
            }

            let idx = ((py * width + px) * 4) as usize;
            data[idx..idx + 4].copy_from_slice(&out);
        }
    }
    (width, height, data)
}

fn render_checkmark_rgba() -> (u32, u32, Vec<u8>) {
    let width = 44u32;
    let height = 44u32;
    let mut data = vec![0u8; (width * height * 4) as usize];
    let ink = [114u8, 80, 27];
    let a = Vec2::new(8., 23.);
    let b = Vec2::new(17., 33.);
    let c = Vec2::new(36., 11.);
    for py in 0..height {
        for px in 0..width {
            let p = Vec2::new(px as f32 + 0.5, py as f32 + 0.5);
            let d = sd_segment(p, a, b).min(sd_segment(p, b, c));
            let alpha = (3.4 - d).clamp(0., 1.);
            let mut out = [0u8; 4];
            blend_over(&mut out, ink, alpha);
            let idx = ((py * width + px) * 4) as usize;
            data[idx..idx + 4].copy_from_slice(&out);
        }
    }
    (width, height, data)
}

fn revealed_pair(view: &Observation, game: &FieldView) -> Option<[Card; 2]> {
    game.extra_pair.or_else(|| {
        view.extra_commitments?;
        view.current_game_events()
            .iter()
            .rev()
            .find_map(|event| match *event {
                Event::ExtraPairRevealed { cards } => Some(cards),
                _ => None,
            })
    })
}

fn matchup(view: &Observation, game: &FieldView) -> [(Seat, Option<Player>); 2] {
    if let Some(cards) = revealed_pair(view, game) {
        [game.home, game.home.opponent()].map(|seat| (seat, Player::describe(cards[index(seat)])))
    } else if let Some(play) = game.play {
        let defender = if game.glove_pending || game.runner_choice.is_some() {
            game.acting
        } else {
            game.batting
        };
        [
            (defender.opponent(), Some(play.batter)),
            (defender, Some(play.defender)),
        ]
    } else {
        [Seat::SanFrancisco, Seat::NewYork].map(|team| {
            let player = view
                .rosters
                .iter()
                .find(|roster| roster.seat == team)
                .and_then(|roster| roster.in_play.last())
                .copied();
            (team, player)
        })
    }
}

fn face_role(game: &FieldView, position: usize, seat: Seat) -> usize {
    if game.extra_pair.is_some() {
        usize::from(seat == game.acting)
    } else {
        position
    }
}

fn player(view: &Observation, target: Target) -> Option<(usize, Seat, Player)> {
    let Source::GloveFace(slot, card) = target.source else {
        return None;
    };
    let game = view.field.as_ref()?;
    let (seat, player) = *matchup(view, game).get(usize::from(slot))?;
    let player = player?;
    (target.matches(view) && player.card == card).then_some((
        face_role(game, usize::from(slot), seat),
        seat,
        player,
    ))
}

pub(in crate::tabletop) fn reading(view: &Observation, target: Option<Target>) -> Option<Value> {
    let (_, team, player) = player(view, target?)?;
    Some(json!({
        "team": team,
        "card": player.card,
        "name": player.name,
        "symbols": card_help::symbols(player).collect::<Vec<_>>(),
    }))
}

fn face_key(
    view: &Observation,
    game: &FieldView,
    slot: usize,
    team: Seat,
    reveal: bool,
) -> &'static str {
    if game.play.is_some() && (!reveal || view.game_one_end.is_none()) {
        FACE_KEYS[face_role(game, slot, team)]
    } else if view.game_one_end.is_some() || view.extra_commitments.is_some() {
        ["inspect-sf-in-play", "inspect-ny-in-play"][index(team)]
    } else {
        "inspect-field-opener"
    }
}

fn previous_result(events: &[Event], card: Card) -> String {
    let events = current_game_events(events);
    let Some(reveal) = events
        .iter()
        .rposition(|event| matches!(event, Event::ExtraPairRevealed { .. }))
    else {
        return String::new();
    };
    let card_seat = match events[reveal] {
        Event::ExtraPairRevealed { cards } if cards[0] == card => Some(Seat::SanFrancisco),
        Event::ExtraPairRevealed { cards } if cards[1] == card => Some(Seat::NewYork),
        _ => None,
    };
    let mut hits = 0;
    let mut walks = 0;
    let mut runs = 0;
    let mut last_result = None;
    let mut cancelled = None;
    let mut cancelled_by = None;
    let mut stolen_base = false;
    for &event in &events[reveal + 1..] {
        let resolved = match event {
            Event::ImmediateHit {
                card: hitter,
                hit,
                runs: scored,
                ..
            } if hitter == card => Some((hit, scored)),
            Event::HitResolved {
                threat,
                runs: scored,
                ..
            } if threat.target.card == card => Some((threat.hit, scored)),
            Event::StolenBase {
                card: stealer,
                runs: scored,
                ..
            } if stealer == card => {
                stolen_base = true;
                runs += scored;
                None
            }
            Event::GloveCancelled { threat, .. } if threat.target.card == card => {
                cancelled = Some(threat.hit.label());
                None
            }
            Event::FastballCancelled { seat } if card_seat == Some(seat.opponent()) => {
                cancelled_by = Some("Fastball");
                None
            }
            Event::CurveCancelled { seat } if card_seat == Some(seat.opponent()) => {
                cancelled_by = Some("Curve");
                None
            }
            Event::SpitBallCancelled { seat } if card_seat == Some(seat.opponent()) => {
                cancelled_by = Some("Spit Ball");
                None
            }
            Event::KnuckleballApplied {
                seat,
                cancelled: removed,
                ..
            } if card_seat == Some(seat.opponent()) && removed > 0 => {
                cancelled_by = Some("Knuckle Ball");
                None
            }
            _ => None,
        };
        if let Some((hit, scored)) = resolved {
            if hit == Hit::Walk {
                walks += 1;
            } else {
                hits += 1;
            }
            runs += scored;
            last_result = Some(hit.label());
        }
    }
    let scoring = match runs {
        0 => "no runs".into(),
        1 => "1 run".into(),
        runs => format!("{runs} runs"),
    };
    let prefix = if stolen_base { "Stolen Base + " } else { "" };
    match (
        hits,
        walks,
        last_result,
        stolen_base,
        cancelled,
        cancelled_by,
    ) {
        (1, 0, Some(result), _, _, _) | (0, 1, Some(result), _, _, _) => {
            format!("{prefix}{result}, {scoring}")
        }
        (0, 0, _, true, _, _) => format!("Stolen Base, {scoring}"),
        (0, 0, _, false, Some(hit), _) => format!("{hit} cancelled"),
        (0, 0, _, false, None, Some(defense)) => format!("Cancelled by {defense}"),
        (0, 0, _, false, None, None) => "No surviving threats".into(),
        (_, 0, _, _, _, _) => format!("{prefix}{hits} hits, {scoring}"),
        (0, _, _, _, _, _) => format!("{prefix}{walks} walks, {scoring}"),
        _ => {
            let hit_word = if hits == 1 { "hit" } else { "hits" };
            let walk_word = if walks == 1 { "walk" } else { "walks" };
            format!("{prefix}{hits} {hit_word}, {walks} {walk_word}, {scoring}")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_previous_pair(
    root: &mut ChildSpawnerCommands,
    desk: &extra::Desk,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    draw: Option<&PendingDraw>,
    outcome_held: bool,
    event_limit: usize,
) {
    let (layout, top, width) = desk.previous_pair();
    let s = layout.scale;
    let reveal = revealed_pair(view, game).is_some();
    root.spawn((
        Node {
            border_radius: BorderRadius::all(px(7. * s)),
            ..layout.place(18., top, width, 153.)
        },
        BackgroundColor(PANEL),
        Pickable::IGNORE,
    ));
    root.spawn((
        layout.place(30., top + 8., width - 24., 19.),
        Pickable::IGNORE,
    ))
    .with_children(|title| {
        text(
            title,
            if reveal { "Previous pair" } else { "In Play" },
            15. * s,
            GOLD,
        )
    });
    root.spawn((
        layout.place(30., top + 30., width - 24., 1.),
        BackgroundColor(DIVIDER),
        Pickable::IGNORE,
    ));
    let public_events = &view.events[..event_limit.min(view.events.len())];
    for (slot, (team, player)) in matchup(view, game).into_iter().enumerate() {
        let side = index(team);
        let row = top + 36. + side as f32 * 55.;
        let drawing =
            draw.is_some_and(|draw| player.is_some_and(|player| player.card == draw.card));
        let player = player.filter(|_| !drawing);
        let role = if team == game.home { "Home" } else { "Visitor" };
        if let Some(player) = player {
            hand::draw_face(
                root,
                s,
                layout.rect(30., row, 34., 47.),
                player,
                prints,
                Target::new(view, Source::GloveFace(slot as u8, player.card)),
                Name::Component(face_key(view, game, slot, team, reveal).into()),
                format!("Inspect {}, {} {role}", player.name, team.abbreviation()),
                false,
            );
        }
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                ..layout.place(75., row + 2., width - 69., 50.)
            },
            Pickable::IGNORE,
        ))
        .with_children(|caption| {
            let name = player.map_or(
                if drawing {
                    "Drawing from Lineup"
                } else {
                    "No player yet"
                },
                |p| p.name,
            );
            text(
                caption,
                format!("{} {role} / {name}", team.abbreviation()),
                13. * s,
                CREAM,
            );
            if reveal
                && !outcome_held
                && let Some(player) = player
            {
                text(
                    caption,
                    previous_result(public_events, player.card),
                    12. * s,
                    FIELD_LABEL,
                );
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_faces(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    draw: Option<&PendingDraw>,
    outcome_held: bool,
    event_limit: usize,
) {
    if layout.extra {
        draw_previous_pair(
            root,
            &extra::Desk::new(layout.size),
            view,
            game,
            prints,
            draw,
            outcome_held,
            event_limit,
        );
        return;
    }
    let s = layout.scale;
    let joint_reveal = revealed_pair(view, game).is_some();
    root.spawn((
        Node {
            border: if joint_reveal {
                UiRect::top(px(3. * s))
            } else {
                UiRect::all(px(2. * s))
            },
            border_radius: BorderRadius::all(px(10. * s)),
            ..layout.place(39., 820., 1034., 254.)
        },
        BackgroundColor(PANEL),
        BorderColor::all(if joint_reveal { GOLD } else { FRAME }),
        Pickable::IGNORE,
    ));
    if joint_reveal {
        let title = if view.extra_commitments.is_some() {
            "Previous pair"
        } else {
            "Joint reveal"
        };
        root.spawn((layout.place(39., 784., 260., 30.), Pickable::IGNORE))
            .with_children(|row| text(row, title, 23. * s, GOLD));
    }
    root.spawn((
        layout.place(555., 843., 2., 208.),
        BackgroundColor(DIVIDER),
        Pickable::IGNORE,
    ));
    for (slot, (team, player)) in matchup(view, game).into_iter().enumerate() {
        let drawing =
            draw.is_some_and(|draw| player.is_some_and(|player| player.card == draw.card));
        let player = player.filter(|_| !drawing);
        let side = index(team);
        let zone = if joint_reveal {
            if team == game.home { "Home" } else { "Visitor" }
        } else if slot == 1
            && game.play.is_some()
            && view.game_one_end == Some(GameOneEnd::VisitorSave)
            && (game.glove_pending || game.runner_choice.is_some())
        {
            "Save card"
        } else {
            "In Play"
        };
        let left = CARD_LEFT[side];
        let portrait = Node {
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            border: UiRect::all(px(2. * s)),
            ..layout.place(left, CARD_TOP, CARD_WIDTH, CARD_HEIGHT)
        };
        if let Some(player) = player {
            let region = Region {
                target: Target::new(view, Source::GloveFace(slot as u8, player.card)),
                part: Part::Face,
            };
            let key = face_key(view, game, slot, team, joint_reveal);
            let face = controls::button(
                root,
                Name::Component(key.into()),
                format!("Inspect {}, {} {zone}", player.name, team.abbreviation()),
                Input::ReadCard(region),
                BACKGROUND,
                portrait,
            );
            root.commands()
                .entity(face)
                .insert((
                    region,
                    BorderColor::all(FRAME),
                    Outline::new(px(4. * s), px(2. * s), Color::NONE),
                ))
                .with_children(|face| {
                    picture(face, prints.front(player.card.identity), 148. * s, 208. * s);
                });
        } else {
            root.spawn((
                Node {
                    border_radius: BorderRadius::all(px(5. * s)),
                    ..portrait
                },
                BackgroundColor(BACKGROUND),
                BorderColor::all(FRAME),
                Pickable::IGNORE,
            ));
        }
        let heading_top = 904.;
        let justify = if side == 0 {
            Justify::Left
        } else {
            Justify::Right
        };
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(3. * s),
                ..layout.place([239., 563.][side], heading_top, 312., 1054. - heading_top)
            },
            Pickable::IGNORE,
        ))
        .with_children(|caption| {
            let mut line = |words: String, size: f32, color| {
                caption.spawn((
                    Text::new(words),
                    TextFont::from_font_size(size * s),
                    TextColor(color),
                    TextLayout::justify(justify),
                    Pickable::IGNORE,
                ));
            };
            line(format!("{} {zone}", team.abbreviation()), 22., FIELD_LABEL);
            if let Some(player) = player {
                line(player.name.into(), 28., CREAM);
            } else if drawing {
                line("Drawing from Lineup".into(), 22., FIELD_LABEL);
            } else {
                line("No player yet".into(), 22., FIELD_LABEL);
            }
        });
    }
}

fn movement(advance: &RunnerAdvance) -> String {
    let name = Player::describe(advance.runner.card).map_or("Runner", |player| player.name);
    let base = |index: usize| BASES[index - 1].to_lowercase();
    match (advance.from_base, advance.to_base) {
        (Some(from), None) => format!("{name} scores from {}.", base(from)),
        (None, None) => format!("{name} scores."),
        (None, Some(to)) => format!("{name} reaches {}.", base(to)),
        (Some(from), Some(to)) if from == to => format!("{name} holds {}.", base(from)),
        (Some(from), Some(to)) => format!("{name} advances from {} to {}.", base(from), base(to)),
    }
}

#[derive(Component)]
struct MiniDiamond;

#[derive(Component)]
struct SelectedCheckmark;

pub(in crate::tabletop) fn preview_accessible_label(
    game: &FieldView,
    preview: &GlovePreview,
) -> String {
    let hit_box = preview.target;
    let hit = preview.cancelled.label().to_lowercase();
    let batter = Player::describe(hit_box.card).map_or("Batter", |player| player.name);
    let surviving = if preview.surviving.is_empty() {
        "none".into()
    } else {
        preview
            .surviving
            .iter()
            .map(|threat| threat.hit.label().to_lowercase())
            .collect::<Vec<_>>()
            .join(" then ")
    };
    let remains = format!("Survives: {surviving}");
    let score = if game.extra_pair.is_some() {
        format!(
            "Projected {} score / {}",
            game.batting.abbreviation(),
            preview.diamonds[index(game.batting)].score,
        )
    } else {
        format!(
            "Projected  NY {}  /  SF {}",
            preview.diamonds[1].score, preview.diamonds[0].score
        )
    };
    let movements: Vec<_> = preview.runner_advances.iter().map(movement).collect();
    let mut bases = runners(&preview.diamonds[index(game.batting)]);
    if bases.is_empty() {
        bases.push("Bases empty".into());
    }
    format!(
        "Preview canceling {batter}'s {hit}, box {}. {remains}. {} {score}. {}.",
        hit_box.number,
        movements.join(" "),
        bases.join("; "),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_outcomes(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    targets: &[GlovePreview],
    selected: Option<Target>,
    mut images: Option<&mut Assets<Image>>,
    textures: &mut Textures,
) {
    let s = layout.scale;
    let (width, gap) = ticket_span(targets.len());
    let compact = targets.len() >= 3;

    // Subtle scorebook row rules across the shared headings and gaps between tickets.
    let rule_ys = [
        OUTCOMES_TOP + TICKET_BORDER + TICKET_TOP_PAD + ROW_CANCEL_H,
        OUTCOMES_TOP + TICKET_BORDER + TICKET_TOP_PAD + ROW_CANCEL_H + ROW_RULE_H + ROW_SURVIVES_H,
        OUTCOMES_TOP
            + TICKET_BORDER
            + TICKET_TOP_PAD
            + ROW_CANCEL_H
            + ROW_RULE_H
            + ROW_SURVIVES_H
            + ROW_RULE_H
            + ROW_SCORE_H,
        OUTCOMES_TOP
            + TICKET_BORDER
            + TICKET_TOP_PAD
            + ROW_CANCEL_H
            + ROW_RULE_H
            + ROW_SURVIVES_H
            + ROW_RULE_H
            + ROW_SCORE_H
            + ROW_RULE_H
            + ROW_BASES_H,
    ];
    for y in rule_ys {
        root.spawn((
            layout.place(HEADING_LEFT, y, TICKETS_RIGHT - HEADING_LEFT, ROW_RULE_H),
            BackgroundColor(RULE_TINT),
            Pickable::IGNORE,
        ));
    }

    // Shared scorebook headings printed once on the left, vertically aligned with each row.
    let heading_rows = [
        (
            "Cancel",
            OUTCOMES_TOP + TICKET_BORDER + TICKET_TOP_PAD,
            ROW_CANCEL_H,
        ),
        ("Survives", rule_ys[0] + ROW_RULE_H, ROW_SURVIVES_H),
        ("Score", rule_ys[1] + ROW_RULE_H, ROW_SCORE_H),
        ("Bases", rule_ys[2] + ROW_RULE_H, ROW_BASES_H),
    ];
    for (heading, top, height) in heading_rows {
        root.spawn((
            Node {
                align_items: AlignItems::Center,
                ..layout.place(HEADING_LEFT, top, HEADING_WIDTH, height)
            },
            Pickable::IGNORE,
        ))
        .with_children(|cell| text(cell, heading, 21. * s, CREAM));
    }

    let checkmark_handle = textures.checkmark(images.as_deref_mut());
    let mut selected_choice: Option<(&GlovePreview, bool)> = None;

    for (slot, preview) in targets.iter().enumerate() {
        let hit_box = preview.target;
        let target = Target::new(view, Source::GloveBox(hit_box));
        let chosen = selected == Some(target);
        let left = TICKETS_LEFT + slot as f32 * (width + gap);
        let repeated = targets
            .iter()
            .any(|other| other.target != hit_box && other.cancelled == preview.cancelled);
        if chosen {
            selected_choice = Some((preview, repeated));
        }
        let label = preview_accessible_label(game, preview);
        let diamond_bases = preview.diamonds[index(game.batting)]
            .bases
            .map(|runner| runner.map(|r| r.speed));
        let diamond_handle = textures.diamond(images.as_deref_mut(), diamond_bases);
        let score_line = if game.extra_pair.is_some() {
            format!(
                "{} {}",
                game.batting.abbreviation(),
                preview.diamonds[index(game.batting)].score,
            )
        } else {
            format!(
                "NY {}  SF {}",
                preview.diamonds[1].score, preview.diamonds[0].score
            )
        };
        let score_font = if compact { 20. } else { 23. };
        let cancel_disc = if compact { 44. } else { 46. };
        let survives_disc = if compact { 34. } else { 36. };

        let outcome = controls::button(
            root,
            Name::Component(format!("glove-hit-box-{}", hit_box.number)),
            label,
            Input::Inspect(Selection::Glove(target)),
            PAPER,
            Node {
                padding: UiRect::top(px(TICKET_TOP_PAD * s)),
                border: UiRect::all(px(TICKET_BORDER * s)),
                border_radius: BorderRadius::all(px(8. * s)),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                ..layout.place(left, OUTCOMES_TOP, width, TICKET_HEIGHT)
            },
        );
        root.commands()
            .entity(outcome)
            .insert((
                Region {
                    target,
                    part: Part::Action,
                },
                BorderColor::all(if chosen { GOLD } else { PAPER }),
                Outline::new(px(4. * s), px(2. * s), Color::NONE),
            ))
            .with_children(|choice| {
                // Row 1: Cancelled Score disc (+ ordinal when duplicate hit boxes exist)
                choice
                    .spawn((
                        Node {
                            height: px(ROW_CANCEL_H * s),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            column_gap: px(8. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|row| {
                        super::hit_disc(row, preview.cancelled, cancel_disc * s, 18. * s, INK);
                        if repeated {
                            text(row, format!("#{}", hit_box.number), 21. * s, INK);
                        }
                    });
                choice.spawn((
                    Node {
                        height: px(ROW_RULE_H * s),
                        margin: UiRect::horizontal(px(10. * s)),
                        ..default()
                    },
                    BackgroundColor(TICKET_RULE),
                    Pickable::IGNORE,
                ));

                // Row 2: Surviving boxes in printed order (or None / Walk)
                choice
                    .spawn((
                        Node {
                            height: px(ROW_SURVIVES_H * s),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            column_gap: px(8. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|row| {
                        if preview.surviving.is_empty() {
                            text(row, "None", 19. * s, INK);
                        } else {
                            for threat in &preview.surviving {
                                super::hit_disc(row, threat.hit, survives_disc * s, 15. * s, INK);
                            }
                        }
                    });
                choice.spawn((
                    Node {
                        height: px(ROW_RULE_H * s),
                        margin: UiRect::horizontal(px(10. * s)),
                        ..default()
                    },
                    BackgroundColor(TICKET_RULE),
                    Pickable::IGNORE,
                ));

                // Row 3: Projected score
                choice
                    .spawn((
                        Node {
                            height: px(ROW_SCORE_H * s),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|row| text(row, score_line, score_font * s, INK));
                choice.spawn((
                    Node {
                        height: px(ROW_RULE_H * s),
                        margin: UiRect::horizontal(px(10. * s)),
                        ..default()
                    },
                    BackgroundColor(TICKET_RULE),
                    Pickable::IGNORE,
                ));

                // Row 4: Painted miniature diamond with generous clearance below stroked home tip
                choice
                    .spawn((
                        Node {
                            height: px(ROW_BASES_H * s),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|row| {
                        row.spawn((
                            MiniDiamond,
                            ImageNode::new(diamond_handle),
                            Node {
                                width: px(DIAMOND_W * s),
                                height: px(DIAMOND_H * s),
                                flex_shrink: 0.,
                                ..default()
                            },
                            Pickable::IGNORE,
                        ));
                    });

                // Inner selection accent + bottom-right checkmark badge inside the bottom reserve
                if chosen {
                    choice.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0.),
                            top: px(0.),
                            right: px(0.),
                            bottom: px(0.),
                            border: UiRect::all(px(2. * s)),
                            border_radius: BorderRadius::all(px(5. * s)),
                            ..default()
                        },
                        BorderColor::all(SELECTED_ACCENT),
                        Pickable::IGNORE,
                    ));
                    choice.spawn((
                        SelectedCheckmark,
                        ImageNode::new(checkmark_handle.clone()),
                        Node {
                            position_type: PositionType::Absolute,
                            right: px(CHECKMARK_PAD_X * s),
                            bottom: px(CHECKMARK_PAD_Y * s),
                            width: px(CHECKMARK_SIZE * s),
                            height: px(CHECKMARK_SIZE * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
            });
    }

    // Status line + single separate Use Glove confirmation button below all tickets.
    let status = match selected_choice {
        Some((preview, repeated)) => {
            let hit = preview.cancelled.label();
            if repeated {
                format!("Box {} selected / Cancel {hit}", preview.target.number)
            } else {
                format!("Selected / Cancel {hit}")
            }
        }
        None => "Select a ticket or shelf disc.".into(),
    };
    root.spawn((
        Node {
            align_items: AlignItems::Center,
            ..layout.place(
                HEADING_LEFT,
                USE_GLOVE_TOP,
                USE_GLOVE_LEFT - HEADING_LEFT - 12.,
                USE_GLOVE_HEIGHT,
            )
        },
        Pickable::IGNORE,
    ))
    .with_children(|caption| {
        text(
            caption,
            status,
            20. * s,
            if selected_choice.is_some() {
                CREAM
            } else {
                FIELD_LABEL
            },
        )
    });

    if let Some((preview, _)) = selected_choice {
        let hit_box = preview.target;
        let hit = preview.cancelled.label().to_lowercase();
        let batter = Player::describe(hit_box.card).map_or("Batter", |player| player.name);
        let action = controls::button(
            root,
            Name::Choice("commit-glove-target".into()),
            format!(
                "Use Glove to cancel {batter}'s {hit}, box {}",
                hit_box.number
            ),
            Input::Submit(view.submission(Action::CancelHit { target: hit_box })),
            GOLD,
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(px(2. * s)),
                border_radius: BorderRadius::all(px(6. * s)),
                ..layout.place(
                    USE_GLOVE_LEFT,
                    USE_GLOVE_TOP,
                    USE_GLOVE_WIDTH,
                    USE_GLOVE_HEIGHT,
                )
            },
        );
        root.commands()
            .entity(action)
            .insert((
                Region {
                    target: Target::new(view, Source::UseGlove),
                    part: Part::Action,
                },
                BorderColor::all(SELECTED_ACCENT),
                Outline::new(px(4. * s), px(2. * s), Color::NONE),
            ))
            .with_children(|button| text(button, "Use Glove", 23. * s, DARK));
    } else {
        root.spawn((
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                border: UiRect::all(px(1.5 * s)),
                border_radius: BorderRadius::all(px(6. * s)),
                ..layout.place(
                    USE_GLOVE_LEFT,
                    USE_GLOVE_TOP,
                    USE_GLOVE_WIDTH,
                    USE_GLOVE_HEIGHT,
                )
            },
            BackgroundColor(DISABLED_BG),
            BorderColor::all(DIVIDER),
            Pickable::IGNORE,
        ))
        .with_children(|button| text(button, "Use Glove", 23. * s, DISABLED_INK));
    }
}

#[derive(Component)]
pub(in crate::tabletop) struct Disclosure;

fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    target: Target,
    slot: usize,
    team: Seat,
    player: Player,
    prints: &Prints,
) {
    let s = layout.scale;
    let face_left = CARD_LEFT[index(team)];
    let side = index(team);
    let help_width = 464.;
    let help_left = face_left.min(1073. - help_width);
    let help_height = card_help::height(player, 1.9);
    let bottom = HELP_TOP + help_height;
    let corridor = if side == 0 {
        face_left
    } else {
        face_left + CARD_WIDTH - 18.
    };
    card_focus::bridge(
        root,
        target,
        layout.place(corridor, bottom - 2., 18., CARD_TOP - bottom + 4.),
    );
    let region = Region {
        target,
        part: Part::Help,
    };
    let help = controls::button(
        root,
        Name::Component(HELP_KEYS[slot].into()),
        format!("{}'s card symbols", player.name),
        Input::ReadCard(region),
        CREAM,
        card_help::frame(
            layout.place(help_left, HELP_TOP, help_width, help_height),
            s,
        ),
    );
    root.commands()
        .entity(help)
        .insert((
            region,
            BorderColor::all(card_help::BORDER),
            Outline::new(px(3. * s), px(2. * s), Color::NONE),
        ))
        .with_children(|help| card_help::draw(help, prints, player, 1.45 * s));
}

pub(in crate::tabletop) fn present(
    mut commands: Commands,
    layout: Query<(Entity, &Layout)>,
    interaction: Res<Interaction>,
    session: Res<Session>,
    prints: Res<Prints>,
    mut controls: Query<(&Region, &mut Outline)>,
    disclosures: Query<Entity, With<Disclosure>>,
    mut shown: Local<Option<(Entity, Target)>>,
) {
    let visible = interaction
        .visible()
        .filter(|target| matches!(target.source, Source::GloveFace(..)));
    let next = layout
        .single()
        .ok()
        .zip(visible)
        .map(|((entity, _), target)| (entity, target));
    if *shown != next {
        *shown = next;
        for entity in &disclosures {
            commands.entity(entity).despawn();
        }
        if let Some((root, target)) = next
            && let Ok((_, layout)) = layout.get(root)
            && let Some((slot, team, player)) = player(&session.game.observe(session.seat), target)
        {
            commands.entity(root).with_children(|root| {
                root.spawn((
                    Disclosure,
                    Node {
                        position_type: PositionType::Absolute,
                        width: percent(100.),
                        height: percent(100.),
                        ..default()
                    },
                    ZIndex(2),
                    Pickable::IGNORE,
                ))
                .with_children(|layer| {
                    if layout.extra {
                        extra::disclose(layer, *layout, player, &prints);
                    } else {
                        disclose(layer, *layout, target, slot, team, player, &prints);
                    }
                });
            });
        }
    }
    for (region, outline) in &mut controls {
        if matches!(
            region.target.source,
            Source::GloveFace(..) | Source::GloveBox(_) | Source::UseGlove
        ) {
            let color = if interaction.keyboard_focus() == Some(*region) {
                FOCUS
            } else if region.part == Part::Face && Some(region.target) == visible {
                GOLD
            } else {
                Color::NONE
            };
            outline
                .map_unchanged(|outline| &mut outline.color)
                .set_if_neq(color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tabletop::{
        card_focus,
        controls::{self, Control, Interface},
        shelves::{self, DiscHighlight, ThreatDisc},
        stage, test_support,
    };
    use baseball_highlights_unfolded::{
        Decision, Game, GloveReview, HitBox, Runner, RunnerSpeed, Threat,
    };
    use bevy::{
        a11y::{AccessibilityNode, ActionRequest},
        input::keyboard::Key,
        input_focus::InputFocus,
    };
    use std::fs;

    #[test]
    fn previous_pair_reports_walks_separately_from_hits() {
        let batter = Card {
            identity: "ST-015".parse().unwrap(),
            instance: 77,
        };
        let defender = Card {
            identity: "ST-051".parse().unwrap(),
            instance: 111,
        };
        let reveal = Event::ExtraPairRevealed {
            cards: [batter, defender],
        };
        let resolved = |number, hit, runs| Event::HitResolved {
            seat: Seat::SanFrancisco,
            threat: Threat {
                target: HitBox {
                    card: batter,
                    number,
                },
                hit,
                batter: Runner {
                    card: batter,
                    speed: RunnerSpeed::Average,
                },
            },
            runs,
        };
        let walk = resolved(1, Hit::Walk, 0);
        assert_eq!(previous_result(&[reveal, walk], batter), "Walk, no runs");
        assert_eq!(
            previous_result(&[reveal, walk, resolved(2, Hit::Walk, 1)], batter),
            "2 walks, 1 run"
        );
        assert_eq!(
            previous_result(&[reveal, walk, resolved(2, Hit::Single, 1)], batter),
            "1 hit, 1 walk, 1 run"
        );

        let sf_card = Card {
            identity: "FA-104".parse().unwrap(),
            instance: 104,
        };
        let ny_card = Card {
            identity: "FA-092".parse().unwrap(),
            instance: 92,
        };
        let pair_reveal = Event::ExtraPairRevealed {
            cards: [sf_card, ny_card],
        };
        assert_eq!(
            previous_result(
                &[
                    pair_reveal,
                    Event::StolenBase {
                        seat: Seat::SanFrancisco,
                        card: sf_card,
                        advanced: 1,
                        runs: 1,
                    },
                    Event::CurveCancelled {
                        seat: Seat::NewYork,
                    },
                ],
                sf_card,
            ),
            "Stolen Base, 1 run"
        );
        assert_eq!(
            previous_result(
                &[
                    pair_reveal,
                    Event::CurveCancelled {
                        seat: Seat::NewYork,
                    },
                ],
                sf_card,
            ),
            "Cancelled by Curve"
        );
        assert_eq!(
            previous_result(
                &[
                    pair_reveal,
                    Event::KnuckleballApplied {
                        seat: Seat::SanFrancisco,
                        cancelled: 1,
                        reduced: 0,
                    },
                ],
                ny_card,
            ),
            "Cancelled by Knuckle Ball"
        );
    }

    #[test]
    fn mini_diamond_paints_home_tip_speed_markers_and_keeps_full_clearance() {
        let cases: &[([Option<RunnerSpeed>; 3], &str)] = &[
            ([None, None, None], "empty"),
            ([Some(RunnerSpeed::Average), None, None], "maris-1b"),
            (
                [Some(RunnerSpeed::Slow), Some(RunnerSpeed::Slow), None],
                "wiffle-1b-2b",
            ),
            ([None, None, Some(RunnerSpeed::Fast)], "fast-3b"),
        ];
        for &(bases, name) in cases {
            let (width, height, rgba) = render_mini_diamond_rgba(bases);
            assert_eq!(rgba.len(), (width * height * 4) as usize);
            let (mut min_x, mut max_x) = (width, 0);
            let (mut min_y, mut max_y) = (height, 0);
            let mut painted = 0usize;
            for y in 0..height {
                for x in 0..width {
                    let a = rgba[((y * width + x) * 4 + 3) as usize];
                    if a > 0 {
                        painted += 1;
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(painted > 200, "{name}: diamond must paint visible pixels");
            assert!(
                min_x >= 16 && max_x + 16 < width,
                "{name}: horizontal bounds ({min_x}..={max_x}) must stay clear inside {width}px"
            );
            assert!(
                min_y >= 16 && max_y + 32 < height,
                "{name}: vertical bounds ({min_y}..={max_y}) must keep home-plate tip clear inside {height}px"
            );
            // Home-plate bottom tip must be visibly painted near center X in the lower half.
            let tip_painted = ((height * 60 / 100)..(height * 86 / 100)).any(|y| {
                let x = width / 2;
                rgba[((y * width + x) * 4 + 3) as usize] > 200
            });
            assert!(
                tip_painted,
                "{name}: stroked home plate tip must be painted"
            );
        }

        // Occupied bases must paint distinct speed hues vs empty bases.
        let (_, _, empty) = render_mini_diamond_rgba([None, None, None]);
        let (_, _, avg) = render_mini_diamond_rgba([Some(RunnerSpeed::Average), None, None]);
        let (_, _, slow) = render_mini_diamond_rgba([Some(RunnerSpeed::Slow), None, None]);
        let (_, _, fast) = render_mini_diamond_rgba([Some(RunnerSpeed::Fast), None, None]);
        assert_ne!(empty, avg);
        assert_ne!(empty, slow);
        assert_ne!(avg, slow);
        assert_ne!(avg, fast);
    }

    #[test]
    fn outcome_ticket_geometry_clears_home_tip_and_checkmark_at_minimum_window() {
        for size in [Vec2::new(1080., 720.), Vec2::new(3840., 2160.)] {
            let layout = Layout::new(size, false);
            for count in [2usize, 3] {
                let metrics = OutcomeMetrics::for_count(layout, count);
                assert_eq!(metrics.tickets.len(), count);
                for (i, ticket) in metrics.tickets.iter().enumerate() {
                    assert!(
                        ticket.outer.min.x > metrics.headings.max.x,
                        "ticket {i} must clear shared headings at {size:?} (count={count})"
                    );
                    if i > 0 {
                        assert!(
                            ticket.outer.min.x > metrics.tickets[i - 1].outer.max.x,
                            "ticket {i} must not overlap previous ticket"
                        );
                    }
                    assert!(
                        ticket.diamond_painted.min.x >= ticket.inner.min.x + 4. * layout.scale
                            && ticket.diamond_painted.max.x
                                <= ticket.inner.max.x - 4. * layout.scale,
                        "diamond sides must clear inner ticket border"
                    );
                    assert!(
                        ticket.diamond_painted.min.y >= ticket.inner.min.y + 4. * layout.scale,
                        "diamond 2B top must clear inner ticket border"
                    );
                    let bottom_clearance = ticket.inner.max.y - ticket.diamond_painted.max.y;
                    assert!(
                        bottom_clearance >= 24. * layout.scale,
                        "stroked home-plate tip needs >= 24 design units clearance (got {bottom_clearance} at scale {})",
                        layout.scale
                    );
                    assert!(
                        ticket.checkmark.min.y > ticket.diamond_painted.max.y
                            || ticket.checkmark.min.x > ticket.diamond_painted.max.x,
                        "selected checkmark must clear the full painted diamond"
                    );
                    assert!(
                        ticket.checkmark.max.x <= ticket.inner.max.x
                            && ticket.checkmark.max.y <= ticket.inner.max.y,
                        "selected checkmark must fit inside inner ticket border"
                    );
                }
                assert!(
                    metrics.use_glove.min.y > metrics.tickets[0].outer.max.y,
                    "single Use Glove button must sit clear below outcome tickets"
                );
            }
        }
    }

    fn glove_app(game: Game, seat: Seat) -> (App, Entity) {
        let view = game.observe(seat);
        let faces = view
            .rosters
            .iter()
            .flat_map(|r| r.in_play.iter().map(|p| p.card.identity))
            .collect::<Vec<_>>();
        let (mut app, window) = test_support::tabletop(game, seat, faces);
        app.init_resource::<Assets<Image>>()
            .init_resource::<InputFocus>()
            .add_message::<ActionRequest>()
            .add_systems(
                Update,
                (
                    controls::draw,
                    stage::draw,
                    controls::accessibility,
                    card_focus::interact,
                    present,
                    shelves::present,
                    controls::accessibility_focus,
                )
                    .chain(),
            );
        app.update();
        (app, window)
    }

    fn all_texts(app: &mut App) -> Vec<String> {
        let world = app.world_mut();
        world
            .query::<&Text>()
            .iter(world)
            .map(|t| t.0.clone())
            .collect()
    }

    fn control_entity(app: &mut App, name: Name) -> Option<Entity> {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| (control.name() == &name).then_some(entity))
    }

    fn click_accessible(app: &mut App, entity: Entity) {
        app.world_mut()
            .write_message(ActionRequest(accesskit::ActionRequest {
                action: accesskit::Action::Click,
                target_tree: accesskit::TreeId::ROOT,
                target_node: accesskit::NodeId(entity.to_bits()),
                data: None,
            }))
            .unwrap();
        app.update();
    }

    #[test]
    fn maris_outcome_tickets_use_shared_headings_dual_surface_selection_and_commit_both_branches() {
        for expected_box in [1u8, 2] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("maris.json");
            let game = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let mut observer = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
            let initial_bytes = fs::read(&path).unwrap();
            let initial_ny = observer.observe(Seat::NewYork);
            let initial_field = game.observe(Seat::SanFrancisco).field.unwrap();
            let (mut app, window) = glove_app(game, Seat::SanFrancisco);

            // Shared scorebook headings printed once (not repeated per ticket).
            let texts = all_texts(&mut app);
            for heading in ["Cancel", "Survives", "Score", "Bases"] {
                assert_eq!(
                    texts.iter().filter(|t| t.as_str() == heading).count(),
                    1,
                    "shared heading '{heading}' must be printed exactly once; texts={texts:?}"
                );
            }
            assert!(texts.iter().any(|t| t == "NY 4  SF 1"));
            assert!(texts.iter().any(|t| t == "NY 3  SF 1"));

            // Distinct rendered miniature diamond images for box 1 (empty) vs box 2 (Maris on 1B).
            let world = app.world_mut();
            let diamond_handles: Vec<_> = world
                .query_filtered::<&ImageNode, With<MiniDiamond>>()
                .iter(world)
                .map(|node| node.image.id())
                .collect();
            assert_eq!(diamond_handles.len(), 2);
            assert_ne!(diamond_handles[0], diamond_handles[1]);

            // Initial state: Use Glove is unarmed, no checkmark, no shelf highlight.
            assert!(control_entity(&mut app, Name::Choice("commit-glove-target".into())).is_none());
            assert_eq!(
                app.world_mut()
                    .query_filtered::<Entity, With<SelectedCheckmark>>()
                    .iter(app.world())
                    .count(),
                0
            );
            assert_eq!(
                app.world_mut()
                    .query_filtered::<Entity, With<DiscHighlight>>()
                    .iter(app.world())
                    .count(),
                0
            );

            // Keyboard focus alone across faces, 3D shelf discs, and outcome tickets MUST leave Use Glove unarmed.
            for _ in 0..6 {
                test_support::press(&mut app, window, KeyCode::Tab, Key::Tab);
                app.update();
                assert!(
                    control_entity(&mut app, Name::Choice("commit-glove-target".into())).is_none(),
                    "keyboard focus alone must never arm Use Glove"
                );
            }

            // Explicit selection via the OTHER box's outcome ticket highlights BOTH surfaces and arms Use Glove.
            let other_box = 3 - expected_box;
            let other_ticket = control_entity(
                &mut app,
                Name::Component(format!("glove-hit-box-{other_box}")),
            )
            .expect("outcome ticket control");
            click_accessible(&mut app, other_ticket);
            app.update();
            assert!(
                control_entity(&mut app, Name::Choice("commit-glove-target".into())).is_some(),
                "explicit ticket selection must arm Use Glove"
            );
            assert_eq!(
                app.world_mut()
                    .query_filtered::<Entity, With<SelectedCheckmark>>()
                    .iter(app.world())
                    .count(),
                1
            );
            let other_disc_pos = app
                .world_mut()
                .query::<&ThreatDisc>()
                .iter(app.world())
                .find(|d| d.slot.threat.target.number == other_box)
                .unwrap()
                .slot
                .world_pos;
            let highlight_positions: Vec<_> = app
                .world_mut()
                .query_filtered::<&Transform, With<DiscHighlight>>()
                .iter(app.world())
                .map(|t| t.translation)
                .collect();
            assert!(
                highlight_positions
                    .iter()
                    .any(|p| p.distance(other_disc_pos) < 0.01),
                "selecting ticket {other_box} must highlight matching 3D shelf disc"
            );

            // Switch preview by explicitly selecting the TARGET box's 3D shelf disc!
            let target_disc = control_entity(
                &mut app,
                Name::Component(format!("threat-disc-ny-box-{expected_box}")),
            )
            .expect("3D shelf disc control");
            click_accessible(&mut app, target_disc);
            app.update();
            let target_disc_pos = app
                .world_mut()
                .query::<&ThreatDisc>()
                .iter(app.world())
                .find(|d| d.slot.threat.target.number == expected_box)
                .unwrap()
                .slot
                .world_pos;
            let highlight_positions: Vec<_> = app
                .world_mut()
                .query_filtered::<&Transform, With<DiscHighlight>>()
                .iter(app.world())
                .map(|t| t.translation)
                .collect();
            assert!(
                highlight_positions
                    .iter()
                    .any(|p| p.distance(target_disc_pos) < 0.01),
                "selecting 3D shelf disc {expected_box} must highlight it"
            );
            assert_eq!(
                app.world()
                    .resource::<Interface>()
                    .glove_target
                    .map(|t| t.source),
                Some(Source::GloveBox(HitBox {
                    card: initial_field.threatened[0].target.card,
                    number: expected_box,
                }))
            );

            // Previews must leave live board, save file, and NY observer completely intact.
            assert_eq!(fs::read(&path).unwrap(), initial_bytes);
            assert!(!observer.refresh().unwrap());
            assert_eq!(observer.observe(Seat::NewYork), initial_ny);
            assert_eq!(
                app.world()
                    .resource::<Session>()
                    .game
                    .observe(Seat::SanFrancisco)
                    .field
                    .unwrap(),
                initial_field
            );

            // Escape (dismissing disc ticket first, then clearing preview) disarms Use Glove cleanly.
            test_support::press(&mut app, window, KeyCode::Escape, Key::Escape);
            app.update();
            test_support::press(&mut app, window, KeyCode::Escape, Key::Escape);
            app.update();
            app.update();
            assert!(control_entity(&mut app, Name::Choice("commit-glove-target".into())).is_none());
            assert_eq!(fs::read(&path).unwrap(), initial_bytes);

            // Re-select target via 3D shelf disc and commit via Use Glove!
            let target_disc = control_entity(
                &mut app,
                Name::Component(format!("threat-disc-ny-box-{expected_box}")),
            )
            .unwrap();
            click_accessible(&mut app, target_disc);
            app.update();
            let use_glove =
                control_entity(&mut app, Name::Choice("commit-glove-target".into())).unwrap();
            let use_glove_label = app
                .world()
                .get::<AccessibilityNode>(use_glove)
                .unwrap()
                .label()
                .unwrap()
                .to_owned();
            assert!(use_glove_label.contains(&format!("box {expected_box}")));
            click_accessible(&mut app, use_glove);
            app.update();

            let after = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco);
            let field = after.field.unwrap();
            assert!(!field.glove_pending);
            assert_eq!(field.diamonds[0].score, 1);
            if expected_box == 1 {
                assert_eq!(field.diamonds[1].score, 4);
                assert_eq!(field.diamonds[1].bases, [None; 3]);
            } else {
                assert_eq!(field.diamonds[1].score, 3);
                assert_eq!(
                    field.diamonds[1].bases[0]
                        .unwrap()
                        .card
                        .identity
                        .to_string(),
                    "FA-067"
                );
                assert_eq!(&field.diamonds[1].bases[1..], [None; 2]);
            }
            // Cancelled box cleared without releasing its batter; SF's ST-001 threat is now on SF's shelf.
            let shelf_discs: Vec<_> = app
                .world_mut()
                .query::<&ThreatDisc>()
                .iter(app.world())
                .map(|d| (d.slot.seat, d.slot.threat.hit))
                .collect();
            assert_eq!(shelf_discs, vec![(Seat::SanFrancisco, Hit::Single)]);
        }
    }

    #[test]
    fn wiffle_three_targets_show_ordinals_and_resolve_survivors_in_order() {
        for expected_box in 1..=3u8 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("wiffle.json");
            let game = Game::open_glove_review(&path, GloveReview::Rulebook).unwrap();
            let (mut app, _) = glove_app(game, Seat::SanFrancisco);

            let texts = all_texts(&mut app);
            for heading in ["Cancel", "Survives", "Score", "Bases"] {
                assert_eq!(texts.iter().filter(|t| t.as_str() == heading).count(), 1);
            }
            for ordinal in ["#1", "#2", "#3"] {
                assert!(
                    texts.iter().any(|t| t == ordinal),
                    "Wiffle ticket must show visible ordinal {ordinal}"
                );
            }

            // Select exact box via its 3D shelf disc and commit.
            let disc = control_entity(
                &mut app,
                Name::Component(format!("threat-disc-ny-box-{expected_box}")),
            )
            .expect("Wiffle shelf disc");
            click_accessible(&mut app, disc);
            app.update();
            let use_glove =
                control_entity(&mut app, Name::Choice("commit-glove-target".into())).unwrap();
            click_accessible(&mut app, use_glove);
            app.update();

            let after = app
                .world()
                .resource::<Session>()
                .game
                .observe(Seat::SanFrancisco);
            let field = after.field.unwrap();
            assert!(!field.glove_pending);
            assert_eq!(field.diamonds[1].score, 0);
            assert_eq!(
                field.diamonds[1].bases.map(|r| r.map(|p| p.speed)),
                [Some(RunnerSpeed::Slow), Some(RunnerSpeed::Slow), None]
            );
            // Cancelled exact box; two survivors resolved in printed order.
            let cancelled: Vec<_> = after
                .events
                .iter()
                .filter_map(|e| match *e {
                    Event::GloveCancelled { threat, .. } => Some(threat.target.number),
                    _ => None,
                })
                .collect();
            let resolved: Vec<_> = after
                .events
                .iter()
                .filter_map(|e| match *e {
                    Event::HitResolved { threat, .. } => Some(threat.target.number),
                    _ => None,
                })
                .collect();
            let expected_survivors: Vec<u8> = (1..=3).filter(|&n| n != expected_box).collect();
            assert_eq!(cancelled, vec![expected_box]);
            assert_eq!(resolved, expected_survivors);
        }
    }

    #[test]
    fn zero_or_one_target_auto_resolves_and_stale_choice_is_refused() {
        for review in [GloveReview::Lone, GloveReview::NoTarget] {
            let dir = tempfile::tempdir().unwrap();
            let game = Game::open_glove_review(dir.path().join("auto.json"), review).unwrap();
            let (mut app, _) = glove_app(game, Seat::SanFrancisco);
            assert!(control_entity(&mut app, Name::Component("glove-hit-box-1".into())).is_none());
            assert!(control_entity(&mut app, Name::Choice("commit-glove-target".into())).is_none());
        }

        // Reopen pending decision & refuse stale choice after another handle commits.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stale.json");
        let first = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let stale_view = first.observe(Seat::SanFrancisco);
        let Some(Decision::Glove { targets }) = stale_view.decision.clone() else {
            panic!("expected pending Glove");
        };
        drop(first);

        let mut reopened = Game::open_glove_review(&path, GloveReview::Maris).unwrap();
        let (mut app, _) = glove_app(
            Game::open_glove_review(&path, GloveReview::Maris).unwrap(),
            Seat::SanFrancisco,
        );
        // Commit on the reopened handle first, advancing the save.
        reopened
            .submit(stale_view.submission(Action::CancelHit {
                target: targets[0].target,
            }))
            .unwrap();
        let committed_bytes = fs::read(&path).unwrap();

        // Attempting to commit the stale target through the UI session is refused and leaves the save intact.
        {
            let world = app.world_mut();
            let stale_submission = stale_view.submission(Action::CancelHit {
                target: targets[1].target,
            });
            world.resource_scope(|world, mut session: Mut<Session>| {
                let mut ui = world.resource_mut::<Interface>();
                controls::submit(&mut session, &mut ui, stale_submission);
                assert!(
                    ui.error.is_some(),
                    "stale Glove commit must report an error"
                );
            });
        }
        assert_eq!(fs::read(&path).unwrap(), committed_bytes);
    }

    #[test]
    fn passive_runner_descriptions_are_omitted_from_in_play_faces_and_previous_pair() {
        use baseball_highlights_unfolded::{Game, GloveReview};
        let dir = tempfile::tempdir().unwrap();
        let game =
            Game::open_glove_review(dir.path().join("copy.json"), GloveReview::Maris).unwrap();
        let view = game.observe(Seat::SanFrancisco);
        let field_view = view.field.as_ref().unwrap();
        assert!(
            field_view.diamonds[1].bases[1].is_some(),
            "Fixture must have a runner on second base"
        );

        let faces: std::collections::HashMap<_, _> = view
            .rosters
            .iter()
            .flat_map(|r| &r.in_play)
            .map(|p| (p.card.identity, Handle::default()))
            .collect();
        let prints = Prints { faces, ..default() };

        // 1) Normal regulation draw_faces
        let mut world = World::new();
        {
            let mut commands = world.commands();
            let layout = Layout::new(Vec2::new(1920., 1080.), false);
            commands.spawn(Node::default()).with_children(|root| {
                draw_faces(
                    root,
                    layout,
                    &view,
                    field_view,
                    &prints,
                    None,
                    false,
                    view.events.len(),
                );
            });
        }
        world.flush();
        let texts: Vec<_> = world
            .query::<&Text>()
            .iter(&world)
            .map(|t| t.0.clone())
            .collect();
        assert!(
            texts.iter().any(|t| t == "Mickey Maris"),
            "Public In Play player name must remain"
        );
        assert!(
            !texts.iter().any(|t| t.starts_with("Second /")
                || t.starts_with("First /")
                || t.starts_with("Third /")),
            "Passive base/name/speed list must be removed from draw_faces, found: {texts:?}"
        );

        // 2) Compact extra-inning draw_previous_pair
        let mut world = World::new();
        {
            let mut commands = world.commands();
            let desk = extra::Desk::new(Vec2::new(1080., 720.));
            commands.spawn(Node::default()).with_children(|root| {
                draw_previous_pair(
                    root,
                    &desk,
                    &view,
                    field_view,
                    &prints,
                    None,
                    false,
                    view.events.len(),
                );
            });
        }
        world.flush();
        let compact_texts: Vec<_> = world
            .query::<&Text>()
            .iter(&world)
            .map(|t| t.0.clone())
            .collect();
        assert!(
            compact_texts.iter().any(|t| t.contains("Mickey Maris")),
            "Compact previous pair must preserve player name"
        );
        assert!(
            !compact_texts
                .iter()
                .any(|t| t.contains("2B Average") || t.contains("1B ") || t.contains("3B ")),
            "Passive compact base/speed summary must be removed from draw_previous_pair, found: {compact_texts:?}"
        );
    }

    #[test]
    fn game_two_first_extra_inning_ignores_game_one_extra_pair() {
        use baseball_highlights_unfolded::{PinchHitSource, ResponseSource};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("seed-61-g2-first-extra.json");
        let mut game = Game::open_game_one(&path, Some(61)).unwrap();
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
        let extra_play =
            |game: &mut Game, seat: Seat, serial: u8, source: Option<PinchHitSource>| {
                let card = held(game, seat, serial);
                let action = match source {
                    None => Action::PlayCard { card },
                    Some(source) => Action::PinchHit { card, source },
                };
                submit(game, seat, action);
            };

        // Finish Game 1 on Seed 61 in extra innings (16-14 SF), leaving Event::ExtraPairRevealed in Game 1.
        let sf_od = held(&game, Seat::SanFrancisco, 11);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::SetOnDeck { card: sf_od },
        );
        submit(&mut game, Seat::NewYork, Action::KeepSix);
        for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
            play(&mut game, Seat::SanFrancisco, sf);
            play(&mut game, Seat::NewYork, ny);
        }
        submit(&mut game, Seat::SanFrancisco, Action::DeclineVisitorSave);
        extra_play(&mut game, Seat::SanFrancisco, 15, None);
        extra_play(&mut game, Seat::NewYork, 59, Some(PinchHitSource::Lineup));
        submit(
            &mut game,
            Seat::NewYork,
            Action::RemoveRunners {
                bases: [false, true, false],
            },
        );
        for (sf, ny) in [(9, 57), (13, 51), (8, 55)] {
            extra_play(&mut game, Seat::SanFrancisco, sf, None);
            extra_play(&mut game, Seat::NewYork, ny, None);
        }
        extra_play(
            &mut game,
            Seat::SanFrancisco,
            14,
            Some(PinchHitSource::Lineup),
        );
        extra_play(&mut game, Seat::NewYork, 49, None);
        extra_play(&mut game, Seat::SanFrancisco, 1, None);
        extra_play(&mut game, Seat::NewYork, 58, Some(PinchHitSource::Lineup));
        extra_play(
            &mut game,
            Seat::SanFrancisco,
            6,
            Some(PinchHitSource::OnDeck),
        );
        extra_play(&mut game, Seat::NewYork, 59, None);
        for (sf, ny) in [
            (12, 58),
            (14, 60),
            (13, 49),
            (9, 57),
            (8, 46),
            (1, 60),
            (15, 58),
        ] {
            extra_play(&mut game, Seat::SanFrancisco, sf, None);
            extra_play(&mut game, Seat::NewYork, ny, None);
        }

        // Earned Buy Round: SF signs FA-068 Babe Bench, NY signs FA-096 Wiffle, Start Game 2.
        submit(&mut game, Seat::SanFrancisco, Action::OpenBuyRound);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::ChooseOrder {
                first: Seat::SanFrancisco,
            },
        );
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let card = game.observe(seat).offers[5].player.card;
            submit(&mut game, seat, Action::Sign { slot: 6, card });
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
        submit(&mut game, Seat::NewYork, Action::StartGame);

        // Play Game 2 regulation to a genuine 4-4 tie after NY's On Deck Visitor Save.
        let sf_g2_od = held(&game, Seat::SanFrancisco, 3);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::SetOnDeck { card: sf_g2_od },
        );
        let ny_g2_od = held(&game, Seat::NewYork, 50);
        submit(
            &mut game,
            Seat::NewYork,
            Action::SetOnDeck { card: ny_g2_od },
        );
        for (ny, sf) in [(59, 68), (51, 11), (96, 6), (60, 7), (53, 13), (55, 4)] {
            play(&mut game, Seat::NewYork, ny);
            play(&mut game, Seat::SanFrancisco, sf);
        }
        submit(
            &mut game,
            Seat::NewYork,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );

        let view = game.observe(Seat::SanFrancisco);
        let field_view = view.field.as_ref().unwrap();
        assert_eq!(view.extra_commitments, Some([false, false]));
        assert_eq!(field_view.diamonds.map(|d| d.score), [4, 4]);
        assert!(
            revealed_pair(&view, field_view).is_none(),
            "Game 2's first extra inning has no revealed pair yet; must not reuse Game 1's ExtraPairRevealed"
        );
        assert_eq!(
            previous_result(&view.events, view.rosters[0].in_play.last().unwrap().card),
            "",
            "Game 2's first extra inning must not pull Game 1's extra-pair result"
        );

        let render_pair = |view: &Observation| -> Vec<String> {
            let field_view = view.field.as_ref().unwrap();
            let faces: HashMap<_, _> = view
                .rosters
                .iter()
                .flat_map(|r| &r.in_play)
                .map(|p| (p.card.identity, Handle::default()))
                .collect();
            let prints = Prints { faces, ..default() };
            let mut world = World::new();
            {
                let mut commands = world.commands();
                let desk = extra::Desk::new(Vec2::new(1080., 720.));
                commands.spawn(Node::default()).with_children(|root| {
                    draw_previous_pair(
                        root,
                        &desk,
                        view,
                        field_view,
                        &prints,
                        None,
                        false,
                        view.events.len(),
                    );
                });
            }
            world.flush();
            world
                .query::<&Text>()
                .iter(&world)
                .map(|t| t.0.clone())
                .collect()
        };

        // Before Game 2 reveals any extra pair, the compact box shows Game 2's In Play regulation pair,
        // NOT "Previous pair" with Game 1's final extra-inning cards (ST-015 / ST-058 Veteran Robot).
        let before_texts = render_pair(&view);
        assert!(before_texts.iter().any(|t| t == "In Play"));
        assert!(!before_texts.iter().any(|t| t == "Previous pair"));
        assert!(!before_texts.iter().any(|t| t.contains("Veteran Robot")));

        // Reveal Game 2 Pair 1 (SF ST-005 Glove vs NY ST-057 Fastball 1B -> 4-4 tie):
        // now Game 2's own revealed pair becomes the Previous pair.
        let sf_p1 = held(&game, Seat::SanFrancisco, 5);
        let ny_p1 = held(&game, Seat::NewYork, 57);
        submit(
            &mut game,
            Seat::SanFrancisco,
            Action::PlayCard { card: sf_p1 },
        );
        submit(&mut game, Seat::NewYork, Action::PlayCard { card: ny_p1 });
        let after = game.observe(Seat::SanFrancisco);
        let after_field = after.field.as_ref().unwrap();
        assert_eq!(revealed_pair(&after, after_field), Some([sf_p1, ny_p1]));
        let after_texts = render_pair(&after);
        assert!(after_texts.iter().any(|t| t == "Previous pair"));
        assert!(
            after_texts
                .iter()
                .any(|t| t == "NY Visitor / Veteran Cyborg")
        );
        assert!(after_texts.iter().any(|t| t == "Single cancelled"));
    }
}
