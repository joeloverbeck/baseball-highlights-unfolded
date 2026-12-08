//! Shared headless playback test helpers and deterministic seed-61 Game 1 setups
//! used across `play_motion`, `score_ribbon_regulation_tests`,
//! `score_ribbon_settlement_tests`, and `press_box` tests.
use super::{
    card_focus, controls, field,
    pins::{self, PinScenes, Pins},
    play_motion::{self, Playback},
    press_box::PressBoxUi,
    score_ribbon::{self, HeaderRuns, RibbonRoot, RibbonText, seat_index},
    shuffle, stage,
    test_support::tabletop,
};
use baseball_highlights_unfolded::{Action, Card, CardId, Decision, Game, ResponseSource, Seat};
use bevy::{a11y::ActionRequest, picking::hover::HoverMap, prelude::*, window::PrimaryWindow};
use std::{path::Path, time::Duration};

pub(super) fn all_card_ids() -> impl Iterator<Item = CardId> {
    (1_u8..=120).map(|serial| {
        let prefix = if serial <= 60 { "ST" } else { "FA" };
        format!("{prefix}-{serial:03}").parse().unwrap()
    })
}

pub(super) fn held_card(game: &Game, seat: Seat, serial: u8) -> Card {
    game.observe(seat).rosters[seat_index(seat)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap()
}

pub(super) fn submit_play(game: &mut Game, seat: Seat, serial: u8, source: Option<ResponseSource>) {
    let view = game.observe(seat);
    let card = held_card(game, seat, serial);
    let action = match source {
        None => Action::PlayCard { card },
        Some(source) => Action::PinchHit { card, source },
    };
    game.submit(view.submission(action)).unwrap();
}

/// Headless playback app running `play_motion`, UI draw, stage, and `score_ribbon::sync`
/// without `shuffle::Playback` deferral.
pub(super) fn setup_motion_app(game: Game, seat: Seat) -> App {
    let playback = Playback::new(&game, seat);
    let (mut app, _) = tabletop(game, seat, all_card_ids());
    app.insert_resource(playback)
        .insert_resource(Pins::Ready(PinScenes::dummy()))
        .init_resource::<ButtonInput<KeyCode>>()
        .add_message::<ActionRequest>()
        .add_systems(
            Update,
            (
                play_motion::advance,
                controls::draw,
                stage::draw,
                play_motion::draw,
                play_motion::animate,
                play_motion::status,
                score_ribbon::sync,
                card_focus::interact,
                pins::present_ticket,
            )
                .chain(),
        );
    app.update();
    app
}

/// Headless desktop app running the full combined tabletop schedule (including
/// `controls::refresh`, `shuffle::advance`, `play_motion::advance`, `score_ribbon::sync`,
/// hover/focus presenters, and optional explicit window size).
pub(super) fn setup_desktop_app(game: Game, seat: Seat, size: Option<Vec2>) -> App {
    let playback = Playback::new(&game, seat);
    let shuffle_pb = shuffle::Playback::new(&game, seat);
    let (mut app, _) = tabletop(game, seat, all_card_ids());
    app.insert_resource(playback)
        .insert_resource(shuffle_pb)
        .insert_resource(Pins::Ready(PinScenes::dummy()))
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<HoverMap>()
        .init_resource::<PressBoxUi>()
        .insert_resource(stage::field_orbit())
        .add_message::<ActionRequest>()
        .add_systems(
            Update,
            (
                controls::refresh,
                shuffle::advance,
                play_motion::advance,
                controls::draw,
                stage::draw,
                play_motion::draw,
                play_motion::animate,
                play_motion::status,
                score_ribbon::sync,
                card_focus::interact,
                field::hand::present,
                field::glove::present,
                pins::present_ticket,
            )
                .chain(),
        );
    if let Some(size) = size {
        app.world_mut()
            .query_filtered::<&mut Window, With<PrimaryWindow>>()
            .single_mut(app.world_mut())
            .unwrap()
            .resolution
            .set(size.x, size.y);
    }
    app.update();
    app
}

pub(super) fn step_app(app: &mut App, secs: f32) {
    app.world_mut()
        .resource_mut::<Time>()
        .advance_by(Duration::from_secs_f32(secs));
    app.update();
}

pub(super) fn header_scores(app: &mut App) -> [String; 2] {
    let mut out = [String::new(), String::new()];
    for (HeaderRuns(team), text) in app
        .world_mut()
        .query::<(&HeaderRuns, &Text)>()
        .iter(app.world())
    {
        out[seat_index(*team)] = text.0.clone();
    }
    out
}

pub(super) fn ribbon_state(app: &mut App) -> (Visibility, String, String, String, Color, Color) {
    let vis = *app
        .world_mut()
        .query_filtered::<&Visibility, With<RibbonRoot>>()
        .single(app.world())
        .expect("RibbonRoot must exist on match field");
    let mut sf = String::new();
    let mut ny = String::new();
    let mut tally = String::new();
    let mut sf_color = Color::NONE;
    let mut ny_color = Color::NONE;
    for (slot, text, color) in app
        .world_mut()
        .query::<(&RibbonText, &Text, &TextColor)>()
        .iter(app.world())
    {
        match slot {
            RibbonText::SfRuns => {
                sf = text.0.clone();
                sf_color = color.0;
            }
            RibbonText::NyRuns => {
                ny = text.0.clone();
                ny_color = color.0;
            }
            RibbonText::Tally => tally = text.0.clone(),
            _ => {}
        }
    }
    (vis, sf, tally, ny, sf_color, ny_color)
}

pub(super) fn ribbon_snapshot(app: &mut App) -> (Visibility, String, String, String) {
    let (vis, sf, tally, ny, _, _) = ribbon_state(app);
    (vis, sf, tally, ny)
}

pub(super) fn all_ui_texts(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&Text>()
        .iter(app.world())
        .map(|t| t.0.clone())
        .collect()
}

fn auto_resolve_regulation_followups(game: &mut Game, seat: Seat) {
    let view = game.observe(seat);
    let action = match &view.decision {
        Some(Decision::Glove { targets }) => Action::CancelHit {
            target: targets[0].target,
        },
        Some(Decision::RemoveRunners { .. }) => Action::RemoveRunners { bases: [false; 3] },
        _ => return,
    };
    game.submit(view.submission(action)).unwrap();
}

/// Real seed-61 Game 1 regulation position where NY's ST-054 threatens two singles with runners
/// on base and SF plays ST-005 (Glove), yielding occupied threat shelves + `Decision::Glove`.
pub(super) fn seed_61_pending_regulation_glove(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let sf_reserve = held_card(&game, Seat::SanFrancisco, 11);
    game.submit(
        game.observe(Seat::SanFrancisco)
            .submission(Action::SetOnDeck { card: sf_reserve }),
    )
    .unwrap();
    let ny_reserve = held_card(&game, Seat::NewYork, 50);
    game.submit(
        game.observe(Seat::NewYork)
            .submission(Action::SetOnDeck { card: ny_reserve }),
    )
    .unwrap();
    for (sf, ny) in [(3, 52), (2, 47), (10, 54)] {
        for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
            submit_play(&mut game, seat, serial, None);
            auto_resolve_regulation_followups(&mut game, seat);
        }
    }
    submit_play(&mut game, Seat::SanFrancisco, 5, None);
    assert!(matches!(
        game.observe(Seat::SanFrancisco).decision,
        Some(Decision::Glove { ref targets }) if targets.len() == 2
    ));
    game
}

