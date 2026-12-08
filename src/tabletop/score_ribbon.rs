//! Approved D · Field-edge score ribbon state, procedural brass-and-enamel frame,
//! and live synchronization with the permanent RUNS header during playback.
use super::{Prints, Session, hit_route::geometry::smoothstep, play_motion, shuffle};
use baseball_highlights_unfolded::{FieldView, Seat};
use bevy::{
    asset::RenderAssetUsages,
    picking::prelude::Pickable,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

/// Native artboard dimensions from `art/manager-review/run-scoring/field-edge-frame.vectorcraft`.
pub(super) const ART_W: f32 = 280.;
pub(super) const ART_H: f32 = 30.;

/// Smooth post-crossing decay timings (purely visual; add zero hold to playback or legal choices).
const DECAY_HOLD_SECS: f32 = 1.1;
const DECAY_FADE_SECS: f32 = 0.55;
const SETTLED_MIN_HOLD_SECS: f32 = 0.25;

/// Supersampling factor for the procedural brass-and-enamel frame texture (1120 × 120 px).
const FRAME_SCALE: u32 = 4;

// Approved FigCraft text palette (`art/manager-review/run-scoring/field-edge-score.figcraft`).
const SF_LABEL_COLOR: Color = Color::srgb_u8(0xFF, 0xE5, 0xB6);
const NY_LABEL_COLOR: Color = Color::srgb_u8(0xD4, 0xEF, 0xF5);
const RUNS_LIT_COLOR: Color = Color::srgb_u8(0xFF, 0xD4, 0x7C);
const RUNS_IDLE_COLOR: Color = Color::srgb_u8(0xFD, 0xF0, 0xDC);

// Approved VectorCraft frame palette (`art/manager-review/run-scoring/field-edge-frame.vectorcraft`).
const SHADOW_RGB: [f32; 3] = [11. / 255., 21. / 255., 24. / 255.];
const WELL_RGB: [f32; 3] = [21. / 255., 39. / 255., 42. / 255.];
const BRASS_RGB: [f32; 3] = [234. / 255., 210. / 255., 157. / 255.];
const SF_ENAMEL_RGB: [f32; 3] = [71. / 255., 45. / 255., 33. / 255.];
const NY_ENAMEL_RGB: [f32; 3] = [31. / 255., 67. / 255., 81. / 255.];
const SF_BEVEL_RGB: [f32; 3] = [210. / 255., 139. / 255., 89. / 255.];
const NY_BEVEL_RGB: [f32; 3] = [118. / 255., 172. / 255., 193. / 255.];
const LEFT_TICK_RGB: [f32; 3] = [137. / 255., 94. / 255., 64. / 255.];
const RIGHT_TICK_RGB: [f32; 3] = [77. / 255., 118. / 255., 128. / 255.];

const SHADOW_POLY: &[[f32; 2]] = &[
    [10., 3.],
    [270., 3.],
    [279., 10.],
    [279., 21.],
    [270., 29.],
    [10., 29.],
    [1., 21.],
    [1., 10.],
];
const FRAME_POLY: &[[f32; 2]] = &[
    [10., 1.],
    [270., 1.],
    [278., 9.],
    [278., 19.],
    [270., 27.],
    [10., 27.],
    [2., 19.],
    [2., 9.],
];
const SF_ENAMEL_POLY: &[[f32; 2]] = &[
    [10., 4.],
    [102., 4.],
    [102., 24.],
    [10., 24.],
    [5., 18.],
    [5., 11.],
];
const NY_ENAMEL_POLY: &[[f32; 2]] = &[
    [178., 4.],
    [270., 4.],
    [275., 11.],
    [275., 18.],
    [270., 24.],
    [178., 24.],
];

/// Visible state of the field-edge score ribbon at a rendered frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ScoreCue {
    /// Visible `[SF, NY]` run totals.
    pub(super) runs: [u16; 2],
    /// Club credited on the current/most recent crossing.
    pub(super) scorer: Seat,
    /// Hit-scoped tally (`1`, `2`, ...) within the active beat; resets to `1` on beat or club change.
    pub(super) tally: u16,
    /// Overall ribbon opacity in `0.0..=1.0` (`1.0` during playback and hold, fading smoothly after).
    pub(super) opacity: f32,
    /// Highlight warmth in `0.0..=1.0` for the lit club total and center tally.
    pub(super) highlight: f32,
}

