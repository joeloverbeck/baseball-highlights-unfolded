use super::{DIVIDER, Layout, club_name, hand, index, opening, pinch_hit, prompt};
use crate::tabletop::{
    Prints,
    card_focus::{Source, Target},
    card_help,
    controls::{CREAM, DARK, FIELD_LABEL, GOLD, INK, Input, Interface, PAPER, picture, text},
    score_ribbon,
};
use baseball_highlights_unfolded::{Action, Decision, FieldView, Observation, Player, Seat};
use bevy::{picking::prelude::Pickable, prelude::*};
use unfolded_tabletop::seat::Name;

const FIELD_LEFT: f32 = 30.;
const FIELD_TOP: f32 = 126.;
const CARD_TOP: f32 = 207.;
const CARD_GAP: f32 = 12.;
const FOOTER_TOP: f32 = 640.;
const HAND_PANEL: Color = Color::srgb_u8(24, 51, 57);
const HELP_WELL: Color = Color::srgb_u8(20, 45, 50);

/// The left field and three-card hand share a 720-unit canvas at both playing sizes.
pub(super) struct Desk {
    layout: Layout,
    width: f32,
    field_width: f32,
    hand_left: f32,
    hand_width: f32,
    face_width: f32,
    face_height: f32,
}

impl Desk {
    pub(super) fn new(size: Vec2) -> Self {
        // Stages narrower than 3:2 (e.g., 800x720 with the Press Box dock open at 1080x720)
        // compact down to 960 design units so full printed faces and controls stay legible;
        // non-manager 1080x720 and 3756x2074 stages keep their exact 1080..=1280 geometry.
        let width = (size.x / size.y * 720.).clamp(960., 1280.);
        let field_width = 328. + ((width - 1080.) * 0.53).round();
        let hand_left = FIELD_LEFT + field_width + 26.;
        let hand_width = width - hand_left - 22.;
        let face_width = ((hand_width - 2. * CARD_GAP) / 3.).floor();
        Self {
            layout: Layout::fit(size, Vec2::new(width, 720.)),
            width,
            field_width,
            hand_left,
            hand_width,
            face_width,
            face_height: (face_width * 1.393).round(),
        }
    }

    pub(super) fn stadium(&self) -> Rect {
        self.layout
            .rect(FIELD_LEFT, FIELD_TOP, self.field_width, self.field_height())
    }

    pub(super) fn header(&self) -> Layout {
        Layout::fit(self.layout.size, self.layout.design * 1.5)
    }

    pub(super) fn ballpark_title(&self, root: &mut ChildSpawnerCommands) {
        line(
            root,
            self.layout.place(FIELD_LEFT, 100., self.field_width, 25.),
            crate::tabletop::harbor::NAME,
            17. * self.layout.scale,
            CREAM,
        );
    }

    pub(super) fn shuffle_controls(&self) -> (Node, Node, f32) {
        (
            self.layout
                .place(FIELD_LEFT, 68., self.field_width - 108., 31.),
            self.layout
                .place(FIELD_LEFT + self.field_width - 99., 72., 99., 24.),
            12. * self.layout.scale,
        )
    }

    fn field_height(&self) -> f32 {
        self.field_width * 7. / 12.
    }

    pub(super) fn score_ribbon(&self) -> Rect {
        let width = self.field_width.min(score_ribbon::ART_W);
        let height = (width * score_ribbon::ART_H / score_ribbon::ART_W).round();
        let left = FIELD_LEFT + ((self.field_width - width) / 2.).round();
        let top = FIELD_TOP + self.field_height().round() + 8.;
        self.layout.rect(left, top, width, height)
    }

    pub(super) fn previous_pair(&self) -> (Layout, f32, f32) {
        (
            self.layout,
            FIELD_TOP + self.field_height().round() + 48.,
            self.field_width + 20.,
        )
    }

    fn face(&self, slot: usize) -> Rect {
        let inset = ((self.hand_width - 3. * self.face_width - 2. * CARD_GAP) / 2.).floor();
        self.layout.rect(
            self.hand_left + inset + slot as f32 * (self.face_width + CARD_GAP),
            CARD_TOP,
            self.face_width,
            self.face_height,
        )
    }

