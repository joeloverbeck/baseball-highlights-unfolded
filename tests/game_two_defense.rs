use baseball_highlights_unfolded::{
    Action, BuyRoundFixture, Card, CardId, Decision, Event, Game, GameOneEnd, Hit, HitBox,
    Observation, Player, PlayerType, ResponseSource, ResponseSources, RunnerSpeed, Seat,
};
use std::{fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

struct AuditedFreeAgent {
    serial: u8,
    name: &'static str,
    player_type: PlayerType,
    cost: u8,
    revenue: u8,
    speed: &'static str,
    pinch_hitter: bool,
    immediate_action: &'static str,
    threatened_hits: &'static [&'static str],
}

// Independently transcribed from the pinned original Free Agent faces
// (local/issue-43/assets, manifest ffe09b09... and Bases Loaded v5 booklets).
const AUDITED_FREE_AGENTS: [AuditedFreeAgent; 60] = [
    AuditedFreeAgent {
        serial: 61,
        name: "Bucky Cano",
        player_type: PlayerType::Natural,
        cost: 7,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Double Play (remove up to two non-fast runners)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 62,
        name: "Peewee Rizzuto",
        player_type: PlayerType::Natural,
        cost: 4,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 63,
        name: "Ichiro Matsui",
        player_type: PlayerType::Natural,
        cost: 6,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 64,
        name: "Brooks Nettles",
        player_type: PlayerType::Natural,
        cost: 6,
        revenue: 1,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Clutch (single with a runner on second or third)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 65,
        name: "Frankie Foxx",
        player_type: PlayerType::Natural,
        cost: 4,
        revenue: 2,
        speed: "Slow",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Double"],
    },
    AuditedFreeAgent {
        serial: 66,
        name: "Maury Aparicio",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Double Play (remove up to two non-fast runners)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 67,
        name: "Mickey Maris",
        player_type: PlayerType::Natural,
        cost: 7,
        revenue: 0,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single", "Home run"],
    },
    AuditedFreeAgent {
        serial: 68,
        name: "Babe Bench",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 1,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 69,
        name: "Mark Lopes",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 3,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 70,
        name: "Derek Belanger",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 4,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Double Play (remove up to two non-fast runners)",
        threatened_hits: &[],
    },
    AuditedFreeAgent {
        serial: 71,
        name: "Joe Mays",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 1,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Clutch (single with a runner on second or third)",
        threatened_hits: &["Double"],
    },
    AuditedFreeAgent {
        serial: 72,
        name: "Boog Banks",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Double"],
    },
    AuditedFreeAgent {
        serial: 73,
        name: "Dave Trout",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "",
        threatened_hits: &["Triple"],
    },
    AuditedFreeAgent {
        serial: 74,
        name: "Josh Lynn",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 2,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Leadoff (single on your first play)",
        threatened_hits: &[],
    },
    AuditedFreeAgent {
        serial: 75,
        name: "Ozzie Foxx",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Double Play (remove up to two non-fast runners)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 76,
        name: "Nellie McGhee",
        player_type: PlayerType::Natural,
        cost: 5,
        revenue: 2,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 77,
        name: "Bucky Tulo",
        player_type: PlayerType::Natural,
        cost: 6,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Triple"],
    },
    AuditedFreeAgent {
        serial: 78,
        name: "Moose Giambi",
        player_type: PlayerType::Natural,
        cost: 7,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 79,
        name: "Hank Hornsby",
        player_type: PlayerType::Natural,
        cost: 8,
        revenue: 3,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Leadoff (single on your first play)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 80,
        name: "Ty Terry",
        player_type: PlayerType::Natural,
        cost: 8,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Clutch (single with a runner on second or third)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 81,
        name: "Troy Jeter",
        player_type: PlayerType::Natural,
        cost: 7,
        revenue: 3,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 82,
        name: "Willie McGwire",
        player_type: PlayerType::Natural,
        cost: 8,
        revenue: 2,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Glove (cancel one hit)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 83,
        name: "Barry Sosa",
        player_type: PlayerType::Natural,
        cost: 9,
        revenue: 1,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Home run", "Home run"],
    },
    AuditedFreeAgent {
        serial: 84,
        name: "Dizzy Drysdale",
        player_type: PlayerType::Cyborg,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Spit Ball (cancel a Cyborg's hits)",
        threatened_hits: &["Double"],
    },
    AuditedFreeAgent {
        serial: 85,
        name: "Hoyt Niekro",
        player_type: PlayerType::Cyborg,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Knuckle Ball (reduce all hits by one base)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 86,
        name: "Blue Moon Odoul",
        player_type: PlayerType::Cyborg,
        cost: 6,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Fastball (cancel a Natural's hits)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 87,
        name: "Satchel Seaver",
        player_type: PlayerType::Cyborg,
        cost: 6,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Fastball (cancel a Natural's hits)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 88,
        name: "Juan Spahn",
        player_type: PlayerType::Cyborg,
        cost: 8,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Curve (cancel a Robot's hits)",
        threatened_hits: &["Double", "Single"],
    },
    AuditedFreeAgent {
        serial: 89,
        name: "CC Clemens",
        player_type: PlayerType::Cyborg,
        cost: 7,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Fastball (cancel a Natural's hits)",
        threatened_hits: &["Triple"],
    },
    AuditedFreeAgent {
        serial: 90,
        name: "Hideo Tanaka",
        player_type: PlayerType::Cyborg,
        cost: 8,
        revenue: 0,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Curve (cancel a Robot's hits)",
        threatened_hits: &["Single", "Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 91,
        name: "Nolan Gooden",
        player_type: PlayerType::Cyborg,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Walk (change all hits to walks)",
        threatened_hits: &["Double"],
    },
    AuditedFreeAgent {
        serial: 92,
        name: "Daisuke Darvish",
        player_type: PlayerType::Cyborg,
        cost: 7,
        revenue: 1,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Curve (cancel a Robot's hits)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 93,
        name: "Sandy Gibson",
        player_type: PlayerType::Cyborg,
        cost: 7,
        revenue: 1,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Fastball (cancel a Natural's hits)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 94,
        name: "Yu Nomo",
        player_type: PlayerType::Cyborg,
        cost: 8,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Knuckle Ball (reduce all hits by one base)",
        threatened_hits: &["Triple"],
    },
    AuditedFreeAgent {
        serial: 95,
        name: "Z Bat",
        player_type: PlayerType::Robot,
        cost: 5,
        revenue: 0,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Double", "Home run"],
    },
    AuditedFreeAgent {
        serial: 96,
        name: "Wiffle",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 0,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 97,
        name: "Model T",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 0,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Double", "Double"],
    },
    AuditedFreeAgent {
        serial: 98,
        name: "Bat 90",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 1,
        speed: "Slow",
        pinch_hitter: true,
        immediate_action: "Quick Eye (single against a Cyborg)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 99,
        name: "Sonic Bat",
        player_type: PlayerType::Robot,
        cost: 5,
        revenue: 2,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "Quick Eye (triple against a Cyborg)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 100,
        name: "Big Mo",
        player_type: PlayerType::Robot,
        cost: 5,
        revenue: 0,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "Quick Eye (home run against a Cyborg)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 101,
        name: "Bat 90",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 1,
        speed: "Slow",
        pinch_hitter: true,
        immediate_action: "Quick Eye (single against a Cyborg)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 102,
        name: "Kong 35",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 1,
        speed: "Slow",
        pinch_hitter: true,
        immediate_action: "Clutch (single with a runner on second or third)",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 103,
        name: "Sprint 36",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Stolen Base (advance all average and fast runners one base)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 104,
        name: "Speedo 42",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Stolen Base (advance all average and fast runners one base)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 105,
        name: "Speedbot",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Triple"],
    },
    AuditedFreeAgent {
        serial: 106,
        name: "Bat 44",
        player_type: PlayerType::Robot,
        cost: 5,
        revenue: 2,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "Stolen Base (advance all average and fast runners one base)",
        threatened_hits: &["Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 107,
        name: "Bat 100 L",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 108,
        name: "Bat 100 R",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 3,
        speed: "Average",
        pinch_hitter: true,
        immediate_action: "",
        threatened_hits: &["Home run"],
    },
    AuditedFreeAgent {
        serial: 109,
        name: "5 Tool Model",
        player_type: PlayerType::Robot,
        cost: 10,
        revenue: 1,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Clutch (single with a runner on second or third)",
        threatened_hits: &["Single", "Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 110,
        name: "See Ya",
        player_type: PlayerType::Robot,
        cost: 7,
        revenue: 0,
        speed: "Slow",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Home run", "Home run"],
    },
    AuditedFreeAgent {
        serial: 111,
        name: "Turtlebot TR",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 112,
        name: "Turtlebot LG",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 113,
        name: "Boomer 3",
        player_type: PlayerType::Robot,
        cost: 7,
        revenue: 0,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Leadoff (single on your first play)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 114,
        name: "Mini Motor CX",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 0,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Stolen Base (advance all average and fast runners one base)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 115,
        name: "Mini Motor FX",
        player_type: PlayerType::Robot,
        cost: 4,
        revenue: 0,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Stolen Base (advance all average and fast runners one base)",
        threatened_hits: &["Single", "Single"],
    },
    AuditedFreeAgent {
        serial: 116,
        name: "Cy Pie",
        player_type: PlayerType::Natural,
        cost: 8,
        revenue: 2,
        speed: "Fast",
        pinch_hitter: true,
        immediate_action: "Leadoff (double on your first play)",
        threatened_hits: &["Single"],
    },
    AuditedFreeAgent {
        serial: 117,
        name: "Max Verlander",
        player_type: PlayerType::Cyborg,
        cost: 11,
        revenue: 2,
        speed: "Fast",
        pinch_hitter: false,
        immediate_action: "Curve (cancel a Robot's hits)",
        threatened_hits: &["Triple", "Double"],
    },
    AuditedFreeAgent {
        serial: 118,
        name: "Catfish Carlton",
        player_type: PlayerType::Cyborg,
        cost: 9,
        revenue: 1,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Spit Ball (cancel a Cyborg's hits)",
        threatened_hits: &["Single", "Single", "Double"],
    },
    AuditedFreeAgent {
        serial: 119,
        name: "Model SK",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Quick Eye (single against a Cyborg)",
        threatened_hits: &["Double", "Single"],
    },
    AuditedFreeAgent {
        serial: 120,
        name: "Model TT",
        player_type: PlayerType::Robot,
        cost: 6,
        revenue: 2,
        speed: "Average",
        pinch_hitter: false,
        immediate_action: "Quick Eye (single against a Cyborg)",
        threatened_hits: &["Double", "Single"],
    },
];

#[test]
fn sixty_original_free_agents_and_starters_match_audited_printed_fields() {
    let dir = tempfile::tempdir().unwrap();
    let mut naturals = 0;
    let mut cyborgs = Vec::new();
    let mut robots = 0;

    for page_num in 1u8..=10 {
        let path = dir.path().join(format!("market-page-{page_num}.json"));
        let fixture = BuyRoundFixture::MarketReview {
            page: page_num.try_into().unwrap(),
        };
        let game = Game::open_buy_round_fixture(&path, fixture).unwrap();
        let view = game.observe(SF);
        assert_eq!(view.offers.len(), 6, "six-offer market on page {page_num}");

        for (slot_index, offer) in view.offers.iter().flatten().enumerate() {
            let offset = usize::from(page_num - 1) * 6 + slot_index;
            let expected = &AUDITED_FREE_AGENTS[offset];
            let expected_id: CardId = format!("FA-{:03}", expected.serial).parse().unwrap();
            let player = offer.player;

            assert_eq!(player.card.identity, expected_id);
            assert_eq!(player.printed_face, expected_id);
            assert_eq!(player.name, expected.name, "{expected_id} name");
            assert_eq!(
                player.player_type, expected.player_type,
                "{expected_id} printed type"
            );
            assert_eq!(offer.cost, expected.cost, "{expected_id} price");
            assert_eq!(player.revenue, expected.revenue, "{expected_id} revenue");
            assert_eq!(player.speed, expected.speed, "{expected_id} speed");
            assert_eq!(
                player.pinch_hitter, expected.pinch_hitter,
                "{expected_id} PH"
            );
            assert_eq!(
                player.immediate_action, expected.immediate_action,
                "{expected_id} Immediate Action"
            );
            assert_eq!(
                player.threatened_hits, expected.threatened_hits,
                "{expected_id} hit boxes"
            );

            match player.player_type {
                PlayerType::Natural => naturals += 1,
                PlayerType::Cyborg => cyborgs.push(expected.serial),
                PlayerType::Robot => robots += 1,
            }
        }
    }

    assert_eq!((naturals, cyborgs.len(), robots), (24, 13, 23));
    assert_eq!(
        cyborgs,
        vec![84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 117, 118],
        "audited Cyborg Free Agent list for Spit Ball and Quick Eye"
    );

    // Approved starter proxies keep distinct logical identities while using donor printed faces.
    for (logical, donor) in [
        (3, 4),
        (9, 10),
        (19, 18),
        (24, 25),
        (34, 33),
        (39, 40),
        (48, 49),
        (55, 54),
    ] {
        let logical_id: CardId = format!("ST-{logical:03}").parse().unwrap();
        let donor_id: CardId = format!("ST-{donor:03}").parse().unwrap();
        assert_eq!(logical_id.printed_face(), donor_id);
    }

    // All 30 SF and NY starters classify cleanly as Natural / Robot / Cyborg separate from speed.
    let expected_starter_type = |serial: u8| match serial {
        1 | 3 | 4 | 5 | 11 | 13 | 46 | 48 | 49 | 50 | 56 | 59 => PlayerType::Natural,
        2 | 6 | 12 | 47 | 51 | 57 => PlayerType::Cyborg,
        7 | 8 | 9 | 10 | 14 | 15 | 52 | 53 | 54 | 55 | 58 | 60 => PlayerType::Robot,
        _ => unreachable!(),
    };
    for serial in (1u8..=15).chain(46u8..=60) {
        let id: CardId = format!("ST-{serial:03}").parse().unwrap();
        let player = Player::describe(Card {
            identity: id,
            instance: serial,
        })
        .unwrap();
        assert_eq!(
            player.player_type,
            expected_starter_type(serial),
            "{id} starter type"
        );
    }
}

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

fn held_player_of_type_with_hits(view: &Observation, seat: Seat, kind: PlayerType) -> Card {
    view.rosters[usize::from(seat == NY)]
        .hand
        .as_ref()
        .unwrap()
        .iter()
        .copied()
        .find(|&card| {
            let player = Player::describe(card).unwrap();
            player.player_type == kind && !player.threatened_hits.is_empty()
        })
        .unwrap_or_else(|| panic!("seat {seat:?} held no {kind:?} card with hit boxes"))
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

/// Plays Game 1 regulation, completes an earned Buy Round signing `sf_buy` and `ny_buy`,
/// and advances through `Action::StartGame` into Game 2 opening setup.
fn earned_game_two(path: &Path, seed: u64, sf_buy: Option<u8>, ny_buy: Option<u8>) -> Game {
    let mut game = Game::open_game_one(path, Some(seed)).unwrap();
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);

    // Play out Game 1 regulation (6 plays per club), resolving any Glove/RemoveRunners choices.
    for _ in 0..12 {
        let seat = game
            .observe(SF)
            .acting_manager
            .expect("regulation has an acting manager");
        let view = game.observe(seat);
        let card = view.rosters[usize::from(seat == NY)].hand.as_ref().unwrap()[0];
        play_and_settle_choices(&mut game, seat, card);
    }

    // Decline Visitor Save to decide Game 1.
    let save_seat = game
        .observe(SF)
        .acting_manager
        .expect("visitor save pending");
    submit(&mut game, save_seat, Action::DeclineVisitorSave);

    // Open Buy Round (winner opens).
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
fn curve_cancels_robot_threats_and_ignores_natural_and_cyborg_in_game_two() {
    // Seed 70: Game 1 Buy Row contains FA-092 Daisuke Darvish ($7, Curve, Cyborg)
    // and FA-084 Dizzy Drysdale ($5, Spit Ball, Cyborg). Game 2: SF is Home, NY is Visitor.
    let dir = tempfile::tempdir().unwrap();

    // Branch 1: Eligible opposing Robot -> Curve cancels all opposing threats.
    {
        let mut game =
            earned_game_two(&dir.path().join("curve-robot.json"), 70, Some(92), Some(84));
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_view = game.observe(NY);
        let robot = held_player_of_type_with_hits(&ny_view, NY, PlayerType::Robot);
        let darvish = held_card(&game.observe(SF), SF, 92);

        play_and_settle_choices(&mut game, NY, robot);
        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: darvish });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::CurveCancelled { seat: SF }),
            "Curve must cancel opposing Robot threats: {added:?}"
        );
        assert!(
            !added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { .. })),
            "cancelled Robot threats must not resolve: {added:?}"
        );
        let field = after.field.as_ref().unwrap();
        assert_eq!(field.diamonds[1].score, 0);
        assert_eq!(field.diamonds[1].bases, [None, None, None]);
        assert_eq!(field.threatened.len(), 2);
        assert_eq!(field.threatened[0].hit, Hit::Single);
        assert_eq!(field.threatened[1].hit, Hit::Double);
    }

    // Branch 2: Ineligible opposing Natural -> Curve does not cancel.
    {
        let mut game = earned_game_two(
            &dir.path().join("curve-natural.json"),
            70,
            Some(92),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_view = game.observe(NY);
        let natural = held_player_of_type_with_hits(&ny_view, NY, PlayerType::Natural);
        let darvish = held_card(&game.observe(SF), SF, 92);

        play_and_settle_choices(&mut game, NY, natural);
        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: darvish });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            !added.contains(&Event::CurveCancelled { seat: SF }),
            "Curve must ignore an opposing Natural: {added:?}"
        );
        assert!(
            added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { seat: NY, .. })),
            "Natural's threatened hit must still resolve: {added:?}"
        );
    }

    // Branch 3: Ineligible opposing Cyborg (FA-084 Dizzy Drysdale) -> Curve does not cancel.
    {
        let mut game = earned_game_two(
            &dir.path().join("curve-cyborg.json"),
            70,
            Some(92),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let drysdale = held_card(&game.observe(NY), NY, 84);
        let darvish = held_card(&game.observe(SF), SF, 92);

        submit(&mut game, NY, Action::PlayCard { card: drysdale });
        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: darvish });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            !added.contains(&Event::CurveCancelled { seat: SF }),
            "Curve must ignore an opposing Cyborg: {added:?}"
        );
        assert!(
            added.iter().any(|event| matches!(
                event,
                Event::HitResolved {
                    seat: NY,
                    threat,
                    ..
                } if threat.target.card == drysdale && threat.hit == Hit::Double
            )),
            "Drysdale's Double must resolve against Curve: {added:?}"
        );
    }
}

#[test]
fn spit_ball_cancels_cyborg_threats_and_ignores_natural_and_robot_in_game_two() {
    // Seed 70: SF buys FA-092 Daisuke Darvish (Cyborg, Single + Double),
    // NY buys FA-084 Dizzy Drysdale (Spit Ball, Cyborg, Double).
    let dir = tempfile::tempdir().unwrap();

    // Branch 1: Eligible opposing Cyborg FA (FA-092 Daisuke Darvish) -> Spit Ball cancels both hits.
    {
        let mut game = earned_game_two(
            &dir.path().join("spitball-cyborg.json"),
            70,
            Some(92),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_opener = held_player_of_type_with_hits(&game.observe(NY), NY, PlayerType::Natural);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        let darvish = held_card(&game.observe(SF), SF, 92);

        play_and_settle_choices(&mut game, NY, ny_opener);
        submit(&mut game, SF, Action::PlayCard { card: darvish });

        let before_events = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: drysdale });

        let after = game.observe(NY);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::SpitBallCancelled { seat: NY }),
            "Spit Ball must cancel opposing Cyborg FA threats: {added:?}"
        );
        assert!(
            !added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { seat: SF, .. })),
            "cancelled Cyborg threats must not resolve: {added:?}"
        );
        let field = after.field.as_ref().unwrap();
        assert_eq!(field.diamonds[0].score, 0);
        assert_eq!(field.diamonds[0].bases, [None, None, None]);
        assert_eq!(field.threatened.len(), 1);
        assert_eq!(field.threatened[0].hit, Hit::Double);
    }

    // Branch 2: Ineligible opposing Natural -> Spit Ball does not cancel.
    {
        let mut game = earned_game_two(
            &dir.path().join("spitball-natural.json"),
            70,
            Some(92),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_opener = held_player_of_type_with_hits(&game.observe(NY), NY, PlayerType::Natural);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        let sf_natural = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Natural);

        play_and_settle_choices(&mut game, NY, ny_opener);
        play_and_settle_choices(&mut game, SF, sf_natural);

        let before_events = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: drysdale });

        let after = game.observe(NY);
        let added = &after.events[before_events..];
        assert!(
            !added.contains(&Event::SpitBallCancelled { seat: NY }),
            "Spit Ball must ignore an opposing Natural: {added:?}"
        );
        assert!(
            added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { seat: SF, .. })),
            "opposing Natural threats must resolve against Spit Ball: {added:?}"
        );
    }

    // Branch 3: Ineligible opposing Robot -> Spit Ball does not cancel.
    {
        let mut game = earned_game_two(
            &dir.path().join("spitball-robot.json"),
            70,
            Some(92),
            Some(84),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_opener = held_player_of_type_with_hits(&game.observe(NY), NY, PlayerType::Natural);
        let drysdale = held_card(&game.observe(NY), NY, 84);
        let sf_robot = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Robot);

        play_and_settle_choices(&mut game, NY, ny_opener);
        play_and_settle_choices(&mut game, SF, sf_robot);

        let before_events = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: drysdale });

        let after = game.observe(NY);
        let added = &after.events[before_events..];
        assert!(
            !added.contains(&Event::SpitBallCancelled { seat: NY }),
            "Spit Ball must ignore an opposing Robot: {added:?}"
        );
        assert!(
            added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { seat: SF, .. })),
            "opposing Robot threats must resolve against Spit Ball: {added:?}"
        );
    }
}