impl ScoreCue {
    pub(super) fn tally_text(&self) -> String {
        format!("{} +{}", self.scorer.abbreviation(), self.tally)
    }
}

/// Transient cue state tracking post-crossing hold and smooth fade decay.
#[derive(Clone, Copy, Debug)]
pub(super) struct ActiveCue {
    runs: [u16; 2],
    scorer: Seat,
    tally: u16,
    since_crossing: f32,
    settled_age: f32,
    in_motion: bool,
}

impl ActiveCue {
    pub(super) fn on_crossing(runs: [u16; 2], scorer: Seat, tally: u16, in_motion: bool) -> Self {
        Self {
            runs,
            scorer,
            tally,
            since_crossing: 0.0,
            settled_age: 0.0,
            in_motion,
        }
    }

    pub(super) fn advance_in_sequence(&mut self, dt: f32, in_motion: bool) {
        self.since_crossing += dt;
        self.in_motion = in_motion;
    }

    /// Advances a settled cue by `dt` seconds and returns `true` once it expires.
    pub(super) fn advance_settled(&mut self, dt: f32) -> bool {
        self.in_motion = false;
        self.since_crossing += dt;
        self.settled_age += dt;
        self.is_expired()
    }

    fn fade_over(self) -> f32 {
        if self.in_motion {
            return 0.0;
        }
        (self.since_crossing - DECAY_HOLD_SECS)
            .min(self.settled_age - SETTLED_MIN_HOLD_SECS)
            .max(0.0)
    }

    pub(super) fn is_expired(self) -> bool {
        !self.in_motion && self.fade_over() >= DECAY_FADE_SECS
    }

    pub(super) fn to_score_cue(self) -> ScoreCue {
        let opacity = if self.in_motion {
            1.0
        } else {
            let t = (self.fade_over() / DECAY_FADE_SECS).clamp(0.0, 1.0);
            1.0 - smoothstep(0.0, 1.0, t)
        };
        let highlight = if self.since_crossing <= 0.7 {
            1.0
        } else {
            let t = ((self.since_crossing - 0.7) / 0.5).clamp(0.0, 1.0);
            1.0 - 0.22 * smoothstep(0.0, 1.0, t)
        };
        ScoreCue {
            runs: self.runs,
            scorer: self.scorer,
            tally: self.tally,
            opacity,
            highlight,
        }
    }
}

/// Attached to the permanent RUNS header text entity for each club so playback
/// can advance it on the exact frame a scoring runner crosses home plate.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeaderRuns(pub(super) Seat);

/// Root UI node for the field-edge score ribbon below the stadium.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct RibbonRoot;

/// Procedural brass-and-enamel frame image node inside [`RibbonRoot`].
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct RibbonFrame;

/// Fixed-width centered text slot inside [`RibbonRoot`].
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RibbonText {
    SfLabel,
    SfRuns,
    Tally,
    NyLabel,
    NyRuns,
}

pub(super) fn seat_index(seat: Seat) -> usize {
    match seat {
        Seat::SanFrancisco => 0,
        Seat::NewYork => 1,
    }
}

pub(super) fn header_runs_text(team: Seat, score: u16) -> String {
    format!("{}  {score}", team.abbreviation())
}

pub(super) fn outcome_held(
    play_motion: Option<&play_motion::Playback>,
    shuffle: Option<&shuffle::Playback>,
) -> bool {
    play_motion.is_some_and(play_motion::Playback::holds_outcome)
        || shuffle.is_some_and(|pb| pb.pending_draw().is_some())
}

pub(super) fn visible_scores(
    visible_field: &FieldView,
    play_motion: Option<&play_motion::Playback>,
) -> [u16; 2] {
    play_motion.map_or(
        [
            visible_field.diamonds[0].score,
            visible_field.diamonds[1].score,
        ],
        |pb| pb.visible_scores(visible_field),
    )
}

