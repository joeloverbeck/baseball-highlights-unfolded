use baseball_highlights_unfolded::{
    Action, Card, Decision, Event, Game, GameOneEnd, Hit, Observation, PinchHitSource, Player,
    ResolutionKind, ResponseSource, RunnerAdvance, RunnerSpeed, Seat,
};
use std::path::Path;

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn submit(game: &mut Game, seat: Seat, action: Action) {
    game.submit(game.observe(seat).submission(action)).unwrap();
}

fn held_card(view: &Observation, seat: Seat, serial: u8) -> Card {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|card| card.identity.serial() == serial)
        .unwrap_or_else(|| panic!("seat {seat:?} did not hold serial {serial}"))
}

fn hand_cards(view: &Observation, seat: Seat) -> Vec<Card> {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .clone()
}

fn play_and_settle_choices(game: &mut Game, seat: Seat, card: Card) {
    submit(game, seat, Action::PlayCard { card });
    loop {
        let view = game.observe(seat);
        match &view.decision {
            Some(Decision::Glove { targets }) => {
                submit(
                    game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                );
            }
            Some(Decision::RemoveRunners { .. }) => {
                submit(game, seat, Action::RemoveRunners { bases: [false; 3] });
            }
            _ => break,
        }
    }
}

/// Plays Game 1 regulation, prioritizing highest-revenue cards in hand so both clubs
/// maximize Buy Round funds, then signs `sf_buy` and `ny_buy` and starts Game 2.
fn earned_game_two_max_revenue(
    path: &Path,
    seed: u64,
    sf_buy: Option<u8>,
    ny_buy: Option<u8>,
) -> Game {
    let mut game = Game::open_game_one(path, Some(seed)).unwrap();
    // Reserve a $0 card On Deck if held to draw a higher-revenue replacement.
    for seat in [SF, NY] {
        let view = game.observe(seat);
        let hand = hand_cards(&view, seat);
        if let Some(&zero_rev) = hand
            .iter()
            .find(|&&c| Player::describe(c).unwrap().revenue == 0)
        {
            submit(&mut game, seat, Action::SetOnDeck { card: zero_rev });
        } else {
            submit(&mut game, seat, Action::KeepSix);
        }
    }

    for _ in 0..12 {
        let seat = game
            .observe(SF)
            .acting_manager
            .expect("regulation has an acting manager");
        let view = game.observe(seat);
        let card = hand_cards(&view, seat)
            .into_iter()
            .max_by_key(|&c| Player::describe(c).unwrap().revenue)
            .unwrap();
        play_and_settle_choices(&mut game, seat, card);
    }

    let save_seat = game
        .observe(SF)
        .acting_manager
        .expect("visitor save pending");
    submit(&mut game, save_seat, Action::DeclineVisitorSave);

    // If tied after regulation, resolve extra pairs until decided.
    while game.observe(SF).extra_commitments.is_some() {
        for seat in [SF, NY] {
            let card = hand_cards(&game.observe(seat), seat)[0];
            submit(&mut game, seat, Action::PlayCard { card });
        }
        while let Some(seat) = game.observe(SF).acting_manager {
            let view = game.observe(seat);
            match &view.decision {
                Some(Decision::Glove { targets }) => submit(
                    &mut game,
                    seat,
                    Action::CancelHit {
                        target: targets[0].target,
                    },
                ),
                Some(Decision::RemoveRunners { .. }) => {
                    submit(&mut game, seat, Action::RemoveRunners { bases: [false; 3] });
                }
                _ => break,
            }
        }
    }

    // Place any unused On Deck cards into Dugout, then open Buy Round.
    for seat in [SF, NY] {
        if matches!(
            game.observe(seat).decision,
            Some(Decision::PlaceOnDeck { .. })
        ) {
            submit(
                &mut game,
                seat,
                Action::PlaceOnDeck {
                    destination: baseball_highlights_unfolded::OnDeckDestination::Dugout,
                },
            );
        }
    }
    let opener = game
        .observe(SF)
        .acting_manager
        .expect("winner opens Buy Round");
    submit(&mut game, opener, Action::OpenBuyRound);

    let chooser = game.observe(SF).acting_manager.expect("order chooser acts");
    submit(&mut game, chooser, Action::ChooseOrder { first: SF });

    for (seat, target) in [(SF, sf_buy), (NY, ny_buy)] {
        if let Some(serial) = target {
            let view = game.observe(seat);
            let offer = view
                .offers
                .iter()
                .flatten()
                .find(|offer| offer.player.card.identity.serial() == serial)
                .unwrap_or_else(|| panic!("FA-{serial:03} not in Buy Row for seed {seed}"));
            submit(
                &mut game,
                seat,
                Action::Sign {
                    slot: offer.slot,
                    card: offer.player.card,
                },
            );
            let pending = game.observe(seat);
            let Some(Decision::Demote { eligible }) = &pending.decision else {
                panic!("signing FA-{serial:03} must require a demotion");
            };
            submit(&mut game, seat, Action::Demote { card: eligible[0] });
        }
        submit(&mut game, seat, Action::Pass);
    }

    let starter = game
        .observe(SF)
        .acting_manager
        .expect("Game 2 Visitor starts Game 2");
    submit(&mut game, starter, Action::StartGame);
    game
}

#[test]
fn bought_leadoff_single_and_double_fire_only_on_clubs_first_play_and_not_later_or_on_save() {
    // Seed 186: Buy Row contains FA-116 Cy Pie ($8, Fast, PH, Leadoff Double, 1B)
    // and FA-074 Josh Lynn ($5, Fast, PH, Leadoff Single, no hit boxes).
    // Game 1 home = SF -> Game 2 home = NY, Visitor = SF.
    let dir = tempfile::tempdir().unwrap();

    // Branch 1: Visitor (SF) plays FA-074 Josh Lynn on its 1st play -> immediate Single (Fast on 1st), 0 threats.
    // Home (NY) plays FA-116 Cy Pie on its 1st play -> immediate Double (Fast on 2nd) + 1B threat.
    // On SF's 2nd play (without canceling), Cy Pie's surviving 1B scores Fast Cy Pie from 2nd!
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("leadoff-first-plays.json"),
            186,
            Some(74),
            Some(116),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let josh_lynn = held_card(&game.observe(SF), SF, 74);
        let cy_pie = held_card(&game.observe(NY), NY, 116);

        let before_sf = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: josh_lynn });
        let after_sf = game.observe(SF);
        let sf_added = &after_sf.events[before_sf..];
        assert!(
            sf_added.contains(&Event::ImmediateHit {
                seat: SF,
                card: josh_lynn,
                hit: Hit::Single,
                runs: 0,
            }),
            "Josh Lynn must trigger Leadoff Single on SF's 1st play: {sf_added:?}"
        );
        let field = after_sf.field.as_ref().unwrap();
        assert_eq!(
            field.diamonds[0].bases[0].map(|r| (r.card, r.speed)),
            Some((josh_lynn, RunnerSpeed::Fast))
        );
        assert!(field.threatened.is_empty());

        // Home's 1st play: NY plays FA-116 Cy Pie -> Leadoff Double fires on Home's 1st play too!
        let before_ny = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: cy_pie });
        let after_ny = game.observe(NY);
        let ny_added = &after_ny.events[before_ny..];
        assert!(
            ny_added.contains(&Event::ImmediateHit {
                seat: NY,
                card: cy_pie,
                hit: Hit::Double,
                runs: 0,
            }),
            "Cy Pie must trigger Leadoff Double on NY's 1st play: {ny_added:?}"
        );
        let field = after_ny.field.as_ref().unwrap();
        assert_eq!(field.diamonds[1].bases[0], None);
        assert_eq!(
            field.diamonds[1].bases[1].map(|r| (r.card, r.speed)),
            Some((cy_pie, RunnerSpeed::Fast))
        );
        assert_eq!(field.threatened.len(), 1);
        assert_eq!(field.threatened[0].hit, Hit::Single);
    }

    // Branch 2: Ineligible later play (2nd play for SF & NY) -> neither Leadoff fires!
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("leadoff-later-plays.json"),
            186,
            Some(74),
            Some(116),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let josh_lynn = held_card(&game.observe(SF), SF, 74);
        let cy_pie = held_card(&game.observe(NY), NY, 116);
        let sf_other = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| c != josh_lynn)
            .unwrap();
        let ny_other = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| c != cy_pie)
            .unwrap();

        play_and_settle_choices(&mut game, SF, sf_other);
        play_and_settle_choices(&mut game, NY, ny_other);

        // SF 2nd play: Josh Lynn must NOT fire Leadoff Single!
        let before_sf2 = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: josh_lynn });
        let sf2_added = &game.observe(SF).events[before_sf2..];
        assert!(
            !sf2_added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == josh_lynn)),
            "Josh Lynn must NOT trigger Leadoff on SF's 2nd play: {sf2_added:?}"
        );

        // NY 2nd play: Cy Pie must NOT fire Leadoff Double!
        let before_ny2 = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: cy_pie });
        let ny2_added = &game.observe(NY).events[before_ny2..];
        assert!(
            !ny2_added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == cy_pie)),
            "Cy Pie must NOT trigger Leadoff on NY's 2nd play: {ny2_added:?}"
        );
    }

    // Branch 3: Pinch Hit into Leadoff Double on 1st play triggers Leadoff; Visitor Save drops Leadoff Single!
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("leadoff-ph-and-save.json"),
            186,
            Some(74),
            Some(116),
        );
        // SF reserves Josh Lynn On Deck for Visitor Save; NY reserves Cy Pie On Deck for 1st-play PH!
        let josh_lynn = held_card(&game.observe(SF), SF, 74);
        let cy_pie = held_card(&game.observe(NY), NY, 116);
        submit(&mut game, SF, Action::SetOnDeck { card: josh_lynn });
        submit(&mut game, NY, Action::SetOnDeck { card: cy_pie });

        let sf_first = hand_cards(&game.observe(SF), SF)[0];
        play_and_settle_choices(&mut game, SF, sf_first);

        // NY Pinch Hits from On Deck on its 1st play -> brings in Cy Pie -> Leadoff Double MUST fire!
        let ny_ph = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("NY holds a PH card in Game 2 opening hand");
        let before_ph = game.observe(NY).events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let ph_added = &game.observe(NY).events[before_ph..];
        assert!(
            ph_added.contains(&Event::ImmediateHit {
                seat: NY,
                card: cy_pie,
                hit: Hit::Double,
                runs: 0,
            }),
            "Pinch-hitting into Cy Pie on Home's 1st play must trigger Leadoff Double: {ph_added:?}"
        );

        // Finish remaining 5 plays per club, then SF plays Josh Lynn from On Deck as Visitor Save.
        for _ in 0..10 {
            let seat = game.observe(SF).acting_manager.unwrap();
            let card = hand_cards(&game.observe(seat), seat)[0];
            play_and_settle_choices(&mut game, seat, card);
        }
        assert_eq!(game.observe(SF).game_one_end, Some(GameOneEnd::VisitorSave));
        let before_save = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );
        let save_added = &game.observe(SF).events[before_save..];
        assert!(save_added.contains(&Event::VisitorSavePlayed {
            seat: SF,
            card: josh_lynn,
            source: ResponseSource::OnDeck,
        }));
        assert!(
            !save_added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == josh_lynn)),
            "Visitor Save must drop Josh Lynn's offensive Leadoff Single: {save_added:?}"
        );
        assert!(
            !save_added
                .iter()
                .any(|e| matches!(e, Event::ThreatsPlaced { card, .. } if *card == josh_lynn)),
            "Visitor Save card must place zero threats"
        );
    }
}