#[test]
fn fastball_cancels_audited_natural_free_agent_beyond_fa_069() {
    // Seed 250: SF and NY each earn $10 in Game 1.
    // Opening Buy Row: [104, 92, 85, 96, 89, 82].
    // SF signs FA-089 CC Clemens ($7, Fastball, Cyborg); NY signs FA-082 Willie McGwire ($8, Natural).
    // Game 2: NY is Home, SF is Visitor.
    let dir = tempfile::tempdir().unwrap();
    let mut game = earned_game_two(
        &dir.path().join("fastball-natural-fa.json"),
        250,
        Some(89),
        Some(82),
    );
    submit(&mut game, SF, Action::KeepSix);
    submit(&mut game, NY, Action::KeepSix);

    let sf_opener = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Robot);
    let clemens = held_card(&game.observe(SF), SF, 89);
    let mcgwire = held_card(&game.observe(NY), NY, 82);

    play_and_settle_choices(&mut game, SF, sf_opener);
    play_and_settle_choices(&mut game, NY, mcgwire);

    let before_events = game.observe(SF).events.len();
    submit(&mut game, SF, Action::PlayCard { card: clemens });

    let after = game.observe(SF);
    let added = &after.events[before_events..];
    assert!(
        added.contains(&Event::FastballCancelled { seat: SF }),
        "Fastball must cancel audited Natural FA-082 Willie McGwire: {added:?}"
    );
    assert!(
        !added
            .iter()
            .any(|event| matches!(event, Event::HitResolved { seat: NY, .. })),
        "cancelled Natural FA threats must not resolve: {added:?}"
    );
    assert_eq!(
        after.field.as_ref().unwrap().diamonds[1].bases,
        [None, None, None]
    );
}