fn lerp_srgba(a: Color, b: Color, t: f32) -> Color {
    let a = a.to_srgba();
    let b = b.to_srgba();
    let t = t.clamp(0.0, 1.0);
    Color::srgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

fn with_alpha(color: Color, alpha: f32) -> Color {
    color.with_alpha(alpha.clamp(0.0, 1.0))
}

fn slot_text_and_color(slot: RibbonText, cue: Option<ScoreCue>) -> (String, Color) {
    let Some(cue) = cue else {
        return match slot {
            RibbonText::SfLabel => ("SF".into(), with_alpha(SF_LABEL_COLOR, 0.0)),
            RibbonText::NyLabel => ("NY".into(), with_alpha(NY_LABEL_COLOR, 0.0)),
            RibbonText::SfRuns | RibbonText::Tally | RibbonText::NyRuns => {
                (String::new(), with_alpha(RUNS_IDLE_COLOR, 0.0))
            }
        };
    };
    let lit = lerp_srgba(RUNS_IDLE_COLOR, RUNS_LIT_COLOR, cue.highlight);
    let alpha = cue.opacity;
    match slot {
        RibbonText::SfLabel => ("SF".into(), with_alpha(SF_LABEL_COLOR, alpha)),
        RibbonText::SfRuns => (
            cue.runs[0].to_string(),
            with_alpha(
                if cue.scorer == Seat::SanFrancisco {
                    lit
                } else {
                    RUNS_IDLE_COLOR
                },
                alpha,
            ),
        ),
        RibbonText::Tally => (cue.tally_text(), with_alpha(lit, alpha)),
        RibbonText::NyLabel => ("NY".into(), with_alpha(NY_LABEL_COLOR, alpha)),
        RibbonText::NyRuns => (
            cue.runs[1].to_string(),
            with_alpha(
                if cue.scorer == Seat::NewYork {
                    lit
                } else {
                    RUNS_IDLE_COLOR
                },
                alpha,
            ),
        ),
    }
}

/// Spawn the field-edge score ribbon at `rect` (SF always left, NY always right).
/// Starts hidden when `cue` is `None` and stays completely non-interactive (`Pickable::IGNORE`).
pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    rect: Rect,
    prints: &Prints,
    cue: Option<ScoreCue>,
) {
    let sx = rect.width() / ART_W;
    let sy = rect.height() / ART_H;
    let visibility = if cue.is_some() {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    let frame_alpha = cue.map_or(0.0, |c| c.opacity);

    root.spawn((
        RibbonRoot,
        Node {
            position_type: PositionType::Absolute,
            left: px(rect.min.x),
            top: px(rect.min.y),
            width: px(rect.width()),
            height: px(rect.height()),
            ..default()
        },
        visibility,
        Pickable::IGNORE,
    ))
    .with_children(|ribbon| {
        ribbon.spawn((
            RibbonFrame,
            Node {
                position_type: PositionType::Absolute,
                left: px(0.),
                top: px(0.),
                width: px(rect.width()),
                height: px(rect.height()),
                ..default()
            },
            ImageNode::new(prints.score_ribbon.clone()).with_color(Color::srgba(
                1.0,
                1.0,
                1.0,
                frame_alpha,
            )),
            Pickable::IGNORE,
        ));

        // Exact FigCraft slot boxes inside the 280 × 30 frame.
        let slots = [
            (RibbonText::SfLabel, 13., 1., 36., 26., 13.),
            (RibbonText::SfRuns, 48., 1., 42., 26., 20.),
            (RibbonText::Tally, 102., 1., 76., 26., 14.),
            (RibbonText::NyLabel, 189., 1., 36., 26., 13.),
            (RibbonText::NyRuns, 225., 1., 42., 26., 20.),
        ];
        for (slot, x, y, w, h, font_size) in slots {
            let (words, color) = slot_text_and_color(slot, cue);
            ribbon
                .spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: px(x * sx),
                        top: px(y * sy),
                        width: px(w * sx),
                        height: px(h * sy),
                        align_items: AlignItems::Center,
                        justify_content: JustifyContent::Center,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|cell| {
                    cell.spawn((
                        slot,
                        Text::new(words),
                        TextFont::from_font_size(FontSize::Px(font_size * sy)),
                        TextColor(color),
                        TextLayout::new(Justify::Center, LineBreak::NoWrap),
                        Pickable::IGNORE,
                    ));
                });
        }
    });
}

