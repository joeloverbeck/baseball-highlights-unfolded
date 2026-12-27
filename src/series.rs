use crate::{
    Card, CardId, FieldView, GlovePreview, GloveReview, Hit, HitBox, Player, Runner, RunnerRemoval,
    Threat, field::Field,
};
use serde::{Deserialize, Serialize};
use std::{
    fmt, fs,
    io::{self, ErrorKind},
    path::{self, Component, Path, PathBuf},
};
use unfolded_random::SeededRandom;
use unfolded_record_replacement::{lock_path, previous_path, save};

mod game_one;

pub(crate) const SF_IN_PLAY: [u8; 6] = [2, 4, 5, 8, 11, 14];
pub(crate) const NY_IN_PLAY: [u8; 6] = [50, 56, 57, 58, 59, 60];
pub(crate) const OPENING_ROW: [u8; 6] = [61, 62, 63, 64, 65, 66];
pub(crate) const FIRST_REFILL: u8 = 67;
pub(crate) const SECOND_REFILL: u8 = 68;
const THIRD_REFILL: u8 = 69;
const SEATS: [Seat; 2] = [Seat::SanFrancisco, Seat::NewYork];
const FIRST_HOME: Seat = Seat::SanFrancisco;
/// The Expert format's wins to take the World Series, so at most eleven games.
pub const REQUIRED_WINS: u8 = 6;
const REVIEWED_OPENING_PLAYS: usize = 3;
const REGULATION_CARDS: usize = 6;
pub const EXTRA_HAND_SIZE: usize = 3;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Seat {
    SanFrancisco,
    NewYork,
}