#[test]
fn knuckleball_removes_singles_reduces_surviving_hits_and_preserves_box_order() {
    let dir = tempfile::tempdir().unwrap();

    // Case 1 (seed 286): Mixed Single + Double + Double (FA-097 Model T) vs FA-085 Hoyt Niekro.
    // Box 1 (Single) disappears; boxes 2 and 3 (Double, Double) reduce to Single, Single
    // while keeping their original HitBox numbers (2 then 3).
    {
        let mut game = earned_game_two(
            &dir.path().join("knuckle-mixed.json"),
            286,
            Some(85),
            Some(97),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let sf_opener = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Natural);
        let niekro = held_card(&game.observe(SF), SF, 85);
        let model_t = held_card(&game.observe(NY), NY, 97);

        play_and_settle_choices(&mut game, SF, sf_opener);
        submit(&mut game, NY, Action::PlayCard { card: model_t });

        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: niekro });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::KnuckleballApplied {
                seat: SF,
                cancelled: 1,
                reduced: 2,
            }),
            "Knuckleball must report 1 removed single and 2 reduced hits: {added:?}"
        );
        let resolved: Vec<_> = added
            .iter()
            .filter_map(|event| match *event {
                Event::HitResolved {
                    seat: NY,
                    threat,
                    runs,
                } => Some((threat.target, threat.hit, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(
            resolved,
            vec![
                (
                    HitBox {
                        card: model_t,
                        number: 2,
                    },
                    Hit::Single,
                    0,
                ),
                (
                    HitBox {
                        card: model_t,
                        number: 3,
                    },
                    Hit::Single,
                    0,
                ),
            ],
            "surviving Hit Boxes must keep original box numbers 2 and 3 in order"
        );
        let ny_diamond = after.field.as_ref().unwrap().diamonds[1];
        assert_eq!(ny_diamond.score, 0);
        assert_eq!(
            ny_diamond
                .bases
                .map(|r| r.map(|runner| (runner.card, runner.speed))),
            [
                Some((model_t, RunnerSpeed::Slow)),
                Some((model_t, RunnerSpeed::Slow)),
                None,
            ]
        );
    }

    // Case 2 (seed 552): Distinct multi-rank order (FA-095 Z Bat: Double, Home run)
    // vs FA-085 Hoyt Niekro -> Box 1 Double becomes Single, Box 2 Home run becomes Triple.
    // Order matters: Single puts Slow runner on 1st, then Triple scores that runner (1 run)
    // and leaves the batter on 3rd base (reversed order would leave batter on 1st!).
    {
        let mut game = earned_game_two(
            &dir.path().join("knuckle-order.json"),
            552,
            Some(95),
            Some(85),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let ny_opener = held_player_of_type_with_hits(&game.observe(NY), NY, PlayerType::Natural);
        let niekro = held_card(&game.observe(NY), NY, 85);
        let z_bat = held_card(&game.observe(SF), SF, 95);

        play_and_settle_choices(&mut game, NY, ny_opener);
        submit(&mut game, SF, Action::PlayCard { card: z_bat });

        let before_events = game.observe(NY).events.len();
        submit(&mut game, NY, Action::PlayCard { card: niekro });

        let after = game.observe(NY);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::KnuckleballApplied {
                seat: NY,
                cancelled: 0,
                reduced: 2,
            }),
            "Knuckleball must reduce both Z Bat boxes with 0 cancelled singles: {added:?}"
        );
        let resolved: Vec<_> = added
            .iter()
            .filter_map(|event| match *event {
                Event::HitResolved {
                    seat: SF,
                    threat,
                    runs,
                } => Some((threat.target, threat.hit, runs)),
                _ => None,
            })
            .collect();
        assert_eq!(
            resolved,
            vec![
                (
                    HitBox {
                        card: z_bat,
                        number: 1,
                    },
                    Hit::Single,
                    0,
                ),
                (
                    HitBox {
                        card: z_bat,
                        number: 2,
                    },
                    Hit::Triple,
                    1,
                ),
            ],
            "box 1 (Double->Single) must resolve before box 2 (Home run->Triple)"
        );
        let sf_diamond = after.field.as_ref().unwrap().diamonds[0];
        assert_eq!(sf_diamond.score, 1);
        assert_eq!(
            sf_diamond
                .bases
                .map(|r| r.map(|runner| (runner.card, runner.speed))),
            [None, None, Some((z_bat, RunnerSpeed::Slow))]
        );
    }

    // Case 3 (seed 250): All-singles (FA-096 Wiffle: Single, Single, Single)
    // vs FA-085 Hoyt Niekro -> all 3 singles disappear, 0 surviving hits.
    {
        let mut game = earned_game_two(
            &dir.path().join("knuckle-all-singles.json"),
            250,
            Some(85),
            Some(96),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let sf_opener = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Robot);
        let niekro = held_card(&game.observe(SF), SF, 85);
        let wiffle = held_card(&game.observe(NY), NY, 96);

        play_and_settle_choices(&mut game, SF, sf_opener);
        submit(&mut game, NY, Action::PlayCard { card: wiffle });

        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: niekro });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::KnuckleballApplied {
                seat: SF,
                cancelled: 3,
                reduced: 0,
            }),
            "Knuckleball must remove all 3 Wiffle singles with 0 reduced survivors: {added:?}"
        );
        assert!(
            !added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { seat: NY, .. })),
            "all 3 removed singles must disappear without resolving: {added:?}"
        );
        assert_eq!(
            after.field.as_ref().unwrap().diamonds[1].bases,
            [None, None, None]
        );
        assert_eq!(after.field.as_ref().unwrap().diamonds[1].score, 0);
    }

    // Case 4 (seed 552): Triple -> Double reduction (NY ST-060 Veteran Robot vs SF or
    // SF FA-085 vs NY ST-060; here seed 250 has SF FA-085 and NY ST-060/Triple or
    // seed 51 has SF FA-085 and NY ST-060 in hand — check seed 250 NY hand or seed 552!).
    // On seed 286, SF has FA-085 and NY's Game 2 hand contains a Triple or Double — verify
    // Triple -> Double explicitly via FA-089 (Triple) on seed 250!
    {
        let mut game = earned_game_two(
            &dir.path().join("knuckle-triple.json"),
            250,
            Some(85),
            Some(89),
        );
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::KeepSix);

        let sf_opener = held_player_of_type_with_hits(&game.observe(SF), SF, PlayerType::Robot);
        let niekro = held_card(&game.observe(SF), SF, 85);
        let clemens = held_card(&game.observe(NY), NY, 89);

        play_and_settle_choices(&mut game, SF, sf_opener);
        submit(&mut game, NY, Action::PlayCard { card: clemens });

        let before_events = game.observe(SF).events.len();
        submit(&mut game, SF, Action::PlayCard { card: niekro });

        let after = game.observe(SF);
        let added = &after.events[before_events..];
        assert!(
            added.contains(&Event::KnuckleballApplied {
                seat: SF,
                cancelled: 0,
                reduced: 1,
            }),
            "Knuckleball must reduce Clemens's Triple to a Double: {added:?}"
        );
        assert!(
            added.iter().any(|event| matches!(
                event,
                Event::HitResolved {
                    seat: NY,
                    threat,
                    runs: 0,
                } if threat.target == HitBox { card: clemens, number: 1 } && threat.hit == Hit::Double
            )),
            "Triple must reduce to Double on box 1: {added:?}"
        );
        let ny_diamond = after.field.as_ref().unwrap().diamonds[1];
        assert_eq!(ny_diamond.score, 0);
        assert_eq!(
            ny_diamond.bases.map(|r| r.map(|runner| runner.card)),
            [None, Some(clemens), None]
        );
    }
}