/// Synchronize the permanent RUNS header and field-edge score ribbon in-place on
/// every rendered frame so both agree on the exact frame each runner reaches home.
#[allow(clippy::type_complexity)]
pub(super) fn sync(
    session: Res<Session>,
    playback: Option<Res<play_motion::Playback>>,
    shuffle: Option<Res<shuffle::Playback>>,
    mut header_runs: Query<(&HeaderRuns, &mut Text), Without<RibbonText>>,
    mut ribbon_roots: Query<&mut Visibility, With<RibbonRoot>>,
    mut ribbon_frames: Query<&mut ImageNode, With<RibbonFrame>>,
    mut ribbon_texts: Query<(&RibbonText, &mut Text, &mut TextColor), Without<HeaderRuns>>,
) {
    let view = session.game.observe(session.seat);
    let Some(field) = view.field.as_ref() else {
        for mut visibility in &mut ribbon_roots {
            visibility.set_if_neq(Visibility::Hidden);
        }
        return;
    };

    let visible_field = shuffle
        .as_deref()
        .and_then(shuffle::Playback::pending_draw)
        .map_or(field, |draw| &draw.field);
    let scores = visible_scores(visible_field, playback.as_deref());
    for (HeaderRuns(team), mut text) in &mut header_runs {
        let next = header_runs_text(*team, scores[seat_index(*team)]);
        if text.0 != next {
            text.0 = next;
        }
    }

    let cue = playback
        .as_deref()
        .and_then(play_motion::Playback::score_cue);
    let next_vis = if cue.is_some() {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut visibility in &mut ribbon_roots {
        visibility.set_if_neq(next_vis);
    }
    let frame_color = Color::srgba(1.0, 1.0, 1.0, cue.map_or(0.0, |c| c.opacity));
    for mut image in &mut ribbon_frames {
        if image.color != frame_color {
            image.color = frame_color;
        }
    }
    for (slot, mut text, mut color) in &mut ribbon_texts {
        let (next_words, next_color) = slot_text_and_color(*slot, cue);
        if text.0 != next_words {
            text.0 = next_words;
        }
        if color.0 != next_color {
            color.0 = next_color;
        }
    }
}

/// Generate the supersampled RGBA texture matching `field-edge-frame.vectorcraft`.
pub(super) fn build_frame_image() -> Image {
    let width = ART_W as u32 * FRAME_SCALE;
    let height = ART_H as u32 * FRAME_SCALE;
    let data = rasterize_frame(width, height);
    Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    )
}

fn rasterize_frame(width: u32, height: u32) -> Vec<u8> {
    let mut data = vec![0_u8; (width * height * 4) as usize];
    let inv_w = ART_W / width as f32;
    let inv_h = ART_H / height as f32;
    // 2x2 subpixel supersampling per output pixel.
    let sub = [0.25_f32, 0.75_f32];
    for py in 0..height {
        for px in 0..width {
            let mut acc = [0.0_f32; 4];
            for &sy in &sub {
                for &sx in &sub {
                    let x = (px as f32 + sx) * inv_w;
                    let y = (py as f32 + sy) * inv_h;
                    let sample = sample_frame(x, y);
                    acc[0] += sample[0] * sample[3];
                    acc[1] += sample[1] * sample[3];
                    acc[2] += sample[2] * sample[3];
                    acc[3] += sample[3];
                }
            }
            let a = acc[3] * 0.25;
            let idx = ((py * width + px) * 4) as usize;
            if a > 1e-5 {
                let inv_a = 1.0 / acc[3];
                data[idx] = to_u8(acc[0] * inv_a);
                data[idx + 1] = to_u8(acc[1] * inv_a);
                data[idx + 2] = to_u8(acc[2] * inv_a);
                data[idx + 3] = to_u8(a);
            }
        }
    }
    data
}