/// Seed 61 through Game 1 extras -> Buy Round where SF signs FA-104 Speedo 42 ($6, Stolen Base)
/// and NY signs FA-096 Wiffle -> Start Game 2 (short-Lineup recycle for both clubs).
fn seed_61_speedo_game_two_opening(path: &Path) -> Game {
    use PinchHitSource::{Lineup, OnDeck};

    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let c11 = held_card(&game.observe(SF), SF, 11);
    submit(&mut game, SF, Action::SetOnDeck { card: c11 });
    submit(&mut game, NY, Action::KeepSix);
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            let card = held_card(&game.observe(seat), seat, serial);
            play_and_settle_choices(&mut game, seat, card);
        }
    }
    submit(&mut game, SF, Action::DeclineVisitorSave);

    let play_pair = |game: &mut Game,
                     (sf, sf_ph): (u8, Option<PinchHitSource>),
                     (ny, ny_ph): (u8, Option<PinchHitSource>)| {
        for (seat, serial, ph) in [(SF, sf, sf_ph), (NY, ny, ny_ph)] {
            let card = held_card(&game.observe(seat), seat, serial);
            let action = match ph {
                None => Action::PlayCard { card },
                Some(source) => Action::PinchHit { card, source },
            };
            submit(game, seat, action);
        }
    };
    play_pair(&mut game, (15, None), (59, Some(Lineup)));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [false, true, false],
        },
    );
    for (sf, ny) in [(9, 57), (13, 51), (8, 55)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }
    play_pair(&mut game, (14, Some(Lineup)), (49, None));
    play_pair(&mut game, (1, None), (58, Some(Lineup)));
    play_pair(&mut game, (6, Some(OnDeck)), (59, None));
    play_pair(&mut game, (12, None), (58, None));
    play_pair(&mut game, (14, None), (60, None));
    for (sf, ny) in [(13, 49), (9, 57), (8, 46), (1, 60), (15, 58)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }
    submit(&mut game, SF, Action::OpenBuyRound);
    submit(&mut game, SF, Action::ChooseOrder { first: SF });
    for (seat, expected_serial) in [(SF, 104u8), (NY, 96u8)] {
        let offer = game.observe(seat).offers[4].as_ref().unwrap().player.card;
        assert_eq!(offer.identity.serial(), expected_serial);
        submit(
            &mut game,
            seat,
            Action::Sign {
                slot: 5,
                card: offer,
            },
        );
        let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
            panic!("signing must require demotion");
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
    submit(&mut game, NY, Action::StartGame);
    game
}