/// Play seed-61 Game 1 regulation through Visitor Save declined, entering Extra Innings.
pub(super) fn seed_61_extra_innings_start(path: &Path) -> Game {
    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let sf_reserve = held_card(&game, Seat::SanFrancisco, 11);
    game.submit(
        game.observe(Seat::SanFrancisco)
            .submission(Action::SetOnDeck { card: sf_reserve }),
    )
    .unwrap();
    game.submit(game.observe(Seat::NewYork).submission(Action::KeepSix))
        .unwrap();
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(Seat::SanFrancisco, sf), (Seat::NewYork, ny)] {
            submit_play(&mut game, seat, serial, None);
            auto_resolve_regulation_followups(&mut game, seat);
        }
    }
    game.submit(
        game.observe(Seat::SanFrancisco)
            .submission(Action::DeclineVisitorSave),
    )
    .unwrap();
    game
}

/// Play seed-61 Game 1 through the 2-2 -> 7-7 -> 10-10 extra-inning checkpoint.
pub(super) fn seed_61_extra_innings_10_10(path: &Path) -> Game {
    let mut game = seed_61_extra_innings_start(path);
    // Pair 1: SF ST-015, NY ST-059 (lineup PH) -> NY removes runner on 2B.
    submit_play(&mut game, Seat::SanFrancisco, 15, None);
    submit_play(&mut game, Seat::NewYork, 59, Some(ResponseSource::Lineup));
    game.submit(
        game.observe(Seat::NewYork)
            .submission(Action::RemoveRunners {
                bases: [false, true, false],
            }),
    )
    .unwrap();
    // Pairs through 7-7 refill.
    for (sf, ny) in [(9, 57), (13, 51), (8, 55), (14, 49), (1, 58)] {
        submit_play(
            &mut game,
            Seat::SanFrancisco,
            sf,
            (sf == 14).then_some(ResponseSource::Lineup),
        );
        submit_play(
            &mut game,
            Seat::NewYork,
            ny,
            (ny == 58).then_some(ResponseSource::Lineup),
        );
    }
    // Pair to 10-10 checkpoint.
    submit_play(
        &mut game,
        Seat::SanFrancisco,
        6,
        Some(ResponseSource::OnDeck),
    );
    submit_play(&mut game, Seat::NewYork, 59, None);
    game
}

/// Reusable seed-61 Game 1 pre-reveal checkpoint at SF 13 - NY 13 (matching
/// `tools/src/game_one/late.rs` `Late::Finish` before `FINISH_PAIRS[6] = [ST-015, ST-058]`).
/// Both seats have legal extra-inning choices ready to seal and reveal the deciding pair.
pub(super) fn seed_61_deciding_extra_pair_checkpoint(path: &Path) -> Game {
    let mut game = seed_61_extra_innings_10_10(path);
    // Six finish pairs to reach SF 13 - NY 13 right before the deciding pair [ST-015, ST-058].
    for (sf, ny) in [(12, 58), (14, 60), (13, 49), (9, 57), (8, 46), (1, 60)] {
        submit_play(&mut game, Seat::SanFrancisco, sf, None);
        submit_play(&mut game, Seat::NewYork, ny, None);
    }
    let field = game.observe(Seat::SanFrancisco).field.unwrap();
    assert_eq!([field.diamonds[0].score, field.diamonds[1].score], [13, 13]);
    assert_eq!(
        game.observe(Seat::SanFrancisco).extra_commitments,
        Some([false, false])
    );
    game
}
