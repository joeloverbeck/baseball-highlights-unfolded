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
    RunnerAdvance, Seat,
};
use bevy::{picking::prelude::Pickable, prelude::*};
use serde_json::{Value, json};
use unfolded_tabletop::seat::Name;

const CARD_LEFT: [f32; 2] = [61., 897.];
const CARD_TOP: f32 = 806.;
const CARD_WIDTH: f32 = 154.;
const CARD_HEIGHT: f32 = 214.;
const FRAME: Color = Color::srgb_u8(81, 107, 101);
const FOCUS: Color = Color::srgb_u8(255, 242, 205);
const FACE_KEYS: [&str; 2] = ["inspect-glove-batter", "inspect-glove-defender"];
const HELP_KEYS: [&str; 2] = ["glove-batter-help", "glove-defender-help"];

fn revealed_pair(view: &Observation, game: &FieldView) -> Option<[Card; 2]> {
    game.extra_pair.or_else(|| {
        view.extra_commitments?;
        view.events.iter().rev().find_map(|event| match *event {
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
    let Some(reveal) = events
        .iter()
        .rposition(|event| matches!(event, Event::ExtraPairRevealed { .. }))
    else {
        return String::new();
    };
    let mut hits = 0;
    let mut walks = 0;
    let mut runs = 0;
    let mut last_result = None;
    let mut cancelled = None;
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
            Event::GloveCancelled { threat, .. } if threat.target.card == card => {
                cancelled = Some(threat.hit.label());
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
    match (hits, walks, last_result, cancelled) {
        (1, 0, Some(result), _) | (0, 1, Some(result), _) => format!("{result}, {scoring}"),
        (0, 0, _, Some(hit)) => format!("{hit} cancelled"),
        (0, 0, _, _) => "No surviving threats".into(),
        (_, 0, _, _) => format!("{hits} hits, {scoring}"),
        (0, _, _, _) => format!("{walks} walks, {scoring}"),
        _ => {
            let hit_word = if hits == 1 { "hit" } else { "hits" };
            let walk_word = if walks == 1 { "walk" } else { "walks" };
            format!("{hits} {hit_word}, {walks} {walk_word}, {scoring}")
        }
    }
}

fn draw_previous_pair(
    root: &mut ChildSpawnerCommands,
    desk: &extra::Desk,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    draw: Option<&PendingDraw>,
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
    let public_events = &view.events[..draw.map_or(view.events.len(), |draw| draw.history_len)];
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
            if reveal && let Some(player) = player {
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

pub(super) fn draw_faces(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    draw: Option<&PendingDraw>,
) {
    if layout.extra {
        draw_previous_pair(
            root,
            &extra::Desk::new(layout.size),
            view,
            game,
            prints,
            draw,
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
            ..layout.place(39., 786., 1034., 254.)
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
        root.spawn((layout.place(39., 756., 501., 30.), Pickable::IGNORE))
            .with_children(|row| text(row, title, 23. * s, GOLD));
    }
    root.spawn((
        layout.place(555., 809., 2., 208.),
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
        let heading_top = 870.;
        let justify = if side == 0 {
            Justify::Left
        } else {
            Justify::Right
        };
        root.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(3. * s),
                ..layout.place([239., 563.][side], heading_top, 312., 1020. - heading_top)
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

pub(super) fn draw_outcomes(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    targets: &[GlovePreview],
    selected: Option<Target>,
) {
    let s = layout.scale;
    let gap = 12.;
    let width = (772. + gap) / targets.len() as f32 - gap;
    let (panel_height, action_top) = if game.extra_pair.is_some() {
        (415., 780.)
    } else if view.game_one_end == Some(GameOneEnd::VisitorSave) {
        (338., 696.)
    } else {
        (247., 608.)
    };
    for (slot, preview) in targets.iter().enumerate() {
        let hit_box = preview.target;
        let target = Target::new(view, Source::GloveBox(hit_box));
        let chosen = selected == Some(target);
        let left = 1120. + slot as f32 * (width + gap);
        let hit = preview.cancelled.label().to_lowercase();
        let batter = Player::describe(hit_box.card).map_or("Batter", |player| player.name);
        let repeated = targets
            .iter()
            .any(|other| other.target != hit_box && other.cancelled == preview.cancelled);
        let caption = if repeated {
            format!("{} / Box {}", preview.cancelled.label(), hit_box.number)
        } else {
            format!("Cancel {hit}")
        };
        let surviving = preview
            .surviving
            .iter()
            .map(|threat| threat.hit.label().to_lowercase())
            .collect::<Vec<_>>()
            .join(" then ");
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
        let label = format!(
            "Preview canceling {batter}'s {hit}, box {}. {remains}. {} {score}. {}.",
            hit_box.number,
            movements.join(" "),
            bases.join("; "),
        );
        let outcome = controls::button(
            root,
            Name::Component(format!("glove-hit-box-{}", hit_box.number)),
            label,
            Input::Inspect(Selection::Glove(target)),
            PAPER,
            Node {
                padding: UiRect::axes(px(15. * s), px(12. * s)),
                border: UiRect::all(px(3. * s)),
                flex_direction: FlexDirection::Column,
                row_gap: px(5. * s),
                ..layout.place(left, 347., width, panel_height)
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
                choice
                    .spawn((
                        Node {
                            align_items: AlignItems::Center,
                            column_gap: px(7. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|header| {
                        text(header, "Cancel", 25. * s, INK);
                        super::hit_chip(header, preview.cancelled, 24. * s, INK);
                        if repeated {
                            text(header, format!("Box {}", hit_box.number), 23. * s, INK);
                        }
                    });
                choice
                    .spawn((
                        Node {
                            align_items: AlignItems::Center,
                            flex_wrap: FlexWrap::Wrap,
                            column_gap: px(6. * s),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ))
                    .with_children(|survives| {
                        text(survives, "Survives:", 21. * s, INK);
                        for (i, threat) in preview.surviving.iter().enumerate() {
                            if i > 0 {
                                text(survives, "then", 19. * s, INK);
                            }
                            super::hit_chip(survives, threat.hit, 20. * s, INK);
                        }
                    });
                for change in movements {
                    text(choice, change, 20. * s, INK);
                }
                text(choice, score, 23. * s, INK);
                for base in bases {
                    text(choice, base, 19. * s, INK);
                }
            });
        if chosen {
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
                    ..layout.place(left, action_top, width, 47.)
                },
            );
            root.commands()
                .entity(action)
                .insert((
                    Region {
                        target: Target::new(view, Source::UseGlove),
                        part: Part::Action,
                    },
                    Outline::new(px(4. * s), px(2. * s), Color::NONE),
                ))
                .with_children(|action| {
                    let label = if repeated {
                        format!("Use Glove / Box {}", hit_box.number)
                    } else {
                        format!("Use Glove / {caption}")
                    };
                    text(action, label, 23. * s, DARK)
                });
        }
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
    use baseball_highlights_unfolded::{HitBox, Runner, RunnerSpeed, Threat};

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
                draw_faces(root, layout, &view, field_view, &prints, None);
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
                draw_previous_pair(root, &desk, &view, field_view, &prints, None);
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
}
