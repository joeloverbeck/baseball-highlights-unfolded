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

/// Club roster as seen by the choosing manager: private `hand` and `on_deck` carry
/// printed card identity/text ONLY for the viewer's own club, never the opponent's.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ChoiceRoster {
    #[serde(flatten)]
    pub public: PublicRoster,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec<Player>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_deck: Option<Player>,
}

impl ChoiceRoster {
    fn from_roster(mut roster: Roster) -> Self {
        let hand = roster
            .hand
            .take()
            .map(|cards| cards.into_iter().map(describe_card).collect());
        let on_deck = roster.on_deck.take().map(describe_card);
        Self {
            public: PublicRoster::from_roster(roster),
            hand,
            on_deck,
        }
    }
}

/// Strictly public committed table fields shared between `PublicSnapshot` and `ChoiceView`.
///
/// Structurally carries NO club hands, NO `on_deck`, NO hidden draw orders, NO legal
/// options/decision menus, NO `private_seed`, NO save path, and NO sealed cards
/// before joint reveal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PublicTable {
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
    pub offers: [Option<Offer>; 6],
    pub free_agent_deck: usize,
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
    /// The club that took the World Series, once one has the required wins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_winner: Option<Seat>,
    /// Whether the World Series is over, leaving no baseball decision.
    pub series_over: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldView>,
}

impl PublicTable {
    /// What a manager role reads of the committed table, kept one game long so an
    /// eleven-game series stays readable in one answer (#304):
    ///
    /// - `events` holds the current game's play-by-play, led in by the previous game's
    ///   final and the Buy Round after it; `results` and `standing` carry every game.
    /// - `field` holds the live diamonds, play and threats, without `resolutions`, the
    ///   desktop's per-step runner record. Each step's hit, steal or removal, its club and
    ///   its runs are the matching event's; each step's diamonds follow from the steps
    ///   before it; the current diamonds are `field.diamonds`.
    fn from_observation(observation: Observation) -> (Self, Seat, u8, [Roster; 2]) {
        let field = observation.field.map(|mut field| {
            field.resolutions = Vec::new();
            field
        });
        let public = Self {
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
            opening_setup: observation.opening_setup,
            game_one_end: observation.game_one_end,
            final_runs: observation.final_runs,
            results: observation.results,
            extra_commitments: observation.extra_commitments,
            events: lead_in_and_current_game(observation.events),
            standing: observation.standing,
            next_game: observation.next_game,
            series_winner: observation.series_winner,
            series_over: observation.series_over,
            field,
        };
        (
            public,
            observation.seat,
            observation.balance,
            observation.rosters,
        )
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
    #[serde(flatten)]
    pub public: PublicTable,
    pub seat: Seat,
    pub club: &'static str,
    pub balance: u8,
    pub rosters: [ChoiceRoster; 2],
    pub options: Vec<LegalOption>,
}

impl ChoiceView {
    pub fn for_game(game: &Game, seat: Seat) -> Self {
        Self::from_observation(game.observe(seat))
    }

    pub fn from_observation(observation: Observation) -> Self {
        let options = legal_options(&observation);
        let (public, seat, balance, [sf, ny]) = PublicTable::from_observation(observation);
        Self {
            public,
            seat,
            club: seat.abbreviation(),
            balance,
            rosters: [ChoiceRoster::from_roster(sf), ChoiceRoster::from_roster(ny)],
            options,
        }
    }
}

/// The current game's play-by-play, led in by the previous game's final and the Buy Round
/// after it, so a role's view stays one game long across an eleven-game series.
/// `results` and `standing` carry every game's outcome.
fn lead_in_and_current_game(mut events: Vec<Event>) -> Vec<Event> {
    let Some(started) = events
        .iter()
        .rposition(|event| matches!(event, Event::GameStarted { .. }))
    else {
        return events;
    };
    let from = events[..started]
        .iter()
        .rposition(|event| matches!(event, Event::GameFinished { .. }))
        .unwrap_or(0);
    events.drain(..from);
    events
}

/// A card named by its printed player, without the printed fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct NamedCard {
    pub card: Card,
    pub name: &'static str,
}

/// Public roster for the conversation authority, every card by name.
///
/// Like [`PublicRoster`], structurally omits `hand` and `on_deck` for BOTH clubs. Naming
/// the In Play and Dugout cards keeps a long series' talk view readable in one answer
/// (#304): the play-by-play says what each card did, `field.play` describes the current
/// matchup in full, and `offers` describes the Free Agents in full.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TalkRoster {
    pub seat: Seat,
    pub lineup: usize,
    pub in_play: Vec<NamedCard>,
    pub dugout: Vec<NamedCard>,
    pub active: usize,
    pub minor_leagues: usize,
    pub hand_count: usize,
    pub on_deck_count: usize,
}

impl TalkRoster {
    fn from_roster(roster: Roster) -> Self {
        let public = PublicRoster::from_roster(roster);
        let named = |players: Vec<Player>| {
            players
                .into_iter()
                .map(|player| NamedCard {
                    card: player.card,
                    name: player.name,
                })
                .collect()
        };
        Self {
            seat: public.seat,
            lineup: public.lineup,
            in_play: named(public.in_play),
            dugout: named(public.dugout),
            active: public.active,
            minor_leagues: public.minor_leagues,
            hand_count: public.hand_count,
            on_deck_count: public.on_deck_count,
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
    #[serde(flatten)]
    pub public: PublicTable,
    pub rosters: [TalkRoster; 2],
}

impl PublicSnapshot {
    pub fn from_game(game: &Game) -> Self {
        // Observe either seat and immediately strip every viewer-private field.
        let (public, _seat, _balance, [sf, ny]) =
            PublicTable::from_observation(game.observe(Seat::SanFrancisco));
        Self {
            public,
            rosters: [TalkRoster::from_roster(sf), TalkRoster::from_roster(ny)],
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
            for offer in observation.offers.iter().flatten() {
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
