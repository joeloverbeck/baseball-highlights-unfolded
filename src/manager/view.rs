use crate::{
    Action, Card, Decision, Event, FieldView, Game, GameOneEnd, GameResult, NextGame, Observation,
    Offer, OnDeckDestination, Player, ResponseSource, Revenue, Roster, Seat, Standing,
};
use serde::Serialize;

/// One legal action available to the choosing manager at the current revision.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LegalOption {
    pub id: String,
    pub label: String,
    pub action: Action,
}

/// Club roster as seen by the choosing manager: private `hand` and `on_deck` carry
/// printed card identity/text ONLY for the viewer's own club, never the opponent's.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChoiceRoster {
    pub seat: Seat,
    pub lineup: usize,
    pub in_play: Vec<Player>,
    pub dugout: Vec<Player>,
    pub active: usize,
    pub minor_leagues: usize,
    pub hand_count: usize,
    pub on_deck_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec<Player>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_deck: Option<Player>,
}

impl ChoiceRoster {
    fn from_roster(roster: Roster) -> Self {
        let hand = roster
            .hand
            .map(|cards| cards.into_iter().map(describe_card).collect());
        let on_deck = roster.on_deck.map(describe_card);
        Self {
            seat: roster.seat,
            lineup: roster.lineup,
            in_play: roster.in_play,
            dugout: roster.dugout,
            active: roster.active,
            minor_leagues: roster.minor_leagues,
            hand_count: roster.hand_count,
            on_deck_count: roster.on_deck_count,
            hand,
            on_deck,
        }
    }
}

/// Strictly club-scoped view for the isolated choice authority.
///
/// Contains public committed state, ONLY the choosing club's own private `hand` and
/// `on_deck` (with printed identities and card text), and the mechanically derived
/// legal options at `revision`. Never contains opposing private cards, hidden draw
/// orders, sealed opposing commitments, save paths, or human chat text.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChoiceView {
    pub series: String,
    pub revision: u64,
    pub seat: Seat,
    pub club: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_chooser: Option<Seat>,
    pub first_buyer: Option<Seat>,
    pub acting_manager: Option<Seat>,
    pub buyer: Option<Seat>,
    pub demotion_pending: bool,
    pub revenue: [Revenue; 2],
    pub balances: [u8; 2],
    pub balance: u8,
    pub offers: [Offer; 6],
    pub free_agent_deck: usize,
    pub rosters: [ChoiceRoster; 2],
    pub options: Vec<LegalOption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening_setup: Option<[bool; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_one_end: Option<GameOneEnd>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_runs: Option<[u16; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<GameResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_commitments: Option<[bool; 2]>,
    pub events: Vec<Event>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_game: Option<NextGame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldView>,
}

impl ChoiceView {
    pub fn for_game(game: &Game, seat: Seat) -> Self {
        Self::from_observation(game.observe(seat))
    }

    pub fn from_observation(observation: Observation) -> Self {
        let options = legal_options(&observation);
        let [sf, ny] = observation.rosters;
        Self {
            series: observation.series,
            revision: observation.revision,
            seat: observation.seat,
            club: observation.seat.abbreviation(),
            order_chooser: observation.order_chooser,
            first_buyer: observation.first_buyer,
            acting_manager: observation.acting_manager,
            buyer: observation.buyer,
            demotion_pending: observation.demotion_pending,
            revenue: observation.revenue,
            balances: observation.balances,
            balance: observation.balance,
            offers: observation.offers,
            free_agent_deck: observation.free_agent_deck,
            rosters: [ChoiceRoster::from_roster(sf), ChoiceRoster::from_roster(ny)],
            options,
            opening_setup: observation.opening_setup,
            game_one_end: observation.game_one_end,
            final_runs: observation.final_runs,
            results: observation.results,
            extra_commitments: observation.extra_commitments,
            events: observation.events,
            standing: observation.standing,
            next_game: observation.next_game,
            field: observation.field,
        }
    }
}

/// Public-only roster projection: structurally omits `hand` and `on_deck` for BOTH clubs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PublicRoster {
    pub seat: Seat,
    pub lineup: usize,
    pub in_play: Vec<Player>,
    pub dugout: Vec<Player>,
    pub active: usize,
    pub minor_leagues: usize,
    pub hand_count: usize,
    pub on_deck_count: usize,
}

impl PublicRoster {
    fn from_roster(roster: Roster) -> Self {
        Self {
            seat: roster.seat,
            lineup: roster.lineup,
            in_play: roster.in_play,
            dugout: roster.dugout,
            active: roster.active,
            minor_leagues: roster.minor_leagues,
            hand_count: roster.hand_count,
            on_deck_count: roster.on_deck_count,
        }
    }
}