/// Plays 6 Game 2 regulation turns per club while reserving `home_sixth_serial` for Home's
/// 6th play, stopping at Visitor Save.
fn play_game_two_to_visitor_save(
    game: &mut Game,
    home: Seat,
    home_sixth_serial: u8,
    visitor_from_back: bool,
) {
    for turn in 0..12 {
        let seat = game
            .observe(SF)
            .acting_manager
            .expect("Game 2 regulation has an acting manager");
        let view = game.observe(seat);
        let hand = view.rosters[usize::from(seat == NY)].hand.as_ref().unwrap();
        let card = if seat == home && turn < 11 {
            hand.iter()
                .copied()
                .find(|card| card.identity.serial() != home_sixth_serial)
                .unwrap_or(hand[0])
        } else if seat == home {
            held_card(&view, home, home_sixth_serial)
        } else if visitor_from_back {
            *hand.last().unwrap()
        } else {
            hand[0]
        };
        play_and_settle_choices(game, seat, card);
    }
}

#[test]
fn bought_knuckleball_defender_in_game_two_visitor_save_reduces_before_settling() {
    // Seed 286: SF buys FA-085 Hoyt Niekro ($5, Knuckle Ball, printed Single, $2 revenue);
    // NY buys FA-097 Model T ($6, Single, Double, Double).
    // Game 2: NY is Home, SF is Visitor.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("save-knuckleball.json");
    let mut game = earned_game_two(&path, 286, Some(85), Some(97));

    // SF reserves bought FA-085 Hoyt Niekro On Deck for the Visitor Save; NY keeps six.
    let niekro = held_card(&game.observe(SF), SF, 85);
    let model_t = held_card(&game.observe(NY), NY, 97);
    submit(&mut game, SF, Action::SetOnDeck { card: niekro });
    submit(&mut game, NY, Action::KeepSix);

    play_game_two_to_visitor_save(&mut game, NY, 97, true);

    let sf_save = game.observe(SF);
    assert_eq!(sf_save.game_one_end, Some(GameOneEnd::VisitorSave));
    assert_eq!(sf_save.acting_manager, Some(SF));
    assert_eq!(
        sf_save.decision,
        Some(Decision::VisitorSave {
            sources: ResponseSources {
                on_deck: true,
                lineup: true,
            },
        })
    );

    // Control branch: declining the Save lets Model T's full Single + Double + Double settle.
    let control_path = dir.path().join("save-knuckleball-decline.json");
    fs::write(&control_path, fs::read(&path).unwrap()).unwrap();
    let mut control = Game::open_game_one(&control_path, None).unwrap();
    submit(&mut control, SF, Action::DeclineVisitorSave);
    let declined_ny_runs = control.observe(SF).field.as_ref().unwrap().diamonds[1].score;

    // Proving branch: SF plays bought FA-085 Hoyt Niekro from On Deck as Visitor Save.
    let before_events = sf_save.events.len();
    submit(
        &mut game,
        SF,
        Action::PlayVisitorSave {
            source: ResponseSource::OnDeck,
        },
    );

    let sf_after = game.observe(SF);
    let ny_after = game.observe(NY);
    let added = &sf_after.events[before_events..];

    let save_idx = added
        .iter()
        .position(|event| {
            *event
                == Event::VisitorSavePlayed {
                    seat: SF,
                    card: niekro,
                    source: ResponseSource::OnDeck,
                }
        })
        .expect("VisitorSavePlayed must be recorded");
    let knuckle_idx = added
        .iter()
        .position(|event| {
            *event
                == Event::KnuckleballApplied {
                    seat: SF,
                    cancelled: 1,
                    reduced: 2,
                }
        })
        .expect("KnuckleballApplied must distinguish 1 removed single from 2 reduced hits");
    let resolved: Vec<_> = added
        .iter()
        .enumerate()
        .filter_map(|(idx, event)| match *event {
            Event::HitResolved {
                seat: NY,
                threat,
                runs,
            } => Some((idx, threat.target, threat.hit, runs)),
            _ => None,
        })
        .collect();

    assert!(save_idx < knuckle_idx, "Save precedes Knuckleball");
    assert_eq!(resolved.len(), 2, "only boxes 2 and 3 survive: {added:?}");
    assert!(
        knuckle_idx < resolved[0].0 && resolved[0].0 < resolved[1].0,
        "Knuckleball must take effect before surviving Home hits settle in order"
    );
    assert_eq!(
        (resolved[0].1, resolved[0].2),
        (
            HitBox {
                card: model_t,
                number: 2,
            },
            Hit::Single
        )
    );
    assert_eq!(
        (resolved[1].1, resolved[1].2),
        (
            HitBox {
                card: model_t,
                number: 3,
            },
            Hit::Single
        )
    );

    // Knuckleball reduced Model T's scoring compared to declining the Save.
    let saved_ny_runs = sf_after.field.as_ref().unwrap().diamonds[1].score;
    assert!(
        saved_ny_runs < declined_ny_runs,
        "Knuckleball Save ({saved_ny_runs} NY runs) must reduce runs vs decline ({declined_ny_runs})"
    );

    // Save card goes to Visitor's Dugout with zero contributed threats and $0 revenue.
    assert!(
        !added
            .iter()
            .any(|event| matches!(event, Event::ThreatsPlaced { card, .. } if *card == niekro)),
        "Save card must contribute zero threats"
    );
    assert!(
        sf_after.rosters[0]
            .dugout
            .iter()
            .any(|player| player.card == niekro),
        "Hoyt Niekro must go to SF's Dugout after the Save"
    );
    assert!(
        !sf_after.rosters[0]
            .in_play
            .iter()
            .any(|player| player.card == niekro),
        "Hoyt Niekro must not enter In Play on a Save"
    );
    assert_eq!(sf_after.rosters[0].on_deck, None);
    assert_eq!(sf_after.rosters[0].on_deck_count, 0);
    assert!(
        matches!(sf_after.game_one_end, Some(GameOneEnd::Decided { .. })),
        "Game 2 should finish cleanly after the Save: {:?}",
        sf_after.game_one_end
    );
    assert_eq!(sf_after.revenue[0].contributions.len(), 6);
    assert!(
        !sf_after.revenue[0]
            .contributions
            .iter()
            .any(|entry| entry.card == niekro),
        "Hoyt Niekro ($2 printed revenue) must contribute $0 revenue on a Save"
    );

    // Exact-replay reopen reproduces both seats' final state identically.
    let reopened = Game::open_game_one(&path, None).unwrap();
    assert_eq!(reopened.observe(SF), sf_after);
    assert_eq!(reopened.observe(NY), ny_after);
}