fn sample_frame(x: f32, y: f32) -> [f32; 4] {
    let mut out = [0.0_f32; 4];
    if point_in_convex_cw(x, y, SHADOW_POLY) {
        out = [SHADOW_RGB[0], SHADOW_RGB[1], SHADOW_RGB[2], 1.0];
    }
    if point_in_convex_cw(x, y, FRAME_POLY) {
        out = [WELL_RGB[0], WELL_RGB[1], WELL_RGB[2], 1.0];
    }
    if point_in_convex_cw(x, y, SF_ENAMEL_POLY) {
        out = [SF_ENAMEL_RGB[0], SF_ENAMEL_RGB[1], SF_ENAMEL_RGB[2], 1.0];
    }
    if point_in_convex_cw(x, y, NY_ENAMEL_POLY) {
        out = [NY_ENAMEL_RGB[0], NY_ENAMEL_RGB[1], NY_ENAMEL_RGB[2], 1.0];
    }
    if dist_to_segment(x, y, [12., 5.], [101., 5.]) <= 0.5 {
        out = [SF_BEVEL_RGB[0], SF_BEVEL_RGB[1], SF_BEVEL_RGB[2], 1.0];
    }
    if dist_to_segment(x, y, [179., 5.], [268., 5.]) <= 0.5 {
        out = [NY_BEVEL_RGB[0], NY_BEVEL_RGB[1], NY_BEVEL_RGB[2], 1.0];
    }
    if dist_to_segment(x, y, [98., 22.], [104., 16.]) <= 0.5 {
        out = [LEFT_TICK_RGB[0], LEFT_TICK_RGB[1], LEFT_TICK_RGB[2], 1.0];
    }
    if dist_to_segment(x, y, [176., 16.], [182., 22.]) <= 0.5 {
        out = [RIGHT_TICK_RGB[0], RIGHT_TICK_RGB[1], RIGHT_TICK_RGB[2], 1.0];
    }
    if dist_to_closed_poly(x, y, FRAME_POLY) <= 0.65 {
        out = [BRASS_RGB[0], BRASS_RGB[1], BRASS_RGB[2], 1.0];
    }
    out
}

fn point_in_convex_cw(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    // In y-down screen coordinates, clockwise vertices keep the interior on the right
    // of every directed edge (cross >= 0).
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let cross = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        if cross < 0.0 {
            return false;
        }
    }
    true
}

fn dist_to_segment(x: f32, y: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((x - a[0]) * dx + (y - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let px = a[0] + dx * t;
    let py = a[1] + dy * t;
    ((x - px).powi(2) + (y - py).powi(2)).sqrt()
}

fn dist_to_closed_poly(x: f32, y: f32, poly: &[[f32; 2]]) -> f32 {
    let n = poly.len();
    let mut best = f32::INFINITY;
    for i in 0..n {
        best = best.min(dist_to_segment(x, y, poly[i], poly[(i + 1) % n]));
    }
    best
}

fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_frame_matches_vectorcraft_enamel_well_brass_and_transparent_corners() {
        let w = ART_W as u32 * FRAME_SCALE;
        let h = ART_H as u32 * FRAME_SCALE;
        let data = rasterize_frame(w, h);
        let at = |x_pt: f32, y_pt: f32| -> [u8; 4] {
            let px = ((x_pt / ART_W) * w as f32).floor() as u32;
            let py = ((y_pt / ART_H) * h as f32).floor() as u32;
            let i = ((py * w + px) * 4) as usize;
            [data[i], data[i + 1], data[i + 2], data[i + 3]]
        };

        // Transparent corner outside octagonal chamfer.
        assert_eq!(at(0.5, 0.5)[3], 0);
        assert_eq!(at(279.5, 0.5)[3], 0);
        // Brass outer border along top edge.
        assert_eq!(at(140.0, 1.0), [234, 210, 157, 255]);
        // SF enamel plaque (left), center dark well, NY enamel plaque (right).
        assert_eq!(at(50.0, 14.0), [71, 45, 33, 255]);
        assert_eq!(at(140.0, 14.0), [21, 39, 42, 255]);
        assert_eq!(at(230.0, 14.0), [31, 67, 81, 255]);
        // Top bevel highlights.
        assert_eq!(at(50.0, 5.0), [210, 139, 89, 255]);
        assert_eq!(at(230.0, 5.0), [118, 172, 193, 255]);
        // Inner diagonal corner ticks.
        assert_eq!(at(101.0, 19.0), [137, 94, 64, 255]);
        assert_eq!(at(179.0, 19.0), [77, 118, 128, 255]);
    }
}
