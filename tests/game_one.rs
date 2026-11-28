use baseball_highlights_unfolded::{Action, Card, Decision, Game, Refusal, Seat};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

const SF: Seat = Seat::SanFrancisco;
const NY: Seat = Seat::NewYork;

fn saved_position(path: &Path) -> Value {
    let (_, payload) = unfolded_record_replacement::save::unseal(&fs::read(path).unwrap()).unwrap();
    payload["position"].clone()
}

fn cards(zone: &Value) -> Vec<Card> {
    serde_json::from_value(zone.clone()).unwrap()
}

fn assert_complete_inventory(position: &Value) {
    let market = cards(&position["row"])
        .into_iter()
        .chain(cards(&position["free_agent_deck"]));
    let mut instances = BTreeSet::new();
    let mut check_zone = |cards: Vec<Card>, serials: std::ops::RangeInclusive<u8>| {
        let actual = cards
            .iter()
            .map(|card| card.identity.serial())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, serials.clone().collect());
        assert_eq!(cards.len(), serials.count());
        assert!(cards.iter().all(|card| instances.insert(card.instance)));
    };
    check_zone(market.collect(), 61..=120);
    for (club, serials) in position["clubs"]
        .as_array()
        .unwrap()
        .iter()
        .zip([1..=15, 46..=60])
    {
        let held = cards(&club["lineup"])
            .into_iter()
            .chain(cards(&club["hand"]));
        let on_deck: Option<Card> = serde_json::from_value(club["on_deck"].clone()).unwrap();
        check_zone(held.chain(on_deck).collect(), serials);
    }
}

#[test]
fn seeded_deal_keeps_both_hands_private_until_the_visitor_opener() {
    let dir = tempfile::tempdir().unwrap();
    let mut homes = Vec::new();
    let mut deals = Vec::new();
    for seed in [0, 2] {
        let path = dir.path().join(format!("game-{seed}.json"));
        let mut game = Game::open_game_one(&path, Some(seed)).unwrap();
        let sf = game.observe(SF);
        let ny = game.observe(NY);
        let standing = sf.standing.unwrap();
        homes.push(standing.home);
        assert_eq!(standing.game, 1);
        assert_eq!(standing.wins, [0, 0]);
        assert!(
            sf.field
                .as_ref()
                .unwrap()
                .diamonds
                .iter()
                .all(|diamond| { diamond.score == 0 && diamond.bases == [None; 3] })
        );
        assert_eq!(sf.offers, ny.offers);
        assert_eq!(sf.free_agent_deck, 54);
        let offers: BTreeSet<_> = sf
            .offers
            .iter()
            .map(|offer| offer.player.card.identity)
            .collect();
        assert_eq!(offers.len(), 6);
        let initial_position = saved_position(&path);
        assert_complete_inventory(&initial_position);
        let repeat = dir.path().join(format!("same-seed-{seed}.json"));
        Game::open_game_one(&repeat, Some(seed)).unwrap();
        assert_eq!(saved_position(&repeat), initial_position);
        let fresh_deal = [
            initial_position["row"].clone(),
            initial_position["clubs"][0]["lineup"].clone(),
            initial_position["clubs"][1]["lineup"].clone(),
        ]
        .map(|pile| {
            cards(&pile)
                .into_iter()
                .map(|card| card.identity)
                .collect::<Vec<_>>()
        });
        deals.push(fresh_deal);
        for (index, view) in [&sf, &ny].into_iter().enumerate() {
            let Decision::ArrangeOpening { hand } = view.decision.as_ref().unwrap() else {
                panic!("both managers can arrange their own opening hand");
            };
            assert_eq!(hand.len(), 6);
            assert_eq!(view.rosters[index].hand.as_ref().unwrap().len(), 6);
            assert_eq!(view.rosters[1 - index].hand, None);
            assert!(view.rosters.iter().all(|roster| {
                roster.lineup == 9
                    && roster.hand_count == 6
                    && roster.active == 15
                    && roster.dugout.is_empty()
                    && roster.in_play.is_empty()
            }));
        }

        let reserved = ny.rosters[1].hand.as_ref().unwrap()[2];
        let sf_card = sf.rosters[0].hand.as_ref().unwrap()[0];
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            game.submit(ny.submission(Action::SetOnDeck { card: sf_card })),
            Err(Refusal::CardNotInHand)
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);

        game.submit(ny.submission(Action::SetOnDeck { card: reserved }))
            .unwrap();
        assert_eq!(
            game.submit(sf.submission(Action::KeepSix)),
            Err(Refusal::StaleDecision)
        );
        let waiting_sf = game.observe(SF);
        let waiting_ny = game.observe(NY);
        assert_eq!(waiting_ny.decision, None);
        assert_eq!(waiting_sf.rosters[1].on_deck, None);
        assert_eq!(waiting_sf.rosters[1].on_deck_count, 1);
        assert_eq!(waiting_ny.rosters[1].on_deck, Some(reserved));
        let old_hand = ny.rosters[1].hand.as_ref().unwrap();
        let new_hand = waiting_ny.rosters[1].hand.as_ref().unwrap();
        assert_eq!(new_hand.len(), 6);
        assert_eq!(
            new_hand
                .iter()
                .filter(|card| old_hand.contains(card))
                .count(),
            5
        );
        assert!(!new_hand.contains(&reserved));
        assert_eq!(
            new_hand[2],
            *cards(&initial_position["clubs"][1]["lineup"])
                .last()
                .unwrap()
        );
        let pending = saved_position(&path);
        assert_complete_inventory(&pending);
        assert_eq!(
            pending["free_agent_deck"],
            initial_position["free_agent_deck"]
        );
        assert_eq!(waiting_sf.rosters[1].lineup, 8);
        assert_eq!(waiting_sf.rosters[1].active, 15);
        assert_eq!(waiting_sf.events, sf.events);
        assert_eq!(waiting_sf.offers, sf.offers);
        assert_eq!(
            game.submit(waiting_ny.submission(Action::KeepSix)),
            Err(Refusal::WrongDecision)
        );

        let mut reopened = Game::open_game_one(&path, None).unwrap();
        assert_eq!(reopened.observe(SF), waiting_sf);
        assert_eq!(reopened.observe(NY), waiting_ny);
        reopened
            .submit(waiting_sf.submission(Action::KeepSix))
            .unwrap();
        assert!(game.refresh().unwrap());
        assert_eq!(game.observe(SF), reopened.observe(SF));
        assert_eq!(game.observe(NY), reopened.observe(NY));
        let visitor = standing.home.opponent();
        let opener = reopened.observe(visitor);
        assert_eq!(opener.acting_manager, Some(visitor));
        assert_eq!(opener.field.as_ref().unwrap().acting, visitor);
        assert_eq!(
            opener.rosters[0].hand,
            if visitor == SF {
                sf.rosters[0].hand.clone()
            } else {
                None
            }
        );
        assert_eq!(reopened.observe(SF).opening_setup, None);

        let restored =
            Game::recover_game_one(&path, dir.path().join(format!("restored-{seed}.json")))
                .unwrap();
        assert_eq!(restored.observe(SF), waiting_sf);
        assert_eq!(restored.observe(NY), waiting_ny);
        let reopened = Game::open_game_one(&path, Some(seed)).unwrap();
        assert_eq!(reopened.observe(visitor), opener);
    }
    assert_eq!(homes, [NY, SF]);
    for pile in 0..3 {
        assert_ne!(deals[0][pile], deals[1][pile]);
    }
}