    fn help(&self, height: f32) -> Node {
        self.layout.place(
            self.hand_left,
            CARD_TOP + self.face_height + 13.,
            self.hand_width,
            height,
        )
    }
}

pub(super) fn draw(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    ui: &Interface,
) {
    if let Some(target) = ui.pinch_card {
        line(
            root,
            layout.place(1130., 163., 744., 62.),
            "Commit a pinch hitter",
            34. * layout.scale,
            CREAM,
        );
        opening::nav(root, layout, view);
        pinch_hit::draw(root, layout, view, prints, target);
        return;
    }

    let desk = Desk::new(layout.size);
    let layout = desk.layout;
    let s = layout.scale;
    panel(
        root,
        layout.place(desk.hand_left - 12., 75., desk.hand_width + 23., 557.),
        HAND_PANEL,
        s,
    );
    line(
        root,
        layout.place(desk.hand_left, 88., desk.hand_width, 39.),
        prompt(view, game),
        27. * s,
        CREAM,
    );
    let committed = view.extra_commitments.expect("extra-inning commitments");
    let nav_width = ((desk.hand_width - 24.) / 4.).floor().min(149.);
    opening::nav_at(root, view, |i| {
        (
            layout.place(
                desk.hand_left + i as f32 * (nav_width + 8.),
                151.,
                nav_width,
                30.,
            ),
            0.875 * s,
        )
    });
    if let Some(Decision::PlayCard { hand, .. }) = &view.decision {
        line(
            root,
            layout.place(desk.hand_left, 125., desk.hand_width, 21.),
            if committed.contains(&true) {
                "Your opponent has committed. The cards reveal together."
            } else {
                "Both choices stay sealed until the joint reveal."
            },
            14. * s,
            FIELD_LABEL,
        );
        draw_hand(root, &desk, view, hand, prints, ui);
    } else {
        for seat in [Seat::SanFrancisco, Seat::NewYork] {
            let y = 207. + index(seat) as f32 * 159.;
            let sealed = committed[index(seat)];
            panel(
                root,
                layout.place(desk.hand_left, y, desk.hand_width, 143.),
                PAPER,
                s,
            );
            let status = if sealed {
                "Committed face down"
            } else {
                "Choosing"
            };
            line(
                root,
                layout.place(desk.hand_left + 85., y + 18., desk.hand_width - 100., 34.),
                format!("{} / {status}", club_name(seat)),
                17. * s,
                INK,
            );
            if sealed {
                root.spawn((
                    layout.place(desk.hand_left + 15., y + 16., 56., 78.),
                    Pickable::IGNORE,
                ))
                .with_children(|face| picture(face, prints.back.clone(), 56. * s, 78. * s));
            }
        }
    }
    if let Some(error) = &ui.error {
        line(
            root,
            layout.place(desk.hand_left, 608., desk.hand_width, 24.),
            error.as_str(),
            13. * s,
            GOLD,
        );
    }
}

fn draw_hand(
    root: &mut ChildSpawnerCommands,
    desk: &Desk,
    view: &Observation,
    held: &[Player],
    prints: &Prints,
    ui: &Interface,
) {
    let layout = desk.layout;
    let s = layout.scale;
    for (slot, &player) in held.iter().enumerate() {
        hand::draw_face(
            root,
            s,
            desk.face(slot),
            player,
            prints,
            Target::new(view, Source::Hand(slot as u8, player.card)),
            Name::Component(format!("inspect-{}", player.card.identity)),
            format!("Select {}, position {}", player.name, slot + 1),
            true,
        );
    }
    panel(
        root,
        desk.help(2. * card_help::COMPACT_ROW_HEIGHT),
        HELP_WELL,
        s,
    );
    root.spawn((
        Node {
            border: UiRect::top(px(s)),
            ..layout.place(0., FOOTER_TOP, desk.width, 720. - FOOTER_TOP)
        },
        BackgroundColor(DARK),
        BorderColor::all(DIVIDER),
        Pickable::IGNORE,
    ));
    let selected = opening::selected_card(view, ui.opening_card);
    opening::button(
        root,
        view,
        0,
        Name::Choice(selected.map_or_else(
            || "commit-extra".into(),
            |card| format!("commit-extra-{}", card.identity),
        )),
        "Commit from hand",
        selected.map(|card| Input::Submit(view.submission(Action::PlayCard { card }))),
        layout.place(desk.width - 239., 656., 217., 45.),
        s,
    );
    opening::button(
        root,
        view,
        1,
        Name::Component("pinch-hit-options".into()),
        pinch_hit::LABEL,
        ui.opening_card
            .filter(|target| pinch_hit::options(view, *target).is_some())
            .map(Input::OpenPinchHit),
        layout.place(desk.width - 423., 656., 170., 45.),
        s,
    );
}

