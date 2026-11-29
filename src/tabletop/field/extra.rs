use super::{DIVIDER, Layout, club_name, hand, index, opening, pinch_hit, prompt};
use crate::tabletop::{
    Prints,
    card_focus::{Source, Target},
    card_help,
    controls::{CREAM, DARK, FIELD_LABEL, GOLD, INK, Input, Interface, PAPER, picture, text},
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
        let width = (size.x / size.y * 720.).clamp(1080., 1280.);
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

    pub(super) fn ballpark_title(&self, root: &mut ChildSpawnerCommands, home: Seat) {
        line(
            root,
            self.layout.place(FIELD_LEFT, 100., self.field_width, 25.),
            format!("{} ballpark", club_name(home)),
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

    pub(super) fn previous_pair(&self) -> (Layout, f32, f32) {
        (
            self.layout,
            FIELD_TOP + self.field_height().round() + 17.,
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