#[test]
fn bought_stolen_base_scores_lead_runner_and_blocks_trailing_runner_behind_slow_blocker() {
    let dir = tempfile::tempdir().unwrap();

    // Branch 1: Slow runner on 2nd between two eligible Average runners on 3rd and 1st!
    // Seed 61: SF holds FA-104 Speedo 42 (Stolen Base), ST-007 (Slow 2B), ST-013 (Avg 1B),
    // ST-004 (Avg 1B), ST-003 (Avg 1B), ST-011 (Avg 1B); NY holds ST-051 (Walk).
    {
        let path = dir.path().join("stolen-base-blocker.json");
        let mut game = seed_61_speedo_game_two_opening(&path);
        // SF reserves ST-006 (Walk, no hits) On Deck to draw ST-003 / keep offensive hitters.
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let speedo = held_card(&game.observe(SF), SF, 104);
        let slow_2b = held_card(&game.observe(SF), SF, 7);
        let avg_first = held_card(&game.observe(SF), SF, 4);
        let avg_third = held_card(&game.observe(SF), SF, 3);
        let ny_walk = held_card(&game.observe(NY), NY, 51);
        let ny_non_cancel: Vec<Card> = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .filter(|&c| {
                let p = Player::describe(c).unwrap();
                c != ny_walk && p.immediate_action.is_empty()
            })
            .collect();

        // Turn 1: NY plays non-canceling card; SF plays ST-013 (Avg 1B, Glove cancels NY's threat).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[0]);
        play_and_settle_choices(&mut game, SF, avg_third);
        // Turn 2: NY plays non-canceling card -> SF ST-013 lands on 1st (Avg).
        // SF plays ST-007 (Slow 2B).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[1]);
        play_and_settle_choices(&mut game, SF, slow_2b);
        // Turn 3: NY plays non-canceling card -> ST-013 advances 1 -> 3 (Avg), ST-007 takes 2nd (Slow)!
        // SF plays ST-004 (Avg 1B).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[2]);
        play_and_settle_choices(&mut game, SF, avg_first);
        // Turn 4: NY plays ST-051 (Walk) -> ST-004 takes 1st via Walk without forcing 2nd or 3rd!
        // Bases for SF are now EXACTLY: 1st = Avg (ST-004), 2nd = Slow (ST-007), 3rd = Avg (ST-013)!
        play_and_settle_choices(&mut game, NY, ny_walk);

        let before = game.observe(SF);
        let sf_bases_before = before.field.as_ref().unwrap().diamonds[0].bases;
        assert_eq!(
            sf_bases_before.map(|r| r.map(|runner| (runner.card, runner.speed))),
            [
                Some((avg_first, RunnerSpeed::Average)),
                Some((slow_2b, RunnerSpeed::Slow)),
                Some((avg_third, RunnerSpeed::Average)),
            ],
            "setup must place [Avg on 1st, Slow on 2nd, Avg on 3rd]"
        );
        let score_before = before.field.as_ref().unwrap().diamonds[0].score;
        let events_before = before.events.len();
        let res_before = before.field.as_ref().unwrap().resolutions.len();

        // SF plays bought FA-104 Speedo 42 -> Stolen Base fires!
        submit(&mut game, SF, Action::PlayCard { card: speedo });

        let after = game.observe(SF);
        let field = after.field.as_ref().unwrap();
        let added = &after.events[events_before..];
        assert!(
            added.contains(&Event::StolenBase {
                seat: SF,
                card: speedo,
                advanced: 1,
                runs: 1,
            }),
            "Stolen Base must emit event with 1 runner advanced and 1 run scored: {added:?}"
        );
        // Lead eligible runner on 3rd scored; Slow runner stayed on 2nd; trailing eligible runner stayed blocked on 1st!
        assert_eq!(field.diamonds[0].score, score_before + 1);
        assert_eq!(
            field.diamonds[0]
                .bases
                .map(|r| r.map(|runner| (runner.card, runner.speed))),
            [
                Some((avg_first, RunnerSpeed::Average)),
                Some((slow_2b, RunnerSpeed::Slow)),
                None,
            ],
            "3rd-base runner must score, Slow must remain on 2nd, and 1st-base runner must stay blocked on 1st"
        );
        // Exact PlayResolution recorded for animation without a batter hit route.
        let stolen_res = &field.resolutions[res_before];
        assert_eq!(stolen_res.seat, SF);
        assert_eq!(stolen_res.kind, ResolutionKind::StolenBase { card: speedo });
        assert_eq!(stolen_res.runs, 1);
        assert_eq!(
            stolen_res.advances,
            vec![RunnerAdvance {
                runner: sf_bases_before[2].unwrap(),
                from_base: Some(3),
                to_base: None,
            }]
        );
        // Normal hit boxes of Speedo 42 (Single + Double) still follow.
        assert_eq!(field.threatened.len(), 2);
        assert_eq!(field.threatened[0].hit, Hit::Single);
        assert_eq!(field.threatened[1].hit, Hit::Double);

        // Exact-replay reopen reproduces the Stolen Base resolution identically on both seats.
        let reopened = Game::open_game_one(&path, None).unwrap();
        assert_eq!(reopened.observe(SF), after);
        assert_eq!(reopened.observe(NY), game.observe(NY));
    }

    // Branch 2: Unblocked multi-runner advance (1st & 2nd -> 2nd & 3rd) via Pinch Hit into Stolen Base!
    {
        let path = dir.path().join("stolen-base-ph.json");
        let mut game = seed_61_speedo_game_two_opening(&path);
        let speedo = held_card(&game.observe(SF), SF, 104);
        submit(&mut game, SF, Action::SetOnDeck { card: speedo });
        submit(&mut game, NY, Action::KeepSix);

        let ny_non_cancel: Vec<Card> = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .filter(|&c| Player::describe(c).unwrap().immediate_action.is_empty())
            .collect();
        let avg_one = held_card(&game.observe(SF), SF, 3);
        let avg_two = held_card(&game.observe(SF), SF, 4);
        let sf_ph = held_card(&game.observe(SF), SF, 6);

        // Turn 1: NY non-cancel, SF ST-003 (Avg 1B).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[0]);
        play_and_settle_choices(&mut game, SF, avg_one);
        // Turn 2: NY non-cancel -> ST-003 lands on 1st; SF ST-004 (Avg 1B).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[1]);
        play_and_settle_choices(&mut game, SF, avg_two);
        // Turn 3: NY non-cancel -> ST-003 advances to 2nd, ST-004 lands on 1st ([Avg, Avg, None]).
        play_and_settle_choices(&mut game, NY, ny_non_cancel[2]);

        let before = game.observe(SF);
        assert_eq!(
            before.field.as_ref().unwrap().diamonds[0]
                .bases
                .map(|b| b.map(|r| (r.card, r.speed))),
            [
                Some((avg_two, RunnerSpeed::Average)),
                Some((avg_one, RunnerSpeed::Average)),
                None,
            ]
        );
        let before_ev = before.events.len();

        // SF Pinch Hits ST-006 from On Deck -> brings in bought FA-104 Speedo 42 -> both runners advance!
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let after = game.observe(SF);
        let added = &after.events[before_ev..];
        assert!(
            added.contains(&Event::StolenBase {
                seat: SF,
                card: speedo,
                advanced: 2,
                runs: 0,
            }),
            "Pinch-hitting into Speedo 42 must advance both unblocked eligible runners: {added:?}"
        );
        assert_eq!(
            after.field.as_ref().unwrap().diamonds[0]
                .bases
                .map(|b| b.map(|r| r.card)),
            [None, Some(avg_two), Some(avg_one)],
            "2nd-base runner moves to 3rd and 1st-base runner moves to 2nd"
        );
    }

    // Branch 3: Visitor Save with Stolen Base drops offensive Stolen Base completely!
    {
        // Seed 61 Game 2: NY is Visitor, SF is Home. Use Seed 53 where SF is Visitor:
        // Wait — in Seed 53, SF can ALSO buy FA-114 Mini Motor CX ($4) so SF (Visitor in Game 2)
        // reserves FA-114 On Deck and uses it as Visitor Save!
        let path = dir.path().join("stolen-base-save.json");
        let mut game = earned_game_two_max_revenue(&path, 53, Some(114), None);
        let mini_motor = held_card(&game.observe(SF), SF, 114);
        submit(&mut game, SF, Action::SetOnDeck { card: mini_motor });
        submit(&mut game, NY, Action::KeepSix);

        for _ in 0..12 {
            let seat = game.observe(SF).acting_manager.unwrap();
            let card = hand_cards(&game.observe(seat), seat)[0];
            play_and_settle_choices(&mut game, seat, card);
        }
        let before_save = game.observe(SF);
        assert_eq!(before_save.game_one_end, Some(GameOneEnd::VisitorSave));
        let sf_diamond_before = before_save.field.as_ref().unwrap().diamonds[0];
        let events_before = before_save.events.len();

        submit(
            &mut game,
            SF,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );
        let after = game.observe(SF);
        let added = &after.events[events_before..];
        assert!(added.contains(&Event::VisitorSavePlayed {
            seat: SF,
            card: mini_motor,
            source: ResponseSource::OnDeck,
        }));
        assert!(
            !added.iter().any(|e| matches!(e, Event::StolenBase { .. })),
            "Visitor Save must drop Stolen Base: {added:?}"
        );
        assert_eq!(
            after.field.as_ref().unwrap().diamonds[0],
            sf_diamond_before,
            "Visitor Save Stolen Base must not move Visitor's runners or score"
        );
    }
}

