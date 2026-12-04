use crate::{Card, Decision, Event, Player, Refusal, Seat, cards::Immediate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GloveReview {
    Maris,
    Lone,
    NoTarget,
    Rulebook,
}

impl GloveReview {
    pub(crate) fn cards(self) -> (u8, u8) {
        match self {
            Self::Maris => (1, 67),
            Self::Lone => (1, 56),
            Self::NoTarget => (1, 50),
            Self::Rulebook => (82, 96),
        }
    }

    pub(crate) fn face_ids(self) -> impl Iterator<Item = crate::CardId> {
        let (defender, opposing) = self.cards();
        [defender, opposing]
            .into_iter()
            .chain(self.runner())
            .map(crate::CardId::original)
    }

    pub(crate) fn runner(self) -> Option<u8> {
        (self == Self::Maris).then_some(57)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerSpeed {
    Slow,
    Average,
    Fast,
}

impl RunnerSpeed {
    fn of(player: Player) -> Self {
        match player.speed {
            "Slow" => Self::Slow,
            "Average" => Self::Average,
            "Fast" => Self::Fast,
            _ => unreachable!("unknown printed speed"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Slow => "Slow",
            Self::Average => "Average",
            Self::Fast => "Fast",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Hit {
    Single,
    Double,
    Triple,
    HomeRun,
    Walk,
}

impl Hit {
    fn printed(label: &str) -> Self {
        match label {
            "Single" => Self::Single,
            "Double" => Self::Double,
            "Triple" => Self::Triple,
            "Home run" => Self::HomeRun,
            _ => unreachable!("unknown printed hit"),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "Single",
            Self::Double => "Double",
            Self::Triple => "Triple",
            Self::HomeRun => "Home run",
            Self::Walk => "Walk",
        }
    }

    fn distance(self) -> usize {
        match self {
            Self::Single => 1,
            Self::Double => 2,
            Self::Triple => 3,
            Self::HomeRun => 4,
            Self::Walk => 1,
        }
    }

    fn reduce(self) -> Option<Self> {
        match self {
            Self::Single => None,
            Self::Double => Some(Self::Single),
            Self::Triple => Some(Self::Double),
            Self::HomeRun => Some(Self::Triple),
            Self::Walk => Some(Self::Walk),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct HitBox {
    pub card: Card,
    /// The one-based position on the source card.
    pub number: u8,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Runner {
    pub card: Card,
    pub speed: RunnerSpeed,
}

/// An Immediate Action on occupied opposing bases. Indices in the selection
/// correspond to first, second and third, just as they do in Diamond::bases.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerRemoval {
    PickOff { count: u8 },
    DoublePlay,
}

impl RunnerRemoval {
    pub fn limit(self) -> usize {
        match self {
            Self::PickOff { count } => usize::from(count),
            Self::DoublePlay => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PickOff { .. } => "Pick Off",
            Self::DoublePlay => "Double Play",
        }
    }

    pub fn eligible(self, diamond: &Diamond) -> [bool; 3] {
        diamond.bases.map(|base| {
            base.is_some_and(|runner| self != Self::DoublePlay || runner.speed != RunnerSpeed::Fast)
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Threat {
    pub target: HitBox,
    pub hit: Hit,
    pub batter: Runner,
}

impl Threat {
    fn on(card: Card) -> Vec<Self> {
        let player = Player::public(card);
        let batter = Runner {
            card,
            speed: RunnerSpeed::of(player),
        };
        player
            .threatened_hits
            .iter()
            .enumerate()
            .map(|(index, hit)| Self {
                target: HitBox {
                    card,
                    number: index as u8 + 1,
                },
                hit: Hit::printed(hit),
                batter,
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Diamond {
    pub score: u16,
    /// First, second and third base in that order.
    pub bases: [Option<Runner>; 3],
}

impl Diamond {
    fn resolve(&mut self, threat: Threat) -> (u16, Vec<RunnerAdvance>) {
        let mut advances = Vec::new();
        let runs = self.resolve_hit(threat.hit, threat.batter, false, |advance| {
            advances.push(advance);
        });
        (runs, advances)
    }

    fn resolve_hit(
        &mut self,
        hit: Hit,
        batter: Runner,
        clutch: bool,
        mut advance: impl FnMut(RunnerAdvance),
    ) -> u16 {
        if hit == Hit::Walk {
            let mut incoming = batter;
            for (index, base) in self.bases.iter_mut().enumerate() {
                advance(RunnerAdvance {
                    runner: incoming,
                    from_base: (index != 0).then_some(index),
                    to_base: Some(index + 1),
                });
                match base.replace(incoming) {
                    Some(displaced) => incoming = displaced,
                    None => return 0,
                }
            }
            self.score += 1;
            advance(RunnerAdvance {
                runner: incoming,
                from_base: Some(3),
                to_base: None,
            });
            return 1;
        }
        let before = self.score;
        let mut blocker = None;
        let distance = hit.distance();
        for base in (0..self.bases.len()).rev() {
            let Some(runner) = self.bases[base].take() else {
                continue;
            };
            let extra = usize::from(
                clutch
                    || runner.speed == RunnerSpeed::Fast
                    || (runner.speed == RunnerSpeed::Average && base == 1 && hit == Hit::Single),
            );
            let destination = (base + distance + extra).min(blocker.map_or(3, |next| next - 1));
            advance(RunnerAdvance {
                runner,
                from_base: Some(base + 1),
                to_base: (destination != 3).then_some(destination + 1),
            });
            if destination == 3 {
                self.score += 1;
            } else {
                self.bases[destination] = Some(runner);
                blocker = Some(destination);
            }
        }
        advance(RunnerAdvance {
            runner: batter,
            from_base: None,
            to_base: (hit != Hit::HomeRun).then_some(distance),
        });
        if hit == Hit::HomeRun {
            self.score += 1;
        } else {
            self.bases[distance - 1] = Some(batter);
        }
        self.score - before
    }

    fn resolve_stolen_base(&mut self, mut advance: impl FnMut(RunnerAdvance)) -> u16 {
        let before = self.score;
        for base in (0..self.bases.len()).rev() {
            let Some(runner) = self.bases[base] else {
                continue;
            };
            if runner.speed == RunnerSpeed::Slow {
                continue;
            }
            if base == 2 {
                self.bases[2] = None;
                self.score += 1;
                advance(RunnerAdvance {
                    runner,
                    from_base: Some(3),
                    to_base: None,
                });
            } else if self.bases[base + 1].is_none() {
                self.bases[base] = None;
                self.bases[base + 1] = Some(runner);
                advance(RunnerAdvance {
                    runner,
                    from_base: Some(base + 1),
                    to_base: Some(base + 2),
                });
            }
        }
        self.score - before
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct Play {
    defender: Card,
    #[serde(skip_serializing_if = "Option::is_none")]
    opposing: Option<Card>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FieldPlay {
    pub defender: Player,
    pub batter: Player,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FieldView {
    pub home: Seat,
    pub acting: Seat,
    pub batting: Seat,
    /// The SF diamond followed by the NY diamond.
    pub diamonds: [Diamond; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play: Option<FieldPlay>,
    pub threatened: Vec<Threat>,
    /// Jointly revealed players in SF, NY order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_pair: Option<[Card; 2]>,
    pub glove_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runner_choice: Option<RunnerRemoval>,
    /// Ordered per-box runner resolutions committed so far in this game.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub resolutions: Vec<PlayResolution>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RunnerAdvance {
    pub runner: Runner,
    /// One-based origin, or None for a batter.
    pub from_base: Option<usize>,
    /// One-based destination, or None when the runner scores.
    pub to_base: Option<usize>,
}

fn is_empty_removal(removed: &[Option<Runner>; 3]) -> bool {
    removed.iter().all(Option::is_none)
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ResolutionKind {
    Hit { threat: Threat },
    ImmediateHit { card: Card, hit: Hit, clutch: bool },
    StolenBase { card: Card },
    RunnersRemoved { by: Seat, effect: RunnerRemoval },
}

/// One committed rules step on the field, carrying its monotonic game-local
/// occurrence ID and exact ordered runner advances or removals.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlayResolution {
    /// One-based occurrence within this game, stable across seats for
    /// presentation-only seeding without touching card RNG.
    pub occurrence: u32,
    /// The club whose diamond changed on this step.
    pub seat: Seat,
    pub kind: ResolutionKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advances: Vec<RunnerAdvance>,
    #[serde(default, skip_serializing_if = "is_empty_removal")]
    pub removed: [Option<Runner>; 3],
    pub runs: u16,
    /// Resulting `[SF, NY]` diamonds immediately after this step.
    pub diamonds: [Diamond; 2],
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct GlovePreview {
    pub target: HitBox,
    pub cancelled: Hit,
    pub surviving: Vec<Threat>,
    pub runner_advances: Vec<RunnerAdvance>,
    /// The SF diamond followed by the NY diamond after resolving the threats.
    pub diamonds: [Diamond; 2],
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct Field {
    home: Seat,
    acting: Seat,
    diamonds: [Diamond; 2],
    threatened: Vec<Threat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    play: Option<Play>,
    glove_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    runner_choice: Option<RunnerRemoval>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    playing_save: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    extra_pair: Option<[Card; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resolutions: Vec<PlayResolution>,
}

impl Field {
    pub(crate) fn home(&self) -> Seat {
        self.home
    }

    pub(crate) fn opening(home: Seat) -> Self {
        Self {
            home,
            acting: home.opponent(),
            diamonds: [Diamond::default(); 2],
            threatened: Vec::new(),
            play: None,
            glove_pending: false,
            runner_choice: None,
            playing_save: false,
            extra_pair: None,
            resolutions: Vec::new(),
        }
    }

    pub(crate) fn reviewed(
        defender: Card,
        opposing: Card,
        runner: Option<Card>,
        events: &mut Vec<Event>,
    ) -> Self {
        let mut field = Self {
            home: Seat::NewYork,
            acting: Seat::SanFrancisco,
            diamonds: [Diamond::default(); 2],
            threatened: Threat::on(opposing),
            play: Some(Play {
                defender,
                opposing: Some(opposing),
            }),
            glove_pending: false,
            runner_choice: None,
            playing_save: false,
            extra_pair: None,
            resolutions: Vec::new(),
        };
        if let Some(card) = runner {
            field.diamonds[Seat::SanFrancisco.index()].score = 1;
            field.diamonds[Seat::NewYork.index()] = Diamond {
                score: 2,
                bases: [
                    None,
                    Some(Runner {
                        card,
                        speed: RunnerSpeed::of(Player::public(card)),
                    }),
                    None,
                ],
            };
        }
        assert!(matches!(
            Player::public(defender).immediate(),
            Immediate::Glove
        ));
        field.resolve_glove(events);
        field
    }

    pub(crate) fn acting(&self) -> Seat {
        self.acting
    }

    pub(crate) fn play_card(
        &mut self,
        card: Card,
        first_play: bool,
        events: &mut Vec<Event>,
    ) -> Result<(), Refusal> {
        let opposing = self.play.as_ref().map(|play| play.defender);
        self.play = Some(Play {
            defender: card,
            opposing,
        });
        self.resolve_immediate(card, opposing, first_play, events);
        Ok(())
    }

    pub(crate) fn reveal_extra_pair(&mut self, cards: [Card; 2], events: &mut Vec<Event>) {
        self.extra_pair = Some(cards);
        events.push(Event::ExtraPairRevealed { cards });
        for seat in [self.home, self.home.opponent()] {
            let card = cards[seat.index()];
            let threats = Threat::on(card);
            events.push(Event::ThreatsPlaced {
                seat,
                card,
                count: threats.len() as u8,
            });
            self.threatened.extend(threats);
        }
        self.acting = self.home;
        self.extra_immediate(events);
    }

    pub(crate) fn clear_extra_pair(&mut self) {
        self.extra_pair = None;
        self.play = None;
    }

    pub(crate) fn runs(&self) -> [u16; 2] {
        self.diamonds.map(|diamond| diamond.score)
    }

    fn extra_immediate(&mut self, events: &mut Vec<Event>) {
        let cards = self.extra_pair.expect("the pair has been revealed");
        let defender = cards[self.acting.index()];
        let opposing = cards[self.acting.opponent().index()];
        self.play = Some(Play {
            defender,
            opposing: Some(opposing),
        });
        self.resolve_immediate(defender, Some(opposing), false, events);
    }

    fn opposing_threat(&self, threat: &Threat) -> bool {
        self.extra_pair
            .is_none_or(|cards| threat.target.card == cards[self.acting.opponent().index()])
    }

    fn cancel_opposing_threats(&mut self) -> bool {
        let before = self.threatened.len();
        let opposing = self
            .extra_pair
            .map(|cards| cards[self.acting.opponent().index()]);
        self.threatened
            .retain(|threat| opposing.is_some_and(|card| threat.target.card != card));
        self.threatened.len() != before
    }

    fn apply_knuckleball(&mut self, events: &mut Vec<Event>) {
        let opposing = self
            .extra_pair
            .map(|cards| cards[self.acting.opponent().index()]);
        let mut cancelled = 0u8;
        let mut reduced = 0u8;
        self.threatened.retain_mut(|threat| {
            if opposing.is_some_and(|card| threat.target.card != card) {
                return true;
            }
            match threat.hit.reduce() {
                Some(next) if next != threat.hit => {
                    threat.hit = next;
                    reduced += 1;
                    true
                }
                Some(_) => true,
                None => {
                    cancelled += 1;
                    false
                }
            }
        });
        if cancelled > 0 || reduced > 0 {
            events.push(Event::KnuckleballApplied {
                seat: self.acting,
                cancelled,
                reduced,
            });
        }
    }

    fn resolve_immediate(
        &mut self,
        card: Card,
        opposing: Option<Card>,
        first_play: bool,
        events: &mut Vec<Event>,
    ) {
        let player = Player::public(card);
        let opposing = opposing.map(Player::public);
        let batting = self.acting.index();
        let immediate = player.immediate();
        let immediate = if self.playing_save {
            immediate.defensive()
        } else {
            immediate
        };
        let immediate_hit = match immediate {
            Immediate::Glove => {
                self.resolve_glove(events);
                return;
            }
            Immediate::Walk => {
                let opposing = self
                    .extra_pair
                    .map(|cards| cards[self.acting.opponent().index()]);
                for threat in &mut self.threatened {
                    if opposing.is_none_or(|card| threat.target.card == card) {
                        threat.hit = Hit::Walk;
                    }
                }
                None
            }
            Immediate::Fastball if opposing.is_some_and(Player::is_natural) => {
                if self.cancel_opposing_threats() {
                    events.push(Event::FastballCancelled { seat: self.acting });
                }
                None
            }
            Immediate::Curve if opposing.is_some_and(Player::is_robot) => {
                if self.cancel_opposing_threats() {
                    events.push(Event::CurveCancelled { seat: self.acting });
                }
                None
            }
            Immediate::SpitBall if opposing.is_some_and(Player::is_cyborg) => {
                if self.cancel_opposing_threats() {
                    events.push(Event::SpitBallCancelled { seat: self.acting });
                }
                None
            }
            Immediate::Knuckleball => {
                self.apply_knuckleball(events);
                None
            }
            Immediate::Clutch(hit)
                if self.diamonds[batting].bases[1..]
                    .iter()
                    .any(Option::is_some) =>
            {
                Some((hit, true))
            }
            Immediate::QuickEye(hit) if opposing.is_some_and(Player::is_cyborg) => {
                Some((hit, false))
            }
            Immediate::Leadoff(hit) if first_play => Some((hit, false)),
            Immediate::StolenBase => {
                let mut advances = Vec::new();
                let runs = self.diamonds[batting].resolve_stolen_base(|advance| {
                    advances.push(advance);
                });
                if !advances.is_empty() {
                    let advanced = advances.len() as u8;
                    events.push(Event::StolenBase {
                        seat: self.acting,
                        card,
                        advanced,
                        runs,
                    });
                    self.record_resolution(
                        self.acting,
                        ResolutionKind::StolenBase { card },
                        advances,
                        [None; 3],
                        runs,
                    );
                }
                None
            }
            Immediate::RemoveRunners(effect) => {
                if effect
                    .eligible(&self.diamonds[self.acting.opponent().index()])
                    .contains(&true)
                {
                    self.runner_choice = Some(effect);
                    return;
                }
                None
            }
            _ => None,
        };
        if let Some((hit, clutch)) = immediate_hit {
            let runner = Runner {
                card,
                speed: RunnerSpeed::of(player),
            };
            let mut advances = Vec::new();
            let runs = self.diamonds[batting].resolve_hit(hit, runner, clutch, |advance| {
                advances.push(advance);
            });
            events.push(Event::ImmediateHit {
                seat: self.acting,
                card,
                hit,
                runs,
            });
            self.record_resolution(
                self.acting,
                ResolutionKind::ImmediateHit { card, hit, clutch },
                advances,
                [None; 3],
                runs,
            );
        }
        self.resolve(events);
    }

    pub(crate) fn play_visitor_save(
        &mut self,
        card: Card,
        events: &mut Vec<Event>,
    ) -> Result<(), Refusal> {
        self.playing_save = true;
        self.play_card(card, false, events)
    }

    pub(crate) fn visitor_save_card(&self) -> Option<Card> {
        self.play
            .filter(|_| self.playing_save)
            .map(|play| play.defender)
    }

    fn resolve_glove(&mut self, events: &mut Vec<Event>) {
        let mut targets = self
            .threatened
            .iter()
            .filter(|threat| self.opposing_threat(threat));
        match (targets.next(), targets.next()) {
            (None, _) => self.resolve(events),
            (Some(only), None) => {
                self.cancel(only.target, false, events)
                    .expect("the only opposing hit box is present");
                self.resolve(events);
            }
            _ => self.glove_pending = true,
        }
    }

    pub(crate) fn manager(&self) -> Option<Seat> {
        (self.glove_pending || self.runner_choice.is_some()).then_some(self.acting)
    }

    pub(crate) fn view(&self) -> FieldView {
        FieldView {
            home: self.home,
            acting: self.acting,
            batting: self.acting.opponent(),
            diamonds: self.diamonds,
            play: self.play.as_ref().and_then(|play| {
                Some(FieldPlay {
                    defender: Player::public(play.defender),
                    batter: Player::public(play.opposing?),
                })
            }),
            threatened: self.threatened.clone(),
            extra_pair: self.extra_pair,
            glove_pending: self.glove_pending,
            runner_choice: self.runner_choice,
            resolutions: self.resolutions.clone(),
        }
    }

    pub(crate) fn decision(&self, viewer: Seat) -> Option<Decision> {
        if viewer != self.acting {
            return None;
        }
        if let Some(effect) = self.runner_choice {
            return Some(Decision::RemoveRunners {
                effect,
                eligible: effect.eligible(&self.diamonds[self.acting.opponent().index()]),
            });
        }
        self.glove_pending.then(|| Decision::Glove {
            targets: self
                .threatened
                .iter()
                .filter(|threat| self.opposing_threat(threat))
                .map(|threat| {
                    let surviving: Vec<_> = self
                        .threatened
                        .iter()
                        .copied()
                        .filter(|other| {
                            self.opposing_threat(other) && other.target != threat.target
                        })
                        .collect();
                    let mut diamonds = self.diamonds;
                    let diamond = &mut diamonds[self.acting.opponent().index()];
                    let mut runner_advances = Vec::new();
                    for threat in &surviving {
                        diamond.resolve_hit(threat.hit, threat.batter, false, |advance| {
                            runner_advances.push(advance);
                        });
                    }
                    GlovePreview {
                        target: threat.target,
                        cancelled: threat.hit,
                        surviving,
                        runner_advances,
                        diamonds,
                    }
                })
                .collect(),
        })
    }

    pub(crate) fn remove_runners(
        &mut self,
        bases: [bool; 3],
        events: &mut Vec<Event>,
    ) -> Result<(), Refusal> {
        let effect = self.runner_choice.ok_or(Refusal::WrongDecision)?;
        let diamond = &mut self.diamonds[self.acting.opponent().index()];
        let eligible = effect.eligible(diamond);
        if bases.iter().filter(|selected| **selected).count() > effect.limit()
            || bases
                .into_iter()
                .zip(eligible)
                .any(|(selected, legal)| selected && !legal)
        {
            return Err(Refusal::InvalidRunners);
        }
        let removed = std::array::from_fn(|index| {
            if bases[index] {
                diamond.bases[index].take()
            } else {
                None
            }
        });
        events.push(Event::RunnersChosen {
            seat: self.acting,
            effect,
            removed,
        });
        self.record_resolution(
            self.acting.opponent(),
            ResolutionKind::RunnersRemoved {
                by: self.acting,
                effect,
            },
            Vec::new(),
            removed,
            0,
        );
        self.runner_choice = None;
        self.resolve(events);
        Ok(())
    }

    pub(crate) fn cancel_hit(
        &mut self,
        target: HitBox,
        events: &mut Vec<Event>,
    ) -> Result<(), Refusal> {
        if !self.glove_pending {
            return Err(Refusal::WrongDecision);
        }
        self.cancel(target, true, events)?;
        self.resolve(events);
        Ok(())
    }

    fn cancel(
        &mut self,
        target: HitBox,
        chosen: bool,
        events: &mut Vec<Event>,
    ) -> Result<(), Refusal> {
        let index = self
            .threatened
            .iter()
            .position(|threat| self.opposing_threat(threat) && threat.target == target)
            .ok_or(Refusal::HitChanged)?;
        let threat = self.threatened.remove(index);
        events.push(Event::GloveCancelled {
            seat: self.acting,
            threat,
            chosen,
        });
        Ok(())
    }

    pub(crate) fn finish_visitor_save(&mut self, events: &mut Vec<Event>) -> [u16; 2] {
        self.settle_threats(events);
        self.playing_save = false;
        self.play = None;
        self.runs()
    }

    fn record_resolution(
        &mut self,
        seat: Seat,
        kind: ResolutionKind,
        advances: Vec<RunnerAdvance>,
        removed: [Option<Runner>; 3],
        runs: u16,
    ) {
        let occurrence = self.resolutions.len() as u32 + 1;
        self.resolutions.push(PlayResolution {
            occurrence,
            seat,
            kind,
            advances,
            removed,
            runs,
            diamonds: self.diamonds,
        });
    }

    fn settle_threats(&mut self, events: &mut Vec<Event>) {
        let batting = self.acting.opponent();
        for threat in std::mem::take(&mut self.threatened) {
            let (runs, advances) = self.diamonds[batting.index()].resolve(threat);
            events.push(Event::HitResolved {
                seat: batting,
                threat,
                runs,
            });
            self.record_resolution(
                batting,
                ResolutionKind::Hit { threat },
                advances,
                [None; 3],
                runs,
            );
        }
    }

    fn resolve(&mut self, events: &mut Vec<Event>) {
        self.glove_pending = false;
        if self.playing_save {
            // The series discards the Save card before resolving surviving Home hits.
            return;
        }
        if let Some(cards) = self.extra_pair {
            if self.acting == self.home {
                self.acting = self.home.opponent();
                self.extra_immediate(events);
            } else {
                for threat in std::mem::take(&mut self.threatened) {
                    let seat = if threat.target.card == cards[self.home.index()] {
                        self.home
                    } else {
                        self.home.opponent()
                    };
                    let (runs, advances) = self.diamonds[seat.index()].resolve(threat);
                    events.push(Event::HitResolved { seat, threat, runs });
                    self.record_resolution(
                        seat,
                        ResolutionKind::Hit { threat },
                        advances,
                        [None; 3],
                        runs,
                    );
                }
            }
            return;
        }
        self.settle_threats(events);
        let card = self.play.as_ref().expect("a card was played").defender;
        self.threatened = Threat::on(card);
        events.push(Event::ThreatsPlaced {
            seat: self.acting,
            card,
            count: self.threatened.len() as u8,
        });
        self.acting = self.acting.opponent();
    }
}