impl Seat {
    pub fn abbreviation(self) -> &'static str {
        match self {
            Self::SanFrancisco => "SF",
            Self::NewYork => "NY",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::SanFrancisco => "San Francisco",
            Self::NewYork => "New York",
        }
    }

    pub const fn opponent(self) -> Self {
        match self {
            Self::SanFrancisco => Self::NewYork,
            Self::NewYork => Self::SanFrancisco,
        }
    }

    /// The club's place in SF, NY order, as in `Standing::wins` and `GameResult::runs`.
    pub fn index(self) -> usize {
        match self {
            Self::SanFrancisco => 0,
            Self::NewYork => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    KeepSix,
    SetOnDeck { card: Card },
    PlaceOnDeck { destination: OnDeckDestination },
    OpenBuyRound,
    ChooseOrder { first: Seat },
    Sign { slot: u8, card: Card },
    Demote { card: Card },
    Pass,
    StartGame,
    PlayCard { card: Card },
    PinchHit { card: Card, source: ResponseSource },
    DeclineVisitorSave,
    PlayVisitorSave { source: ResponseSource },
    CancelHit { target: HitBox },
    RemoveRunners { bases: [bool; 3] },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OnDeckDestination {
    Lineup,
    Dugout,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResponseSource {
    OnDeck,
    Lineup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ResponseSources {
    pub on_deck: bool,
    pub lineup: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Submission {
    pub series: String,
    pub seat: Seat,
    pub revision: u64,
    pub action: Action,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Refusal {
    WrongSeries,
    StaleDecision,
    WrongSeat,
    WrongDecision,
    OfferChanged,
    Unaffordable,
    Ineligible,
    CardNotInHand,
    PinchHitUnavailable,
    VisitorSaveUnavailable,
    HitChanged,
    InvalidRunners,
    /// The World Series is decided: SF and NY wins, in that order.
    SeriesOver {
        winner: Seat,
        wins: [u8; 2],
    },
    Save(String),
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = match self {
            Self::WrongSeries => "The choice belongs to a different series.",
            Self::StaleDecision => "The decision changed. Observe the current choices.",
            Self::WrongSeat => "This seat is observing the other manager’s decision.",
            Self::WrongDecision => "This action is unavailable at the current decision.",
            Self::OfferChanged => "That card does not occupy the selected Buy Row slot.",
            Self::Unaffordable => "The buyer cannot afford this offer.",
            Self::Ineligible => "Choose an eligible player from the buyer’s In Play cards.",
            Self::CardNotInHand => "Choose a card from this manager’s hand.",
            Self::PinchHitUnavailable => "Choose a PH-marked player and an available source.",
            Self::VisitorSaveUnavailable => "Choose an available Visitor Save source.",
            Self::HitChanged => "That hit box is unavailable on the opposing play.",
            Self::InvalidRunners => "Choose eligible opposing bases within the printed limit.",
            Self::SeriesOver { winner, wins } => {
                return write!(
                    formatter,
                    "The World Series is over. {} won it, {}-{}.",
                    winner.name(),
                    wins[winner.index()],
                    wins[winner.opponent().index()]
                );
            }
            Self::Save(error) => return write!(formatter, "Series save: {error}"),
        };
        formatter.write_str(message)
    }
}

impl std::error::Error for Refusal {}

impl From<save::Error> for Refusal {
    fn from(error: save::Error) -> Self {
        Self::Save(error.to_string())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    OrderChosen {
        chooser: Seat,
        first: Seat,
    },
    Signed {
        seat: Seat,
        card: Card,
        slot: u8,
        paid: u8,
        /// The Free Agent that entered the bought slot, or none when the deck was empty.
        replacement: Option<Card>,
    },
    Demoted {
        seat: Seat,
        card: Card,
    },
    Passed {
        seat: Seat,
        unspent: u8,
    },
    GameStarted {
        home: Seat,
    },
    OpeningLineupRecycled {
        seat: Seat,
        count: usize,
        /// Cards already drawn from the previous Lineup before the recycle.
        drawn: usize,
        /// Total cards required by this opening draw.
        needed: usize,
    },
    CardPlayed {
        seat: Seat,
        card: Card,
    },
    PinchHit {
        seat: Seat,
        outgoing: Card,
        source: ResponseSource,
        recycled: usize,
    },
    ExtraPairRevealed {
        /// SF and NY, in that order.
        cards: [Card; 2],
    },
    ExtraLineupRecycled {
        seat: Seat,
        from: ExtraRecycleSource,
        count: usize,
        /// Cards already drawn for this hand before the recycle.
        drawn: usize,
    },
    VisitorSaveDeclined {
        seat: Seat,
    },
    VisitorSavePlayed {
        seat: Seat,
        card: Card,
        source: ResponseSource,
    },
    GameFinished {
        winner: Seat,
        /// Final SF and NY runs, in that order.
        runs: [u16; 2],
    },
    FastballCancelled {
        seat: Seat,
    },
    CurveCancelled {
        seat: Seat,
    },
    SpitBallCancelled {
        seat: Seat,
    },
    KnuckleballApplied {
        seat: Seat,
        cancelled: u8,
        reduced: u8,
    },
    ImmediateHit {
        seat: Seat,
        card: Card,
        hit: Hit,
        runs: u16,
    },
    StolenBase {
        seat: Seat,
        card: Card,
        advanced: u8,
        runs: u16,
    },
    GloveCancelled {
        seat: Seat,
        threat: Threat,
        chosen: bool,
    },
    RunnersChosen {
        seat: Seat,
        effect: RunnerRemoval,
        removed: [Option<Runner>; 3],
    },
    HitResolved {
        seat: Seat,
        threat: Threat,
        runs: u16,
    },
    ThreatsPlaced {
        seat: Seat,
        card: Card,
        count: u8,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraRecycleSource {
    Dugout,
    PlayedExtraCards,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum Decision {
    ArrangeOpening {
        hand: Vec<Player>,
    },
    PlaceOnDeck {
        card: Card,
    },
    OpenBuyRound,
    ChooseOrder,
    /// The buyer may choose any affordable card or finish buying.
    Sign {
        affordable: Vec<Card>,
    },
    Demote {
        eligible: Vec<Card>,
    },
    StartGame,
    PlayCard {
        hand: Vec<Player>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pinch_hit: Option<ResponseSources>,
    },
    VisitorSave {
        sources: ResponseSources,
    },
    RemoveRunners {
        effect: RunnerRemoval,
        eligible: [bool; 3],
    },
    Glove {
        targets: Vec<GlovePreview>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Offer {
    pub slot: u8,
    pub player: Player,
    pub cost: u8,
    pub balance_after: Option<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Roster {
    pub seat: Seat,
    pub lineup: usize,
    pub in_play: Vec<Player>,
    pub dugout: Vec<Player>,
    pub active: usize,
    pub minor_leagues: usize,
    pub hand_count: usize,
    pub on_deck_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand: Option<Vec<Card>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_deck: Option<Card>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Contribution {
    pub card: Card,
    pub amount: u8,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Revenue {
    pub seat: Seat,
    pub contributions: Vec<Contribution>,
    pub total: u8,
}

impl Revenue {
    fn earned(seat: Seat, cards: &[Card]) -> Self {
        let contributions: Vec<_> = cards
            .iter()
            .map(|&card| Contribution {
                card,
                amount: Player::public(card).revenue,
            })
            .collect();
        let total = contributions.iter().map(|entry| entry.amount).sum();
        Self {
            seat,
            contributions,
            total,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Observation {
    pub series: String,
    pub revision: u64,
    pub seat: Seat,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order_chooser: Option<Seat>,
    pub first_buyer: Option<Seat>,
    pub acting_manager: Option<Seat>,
    pub buyer: Option<Seat>,
    pub demotion_pending: bool,
    pub revenue: [Revenue; 2],
    pub balances: [u8; 2],
    pub balance: u8,
    /// Buy Row slots 1 to 6. A slot is empty once a purchase finds the Free Agent Deck empty.
    pub offers: [Option<Offer>; 6],
    pub free_agent_deck: usize,
    pub rosters: [Roster; 2],
    pub decision: Option<Decision>,
    /// Pending opening decisions in SF, NY order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening_setup: Option<[bool; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_one_end: Option<GameOneEnd>,
    /// Final runs of the current mini-game in SF, NY order, including after cleanup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_runs: Option<[u16; 2]>,
    /// Recorded mini-game finals in series order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub results: Vec<GameResult>,
    /// Sealed commitments in SF, NY order, present until joint reveal.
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
    /// Whether the deciding game is over, leaving no baseball decision.
    pub series_over: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field: Option<FieldView>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum GameOneEnd {
    VisitorSave,
    Decided { winner: Seat },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct GameResult {
    pub game: u8,
    pub home: Seat,
    pub winner: Seat,
    /// Final SF and NY runs, in that order.
    pub runs: [u16; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Standing {
    pub game: u8,
    pub home: Seat,
    /// SF and NY games won, in that order.
    pub wins: [u8; 2],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct NextGame {
    #[serde(flatten)]
    pub standing: Standing,
    pub first_player: Seat,
}

/// The current mini-game's part of `events`, which span the whole series. Per-game UI,
/// accounting and extra-inning state read this, so an earlier mini-game never shows in
/// a later one.
pub fn current_game_events(events: &[Event]) -> &[Event] {
    let start = events
        .iter()
        .rposition(|event| matches!(event, Event::GameStarted { .. }))
        .map_or(0, |index| index + 1);
    &events[start..]
}

fn current_result(results: &[GameResult], game: u8) -> Option<GameResult> {
    results
        .iter()
        .rev()
        .find(|result| result.game == game)
        .copied()
}

impl Observation {
    pub fn submission(&self, action: Action) -> Submission {
        Submission {
            series: self.series.clone(),
            seat: self.seat,
            revision: self.revision,
            action,
        }
    }

    pub fn current_game_events(&self) -> &[Event] {
        current_game_events(&self.events)
    }

    pub fn current_result(&self) -> Option<GameResult> {
        current_result(&self.results, self.standing?.game)
    }

    pub fn prior_results(&self) -> &[GameResult] {
        let Some(game) = self.standing.map(|standing| standing.game) else {
            return &[];
        };
        let end = self.results.partition_point(|result| result.game < game);
        &self.results[..end]
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
struct Club {
    // Back of the vector is the top of the face-down pile.
    lineup: Vec<Card>,
    in_play: Vec<Card>,
    dugout: Vec<Card>,
    minor_leagues: Vec<Card>,
    hand: Vec<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    on_deck: Option<Card>,
}

impl Club {
    fn observe(&self, seat: Seat, viewer: Seat) -> Roster {
        let on_deck_count = usize::from(self.on_deck.is_some());
        Roster {
            seat,
            lineup: self.lineup.len(),
            in_play: self.in_play.iter().copied().map(Player::public).collect(),
            dugout: self.dugout.iter().copied().map(Player::public).collect(),
            active: self.lineup.len()
                + self.in_play.len()
                + self.dugout.len()
                + self.hand.len()
                + on_deck_count,
            minor_leagues: self.minor_leagues.len(),
            hand_count: self.hand.len(),
            on_deck_count,
            hand: (seat == viewer).then(|| self.hand.clone()),
            on_deck: self.on_deck.filter(|_| seat == viewer),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
enum Phase {
    MiniGame { pending: [bool; 2] },
    ExtraInning { sealed: [Option<Action>; 2] },
    ExtraPair,
    Final,
    Order,
    Shopping,
    Demotion,
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PostFinal {
    Stopped,
    PlaceOnDeck([Option<Card>; 2]),
    OpenBuyRound(Seat),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum BuyRoundFixture {
    Reviewed,
    RevenueTie,
    RepeatPurchase,
    MarketReview {
        page: MarketPage,
    },
    /// The reviewed Buy Row with only Mickey Maris left in the Free Agent Deck, and enough
    /// New York revenue to buy until a bought slot stays empty.
    LastFreeAgent,
}

/// Six consecutive original Free Agents in a reproducible market review.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct MarketPage(u8);

impl TryFrom<u8> for MarketPage {
    type Error = &'static str;

    fn try_from(page: u8) -> Result<Self, Self::Error> {
        if (1..=10).contains(&page) {
            Ok(Self(page))
        } else {
            Err("Choose a market review page from 1 to 10.")
        }
    }
}

impl From<MarketPage> for u8 {
    fn from(page: MarketPage) -> Self {
        page.0
    }
}

impl MarketPage {
    fn row(self) -> [u8; 6] {
        let first = CardId::ORIGINAL_FREE_AGENTS.start() + (self.0 - 1) * 6;
        std::array::from_fn(|index| first + index as u8)
    }
}

impl BuyRoundFixture {
    const ALL: [Self; 4] = [
        Self::Reviewed,
        Self::RevenueTie,
        Self::RepeatPurchase,
        Self::LastFreeAgent,
    ];

    fn ny_in_play(self) -> [u8; 6] {
        match self {
            Self::Reviewed | Self::MarketReview { .. } => NY_IN_PLAY,
            Self::RevenueTie => [50, 53, 56, 57, 58, 59],
            Self::RepeatPurchase | Self::LastFreeAgent => [47, 49, 50, 52, 58, 60],
        }
    }

    fn winner(self) -> Seat {
        match self {
            Self::RevenueTie => Seat::SanFrancisco,
            Self::Reviewed
            | Self::RepeatPurchase
            | Self::MarketReview { .. }
            | Self::LastFreeAgent => Seat::NewYork,
        }
    }

    fn refills(self) -> &'static [u8] {
        match self {
            Self::LastFreeAgent => &[FIRST_REFILL],
            Self::Reviewed | Self::RevenueTie => &[FIRST_REFILL, SECOND_REFILL],
            Self::RepeatPurchase => &[FIRST_REFILL, SECOND_REFILL, THIRD_REFILL],
            Self::MarketReview { .. } => &[],
        }
    }
}

pub(crate) fn buy_round_face_ids() -> impl Iterator<Item = CardId> {
    SF_IN_PLAY
        .into_iter()
        .chain(OPENING_ROW)
        .chain(BuyRoundFixture::ALL.into_iter().flat_map(|fixture| {
            fixture
                .ny_in_play()
                .into_iter()
                .chain(fixture.refills().iter().copied())
        }))
        .map(CardId::original)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Position {
    phase: Phase,
    first_buyer: Option<Seat>,
    buyer: Option<Seat>,
    winner: Option<Seat>,
    revenue: [Revenue; 2],
    balances: [u8; 2],
    row: [Option<Card>; 6],
    free_agent_deck: Vec<Card>,
    clubs: [Club; 2],
    events: Vec<Event>,
    field_review: Option<Field>,
    opening: Option<Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recycle_random: Option<u64>,
}

impl Position {
    fn new(private_seed: u64, fixture: BuyRoundFixture) -> Self {
        let mut random = SeededRandom::new(private_seed);
        let physical = physical_cards(&mut random);
        let mut club = |starters: std::ops::RangeInclusive<u8>, in_play: [u8; 6]| {
            let mut lineup: Vec<_> = starters
                .filter(|id| !in_play.contains(id))
                .map(&physical)
                .collect();
            random.shuffle(&mut lineup);
            Club {
                lineup,
                in_play: in_play.map(&physical).to_vec(),
                ..Club::default()
            }
        };
        let clubs = [
            club(1..=15, SF_IN_PLAY),
            club(46..=60, fixture.ny_in_play()),
        ];
        let row = match fixture {
            BuyRoundFixture::MarketReview { page } => page.row(),
            _ => OPENING_ROW,
        };
        let refills = fixture.refills();
        let market_review = matches!(fixture, BuyRoundFixture::MarketReview { .. });
        // The older review's first refill has always been set aside before shuffling.
        let mut free_agent_deck: Vec<_> = CardId::ORIGINAL_FREE_AGENTS
            .filter(|id| !row.contains(id) && (market_review || *id != FIRST_REFILL))
            .map(&physical)
            .collect();
        random.shuffle(&mut free_agent_deck);
        if market_review {
            let ids = CardId::ORIGINAL_FREE_AGENTS;
            let next = if row[5] == *ids.end() {
                *ids.start()
            } else {
                row[5] + 1
            };
            free_agent_deck.retain(|card| card.identity.serial() != next);
            free_agent_deck.push(physical(next));
        } else {
            free_agent_deck.retain(|card| !refills.contains(&card.identity.serial()));
            free_agent_deck.extend(refills.iter().rev().copied().map(&physical));
        }
        if fixture == BuyRoundFixture::LastFreeAgent {
            // Every other Free Agent is set aside, leaving only the refills.
            free_agent_deck.drain(..free_agent_deck.len() - refills.len());
        }
        let revenue = SEATS.map(|seat| Revenue::earned(seat, &clubs[seat.index()].in_play));
        let balances = revenue.each_ref().map(|income| income.total);
        Self {
            phase: Phase::Order,
            first_buyer: None,
            buyer: None,
            winner: Some(fixture.winner()),
            revenue,
            balances,
            row: row.map(|serial| Some(physical(serial))),
            free_agent_deck,
            clubs,
            events: Vec::new(),
            field_review: None,
            opening: None,
            recycle_random: None,
        }
    }

    fn new_glove_review(private_seed: u64, fixture: GloveReview) -> Self {
        let mut position = Self::new(private_seed, BuyRoundFixture::Reviewed);
        position.phase = Phase::Complete;
        position.balances = [0; 2];
        for club in &mut position.clubs {
            club.dugout.append(&mut club.in_play);
        }
        let (defender, opposing) = fixture.cards();
        let runner = fixture
            .runner()
            .map(|serial| position.put_review_card_in_play(Seat::NewYork, serial));
        let defender = position.put_review_card_in_play(Seat::SanFrancisco, defender);
        let opposing = position.put_review_card_in_play(Seat::NewYork, opposing);
        position.field_review = Some(Field::reviewed(
            defender,
            opposing,
            runner,
            &mut position.events,
        ));
        position
    }

    fn put_review_card_in_play(&mut self, seat: Seat, serial: u8) -> Card {
        let club = &mut self.clubs[seat.index()];
        let identity = CardId::original(serial);
        let card = if let Some(index) = club
            .lineup
            .iter()
            .position(|card| card.identity == identity)
        {
            club.lineup.remove(index)
        } else if let Some(index) = club
            .dugout
            .iter()
            .position(|card| card.identity == identity)
        {
            club.dugout.remove(index)
        } else {
            let index = self
                .free_agent_deck
                .iter()
                .position(|card| card.identity == identity)
                .expect("the reviewed Free Agent is in the original deck");
            let demoted = club.dugout.remove(0);
            club.minor_leagues.push(demoted);
            self.free_agent_deck.remove(index)
        };
        club.in_play.push(card);
        card
    }

    fn order_chooser(&self) -> Option<Seat> {
        use std::cmp::Ordering;
        let winner = self.winner?;
        Some(match self.revenue[0].total.cmp(&self.revenue[1].total) {
            Ordering::Less => Seat::SanFrancisco,
            Ordering::Greater => Seat::NewYork,
            Ordering::Equal => winner.opponent(),
        })
    }

    /// The latest game's Home club. A Buy Round fixture's implied Game 1 was hosted by SF.
    fn current_home(&self) -> Seat {
        self.events
            .iter()
            .rev()
            .find_map(|event| match event {
                Event::GameStarted { home } => Some(*home),
                _ => None,
            })
            .unwrap_or(FIRST_HOME)
    }

    pub(super) fn current_game_events(&self) -> &[Event] {
        current_game_events(&self.events)
    }

    fn current_game(&self, setup: StartingSetup) -> Option<u8> {
        let prior = setup.implied_prior_games()?;
        let started = u8::try_from(
            self.events
                .iter()
                .filter(|event| matches!(event, Event::GameStarted { .. }))
                .count(),
        )
        .expect("series game count fits in u8");
        Some(prior + started)
    }

    /// The World Series winner and the SF and NY wins, once a club has the required wins.
    fn series_result(&self, setup: StartingSetup) -> Option<(Seat, [u8; 2])> {
        let wins = self.wins(&self.recorded_results(setup));
        SEATS
            .into_iter()
            .find(|seat| wins[seat.index()] >= REQUIRED_WINS)
            .map(|winner| (winner, wins))
    }

    fn require_series_open(&self, setup: StartingSetup) -> Result<(), Refusal> {
        match self.series_result(setup) {
            Some((winner, wins)) => Err(Refusal::SeriesOver { winner, wins }),
            None => Ok(()),
        }
    }

    fn can_continue_series(&self, setup: StartingSetup) -> bool {
        self.current_game(setup).is_some() && self.series_result(setup).is_none()
    }

    fn can_start_next_game(&self, setup: StartingSetup) -> bool {
        setup.market_review().is_none() && self.can_continue_series(setup)
    }

    /// Each game's Home club is the previous game's Visitor.
    fn next_game_home(&self) -> Seat {
        self.current_home().opponent()
    }

    pub(super) fn post_final(&self, setup: StartingSetup) -> PostFinal {
        if !self.can_continue_series(setup) {
            return PostFinal::Stopped;
        }
        let on_deck = self.clubs.each_ref().map(|club| club.on_deck);
        if on_deck.iter().any(Option::is_some) {
            PostFinal::PlaceOnDeck(on_deck)
        } else if let Some(winner) = self.winner {
            PostFinal::OpenBuyRound(winner)
        } else {
            PostFinal::Stopped
        }
    }

    fn post_final_decision(&self, setup: StartingSetup, seat: Seat) -> Option<Decision> {
        match self.post_final(setup) {
            PostFinal::Stopped => None,
            PostFinal::PlaceOnDeck(on_deck) => {
                on_deck[seat.index()].map(|card| Decision::PlaceOnDeck { card })
            }
            PostFinal::OpenBuyRound(winner) => (winner == seat).then_some(Decision::OpenBuyRound),
        }
    }

    fn recorded_results(&self, setup: StartingSetup) -> Vec<GameResult> {
        let Some(mut game) = setup.implied_prior_games() else {
            return Vec::new();
        };
        let mut results = Vec::new();
        let mut current_home = FIRST_HOME;
        for &event in &self.events {
            match event {
                Event::GameStarted { home } => {
                    game = game.checked_add(1).expect("series game count fits in u8");
                    current_home = home;
                }
                Event::GameFinished { winner, runs } => {
                    debug_assert!(game > 0, "finished game follows a game start");
                    results.push(GameResult {
                        game,
                        home: current_home,
                        winner,
                        runs,
                    });
                }
                _ => {}
            }
        }
        results
    }

    fn wins(&self, results: &[GameResult]) -> [u8; 2] {
        let mut wins = [0u8; 2];
        for result in results {
            wins[result.winner.index()] += 1;
        }
        if results.is_empty()
            && let Some(winner) = self.winner
        {
            wins[winner.index()] += 1;
        }
        wins
    }

    fn acting_manager(&self, setup: StartingSetup) -> Option<Seat> {
        match self.phase {
            Phase::Final => {
                return match self.post_final(setup) {
                    PostFinal::Stopped => None,
                    PostFinal::PlaceOnDeck([Some(_), None]) => Some(Seat::SanFrancisco),
                    PostFinal::PlaceOnDeck([None, Some(_)]) => Some(Seat::NewYork),
                    PostFinal::PlaceOnDeck(_) => None,
                    PostFinal::OpenBuyRound(winner) => Some(winner),
                };
            }
            Phase::ExtraInning { sealed } => {
                return match sealed.map(|choice| choice.is_none()) {
                    [true, false] => Some(Seat::SanFrancisco),
                    [false, true] => Some(Seat::NewYork),
                    _ => None,
                };
            }
            Phase::ExtraPair => return self.opening.as_ref().and_then(Field::manager),
            _ => {}
        }
        if let Phase::MiniGame { pending } = self.phase {
            match pending {
                [true, true] => return None,
                [true, false] => return Some(Seat::SanFrancisco),
                [false, true] => return Some(Seat::NewYork),
                [false, false] => {}
            }
        }
        if let Some(field) = &self.field_review {
            return field.manager();
        }
        if let Some(field) = &self.opening {
            return field.manager().or_else(|| {
                let acting = field.acting();
                let can_play = if matches!(self.phase, Phase::MiniGame { .. }) {
                    self.visitor_save_pending() || !self.clubs[acting.index()].hand.is_empty()
                } else {
                    self.opening_plays() < REVIEWED_OPENING_PLAYS
                };
                can_play.then_some(acting)
            });
        }
        match self.phase {
            Phase::Order => self.order_chooser(),
            Phase::Shopping | Phase::Demotion => self.buyer,
            Phase::Complete => self
                .can_start_next_game(setup)
                .then(|| self.next_game_home().opponent()),
            Phase::MiniGame { .. }
            | Phase::ExtraInning { .. }
            | Phase::ExtraPair
            | Phase::Final => unreachable!("active game handled above"),
        }
    }

    fn opening_plays(&self) -> usize {
        self.clubs.iter().map(|club| club.in_play.len()).sum()
    }

    fn observe(
        &self,
        series: &str,
        revision: u64,
        seat: Seat,
        setup: StartingSetup,
    ) -> Observation {
        let buyer_balance = self.buyer.map(|buyer| self.balances[buyer.index()]);
        let offers: [Option<Offer>; 6] = std::array::from_fn(|index| {
            let player = Player::public(self.row[index]?);
            let cost = player.cost();
            Some(Offer {
                slot: index as u8 + 1,
                player,
                cost,
                balance_after: buyer_balance.and_then(|balance| balance.checked_sub(cost)),
            })
        });
        let acting_manager = self.acting_manager(setup);
        let opening_setup = match self.phase {
            Phase::MiniGame { pending } if pending.contains(&true) => Some(pending),
            _ => None,
        };
        let extra_commitments = match self.phase {
            Phase::ExtraInning { sealed } => Some(sealed.map(|choice| choice.is_some())),
            _ => None,
        };
        let results = self.recorded_results(setup);
        let current_game = self.current_game(setup);
        let current_result = current_game.and_then(|game| current_result(&results, game));
        let wins = self.wins(&results);
        let game_one_end = if self.phase == Phase::Final {
            current_result.map(|result| GameOneEnd::Decided {
                winner: result.winner,
            })
        } else {
            self.visitor_save_pending()
                .then_some(GameOneEnd::VisitorSave)
        };
        let decision = if let Some(pending) = opening_setup {
            pending[seat.index()].then(|| Decision::ArrangeOpening {
                hand: self.clubs[seat.index()]
                    .hand
                    .iter()
                    .copied()
                    .map(Player::public)
                    .collect(),
            })
        } else if self.phase == Phase::Final {
            self.post_final_decision(setup, seat)
        } else if let Some(committed) = extra_commitments {
            (!committed[seat.index()]).then(|| self.clubs[seat.index()].play_decision(true))
        } else if let Some(field) = &self.field_review {
            field.decision(seat)
        } else if let Some(field) = &self.opening {
            if field.manager().is_some() {
                field.decision(seat)
            } else if acting_manager == Some(seat) {
                let club = &self.clubs[seat.index()];
                if game_one_end == Some(GameOneEnd::VisitorSave) {
                    Some(Decision::VisitorSave {
                        sources: club.response_sources(),
                    })
                } else {
                    Some(club.play_decision(matches!(self.phase, Phase::MiniGame { .. })))
                }
            } else {
                None
            }
        } else if acting_manager == Some(seat) {
            match self.phase {
                Phase::Order => Some(Decision::ChooseOrder),
                Phase::Shopping => Some(Decision::Sign {
                    affordable: offers
                        .iter()
                        .flatten()
                        .filter(|offer| offer.balance_after.is_some())
                        .map(|offer| offer.player.card)
                        .collect(),
                }),
                Phase::Demotion => Some(Decision::Demote {
                    eligible: self.clubs[seat.index()].in_play.clone(),
                }),
                Phase::Complete => Some(Decision::StartGame),
                Phase::MiniGame { .. }
                | Phase::ExtraInning { .. }
                | Phase::ExtraPair
                | Phase::Final => {
                    unreachable!("active game handled above")
                }
            }
        } else {
            None
        };
        let current_home = self.current_home();
        let series_winner = self.series_result(setup).map(|(winner, _)| winner);
        Observation {
            series: series.to_owned(),
            revision,
            seat,
            order_chooser: self.order_chooser(),
            first_buyer: self.first_buyer,
            acting_manager,
            buyer: self.buyer,
            demotion_pending: self.phase == Phase::Demotion,
            revenue: self.revenue.clone(),
            balances: self.balances,
            balance: buyer_balance.unwrap_or(0),
            offers,
            free_agent_deck: self.free_agent_deck.len(),
            rosters: SEATS.map(|team| {
                let mut roster = self.clubs[team.index()].observe(team, seat);
                if self.opening.as_ref().is_some_and(|field| {
                    field.acting() == team && field.visitor_save_card().is_some()
                }) {
                    roster.active += 1;
                }
                roster
            }),
            decision,
            opening_setup,
            game_one_end,
            final_runs: current_result.map(|result| result.runs),
            results,
            extra_commitments,
            events: self.events.clone(),
            standing: current_game.map(|game| Standing {
                game,
                home: self.opening.as_ref().map_or(current_home, Field::home),
                wins,
            }),
            next_game: (self.phase == Phase::Complete
                && self.opening.is_none()
                && self.can_start_next_game(setup))
            .then(|| {
                let game = current_game.expect("series game") + 1;
                let home = self.next_game_home();
                NextGame {
                    standing: Standing { game, home, wins },
                    first_player: home.opponent(),
                }
            }),
            series_winner,
            series_over: series_winner.is_some(),
            field: self
                .field_review
                .as_ref()
                .or(self.opening.as_ref())
                .map(Field::view),
        }
    }

    fn apply(
        &mut self,
        choice: ManagerChoice,
        setup: StartingSetup,
        private_seed: u64,
    ) -> Result<(), Refusal> {
        self.require_series_open(setup)?;
        if let Phase::MiniGame { mut pending } = self.phase
            && pending.contains(&true)
        {
            let index = choice.seat.index();
            if !pending[index] {
                return Err(Refusal::WrongDecision);
            }
            let mut random = game_one::recycle_stream(self.recycle_random, private_seed);
            let recycled = self.clubs[index].arrange_opening(choice.action, &mut random)?;
            if recycled > 0 {
                self.recycle_random = Some(random.state());
                self.events.push(Event::OpeningLineupRecycled {
                    seat: choice.seat,
                    count: recycled,
                    drawn: 0,
                    needed: 1,
                });
            }
            pending[index] = false;
            self.phase = Phase::MiniGame { pending };
            return Ok(());
        }
        if let Phase::ExtraInning { sealed } = self.phase {
            return self.commit_extra(sealed, choice, private_seed);
        }
        if self.phase == Phase::Final {
            return self.apply_post_final(setup, choice);
        }
        let seat = self.acting_manager(setup).ok_or(Refusal::WrongDecision)?;
        if choice.seat != seat {
            return Err(Refusal::WrongSeat);
        }
        let action = choice.action;
        if let Some(field) = &mut self.field_review {
            return match action {
                Action::CancelHit { target } => field.cancel_hit(target, &mut self.events),
                _ => Err(Refusal::WrongDecision),
            };
        }
        let save_pending = self.visitor_save_pending();
        if let Some(field) = &mut self.opening
            && field.manager().is_some()
        {
            match action {
                Action::CancelHit { target } => field.cancel_hit(target, &mut self.events)?,
                Action::RemoveRunners { bases } => field.remove_runners(bases, &mut self.events)?,
                _ => return Err(Refusal::WrongDecision),
            }
            if save_pending && field.manager().is_none() {
                self.finish_visitor_save(seat, private_seed);
            } else if self.phase == Phase::ExtraPair && field.manager().is_none() {
                self.finish_extra_pair(private_seed);
            }
            return Ok(());
        }
        if save_pending {
            return self.apply_visitor_save(seat, action, private_seed);
        }
        if self.opening.is_some() {
            let card = self.take_play(
                choice,
                private_seed,
                matches!(self.phase, Phase::MiniGame { .. }),
            )?;
            self.events.push(Event::CardPlayed { seat, card });
            let first_play = self.clubs[seat.index()].in_play.len() == 1;
            return self
                .opening
                .as_mut()
                .unwrap()
                .play_card(card, first_play, &mut self.events);
        }
        let club = &mut self.clubs[seat.index()];
        let balance = &mut self.balances[seat.index()];
        match (self.phase, action) {
            (Phase::Order, Action::ChooseOrder { first }) => {
                self.events.push(Event::OrderChosen {
                    chooser: seat,
                    first,
                });
                self.first_buyer = Some(first);
                self.buyer = Some(first);
                self.phase = Phase::Shopping;
            }
            (Phase::Shopping, Action::Sign { slot, card }) => {
                let index = usize::from(slot)
                    .checked_sub(1)
                    .ok_or(Refusal::OfferChanged)?;
                let offer = self
                    .row
                    .get_mut(index)
                    .filter(|offer| **offer == Some(card))
                    .ok_or(Refusal::OfferChanged)?;
                let paid = Player::public(card).cost();
                let remaining = balance.checked_sub(paid).ok_or(Refusal::Unaffordable)?;
                // Owner ruling, 2026-12-10: an empty Free Agent Deck leaves the slot empty.
                let replacement = self.free_agent_deck.pop();
                *balance = remaining;
                *offer = replacement;
                club.lineup.push(card);
                self.events.push(Event::Signed {
                    seat,
                    card,
                    slot,
                    paid,
                    replacement,
                });
                self.phase = Phase::Demotion;
            }
            (Phase::Demotion, Action::Demote { card }) => {
                let index = club
                    .in_play
                    .iter()
                    .position(|offered| *offered == card)
                    .ok_or(Refusal::Ineligible)?;
                club.minor_leagues.push(club.in_play.remove(index));
                self.events.push(Event::Demoted { seat, card });
                self.phase = Phase::Shopping;
            }
            (Phase::Shopping, Action::Pass) => {
                self.events.push(Event::Passed {
                    seat,
                    unspent: std::mem::take(balance),
                });
                if self.first_buyer == Some(seat) {
                    self.buyer = Some(seat.opponent());
                } else {
                    for club in &mut self.clubs {
                        club.dugout.append(&mut club.in_play);
                    }
                    self.buyer = None;
                    self.phase = Phase::Complete;
                }
            }
            (Phase::Complete, Action::StartGame) => {
                let home = self.next_game_home();
                if matches!(setup, StartingSetup::BuyRound { .. }) {
                    self.events.push(Event::GameStarted { home });
                    self.deal_opening_hands(private_seed);
                    self.opening = Some(Field::opening(home));
                } else {
                    self.start_mini_game(home, private_seed);
                }
            }
            _ => return Err(Refusal::WrongDecision),
        }
        Ok(())
    }
}

fn physical_cards(random: &mut SeededRandom) -> impl Fn(u8) -> Card + use<> {
    let mut instances: Vec<u8> = (1..=120).collect();
    random.shuffle(&mut instances);
    move |serial| Card {
        identity: CardId::original(serial),
        instance: instances[usize::from(serial - 1)],
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "review", rename_all = "snake_case")]
enum StartingSetup {
    GameOne,
    BuyRound {
        fixture: BuyRoundFixture,
    },
    Glove {
        fixture: GloveReview,
    },
    #[cfg(test)]
    PinchHit {
        fixture: game_one::tests::Fixture,
    },
}

impl StartingSetup {
    fn position(self, private_seed: u64) -> Position {
        match self {
            Self::GameOne => Position::new_game_one(private_seed),
            Self::BuyRound { fixture } => Position::new(private_seed, fixture),
            Self::Glove { fixture } => Position::new_glove_review(private_seed, fixture),
            #[cfg(test)]
            Self::PinchHit { fixture } => fixture.position(private_seed),
        }
    }

    fn implied_prior_games(self) -> Option<u8> {
        match self {
            Self::GameOne => Some(0),
            Self::BuyRound { .. } => Some(1),
            Self::Glove { .. } => None,
            #[cfg(test)]
            Self::PinchHit { .. } => Some(0),
        }
    }

    fn glove_review(self) -> Option<GloveReview> {
        match self {
            Self::Glove { fixture } => Some(fixture),
            _ => None,
        }
    }

    /// A market review: its save reopens only in the same review, which ends with its Buy Round.
    fn market_review(self) -> Option<BuyRoundFixture> {
        match self {
            Self::BuyRound {
                fixture:
                    fixture @ (BuyRoundFixture::MarketReview { .. } | BuyRoundFixture::LastFreeAgent),
            } => Some(fixture),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct ManagerChoice {
    seat: Seat,
    action: Action,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct SavedSeries {
    series: String,
    setup: StartingSetup,
    private_seed: u64,
    choices: Vec<ManagerChoice>,
    position: Position,
}

impl SavedSeries {
    fn new(series: String, setup: StartingSetup, private_seed: u64) -> Self {
        Self {
            series,
            setup,
            private_seed,
            choices: Vec::new(),
            position: setup.position(private_seed),
        }
    }

    fn require_review(&self, setup: StartingSetup) -> Result<(), Refusal> {
        #[cfg(test)]
        if matches!(self.setup, StartingSetup::PinchHit { .. })
            || matches!(setup, StartingSetup::PinchHit { .. })
        {
            return (self.setup == setup)
                .then_some(())
                .ok_or_else(|| Refusal::Save("Different Pinch Hit fixture.".into()));
        }
        if matches!(self.setup, StartingSetup::GameOne) != matches!(setup, StartingSetup::GameOne)
            || self.setup.glove_review() != setup.glove_review()
            || self.setup.market_review() != setup.market_review()
        {
            return Err(Refusal::Save(
                "This save belongs to a different review mode. Use the matching launch options."
                    .into(),
            ));
        }
        Ok(())
    }

    fn revision(&self) -> u64 {
        // Keep revisions exact in JSON clients. Submissions also carry the series identity.
        let prefix = u64::from_str_radix(&self.series[..12], 16).expect("valid series identity");
        prefix * 16 + self.choices.len() as u64
    }
}

struct SeriesFormat;

impl save::Format for SeriesFormat {
    type Payload = SavedSeries;
    const LIMIT: u64 = 256 * 1024;

    fn identity(&self, _: &SavedSeries) -> save::Identity {
        [
            ("game", "baseball-highlights-unfolded"),
            ("format", "series-replay-1"),
        ]
        .into_iter()
        .collect()
    }

    fn accepts(&self, identity: &save::Identity) -> bool {
        identity.get("game") == Some("baseball-highlights-unfolded")
            && identity.get("format") == Some("series-replay-1")
    }

    fn validate(&self, payload: &SavedSeries) -> Result<(), String> {
        if payload.series.len() != 32
            || !payload.series.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Invalid series identity.".into());
        }
        let mut expected = payload.setup.position(payload.private_seed);
        for (index, &choice) in payload.choices.iter().enumerate() {
            expected
                .apply(choice, payload.setup, payload.private_seed)
                .map_err(|error| format!("Cannot replay manager choice {}. {error}", index + 1))?;
        }
        (expected == payload.position)
            .then_some(())
            .ok_or_else(|| "The saved position disagrees with its decisions.".into())
    }
}

// The destination's directories and sidecars also need to leave the original
// paths available, including when the source active file is missing.
fn check_recovery_paths(original: &Path, destination: &Path) -> Result<(), save::Error> {
    // Appending the lock suffix to a directory spelling can put the sidecar
    // inside the directory before the shared writer rejects it as a save.
    if destination.file_name().is_none() || lock_path(destination).parent() != destination.parent()
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Recovery requires a destination file path.",
        )
        .into());
    }
    let original = path::absolute(original)?;
    let destination = path::absolute(destination)?;
    let (Some(source_dir), Some(source_name), Some(fresh_dir), Some(fresh_name)) = (
        original.parent(),
        original.file_name(),
        destination.parent(),
        destination.file_name(),
    ) else {
        return Ok(());
    };
    let original = source_dir.canonicalize()?.join(source_name);
    let previous = previous_path(&original);
    let check = |candidate: &Path| {
        if candidate.starts_with(&original) || candidate.starts_with(&previous) {
            return Err(save::Error::SameRecord);
        }
        Ok(())
    };

    // Follow existing directory aliases and account for each missing directory
    // that the writer may create, even one followed by a parent component.
    let mut directory = PathBuf::new();
    for component in fresh_dir.components() {
        if component == Component::ParentDir {
            directory.pop();
            continue;
        }
        directory.push(component);
        check(&directory)?;
        match directory.canonicalize() {
            Ok(resolved) => {
                check(&resolved)?;
                directory = resolved;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    let fresh = directory.join(fresh_name);
    let lock = lock_path(&fresh);
    check(&fresh)?;
    check(&lock)?;
    check(&previous_path(&fresh))?;
    // The shared writer opens or creates the lock. A dangling link at this
    // path could create the source active file even with a distinct destination.
    match fs::symlink_metadata(&lock) {
        Ok(metadata) if metadata.is_symlink() => Err(io::Error::new(
            ErrorKind::InvalidInput,
            "The recovery destination lock is a symbolic link. Choose another save path.",
        )
        .into()),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub struct Game {
    record: SavedSeries,
    path: PathBuf,
    baseline: save::Baseline,
    created_on_open: bool,
}

impl Game {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Refusal> {
        Self::open_buy_round_fixture(path, BuyRoundFixture::Reviewed)
    }

    /// Start or resume Expert game one, optionally requiring a particular private seed.
    pub fn open_game_one(path: impl AsRef<Path>, seed: Option<u64>) -> Result<Self, Refusal> {
        Self::open_position(path.as_ref(), StartingSetup::GameOne, seed)
    }

    pub fn recover_game_one(
        original: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<Self, Refusal> {
        Self::recover_position(
            original.as_ref(),
            destination.as_ref(),
            StartingSetup::GameOne,
        )
    }

    /// Start a fresh fixture at the end of its completed mini-game, or reopen a Buy Round save.
    pub fn open_buy_round_fixture(
        path: impl AsRef<Path>,
        fixture: BuyRoundFixture,
    ) -> Result<Self, Refusal> {
        Self::open_position(path.as_ref(), StartingSetup::BuyRound { fixture }, None)
    }

    /// Start or resume the bounded Glove review using a separate save.
    pub fn open_glove_review(
        path: impl AsRef<Path>,
        fixture: GloveReview,
    ) -> Result<Self, Refusal> {
        Self::open_position(path.as_ref(), StartingSetup::Glove { fixture }, None)
    }

    /// Recover the original's previous decision into an unused destination.
    /// A standalone Glove review needs its matching fixture.
    pub fn recover(
        original: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        review: Option<GloveReview>,
    ) -> Result<Self, Refusal> {
        let setup = match review {
            Some(fixture) => StartingSetup::Glove { fixture },
            None => StartingSetup::BuyRound {
                fixture: BuyRoundFixture::Reviewed,
            },
        };
        Self::recover_position(original.as_ref(), destination.as_ref(), setup)
    }

    pub fn recover_market_review(
        original: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        page: MarketPage,
    ) -> Result<Self, Refusal> {
        Self::recover_buy_round_fixture(
            original,
            destination,
            BuyRoundFixture::MarketReview { page },
        )
    }

    /// Recover the original's previous decision into an unused destination.
    /// A market review needs its matching fixture.
    pub fn recover_buy_round_fixture(
        original: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        fixture: BuyRoundFixture,
    ) -> Result<Self, Refusal> {
        let setup = StartingSetup::BuyRound { fixture };
        Self::recover_position(original.as_ref(), destination.as_ref(), setup)
    }

    fn recover_position(
        original: &Path,
        path: &Path,
        setup: StartingSetup,
    ) -> Result<Self, Refusal> {
        check_recovery_paths(original, path)?;
        let (record, baseline) = save::recover(&SeriesFormat, original, path, |record| {
            record.require_review(setup)
        })?;
        Ok(Self {
            record,
            path: path.to_owned(),
            baseline,
            created_on_open: false,
        })
    }

    fn open_position(
        path: &Path,
        setup: StartingSetup,
        private_seed: Option<u64>,
    ) -> Result<Self, Refusal> {
        let (record, baseline, created_on_open) = match save::load(&SeriesFormat, path)? {
            Some((record, baseline)) => {
                record.require_review(setup)?;
                if private_seed.is_some_and(|seed| seed != record.private_seed) {
                    return Err(Refusal::Save(
                        "The supplied seed differs from this save.".into(),
                    ));
                }
                (record, baseline, false)
            }
            None => {
                let seed = || getrandom::u64().map_err(|error| Refusal::Save(error.to_string()));
                let private_seed = private_seed.map_or_else(seed, Ok)?;
                let record = SavedSeries::new(
                    format!("{:016x}{:016x}", seed()?, seed()?),
                    setup,
                    private_seed,
                );
                let mut baseline = save::Baseline::default();
                save::write(
                    &SeriesFormat,
                    path,
                    &mut baseline,
                    &record,
                    save::Write::Create,
                )?;
                (record, baseline, true)
            }
        };
        Ok(Self {
            record,
            path: path.to_owned(),
            baseline,
            created_on_open,
        })
    }

    /// Whether this handle created the first committed record when it opened.
    pub fn created_on_open(&self) -> bool {
        self.created_on_open
    }

    pub fn observe(&self, seat: Seat) -> Observation {
        self.record.position.observe(
            &self.record.series,
            self.revision(),
            seat,
            self.record.setup,
        )
    }

    pub fn glove_review(&self) -> Option<GloveReview> {
        self.record.setup.glove_review()
    }

    pub fn is_game_one_origin(&self) -> bool {
        self.record.setup == StartingSetup::GameOne
    }

    pub fn revision(&self) -> u64 {
        self.record.revision()
    }

    pub fn has_field(&self) -> bool {
        self.record.position.field_review.is_some() || self.record.position.opening.is_some()
    }

    /// Refresh a second view of the saved series without acquiring write authority.
    pub fn refresh(&mut self) -> Result<bool, Refusal> {
        let record = save::load(&SeriesFormat, &self.path)
            .map_err(|error| Refusal::Save(error.to_string()))?;
        let (stored, baseline) =
            record.ok_or_else(|| Refusal::Save("The saved series is missing.".into()))?;
        if baseline == self.baseline {
            return Ok(false);
        }
        if stored.series != self.record.series
            || stored.setup != self.record.setup
            || stored.private_seed != self.record.private_seed
        {
            return Err(Refusal::WrongSeries);
        }
        if !stored.choices.starts_with(&self.record.choices) {
            return Err(Refusal::StaleDecision);
        }
        self.record = stored;
        self.baseline = baseline;
        Ok(true)
    }

    pub fn submit(&mut self, submission: Submission) -> Result<(), Refusal> {
        if submission.series != self.record.series {
            return Err(Refusal::WrongSeries);
        }
        // A finished series refuses every later choice, however stale.
        self.record
            .position
            .require_series_open(self.record.setup)?;
        if submission.revision != self.revision() {
            return Err(Refusal::StaleDecision);
        }
        let choice = ManagerChoice {
            seat: submission.seat,
            action: submission.action,
        };
        let mut next = self.record.clone();
        next.position.apply(choice, next.setup, next.private_seed)?;
        next.choices.push(choice);
        save::write(
            &SeriesFormat,
            &self.path,
            &mut self.baseline,
            &next,
            save::Write::Replace,
        )
        .map_err(|error| Refusal::Save(format!("Could not save the decision. {error}")))?;
        self.record = next;
        if self
            .record
            .position
            .series_result(self.record.setup)
            .is_some()
        {
            self.keep_final_as_previous()?;
        }
        Ok(())
    }

    /// Writes the finished series over itself, so its previous record is the final too:
    /// explicit recovery, like reopening, then lands on the final position and cannot
    /// reopen the deciding choice. The shared writer keeps an unchanged record only by
    /// archiving it, so this removes the restart archive that write leaves.
    fn keep_final_as_previous(&mut self) -> Result<(), Refusal> {
        let failed = |error: String| {
            Refusal::Save(format!(
                "The World Series result is saved, but its recovery copy is not. {error}"
            ))
        };
        let archive = save::write(
            &SeriesFormat,
            &self.path,
            &mut self.baseline,
            &self.record,
            save::Write::Archive,
        )
        .map_err(|error| failed(error.to_string()))?;
        if let Some(archive) = archive {
            fs::remove_file(archive).map_err(|error| failed(error.to_string()))?;
        }
        Ok(())
    }
}
