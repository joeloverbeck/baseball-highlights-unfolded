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
    revenue, shuffle,
};
use baseball_highlights_unfolded::{
    Action, Card, Decision, Diamond, Event, FieldView, GameOneEnd, Observation, OnDeckDestination,
    Player, ResponseSource, Seat,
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
    pub(super) opening: bool,
    extra: bool,
}

impl Layout {
    pub(super) fn new(size: Vec2, opening: bool) -> Self {
        let design = if opening { OPENING_DESIGN } else { DESIGN };
        Self {
            opening,
            ..Self::fit(size, design)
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
        Self {
            extra: !opening && view.extra_commitments.is_some(),
            ..Self::new(size, opening)
        }
    }

    pub(super) fn resized(self, size: Vec2) -> Self {
        Self {
            extra: self.extra,
            ..Self::new(size, self.opening)
        }
    }

    pub(super) fn stadium(self) -> Rect {
        if self.extra {
            extra::Desk::new(self.size).stadium()
        } else if self.opening {
            self.rect(19., 108., 290., 168.)
        } else {
            self.rect(39., 155., 1034., 603.)
        }
    }

    fn rect(self, x: f32, y: f32, width: f32, height: f32) -> Rect {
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

fn recent_plays_before(view: &Observation, limit: usize) -> Vec<String> {
    let displayed_threat = view
        .field
        .as_ref()
        .filter(|field| field.glove_pending)
        .and_then(|field| field.threatened.first())
        .map(|threat| threat.target.card);
    let mut recent = Vec::new();
    let mut previous = None;
    let events = &view.events[..limit];
    let start = events
        .iter()
        .rposition(|event| matches!(event, Event::GameStarted { .. }))
        .map_or(0, |index| index + 1);
    for &event in &events[start..] {
        match event {
            Event::ThreatsPlaced { seat, card, count }
                if count > 0 && Some(card) != displayed_threat =>
            {
                if let Some(player) = Player::describe(card) {
                    let threats = hits(player.threatened_hits.iter().copied());
                    if previous == Some(Event::CardPlayed { seat, card })
                        && let Some(last) = recent.last_mut()
                        && let Some(play) = play_text(seat, card)
                    {
                        *last = format!("{play}, threatening {threats}.");
                    } else {
                        recent.push(format!("{} now threatens {threats}.", player.name));
                    }
                }
            }
            Event::GloveCancelled {
                seat,
                threat,
                chosen: false,
            } => {
                if let Some(Event::CardPlayed { seat: actor, card }) = previous
                    && actor == seat
                    && let Some(last) = recent.last_mut()
                    && let Some(play) = play_text(seat, card)
                    && let Some(batter) = Player::describe(threat.target.card)
                {
                    *last = format!(
                        "{play} and canceled {}'s {} with Glove.",
                        batter.name,
                        threat.hit.label().to_lowercase()
                    );
                } else if let Some(line) = field_event(event) {
                    recent.push(line);
                }
            }
            _ => {
                if let Some(line) = field_event(event) {
                    recent.push(line);
                }
            }
        }
        previous = Some(event);
    }
    let start = recent.len().saturating_sub(4);
    recent.into_iter().skip(start).collect()
}

fn game_header(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
) {
    let s = layout.scale;
    let title = match view.standing {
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
                        let runs = game.diamonds[index(team)].score;
                        let host = team == game.home;
                        text(
                            scores,
                            format!("{}  {runs}", team.abbreviation()),
                            38. * s,
                            CREAM,
                        );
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
        if let Some(standing) = view.standing {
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

fn ballpark(root: &mut ChildSpawnerCommands, layout: Layout, game: &FieldView) {
    if layout.extra {
        extra::Desk::new(layout.size).ballpark_title(root, game.home);
        return;
    }
    root.spawn((layout.place(39., 109., 1034., 43.), Pickable::IGNORE))
        .with_children(|title| {
            text(
                title,
                format!("{} ballpark", club_name(game.home)),
                33. * layout.scale,
                CREAM,
            );
        });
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
            GameOneEnd::Decided { .. } => "Game one final".into(),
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
    game: &FieldView,
    winner: Seat,
    prints: &Prints,
) {
    let s = layout.scale;
    let standings = view.standing.expect("game one has a series standing");
    for (index, seat) in [Seat::SanFrancisco, Seat::NewYork].into_iter().enumerate() {
        let score = game.diamonds[index].score;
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
    let outcome = format!("{} wins game one.", club_name(winner));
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
            let waiting = view
                .acting_manager
                .expect("another manager can finish cleanup");
            let label = if waiting == winner && view.rosters[index(waiting)].on_deck_count == 0 {
                format!("Waiting for {} to open the Buy Round", club_name(waiting))
            } else {
                format!("Waiting for {} to place On Deck", club_name(waiting))
            };
            root.spawn((layout.place(1130., 892., 744., 64.), Pickable::IGNORE))
                .with_children(|row| text(row, label, 22. * s, FIELD_LABEL));
        }
    }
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

fn adjacent(
    root: &mut ChildSpawnerCommands,
    layout: Layout,
    view: &Observation,
    game: &FieldView,
    prints: &Prints,
    ui: &Interface,
    draw: Option<&shuffle::PendingDraw>,
) {
    let s = layout.scale;
    if layout.extra && ui.pinch_card.is_none() {
        extra::draw(root, layout, view, game, prints, ui);
        return;
    }
    let recent = match draw {
        Some(draw) => recent_plays_before(view, draw.history_len),
        None => recent_plays(view),
    };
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
    root.spawn((
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(3. * s),
            ..layout.place(1130., 147., 744., 113.)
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
            } else {
                prompt(view, game)
            },
            34. * s,
            CREAM,
        );
        if ui.pinch_card.is_some()
            || game.glove_pending
            || game.runner_choice.is_some()
            || view.game_one_end == Some(GameOneEnd::VisitorSave)
        {
            if draw.is_none()
                && let Some(threat) = threat_summary(game)
            {
                text(heading, threat, 22. * s, FIELD_LABEL);
            } else if draw.is_none() && view.game_one_end == Some(GameOneEnd::VisitorSave) {
                text(
                    heading,
                    "Home has no threatened hits.",
                    22. * s,
                    FIELD_LABEL,
                );
            }
        } else if matches!(view.decision, Some(Decision::PlayCard { .. })) {
            if let Some(line) = recent.last() {
                text(heading, line.as_str(), 19. * s, FIELD_LABEL);
            }
        }
    });
    if let Some(effect) = game.runner_choice {
        runner_targets::draw(root, layout, view, game, effect, prints, ui);
    } else if view.game_one_end.is_some() || game.extra_pair.is_some() {
        opening::nav(root, layout, view);
    }
    match &view.decision {
        Some(Decision::PlayCard { hand, .. }) => {
            if let Some(target) = ui.pinch_card {
                opening::nav(root, layout, view);
                pinch_hit::draw(root, layout, view, prints, target);
            } else {
                hand::draw(root, layout, view, hand, prints);
            }
        }
        Some(Decision::Glove { targets }) => {
            glove::draw_outcomes(root, layout, view, game, targets, ui.glove_target);
        }
        Some(Decision::VisitorSave { sources }) => {
            pinch_hit::draw_save(root, layout, view, prints, *sources);
        }
        _ => {}
    }
    if let Some(GameOneEnd::Decided { winner }) = view.game_one_end {
        final_scorebook(root, layout, view, game, winner, prints);
    }
    if game.runner_choice.is_none()
        && !matches!(view.decision, Some(Decision::PlayCard { .. }))
        && !matches!(view.decision, Some(Decision::VisitorSave { .. }))
        && !matches!(view.game_one_end, Some(GameOneEnd::Decided { .. }))
        && !recent.is_empty()
    {
        let top = if matches!(view.decision, Some(Decision::Glove { .. })) {
            if game.extra_pair.is_some() {
                849.
            } else if view.game_one_end == Some(GameOneEnd::VisitorSave) {
                765.
            } else {
                738.
            }
        } else if view.game_one_end == Some(GameOneEnd::VisitorSave) {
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
                text(history, entry, 21. * s, CREAM);
            }
        });
    }
    if let Some(error) = ui.error.as_deref() {
        root.spawn((layout.place(1130., 1000., 744., 35.), Pickable::IGNORE))
            .with_children(|status| text(status, error, 19. * s, GOLD));
    }
}

pub fn draw(
    commands: &mut Commands,
    layout: Layout,
    view: &Observation,
    field: &FieldView,
    prints: &Prints,
    ui: &Interface,
    playback: Option<&shuffle::Playback>,
) {
    commands
        .spawn((
            Board {
                revision: view.revision,
            },
            layout,
            Node {
                width: percent(100.),
                height: percent(100.),
                ..default()
            },
            Pickable::IGNORE,
        ))
        .with_children(|root| {
            if layout.opening {
                if ui.selection == Some(Selection::BuyRow) {
                    area(root, Vec2::ZERO, layout.size, opening::BACKGROUND);
                } else {
                    surround_stadium(root, layout, opening::BACKGROUND);
                }
                opening::draw(root, layout, view, field, prints, ui);
            } else {
                surround_stadium(root, layout, BACKGROUND);
                let draw = playback.and_then(shuffle::Playback::pending_draw);
                let visible_field = draw.map_or(field, |draw| &draw.field);
                let header = if layout.extra {
                    extra::Desk::new(layout.size).header()
                } else {
                    layout
                };
                game_header(root, header, view, visible_field, prints);
                ballpark(root, layout, field);
                glove::draw_faces(root, layout, view, field, prints, draw);
                adjacent(root, layout, view, field, prints, ui, draw);
            }
            if let Some(title) = playback.and_then(shuffle::Playback::title) {
                shuffle_status(root, layout, title);
            }
        });
}

fn shuffle_status(root: &mut ChildSpawnerCommands, layout: Layout, title: &str) {
    let s = layout.scale;
    let (status, button, font) = if layout.extra {
        extra::Desk::new(layout.size).shuffle_controls()
    } else if layout.opening {
        (
            layout.place(19., 427., 290., 33.),
            layout.place(19., 661., 171., 42.),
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