#[test]
fn bought_quick_eye_triple_fires_against_audited_cyborgs_and_ignores_non_cyborgs_and_save() {
    // Seed 33: Buy Row contains FA-099 Sonic Bat ($5, Robot, PH, Quick Eye Triple, 1B)
    // and FA-084 Dizzy Drysdale ($5, Cyborg, PH, Spit Ball, 2B).
    // Game 1 home = SF -> Game 2 home = NY, Visitor = SF.
    let dir = tempfile::tempdir().unwrap();

    // Branch 1: Eligible against bought audited Cyborg FA (FA-084 Dizzy Drysdale) -> immediate Triple fires!
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("quick-eye-cyborg.json"),
            33,
            Some(99),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let sonic_bat = held_card(&game.observe(SF), SF, 99);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        let sf_opener = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| c != sonic_bat)
            .unwrap();

        play_and_settle_choices(&mut game, SF, sf_opener);
        play_and_settle_choices(&mut game, NY, drysdale);

        let before = game.observe(SF);
        let events_before = before.events.len();
        submit(&mut game, SF, Action::PlayCard { card: sonic_bat });
        let after = game.observe(SF);
        let added = &after.events[events_before..];
        assert!(
            added.iter().any(|e| matches!(
                e,
                Event::ImmediateHit { seat: SF, card, hit: Hit::Triple, .. } if *card == sonic_bat
            )),
            "Sonic Bat must trigger Quick Eye Triple against audited Cyborg FA-084: {added:?}"
        );
        let field = after.field.as_ref().unwrap();
        assert_eq!(
            field.diamonds[0].bases[2].map(|r| (r.card, r.speed)),
            Some((sonic_bat, RunnerSpeed::Average)),
            "Sonic Bat (Average) must land on 3rd base from Quick Eye Triple"
        );
        // Normal printed Single threat still follows.
        assert_eq!(field.threatened.len(), 1);
        assert_eq!(field.threatened[0].hit, Hit::Single);
    }

    // Branch 2: Ineligible against opposing Natural and opposing Robot -> Quick Eye Triple does NOT fire!
    for (label, target_type) in [
        ("natural", baseball_highlights_unfolded::PlayerType::Natural),
        ("robot", baseball_highlights_unfolded::PlayerType::Robot),
    ] {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join(format!("quick-eye-{label}.json")),
            33,
            Some(99),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let sonic_bat = held_card(&game.observe(SF), SF, 99);
        let sf_opener = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| c != sonic_bat)
            .unwrap();
        let ny_target = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().player_type == target_type)
            .unwrap_or_else(|| panic!("NY held no {target_type:?} in seed 33 Game 2"));

        play_and_settle_choices(&mut game, SF, sf_opener);
        play_and_settle_choices(&mut game, NY, ny_target);

        let events_before = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: sonic_bat });
        let added = &game.observe(SF).events[events_before..];
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == sonic_bat)),
            "Sonic Bat must NOT fire Quick Eye against opposing {target_type:?}: {added:?}"
        );
    }

    // Branch 3: Pinch Hit into Sonic Bat against Cyborg fires Quick Eye Triple;
    // Visitor Save with Sonic Bat against Home's 6th-play Cyborg drops Quick Eye Triple!
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("quick-eye-ph.json"),
            33,
            Some(99),
            Some(84),
        );
        let sonic_bat = held_card(&game.observe(SF), SF, 99);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        submit(&mut game, SF, Action::SetOnDeck { card: sonic_bat });
        submit(&mut game, NY, Action::KeepSix);

        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF holds a PH card");
        let sf_opener = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| c != sf_ph)
            .unwrap();
        play_and_settle_choices(&mut game, SF, sf_opener);
        play_and_settle_choices(&mut game, NY, drysdale);

        let events_before = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let added = &game.observe(SF).events[events_before..];
        assert!(
            added.iter().any(|e| matches!(
                e,
                Event::ImmediateHit { seat: SF, card, hit: Hit::Triple, .. } if *card == sonic_bat
            )),
            "Pinch-hitting into Sonic Bat against Cyborg must fire Quick Eye Triple: {added:?}"
        );
    }

    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("quick-eye-save.json"),
            33,
            Some(99),
            Some(84),
        );
        let sonic_bat = held_card(&game.observe(SF), SF, 99);
        submit(&mut game, SF, Action::SetOnDeck { card: sonic_bat });
        submit(&mut game, NY, Action::KeepSix);

        // Hold NY's Cyborg FA-084 Dizzy Drysdale for Home's 6th play so Visitor Save faces a Cyborg!
        for turn in 0..12 {
            let seat = game.observe(SF).acting_manager.unwrap();
            let hand = hand_cards(&game.observe(seat), seat);
            let card = if seat == NY && turn < 11 {
                hand.iter()
                    .copied()
                    .find(|&c| c.identity.serial() != 84)
                    .unwrap_or(hand[0])
            } else if seat == NY {
                held_card(&game.observe(NY), NY, 84)
            } else {
                hand[0]
            };
            play_and_settle_choices(&mut game, seat, card);
        }
        assert_eq!(game.observe(SF).game_one_end, Some(GameOneEnd::VisitorSave));
        let sf_diamond_before = game.observe(SF).field.as_ref().unwrap().diamonds[0];
        let events_before = game.observe(SF).events.len();

        submit(
            &mut game,
            SF,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );
        let after = game.observe(SF);
        let added = &after.events[events_before..];
        assert!(added.contains(&Event::VisitorSavePlayed {
            seat: SF,
            card: sonic_bat,
            source: ResponseSource::OnDeck,
        }));
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == sonic_bat)),
            "Visitor Save must drop Sonic Bat's offensive Quick Eye Triple even against a Cyborg: {added:?}"
        );
        assert_eq!(after.field.as_ref().unwrap().diamonds[0], sf_diamond_before);
    }
}

/// Seed 61 through Game 1 extras, where SF buys `sf_buys` and NY buys `ny_buys` from the earned Buy Round,
/// then advances through `Action::StartGame` into Game 2 opening setup.
fn seed_61_custom_buy_game_two(path: &Path, sf_buys: &[u8], ny_buys: &[u8]) -> Game {
    use PinchHitSource::{Lineup, OnDeck};

    let mut game = Game::open_game_one(path, Some(61)).unwrap();
    let c11 = held_card(&game.observe(SF), SF, 11);
    submit(&mut game, SF, Action::SetOnDeck { card: c11 });
    submit(&mut game, NY, Action::KeepSix);
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            let card = held_card(&game.observe(seat), seat, serial);
            play_and_settle_choices(&mut game, seat, card);
        }
    }
    submit(&mut game, SF, Action::DeclineVisitorSave);

    let play_pair = |game: &mut Game,
                     (sf, sf_ph): (u8, Option<PinchHitSource>),
                     (ny, ny_ph): (u8, Option<PinchHitSource>)| {
        for (seat, serial, ph) in [(SF, sf, sf_ph), (NY, ny, ny_ph)] {
            let card = held_card(&game.observe(seat), seat, serial);
            let action = match ph {
                None => Action::PlayCard { card },
                Some(source) => Action::PinchHit { card, source },
            };
            submit(game, seat, action);
        }
    };
    play_pair(&mut game, (15, None), (59, Some(Lineup)));
    submit(
        &mut game,
        NY,
        Action::RemoveRunners {
            bases: [false, true, false],
        },
    );
    for (sf, ny) in [(9, 57), (13, 51), (8, 55)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }
    play_pair(&mut game, (14, Some(Lineup)), (49, None));
    play_pair(&mut game, (1, None), (58, Some(Lineup)));
    play_pair(&mut game, (6, Some(OnDeck)), (59, None));
    play_pair(&mut game, (12, None), (58, None));
    play_pair(&mut game, (14, None), (60, None));
    for (sf, ny) in [(13, 49), (9, 57), (8, 46), (1, 60), (15, 58)] {
        play_pair(&mut game, (sf, None), (ny, None));
    }
    submit(&mut game, SF, Action::OpenBuyRound);
    submit(&mut game, SF, Action::ChooseOrder { first: SF });
    for (seat, buys) in [(SF, sf_buys), (NY, ny_buys)] {
        for &serial in buys {
            let view = game.observe(seat);
            let offer = view
                .offers
                .iter()
                .flatten()
                .find(|offer| offer.player.card.identity.serial() == serial)
                .unwrap_or_else(|| panic!("FA-{serial:03} not in Buy Row for {seat:?}"));
            submit(
                &mut game,
                seat,
                Action::Sign {
                    slot: offer.slot,
                    card: offer.player.card,
                },
            );
            let Some(Decision::Demote { eligible }) = game.observe(seat).decision else {
                panic!("signing FA-{serial:03} must require demotion");
            };
            submit(
                &mut game,
                seat,
                Action::Demote {
                    card: *eligible.last().unwrap(),
                },
            );
        }
        submit(&mut game, seat, Action::Pass);
    }
    submit(&mut game, NY, Action::StartGame);
    game
}