pub(super) fn disclose(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    player: Player,
    prints: &Prints,
) {
    let desk = Desk::new(layout.size);
    let s = desk.layout.scale;
    let height = card_help::COMPACT_ROW_HEIGHT * card_help::symbols(player).count() as f32;
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            ..desk.help(height)
        },
        Pickable::IGNORE,
    ))
    .with_children(|help| card_help::draw_compact(help, prints, player, s));
}

fn panel(root: &mut ChildSpawnerCommands, node: Node, color: Color, scale: f32) {
    root.spawn((
        Node {
            border: UiRect::all(px(scale)),
            border_radius: BorderRadius::all(px(8. * scale)),
            ..node
        },
        BackgroundColor(color),
        BorderColor::all(DIVIDER),
        Pickable::IGNORE,
    ));
}

fn line(
    root: &mut ChildSpawnerCommands,
    node: Node,
    label: impl Into<String>,
    size: f32,
    color: Color,
) {
    root.spawn((node, Pickable::IGNORE))
        .with_children(|line| text(line, label, size, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_inside(inner: Rect, outer: Rect) -> bool {
        inner.min.x >= outer.min.x - 0.5
            && inner.min.y >= outer.min.y - 0.5
            && inner.max.x <= outer.max.x + 0.5
            && inner.max.y <= outer.max.y + 0.5
    }

    fn rects_disjoint(a: Rect, b: Rect) -> bool {
        a.max.x <= b.min.x + 0.5
            || b.max.x <= a.min.x + 0.5
            || a.max.y <= b.min.y + 0.5
            || b.max.y <= a.min.y + 0.5
    }

    #[test]
    fn non_manager_extra_desk_geometry_is_unchanged_at_both_canonical_sizes() {
        let desk_1080 = Desk::new(Vec2::new(1080., 720.));
        assert_eq!(desk_1080.width, 1080.);
        assert_eq!(desk_1080.field_width, 328.);
        assert_eq!(desk_1080.hand_left, 384.);
        assert_eq!(desk_1080.hand_width, 674.);
        assert_eq!(desk_1080.face_width, 216.);
        assert_eq!(desk_1080.face_height, 301.);
        assert!((desk_1080.layout.scale - 1.0).abs() < 1e-5);
        assert!(desk_1080.layout.origin.length() < 1e-5);

        let desk_wide = Desk::new(Vec2::new(3756., 2074.));
        assert_eq!(desk_wide.width, 1280.);
        assert_eq!(desk_wide.field_width, 434.);
        assert_eq!(desk_wide.hand_left, 490.);
        assert_eq!(desk_wide.hand_width, 768.);
        assert_eq!(desk_wide.face_width, 248.);
        assert_eq!(desk_wide.face_height, 345.);
    }

    #[test]
    fn press_box_extra_desk_compacts_docked_stage_and_keeps_all_controls_clear() {
        // 1080x720 with Press Box open -> stage is 800x720.
        // Compacts the design width below 1080 so card faces and controls avoid excessive
        // letterboxing while staying strictly clear inside stage_rect.
        let docked_1080 = Desk::new(Vec2::new(800., 720.));
        assert!(
            docked_1080.width < 1080.,
            "docked 800x720 stage should compact extra desk width below 1080, got {}",
            docked_1080.width
        );
        assert!(
            docked_1080.layout.scale >= 0.83,
            "docked 800x720 stage should preserve legible scale >= 0.83, got {}",
            docked_1080.layout.scale
        );
        assert!(
            docked_1080.face(0).width() >= 164.,
            "docked 800x720 card faces should remain >= 164 px wide, got {}",
            docked_1080.face(0).width()
        );

        // Verify all four Press Box stage sizes (1080x720 closed/open, 3756x2074 closed/open).
        for (label, stage_size) in [
            ("1080x720 closed", Vec2::new(1080., 682.)),
            ("1080x720 open", Vec2::new(800., 720.)),
            ("3756x2074 closed", Vec2::new(3756., 2020.)),
            ("3756x2074 open", Vec2::new(3316., 2074.)),
        ] {
            let stage = Rect::from_corners(Vec2::ZERO, stage_size);
            let desk = Desk::new(stage_size);
            let header = desk.header().rect(0., 0., desk.header().design.x, 96.);
            let stadium = desk.stadium();
            let ribbon = desk.score_ribbon();
            let (prev_layout, prev_top, prev_w) = desk.previous_pair();
            let prev_rect = prev_layout.rect(18., prev_top, prev_w, 153.);
            let hand_panel =
                desk.layout
                    .rect(desk.hand_left - 12., 75., desk.hand_width + 23., 557.);
            let help_rect = desk.layout.rect(
                desk.hand_left,
                CARD_TOP + desk.face_height + 13.,
                desk.hand_width,
                2. * card_help::COMPACT_ROW_HEIGHT,
            );
            let footer = desk
                .layout
                .rect(0., FOOTER_TOP, desk.width, 720. - FOOTER_TOP);
            let pinch_btn = desk.layout.rect(desk.width - 423., 656., 170., 45.);
            let commit_btn = desk.layout.rect(desk.width - 239., 656., 217., 45.);

            assert!(rect_inside(header, stage), "{label}: header outside stage");
            assert!(
                rect_inside(stadium, stage),
                "{label}: stadium outside stage"
            );
            assert!(
                rect_inside(ribbon, stage),
                "{label}: score_ribbon outside stage"
            );
            assert!(
                rects_disjoint(stadium, ribbon),
                "{label}: score_ribbon overlaps stadium"
            );
            assert!(
                rects_disjoint(ribbon, prev_rect),
                "{label}: score_ribbon overlaps previous_pair"
            );
            assert!(
                rects_disjoint(ribbon, hand_panel),
                "{label}: score_ribbon overlaps hand_panel"
            );
            assert!(
                rects_disjoint(ribbon, footer),
                "{label}: score_ribbon overlaps footer"
            );
            assert!(
                rect_inside(prev_rect, stage),
                "{label}: previous_pair outside stage"
            );
            assert!(
                rect_inside(hand_panel, stage),
                "{label}: hand_panel outside stage"
            );
            assert!(
                rect_inside(help_rect, hand_panel),
                "{label}: help_rect outside hand_panel"
            );
            assert!(rect_inside(footer, stage), "{label}: footer outside stage");
            assert!(
                rect_inside(pinch_btn, stage),
                "{label}: pinch_btn outside stage"
            );
            assert!(
                rect_inside(commit_btn, stage),
                "{label}: commit_btn outside stage"
            );
            assert!(
                rects_disjoint(header, hand_panel),
                "{label}: header overlaps hand_panel"
            );
            assert!(
                rects_disjoint(prev_rect, hand_panel),
                "{label}: previous_pair overlaps hand_panel"
            );
            assert!(
                rects_disjoint(prev_rect, footer),
                "{label}: previous_pair overlaps footer"
            );
            assert!(
                rects_disjoint(pinch_btn, commit_btn),
                "{label}: pinch_btn overlaps commit_btn"
            );
            for slot in 0..3 {
                let face = desk.face(slot);
                assert!(
                    rect_inside(face, hand_panel),
                    "{label}: face {slot} outside hand_panel"
                );
                assert!(
                    rects_disjoint(face, help_rect),
                    "{label}: face {slot} overlaps help_rect"
                );
                if slot > 0 {
                    assert!(
                        rects_disjoint(desk.face(slot - 1), face),
                        "{label}: face {slot} overlaps previous face"
                    );
                }
            }
        }
    }
}