#[test]
fn bought_spit_ball_and_curve_defenders_cancel_home_threats_in_game_two_visitor_saves() {
    let dir = tempfile::tempdir().unwrap();

    // Spit Ball Save (seed 70): SF (Home) plays FA-092 Daisuke Darvish (Cyborg, Single + Double)
    // on play 6; NY (Visitor) plays bought FA-084 Dizzy Drysdale (Spit Ball, Double, $2 rev)
    // from On Deck -> cancels both Cyborg threats, goes to NY Dugout with 0 threats & $0 revenue.
    {
        let path = dir.path().join("save-spit-ball.json");
        let mut game = earned_game_two(&path, 70, Some(92), Some(84));

        let drysdale = held_card(&game.observe(NY), NY, 84);
        submit(&mut game, SF, Action::KeepSix);
        submit(&mut game, NY, Action::SetOnDeck { card: drysdale });

        play_game_two_to_visitor_save(&mut game, SF, 92, false);

        let before_events = game.observe(NY).events.len();
        submit(
            &mut game,
            NY,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let ny_after = game.observe(NY);
        let added = &ny_after.events[before_events..];
        assert!(added.contains(&Event::VisitorSavePlayed {
            seat: NY,
            card: drysdale,
            source: ResponseSource::OnDeck,
        }));
        assert!(added.contains(&Event::SpitBallCancelled { seat: NY }));
        assert!(
            !added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { .. })),
            "Spit Ball Save must cancel Darvish's Single + Double before settling: {added:?}"
        );
        assert!(
            !added.iter().any(
                |event| matches!(event, Event::ThreatsPlaced { card, .. } if *card == drysdale)
            ),
            "Save card must place zero threats"
        );
        assert!(
            ny_after.rosters[1]
                .dugout
                .iter()
                .any(|player| player.card == drysdale)
        );
        assert!(
            !ny_after.rosters[1]
                .in_play
                .iter()
                .any(|player| player.card == drysdale)
        );
        assert!(
            matches!(ny_after.game_one_end, Some(GameOneEnd::Decided { .. })),
            "seed 70 Spit Ball Save should decide Game 2: {:?}",
            ny_after.game_one_end
        );
        assert_eq!(ny_after.revenue[1].contributions.len(), 6);
        assert!(
            !ny_after.revenue[1]
                .contributions
                .iter()
                .any(|entry| entry.card == drysdale),
            "Drysdale ($2 printed revenue) must contribute $0 revenue on a Save"
        );

        let reopened = Game::open_game_one(&path, None).unwrap();
        assert_eq!(reopened.observe(SF), sf_after);
        assert_eq!(reopened.observe(NY), ny_after);
    }

    // Curve Save (seed 250): NY (Home) plays FA-096 Wiffle (Robot, Single/Single/Single) on play 6;
    // SF (Visitor) plays bought FA-092 Daisuke Darvish (Curve, Single+Double, $1 rev) from On Deck
    // -> cancels all 3 Robot singles, goes to SF Dugout with 0 threats & $0 revenue.
    {
        let path = dir.path().join("save-curve.json");
        let mut game = earned_game_two(&path, 250, Some(92), Some(96));

        let darvish = held_card(&game.observe(SF), SF, 92);
        submit(&mut game, SF, Action::SetOnDeck { card: darvish });
        submit(&mut game, NY, Action::KeepSix);

        play_game_two_to_visitor_save(&mut game, NY, 96, false);

        let before_events = game.observe(SF).events.len();
        submit(
            &mut game,
            SF,
            Action::PlayVisitorSave {
                source: ResponseSource::OnDeck,
            },
        );

        let sf_after = game.observe(SF);
        let ny_after = game.observe(NY);
        let added = &sf_after.events[before_events..];
        assert!(added.contains(&Event::VisitorSavePlayed {
            seat: SF,
            card: darvish,
            source: ResponseSource::OnDeck,
        }));
        assert!(added.contains(&Event::CurveCancelled { seat: SF }));
        assert!(
            !added
                .iter()
                .any(|event| matches!(event, Event::HitResolved { .. })),
            "Curve Save must cancel all 3 Wiffle singles before settling: {added:?}"
        );
        assert!(
            !added.iter().any(
                |event| matches!(event, Event::ThreatsPlaced { card, .. } if *card == darvish)
            ),
            "Save card must place zero threats"
        );
        assert!(
            sf_after.rosters[0]
                .dugout
                .iter()
                .any(|player| player.card == darvish)
        );
        assert!(
            !sf_after.rosters[0]
                .in_play
                .iter()
                .any(|player| player.card == darvish)
        );
        assert!(
            matches!(sf_after.game_one_end, Some(GameOneEnd::Decided { .. })),
            "seed 250 Curve Save should decide Game 2: {:?}",
            sf_after.game_one_end
        );
        assert_eq!(sf_after.revenue[0].contributions.len(), 6);
        assert!(
            !sf_after.revenue[0]
                .contributions
                .iter()
                .any(|entry| entry.card == darvish),
            "Darvish ($1 printed revenue) must contribute $0 revenue on a Save"
        );

        let reopened = Game::open_game_one(&path, None).unwrap();
        assert_eq!(reopened.observe(SF), sf_after);
        assert_eq!(reopened.observe(NY), ny_after);
    }
}