#[test]
fn bought_defensive_cards_in_pinch_hit_and_sealed_extra_inning_pairs() {
    let dir = tempfile::tempdir().unwrap();

    // Part A: Pinch Hit into bought Curve (FA-092), Spit Ball (FA-084), and Knuckle Ball (FA-085)
    // during Game 2 regulation!
    // Seed 70: SF buys FA-092 Daisuke Darvish (Curve), NY buys FA-084 Dizzy Drysdale (Spit Ball).
    {
        let mut game = earned_game_two_max_revenue(
            &dir.path().join("ph-curve-spitball.json"),
            70,
            Some(92),
            Some(84),
        );
        let darvish = held_card(&game.observe(SF), SF, 92);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        submit(&mut game, SF, Action::SetOnDeck { card: darvish });
        submit(&mut game, NY, Action::SetOnDeck { card: drysdale });

        // NY (Visitor) plays a Robot with hits; SF (Home) Pinch Hits from On Deck into FA-092 Curve!
        let ny_robot = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| {
                let p = Player::describe(c).unwrap();
                p.player_type == baseball_highlights_unfolded::PlayerType::Robot
                    && !p.threatened_hits.is_empty()
            })
            .expect("NY holds a Robot with hits");
        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF holds a PH card");
        let ny_ph = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| c != ny_robot && Player::describe(c).unwrap().pinch_hitter)
            .expect("NY holds a PH card");

        play_and_settle_choices(&mut game, NY, ny_robot);
        let ev_curve = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let curve_added = &game.observe(SF).events[ev_curve..];
        assert!(
            curve_added.contains(&Event::CurveCancelled { seat: SF }),
            "PH into FA-092 Darvish must cancel Robot threats with Curve: {curve_added:?}"
        );
        assert!(
            !curve_added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: NY, .. })),
            "cancelled Robot hits must not resolve"
        );

        // Next turn: Darvish (Cyborg) threatens Single+Double; NY Pinch Hits from On Deck into FA-084 Spit Ball!
        let ev_spit = game.observe(NY).events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let spit_added = &game.observe(NY).events[ev_spit..];
        assert!(
            spit_added.contains(&Event::SpitBallCancelled { seat: NY }),
            "PH into FA-084 Drysdale must cancel Cyborg Darvish's threats with Spit Ball: {spit_added:?}"
        );
        assert!(
            !spit_added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: SF, .. })),
            "cancelled Cyborg hits must not resolve"
        );
    }

    // Pinch Hit into bought Knuckle Ball (FA-085 Hoyt Niekro) in seed 61!
    {
        let mut game =
            seed_61_custom_buy_game_two(&dir.path().join("ph-knuckleball.json"), &[85], &[96]);
        let niekro = held_card(&game.observe(SF), SF, 85);
        let wiffle = held_card(&game.observe(NY), NY, 96);
        submit(&mut game, SF, Action::SetOnDeck { card: niekro });
        submit(&mut game, NY, Action::KeepSix);

        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF holds a PH card");

        play_and_settle_choices(&mut game, NY, wiffle);
        let ev_kb = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let kb_added = &game.observe(SF).events[ev_kb..];
        assert!(
            kb_added.contains(&Event::KnuckleballApplied {
                seat: SF,
                cancelled: 3,
                reduced: 0,
            }),
            "PH into FA-085 Hoyt Niekro must cancel all 3 Wiffle singles: {kb_added:?}"
        );
    }

    // Part B: Real sealed extra-inning pair in Game 2 with bought defensive & offensive Free Agents!
    // Seed 61: SF signs FA-085 Hoyt Niekro ($5, Knuckle Ball, Cyborg, PH, Single);
    // NY signs FA-099 Sonic Bat ($5, Quick Eye Triple, Robot, PH, Single).
    // Both clubs reserve their bought Free Agents On Deck through a 2-2 regulation tie so both
    // draw PH-capable extra hands (SF [5, 14, 9], NY [47, 57, 46]) and commit their bought cards!
    {
        let path = dir.path().join("extra-pair-bought-defense.json");
        let mut game = seed_61_custom_buy_game_two(&path, &[85], &[99]);
        let niekro = held_card(&game.observe(SF), SF, 85);
        let sonic_bat = held_card(&game.observe(NY), NY, 99);

        submit(&mut game, SF, Action::SetOnDeck { card: niekro });
        submit(&mut game, NY, Action::SetOnDeck { card: sonic_bat });

        // Regulation sequence reaching an exact 2-2 tie with occupied bases on both diamonds:
        // 1: NY ST-059 (HR) vs SF ST-013 (Glove cancels HR -> 0-0; SF threatens 1B)
        // 2: NY ST-051 (Walk -> SF ST-013 on 1st) vs SF ST-011 (no Clutch; threatens 1B)
        // 3: NY ST-053 (2B -> SF [11, 13, None]) vs SF ST-007 (Slow 2B -> NY [None, 53, None])
        // 4: NY ST-060 (3B -> SF 2B scores 13 -> 1-0, SF [None, 7, 11]) vs SF ST-003 (1B -> NY 3B scores 53 -> 1-1, NY [None, None, 60])
        // 5: NY ST-055 (1B/1B -> SF 1B scores 11 -> 2-1, SF [3, None, 7]) vs SF ST-004 (1B -> NY 1B/1B scores 60 -> 2-2, NY [55, 55, None])
        // 6: NY ST-050 (Glove cancels ST-004 1B -> 2-2, 0 threats) vs SF ST-006 (Walk, 0 threats -> 2-2)
        for (ny, sf) in [(59u8, 13u8), (51, 11), (53, 7), (60, 3), (55, 4), (50, 6)] {
            let ny_card = held_card(&game.observe(NY), NY, ny);
            play_and_settle_choices(&mut game, NY, ny_card);
            let sf_card = held_card(&game.observe(SF), SF, sf);
            play_and_settle_choices(&mut game, SF, sf_card);
        }
        submit(&mut game, NY, Action::DeclineVisitorSave);

        let sf_tie = game.observe(SF);
        let ny_tie = game.observe(NY);
        assert_eq!(
            sf_tie.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [2, 2]
        );
        assert_eq!(sf_tie.extra_commitments, Some([false, false]));
        assert_eq!(sf_tie.rosters[0].on_deck, Some(niekro));
        assert_eq!(ny_tie.rosters[1].on_deck, Some(sonic_bat));

        let sf_ph = hand_cards(&sf_tie, SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF extra hand holds a PH card");
        let ny_ph = hand_cards(&ny_tie, NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("NY extra hand holds a PH card");

        // Seal SF's On Deck Pinch Hit first; verify NY sees only the sealed flag, never Hoyt Niekro!
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let ny_waiting = game.observe(NY);
        assert_eq!(ny_waiting.extra_commitments, Some([true, false]));
        assert_eq!(ny_waiting.events.len(), ny_tie.events.len());
        assert!(ny_waiting.field.as_ref().unwrap().extra_pair.is_none());
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(NY),
            ny_waiting
        );

        // Seal NY's On Deck Pinch Hit -> JOINT REVEAL!
        let before_reveal = ny_waiting.events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let ny_after = game.observe(NY);
        let added = &sf_after.events[before_reveal..];

        // 1. Joint reveal shows [FA-085 Hoyt Niekro, FA-099 Sonic Bat].
        let reveal_idx = added
            .iter()
            .position(|e| {
                *e == Event::ExtraPairRevealed {
                    cards: [niekro, sonic_bat],
                }
            })
            .expect("joint reveal must expose bought Hoyt Niekro and Sonic Bat");
        // 2. Home (SF) resolves FIRST: Knuckle Ball cancels ONLY opposing Sonic Bat's Single;
        //    Home's own Hoyt Niekro Single stays untouched!
        let kb_idx = added
            .iter()
            .position(|e| {
                *e == Event::KnuckleballApplied {
                    seat: SF,
                    cancelled: 1,
                    reduced: 0,
                }
            })
            .expect("Home Hoyt Niekro Knuckle Ball must cancel Sonic Bat's single");
        // 3. Visitor (NY) resolves SECOND: Sonic Bat's Quick Eye Triple fires INDEPENDENTLY against Home Cyborg!
        //    NY carried two Slow runners (ST-055 on 1st and 2nd) -> Triple scores BOTH (2 runs), Sonic Bat to 3rd!
        let qe_idx = added
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::ImmediateHit { seat: NY, card, hit: Hit::Triple, runs }
                        if *card == sonic_bat && *runs == 2
                )
            })
            .expect(
                "Visitor Sonic Bat Quick Eye Triple must resolve independently and score 2 runs",
            );
        // 4. Only Home's surviving Hoyt Niekro Single resolves (scoring SF ST-007 from 3rd -> 1 run);
        //    Visitor's cancelled Single does NOT!
        let sf_hit_idx = added
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::HitResolved { seat: SF, threat, runs }
                        if threat.target.card == niekro && threat.hit == Hit::Single && *runs == 1
                )
            })
            .expect(
                "Home Hoyt Niekro's own Single must survive its own Knuckle Ball and score 1 run",
            );
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: NY, .. })),
            "Sonic Bat's printed Single was cancelled by Knuckle Ball and must not resolve: {added:?}"
        );
        assert!(
            reveal_idx < kb_idx && kb_idx < qe_idx && qe_idx < sf_hit_idx,
            "order must be Joint Reveal -> Home Knuckle Ball -> Visitor Quick Eye Triple -> surviving Home Single: {added:?}"
        );
        // SF: 2 + 1 = 3; NY: 2 + 2 = 4 -> NY wins Game 2 4-3 (series split 1-1)!
        assert_eq!(sf_after.final_runs, Some([3, 4]));
        assert_eq!(
            sf_after.game_one_end,
            Some(GameOneEnd::Decided { winner: NY })
        );
        assert_eq!(sf_after.standing.unwrap().wins, [1, 1]);
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(SF),
            sf_after
        );
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(NY),
            ny_after
        );
    }

    // Part C: Same 2-2 tie with SF FA-104 Speedo 42 (Stolen Base) vs NY FA-113 Boomer 3 (Leadoff Single):
    // In Extra Pair 1, Home Stolen Base fires BEFORE threats settle (advancing SF ST-003 Avg from 1st -> 2nd
    // while Slow ST-007 stays on 3rd!), and Visitor Boomer 3's Leadoff Single does NOT fire in extra innings!
    {
        let path = dir.path().join("extra-pair-stolen-base-and-leadoff.json");
        let mut game = seed_61_custom_buy_game_two(&path, &[104], &[113]);
        let speedo = held_card(&game.observe(SF), SF, 104);
        let boomer = held_card(&game.observe(NY), NY, 113);

        submit(&mut game, SF, Action::SetOnDeck { card: speedo });
        submit(&mut game, NY, Action::SetOnDeck { card: boomer });

        for (ny, sf) in [(59u8, 13u8), (51, 11), (53, 7), (60, 3), (55, 4), (50, 6)] {
            let ny_card = held_card(&game.observe(NY), NY, ny);
            play_and_settle_choices(&mut game, NY, ny_card);
            let sf_card = held_card(&game.observe(SF), SF, sf);
            play_and_settle_choices(&mut game, SF, sf_card);
        }
        submit(&mut game, NY, Action::DeclineVisitorSave);

        let sf_tie = game.observe(SF);
        let ny_tie = game.observe(NY);
        assert_eq!(
            sf_tie.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [2, 2]
        );
        let sf_ph = hand_cards(&sf_tie, SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .unwrap();
        let ny_ph = hand_cards(&ny_tie, NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .unwrap();

        let before_reveal = sf_tie.events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let after = game.observe(SF);
        let added = &after.events[before_reveal..];
        let sb_idx = added
            .iter()
            .position(|e| {
                *e == Event::StolenBase {
                    seat: SF,
                    card: speedo,
                    advanced: 1,
                    runs: 0,
                }
            })
            .expect("Speedo 42 Stolen Base must advance SF's Average runner 1st -> 2nd in extra innings");
        let first_hit_idx = added
            .iter()
            .position(|e| matches!(e, Event::HitResolved { seat: SF, .. }))
            .expect("Speedo 42's printed hits must settle after Stolen Base");
        assert!(
            sb_idx < first_hit_idx,
            "Stolen Base must resolve before surviving extra-inning hits settle: {added:?}"
        );
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::ImmediateHit { card, .. } if *card == boomer)),
            "Boomer 3's Leadoff Single must NOT fire in extra innings: {added:?}"
        );
        // SF: Speedo's Stolen Base moved ST-003 (Avg) 1st -> 2nd before Speedo's 1B+2B settled (3 runs -> SF 5);
        // NY: Boomer 3's Leadoff did NOT fire, and its two printed Singles scored 1 Slow runner (2 + 1 = NY 3)!
        assert_eq!(after.final_runs, Some([5, 3]));
        assert_eq!(after.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
    }

    // Part D: Real sealed extra-inning pairs in Game 2 for bought Curve (FA-092 Daisuke Darvish)
    // and bought Spit Ball (FA-084 Dizzy Drysdale), verifying joint reveal, Home-first Immediate
    // Actions, opposing-only threat cancellation (own threats survive!), and independent resolution
    // of eligible immediate hits.
    // Seed 70 Buy Row holds both FA-092 ($7, Cyborg, Curve, 1B+2B) and FA-084 ($5, Cyborg, Spit Ball, 2B);
    // Game 2 Home = SF, Visitor = NY.
    let tie_seed_70_game_two = |game: &mut Game, ny_turn_six: u8| {
        let play_reg = |game: &mut Game, seat: Seat, serial: u8, ph_lineup: bool| {
            let card = held_card(&game.observe(seat), seat, serial);
            if ph_lineup {
                submit(
                    game,
                    seat,
                    Action::PinchHit {
                        card,
                        source: PinchHitSource::Lineup,
                    },
                );
                loop {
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
                            submit(game, seat, Action::RemoveRunners { bases: [false; 3] });
                        }
                        _ => break,
                    }
                }
            } else {
                play_and_settle_choices(game, seat, card);
            }
        };
        for (ny, ny_ph, sf, sf_ph) in [
            (ny_turn_six, false, 3u8, false),
            (46u8, false, 11u8, false),
            (47, true, 2, true),
            (50, false, 9, false),
            (48, false, 10, false),
            (59, false, 6, false),
        ] {
            play_reg(game, NY, ny, ny_ph);
            play_reg(game, SF, sf, sf_ph);
        }
        submit(
            game,
            NY,
            Action::PlayVisitorSave {
                source: ResponseSource::Lineup,
            },
        );
        if matches!(
            game.observe(NY).decision,
            Some(Decision::RemoveRunners { .. })
        ) {
            submit(game, NY, Action::RemoveRunners { bases: [false; 3] });
        }
        let sf_tie = game.observe(SF);
        assert_eq!(
            sf_tie.field.as_ref().unwrap().diamonds.map(|d| d.score),
            [2, 2],
            "seed 70 regulation sequence must end in a 2-2 tie"
        );
        assert_eq!(sf_tie.extra_commitments, Some([false, false]));
    };

    // D1: Home Curve (FA-092 Daisuke Darvish) vs Visitor Robot with Quick Eye (ST-058 Veteran Robot).
    {
        let path = dir.path().join("extra-pair-curve-vs-quick-eye.json");
        let mut game = earned_game_two_max_revenue(&path, 70, Some(92), Some(84));
        let darvish = held_card(&game.observe(SF), SF, 92);
        let ny_vet_robot = held_card(&game.observe(NY), NY, 58);

        submit(&mut game, SF, Action::SetOnDeck { card: darvish });
        submit(&mut game, NY, Action::SetOnDeck { card: ny_vet_robot });
        tie_seed_70_game_two(&mut game, 84);

        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF extra hand holds a PH card");
        let ny_ph = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("NY extra hand holds a PH card");

        // Seal SF's On Deck Pinch Hit first; NY must see only the sealed flag, never Darvish.
        let ny_before = game.observe(NY);
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        let ny_waiting = game.observe(NY);
        assert_eq!(ny_waiting.extra_commitments, Some([true, false]));
        assert_eq!(ny_waiting.events.len(), ny_before.events.len());
        assert!(ny_waiting.field.as_ref().unwrap().extra_pair.is_none());

        // Seal NY's On Deck Pinch Hit -> JOINT REVEAL [FA-092 Darvish, ST-058 Veteran Robot].
        let before_reveal = ny_waiting.events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let ny_after = game.observe(NY);
        let added = &sf_after.events[before_reveal..];

        let reveal_idx = added
            .iter()
            .position(|e| {
                *e == Event::ExtraPairRevealed {
                    cards: [darvish, ny_vet_robot],
                }
            })
            .expect("joint reveal must expose FA-092 Darvish and ST-058 Veteran Robot");
        // Home (SF) resolves FIRST: Curve cancels ONLY opposing Robot ST-058's printed Double.
        let curve_idx = added
            .iter()
            .position(|e| *e == Event::CurveCancelled { seat: SF })
            .expect("Home Darvish Curve must cancel opposing Robot ST-058's printed Double");
        // Visitor (NY) resolves SECOND: ST-058's Quick Eye Single fires INDEPENDENTLY against Home Cyborg!
        // NY had bases loaded [59 (Avg), 48 (Avg), 54 (Slow)] -> Single scores 54 from 3rd and Avg 48 from 2nd (2 runs)!
        let qe_idx = added
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::ImmediateHit { seat: NY, card, hit: Hit::Single, runs }
                        if *card == ny_vet_robot && *runs == 2
                )
            })
            .expect("Visitor ST-058 Quick Eye Single must resolve independently against Home Cyborg Darvish");
        // Home Darvish's own Single + Double survive and resolve; Visitor's cancelled Double does NOT.
        let sf_hits: Vec<Hit> = added
            .iter()
            .filter_map(|e| match *e {
                Event::HitResolved {
                    seat: SF, threat, ..
                } if threat.target.card == darvish => Some(threat.hit),
                _ => None,
            })
            .collect();
        assert_eq!(
            sf_hits,
            vec![Hit::Single, Hit::Double],
            "Home Darvish's own Single + Double must survive Curve: {added:?}"
        );
        let first_sf_hit_idx = added
            .iter()
            .position(|e| matches!(e, Event::HitResolved { seat: SF, .. }))
            .unwrap();
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: NY, .. })),
            "ST-058's printed Double was cancelled by Curve and must not resolve: {added:?}"
        );
        assert!(
            reveal_idx < curve_idx && curve_idx < qe_idx && qe_idx < first_sf_hit_idx,
            "order must be Joint Reveal -> Home Curve -> Visitor Quick Eye Single -> surviving Home hits: {added:?}"
        );
        // Exact-replay reopen matches on both seats.
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(SF),
            sf_after
        );
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(NY),
            ny_after
        );
    }

    // D2: Home Spit Ball (FA-084 Dizzy Drysdale, Cyborg) vs Visitor Cyborg (FA-092 Daisuke Darvish).
    {
        let path = dir.path().join("extra-pair-home-spit-ball.json");
        let mut game = earned_game_two_max_revenue(&path, 70, Some(84), Some(92));
        let drysdale = held_card(&game.observe(SF), SF, 84);
        let darvish = held_card(&game.observe(NY), NY, 92);

        submit(&mut game, SF, Action::SetOnDeck { card: drysdale });
        submit(&mut game, NY, Action::SetOnDeck { card: darvish });
        tie_seed_70_game_two(&mut game, 58);

        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF extra hand holds a PH card");
        let ny_ph = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("NY extra hand holds a PH card");

        let before_reveal = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let ny_after = game.observe(NY);
        let added = &sf_after.events[before_reveal..];

        let reveal_idx = added
            .iter()
            .position(|e| {
                *e == Event::ExtraPairRevealed {
                    cards: [drysdale, darvish],
                }
            })
            .expect("joint reveal must expose Home FA-084 Drysdale and Visitor FA-092 Darvish");
        let spit_idx = added
            .iter()
            .position(|e| *e == Event::SpitBallCancelled { seat: SF })
            .expect("Home Drysdale Spit Ball must cancel opposing Cyborg Darvish's threats");
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::CurveCancelled { .. })),
            "Visitor Darvish's Curve must not fire against Home Cyborg Drysdale: {added:?}"
        );
        let sf_hits: Vec<Hit> = added
            .iter()
            .filter_map(|e| match *e {
                Event::HitResolved {
                    seat: SF, threat, ..
                } if threat.target.card == drysdale => Some(threat.hit),
                _ => None,
            })
            .collect();
        assert_eq!(
            sf_hits,
            vec![Hit::Double],
            "Home Cyborg Drysdale's own Double must survive its own Spit Ball: {added:?}"
        );
        let hit_idx = added
            .iter()
            .position(|e| matches!(e, Event::HitResolved { seat: SF, .. }))
            .unwrap();
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: NY, .. })),
            "Visitor Cyborg Darvish's Single + Double were cancelled by Spit Ball and must not resolve: {added:?}"
        );
        assert!(
            reveal_idx < spit_idx && spit_idx < hit_idx,
            "order must be Joint Reveal -> Home Spit Ball -> surviving Home Double: {added:?}"
        );
        assert_eq!(
            sf_after.game_one_end,
            Some(GameOneEnd::Decided { winner: SF })
        );
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(SF),
            sf_after
        );
        assert_eq!(
            Game::open_game_one(&path, None).unwrap().observe(NY),
            ny_after
        );
    }

    // D3: Visitor Spit Ball (FA-084 Dizzy Drysdale, Cyborg) vs Home Cyborg (FA-092 Daisuke Darvish).
    {
        let path = dir.path().join("extra-pair-visitor-spit-ball.json");
        let mut game = earned_game_two_max_revenue(&path, 70, Some(92), Some(84));
        let darvish = held_card(&game.observe(SF), SF, 92);
        let drysdale = held_card(&game.observe(NY), NY, 84);

        submit(&mut game, SF, Action::SetOnDeck { card: darvish });
        submit(&mut game, NY, Action::SetOnDeck { card: drysdale });
        tie_seed_70_game_two(&mut game, 58);

        let sf_ph = hand_cards(&game.observe(SF), SF)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("SF extra hand holds a PH card");
        let ny_ph = hand_cards(&game.observe(NY), NY)
            .into_iter()
            .find(|&c| Player::describe(c).unwrap().pinch_hitter)
            .expect("NY extra hand holds a PH card");

        let before_reveal = game.observe(SF).events.len();
        submit(
            &mut game,
            NY,
            Action::PinchHit {
                card: ny_ph,
                source: PinchHitSource::OnDeck,
            },
        );
        submit(
            &mut game,
            SF,
            Action::PinchHit {
                card: sf_ph,
                source: PinchHitSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let added = &sf_after.events[before_reveal..];
        let reveal_idx = added
            .iter()
            .position(|e| {
                *e == Event::ExtraPairRevealed {
                    cards: [darvish, drysdale],
                }
            })
            .expect("joint reveal must expose Home Darvish and Visitor Drysdale");
        let spit_idx = added
            .iter()
            .position(|e| *e == Event::SpitBallCancelled { seat: NY })
            .expect("Visitor Drysdale Spit Ball must cancel opposing Home Cyborg Darvish");
        let ny_hits: Vec<Hit> = added
            .iter()
            .filter_map(|e| match *e {
                Event::HitResolved {
                    seat: NY, threat, ..
                } if threat.target.card == drysdale => Some(threat.hit),
                _ => None,
            })
            .collect();
        assert_eq!(
            ny_hits,
            vec![Hit::Double],
            "Visitor Cyborg Drysdale's own Double must survive its own Spit Ball: {added:?}"
        );
        let hit_idx = added
            .iter()
            .position(|e| matches!(e, Event::HitResolved { seat: NY, .. }))
            .unwrap();
        assert!(
            !added
                .iter()
                .any(|e| matches!(e, Event::HitResolved { seat: SF, .. })),
            "Home Cyborg Darvish's threats were cancelled by Visitor Spit Ball: {added:?}"
        );
        assert!(
            reveal_idx < spit_idx && spit_idx < hit_idx,
            "order must be Joint Reveal -> Visitor Spit Ball -> surviving Visitor Double: {added:?}"
        );
        assert_eq!(
            sf_after.game_one_end,
            Some(GameOneEnd::Decided { winner: NY })
        );
    }
}

#[test]
fn seed_61_owner_walkthrough_shows_short_lineup_recycle_acquisitions_and_second_scorebook() {
    use baseball_highlights_unfolded::{OnDeckDestination, Standing};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("seed-61-owner-walkthrough.json");
    let recovered_path = dir.path().join("seed-61-owner-walkthrough-recovered.json");
    let mut game = Game::open_game_one(&path, Some(61)).unwrap();

    // Game 1 opening (NY hosts, SF Visitor): SF sets ST-011 On Deck, NY keeps six.
    let c11 = held_card(&game.observe(SF), SF, 11);
    submit(&mut game, SF, Action::SetOnDeck { card: c11 });
    submit(&mut game, NY, Action::KeepSix);

    // Game 1 regulation (6 pairs -> 2-2 tie).
    for (sf, ny) in [(5, 52), (3, 47), (2, 53), (10, 54), (7, 48), (4, 50)] {
        for (seat, serial) in [(SF, sf), (NY, ny)] {
            let card = held_card(&game.observe(seat), seat, serial);
            play_and_settle_choices(&mut game, seat, card);
        }
    }

    // SF cycles 1 card from Lineup on Visitor Save -> stays 2-2 tie -> SF Lineup drops to 4!
    submit(
        &mut game,
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::Lineup,
        },
    );
    assert_eq!(game.observe(SF).rosters[0].lineup, 4);
    assert_eq!(game.observe(SF).extra_commitments, Some([false, false]));

    // Game 1 Extra Pair 1: SF commits ST-015 (1B/1B), NY commits ST-059 (HR) -> NY wins Game 1 6-4!
    let sf_x1 = held_card(&game.observe(SF), SF, 15);
    let ny_x1 = held_card(&game.observe(NY), NY, 59);
    submit(&mut game, SF, Action::PlayCard { card: sf_x1 });
    submit(&mut game, NY, Action::PlayCard { card: ny_x1 });
    assert_eq!(game.observe(SF).final_runs, Some([4, 6]));
    assert_eq!(
        game.observe(SF).game_one_end,
        Some(GameOneEnd::Decided { winner: NY })
    );

    // Cleanup: SF sends unused On Deck ST-011 to Dugout; NY opens Buy Round and chooses SF buys first.
    submit(
        &mut game,
        SF,
        Action::PlaceOnDeck {
            destination: OnDeckDestination::Dugout,
        },
    );
    submit(&mut game, NY, Action::OpenBuyRound);
    submit(&mut game, NY, Action::ChooseOrder { first: SF });

    // Earned Buy Round (SF $12, NY $9):
    // SF signs FA-104 Speedo 42 ($6, slot 5, Stolen Base), demotes last In Play (ST-015), finishes.
    let speedo = game.observe(SF).offers[4].as_ref().unwrap().player.card;
    assert_eq!(speedo.identity.serial(), 104);
    submit(
        &mut game,
        SF,
        Action::Sign {
            slot: 5,
            card: speedo,
        },
    );
    let Some(Decision::Demote { eligible }) = game.observe(SF).decision else {
        panic!("SF signing must require demotion");
    };
    submit(
        &mut game,
        SF,
        Action::Demote {
            card: *eligible.last().unwrap(),
        },
    );
    submit(&mut game, SF, Action::Pass);

    // NY signs FA-099 Sonic Bat ($5, slot 4, Quick Eye Triple), demotes last In Play (ST-059), finishes.
    let sonic_bat = game.observe(NY).offers[3].as_ref().unwrap().player.card;
    assert_eq!(sonic_bat.identity.serial(), 99);
    submit(
        &mut game,
        NY,
        Action::Sign {
            slot: 4,
            card: sonic_bat,
        },
    );
    let Some(Decision::Demote { eligible }) = game.observe(NY).decision else {
        panic!("NY signing must require demotion");
    };
    submit(
        &mut game,
        NY,
        Action::Demote {
            card: *eligible.last().unwrap(),
        },
    );
    submit(&mut game, NY, Action::Pass);

    // Between games: SF has short Lineup of 5 (4 + Speedo 42), NY has 7; NY (Game 2 Visitor) starts Game 2.
    assert_eq!(game.observe(SF).rosters[0].lineup, 5);
    let before_start = game.observe(SF).events.len();
    submit(&mut game, NY, Action::StartGame);

    let sf_g2 = game.observe(SF);
    let ny_g2 = game.observe(NY);
    assert_eq!(
        &sf_g2.events[before_start..],
        &[
            Event::GameStarted { home: SF },
            Event::OpeningLineupRecycled {
                seat: SF,
                count: 10,
                drawn: 5,
                needed: 6,
            },
        ],
        "Start Game 2 must alternate Home to SF and trigger SF's face-down 10-card Dugout recycle"
    );
    assert_eq!(hand_cards(&sf_g2, SF)[0], speedo);
    assert_eq!(hand_cards(&ny_g2, NY)[0], sonic_bat);

    // Game 2 opening setup: both Keep six.
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);

    let play_serial = |game: &mut Game, seat: Seat, serial: u8| {
        let card = held_card(&game.observe(seat), seat, serial);
        play_and_settle_choices(game, seat, card);
    };

    // Play 1: NY ST-049 (Natural 1B) vs SF ST-012 (Cyborg Fastball cancels 1B -> 0-0).
    play_serial(&mut game, NY, 49);
    play_serial(&mut game, SF, 12);

    // Play 2: NY plays bought FA-099 Sonic Bat -> Quick Eye Triple fires vs Cyborg ST-012!
    let before_qe = game.observe(NY).events.len();
    submit(&mut game, NY, Action::PlayCard { card: sonic_bat });
    assert!(
        game.observe(NY).events[before_qe..].contains(&Event::ImmediateHit {
            seat: NY,
            card: sonic_bat,
            hit: Hit::Triple,
            runs: 0,
        }),
        "acquired Sonic Bat must trigger Quick Eye Triple against SF's Cyborg"
    );
    // SF ST-001 (Glove cancels Sonic Bat's 1B, threatens 1B).
    play_serial(&mut game, SF, 1);

    // Play 3: NY ST-055 (1B/1B -> SF ST-001 Avg takes 1st) vs SF bought FA-104 Speedo 42 (Stolen Base 1st -> 2nd!).
    play_serial(&mut game, NY, 55);
    let before_sb = game.observe(SF).events.len();
    submit(&mut game, SF, Action::PlayCard { card: speedo });
    assert!(
        game.observe(SF).events[before_sb..].contains(&Event::StolenBase {
            seat: SF,
            card: speedo,
            advanced: 1,
            runs: 0,
        }),
        "acquired Speedo 42 must advance SF's ST-001 from 1st -> 2nd with Stolen Base"
    );
    assert_eq!(
        game.observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [0, 1],
        "Sonic Bat scored from 3rd on ST-055's singles"
    );

    // Play 4: NY ST-046 (Glove -> cancels Speedo's Double; Speedo's surviving Single scores ST-001 from 2nd -> 1-1!).
    let ny_46 = held_card(&game.observe(NY), NY, 46);
    submit(&mut game, NY, Action::PlayCard { card: ny_46 });
    let ny_glove = game.observe(NY);
    let Some(Decision::Glove { targets }) = &ny_glove.decision else {
        panic!("NY ST-046 must pause on Speedo 42's Single + Double");
    };
    let cancel_double = targets
        .iter()
        .find(|t| t.cancelled == Hit::Double)
        .expect("Double target present")
        .target;
    submit(
        &mut game,
        NY,
        Action::CancelHit {
            target: cancel_double,
        },
    );
    assert_eq!(
        game.observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [1, 1],
        "ST-001 scored from 2nd on Speedo's Single only because Speedo's Stolen Base moved it from 1st -> 2nd"
    );
    // SF plays ST-014 (HR).
    play_serial(&mut game, SF, 14);

    // Play 5: NY ST-058 (2B; SF ST-014 HR scores Fast Speedo 42 + ST-014 -> SF 3-1 NY!)
    play_serial(&mut game, NY, 58);
    assert_eq!(
        game.observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 1]
    );
    // SF plays ST-002 (Pick Off -> removes NY runner on 3rd!).
    let sf_2 = held_card(&game.observe(SF), SF, 2);
    submit(&mut game, SF, Action::PlayCard { card: sf_2 });
    submit(
        &mut game,
        SF,
        Action::RemoveRunners {
            bases: [false, false, true],
        },
    );
    assert_eq!(
        game.observe(SF)
            .field
            .as_ref()
            .unwrap()
            .diamonds
            .map(|d| d.score),
        [3, 2]
    );

    // Play 6: NY ST-056 (DP -> no SF runners; threatens 1B) vs SF ST-006 (Walk -> 0 runs -> SF 3-2 NY!).
    play_serial(&mut game, NY, 56);
    play_serial(&mut game, SF, 6);

    // Same-build reopen & recovery check right at Visitor Save before finishing Game 2!
    let before_save = game.observe(NY);
    assert_eq!(before_save.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(
        Game::open_game_one(&path, None).unwrap().observe(NY),
        before_save
    );

    submit(&mut game, NY, Action::DeclineVisitorSave);
    let sf_final = game.observe(SF);
    let ny_final = game.observe(NY);

    // Recover the previous committed decision (Visitor Save) into a fresh save and replay identically.
    let mut recovered = Game::recover_game_one(&path, &recovered_path).unwrap();
    assert_eq!(recovered.observe(NY), before_save);
    submit(&mut recovered, NY, Action::DeclineVisitorSave);
    assert_eq!(recovered.observe(SF), sf_final);
    assert_eq!(recovered.observe(NY), ny_final);

    // Second final Scorebook: SF wins Game 2 3-2 -> series tied 1-1, both acquisitions credited!
    for view in [&sf_final, &ny_final] {
        assert_eq!(view.game_one_end, Some(GameOneEnd::Decided { winner: SF }));
        assert_eq!(view.final_runs, Some([3, 2]));
        assert_eq!(
            view.standing,
            Some(Standing {
                game: 2,
                home: SF,
                wins: [1, 1],
            })
        );
        assert_eq!(view.acting_manager, None);
        assert_eq!(view.decision, None);
        assert!(
            view.revenue[0]
                .contributions
                .iter()
                .any(|c| c.card == speedo && c.amount == 1),
            "Speedo 42 must appear in SF's Game 2 itemized revenue ($1)"
        );
        assert!(
            view.revenue[1]
                .contributions
                .iter()
                .any(|c| c.card == sonic_bat && c.amount == 2),
            "Sonic Bat must appear in NY's Game 2 itemized revenue ($2)"
        );
    }
}