/// Strictly public committed game facts for the isolated conversation authority.
///
/// Structurally carries NO `hand`, NO `on_deck`, NO hidden draw orders, NO legal
/// options/decision menus, NO `private_seed`, NO save path, and NO sealed cards
/// before joint reveal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PublicSnapshot {
    pub series: String,
    pub revision: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_chooser: Option<Seat>,
    pub first_buyer: Option<Seat>,
    pub acting_manager: Option<Seat>,
    pub buyer: Option<Seat>,
    pub demotion_pending: bool,
    pub revenue: [Revenue; 2],
    pub balances: [u8; 2],
    pub offers: [Offer; 6],
    pub free_agent_deck: usize,
    pub rosters: [PublicRoster; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening_setup: Option<[bool; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_one_end: Option<GameOneEnd>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_runs: Option<[u16; 2]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<GameResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_commitments: Option<[bool; 2]>,
    pub events: Vec<Event>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_game: Option<NextGame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldView>,
}

impl PublicSnapshot {
    pub fn from_game(game: &Game) -> Self {
        // Observe either seat and immediately strip every viewer-private field.
        let observation = game.observe(Seat::SanFrancisco);
        let [sf, ny] = observation.rosters;
        Self {
            series: observation.series,
            revision: observation.revision,
            order_chooser: observation.order_chooser,
            first_buyer: observation.first_buyer,
            acting_manager: observation.acting_manager,
            buyer: observation.buyer,
            demotion_pending: observation.demotion_pending,
            revenue: observation.revenue,
            balances: observation.balances,
            offers: observation.offers,
            free_agent_deck: observation.free_agent_deck,
            rosters: [PublicRoster::from_roster(sf), PublicRoster::from_roster(ny)],
            opening_setup: observation.opening_setup,
            game_one_end: observation.game_one_end,
            final_runs: observation.final_runs,
            results: observation.results,
            extra_commitments: observation.extra_commitments,
            events: observation.events,
            standing: observation.standing,
            next_game: observation.next_game,
            field: observation.field,
        }
    }
}

fn describe_card(card: Card) -> Player {
    Player::describe(card).expect("every card in play has audited printed fields")
}

/// Mechanically derive the choosing manager's legal options from its `Observation`.
pub fn legal_options(observation: &Observation) -> Vec<LegalOption> {
    let Some(decision) = &observation.decision else {
        return Vec::new();
    };
    let mut options = Vec::new();
    match decision {
        Decision::ArrangeOpening { hand } => {
            options.push(LegalOption {
                id: "keep-six".into(),
                label: "Keep all six cards in hand".into(),
                action: Action::KeepSix,
            });
            for player in hand {
                options.push(LegalOption {
                    id: format!("set-on-deck-{}", player.card.identity),
                    label: format!("Set {} ({}) On Deck", player.card.identity, player.name),
                    action: Action::SetOnDeck { card: player.card },
                });
            }
        }
        Decision::PlaceOnDeck { card } => {
            let player = describe_card(*card);
            options.push(LegalOption {
                id: "place-on-deck-lineup".into(),
                label: format!(
                    "Return On Deck {} ({}) to Lineup",
                    card.identity, player.name
                ),
                action: Action::PlaceOnDeck {
                    destination: OnDeckDestination::Lineup,
                },
            });
            options.push(LegalOption {
                id: "place-on-deck-dugout".into(),
                label: format!(
                    "Place On Deck {} ({}) in Dugout",
                    card.identity, player.name
                ),
                action: Action::PlaceOnDeck {
                    destination: OnDeckDestination::Dugout,
                },
            });
        }
        Decision::OpenBuyRound => {
            options.push(LegalOption {
                id: "open-buy-round".into(),
                label: "Open the Buy Round".into(),
                action: Action::OpenBuyRound,
            });
        }
        Decision::ChooseOrder => {
            options.push(LegalOption {
                id: "choose-order-sf".into(),
                label: "San Francisco buys first".into(),
                action: Action::ChooseOrder {
                    first: Seat::SanFrancisco,
                },
            });
            options.push(LegalOption {
                id: "choose-order-ny".into(),
                label: "New York buys first".into(),
                action: Action::ChooseOrder {
                    first: Seat::NewYork,
                },
            });
        }
        Decision::Sign { affordable } => {
            for offer in &observation.offers {
                if affordable.contains(&offer.player.card) {
                    options.push(LegalOption {
                        id: format!("sign-slot-{}-{}", offer.slot, offer.player.card.identity),
                        label: format!(
                            "Sign {} ({}) from slot {} for ${}",
                            offer.player.card.identity, offer.player.name, offer.slot, offer.cost
                        ),
                        action: Action::Sign {
                            slot: offer.slot,
                            card: offer.player.card,
                        },
                    });
                }
            }
            options.push(LegalOption {
                id: "pass".into(),
                label: "Finish buying".into(),
                action: Action::Pass,
            });
        }
        Decision::Demote { eligible } => {
            for &card in eligible {
                let player = describe_card(card);
                options.push(LegalOption {
                    id: format!("demote-{}", card.identity),
                    label: format!("Demote {} ({})", card.identity, player.name),
                    action: Action::Demote { card },
                });
            }
        }
        Decision::StartGame => {
            options.push(LegalOption {
                id: "start-game".into(),
                label: "Start the next mini-game".into(),
                action: Action::StartGame,
            });
        }
        Decision::PlayCard { hand, pinch_hit } => {
            let extra = observation.extra_commitments.is_some();
            let prefix = if extra { "commit-extra" } else { "play" };
            for player in hand {
                options.push(LegalOption {
                    id: format!("{prefix}-{}", player.card.identity),
                    label: format!(
                        "{} {} ({})",
                        if extra { "Commit" } else { "Play" },
                        player.card.identity,
                        player.name
                    ),
                    action: Action::PlayCard { card: player.card },
                });
                if player.pinch_hitter
                    && let Some(sources) = pinch_hit
                {
                    if sources.on_deck {
                        options.push(LegalOption {
                            id: format!("pinch-hit-{}-on-deck", player.card.identity),
                            label: format!(
                                "Pinch Hit {} ({}) from On Deck",
                                player.card.identity, player.name
                            ),
                            action: Action::PinchHit {
                                card: player.card,
                                source: ResponseSource::OnDeck,
                            },
                        });
                    }
                    if sources.lineup {
                        options.push(LegalOption {
                            id: format!("pinch-hit-{}-lineup", player.card.identity),
                            label: format!(
                                "Pinch Hit {} ({}) from Lineup",
                                player.card.identity, player.name
                            ),
                            action: Action::PinchHit {
                                card: player.card,
                                source: ResponseSource::Lineup,
                            },
                        });
                    }
                }
            }
        }
        Decision::VisitorSave { sources } => {
            options.push(LegalOption {
                id: "decline-visitor-save".into(),
                label: "Decline Visitor Save".into(),
                action: Action::DeclineVisitorSave,
            });
            if sources.on_deck {
                options.push(LegalOption {
                    id: "visitor-save-on-deck".into(),
                    label: "Play Visitor Save from On Deck".into(),
                    action: Action::PlayVisitorSave {
                        source: ResponseSource::OnDeck,
                    },
                });
            }
            if sources.lineup {
                options.push(LegalOption {
                    id: "visitor-save-lineup".into(),
                    label: "Play Visitor Save from Lineup".into(),
                    action: Action::PlayVisitorSave {
                        source: ResponseSource::Lineup,
                    },
                });
            }
        }
        Decision::RemoveRunners { effect, eligible } => {
            let limit = effect.limit();
            for mask in 0u8..8 {
                let bases = [mask & 1 != 0, mask & 2 != 0, mask & 4 != 0];
                let count = bases.iter().filter(|&&selected| selected).count();
                let all_legal = bases
                    .into_iter()
                    .zip(*eligible)
                    .all(|(selected, legal)| !selected || legal);
                if count <= limit && all_legal {
                    let suffix = match bases {
                        [false, false, false] => "none".to_owned(),
                        _ => (1..=3)
                            .filter(|&base| bases[base - 1])
                            .map(|base| base.to_string())
                            .collect::<Vec<_>>()
                            .join("-"),
                    };
                    options.push(LegalOption {
                        id: format!("remove-runners-{suffix}"),
                        label: format!("{} ({suffix})", effect.label()),
                        action: Action::RemoveRunners { bases },
                    });
                }
            }
        }
        Decision::Glove { targets } => {
            for preview in targets {
                options.push(LegalOption {
                    id: format!(
                        "cancel-hit-{}-{}",
                        preview.target.card.identity, preview.target.number
                    ),
                    label: format!(
                        "Cancel {} box {} ({})",
                        preview.target.card.identity,
                        preview.target.number,
                        preview.cancelled.label()
                    ),
                    action: Action::CancelHit {
                        target: preview.target,
                    },
                });
            }
        }
    }
    options
}
