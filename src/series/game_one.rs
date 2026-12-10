use super::{
    Action, Card, CardId, Club, Decision, EXTRA_HAND_SIZE, Event, ExtraRecycleSource, Field,
    ManagerChoice, OnDeckDestination, Phase, Player, Position, PostFinal, REGULATION_CARDS,
    Refusal, ResponseSource, ResponseSources, Revenue, SEATS, Seat, SeededRandom, StartingSetup,
    physical_cards,
};

#[cfg(test)]
pub(super) mod tests;

pub(super) fn recycle_stream(saved: Option<u64>, private_seed: u64) -> SeededRandom {
    // Recycles use a private stream independent of the initial deal.
    SeededRandom::new(saved.unwrap_or(private_seed ^ 0x2d42_4769_1f64_a3eb))
}

impl Position {
    pub(super) fn visitor_save_pending(&self) -> bool {
        matches!(
            self.phase,
            Phase::MiniGame {
                pending: [false, false],
            }
        ) && self.clubs.iter().all(|club| club.hand.is_empty())
            && self
                .opening
                .as_ref()
                .is_some_and(|field| field.acting() == field.home().opponent())
    }

    pub(super) fn apply_visitor_save(
        &mut self,
        seat: Seat,
        action: Action,
        private_seed: u64,
    ) -> Result<(), Refusal> {
        let field = self.opening.as_mut().expect("active mini-game has a field");
        match action {
            Action::DeclineVisitorSave => self.events.push(Event::VisitorSaveDeclined { seat }),
            Action::PlayVisitorSave { source } => {
                let mut random = recycle_stream(self.recycle_random, private_seed);
                let (card, recycled) = self.clubs[seat.index()]
                    .draw_response(source, &mut random)
                    .ok_or(Refusal::VisitorSaveUnavailable)?;
                if recycled > 0 {
                    self.recycle_random = Some(random.state());
                }
                self.events
                    .push(Event::VisitorSavePlayed { seat, card, source });
                field.play_visitor_save(card, &mut self.events)?;
            }
            _ => return Err(Refusal::WrongDecision),
        }
        if field.manager().is_none() {
            self.finish_visitor_save(seat, private_seed);
        }
        Ok(())
    }

    pub(super) fn finish_visitor_save(&mut self, seat: Seat, private_seed: u64) {
        let field = self.opening.as_mut().expect("active mini-game has a field");
        if let Some(card) = field.visitor_save_card() {
            self.clubs[seat.index()].dugout.push(card);
        }
        let runs = field.finish_visitor_save(&mut self.events);
        if runs[0] == runs[1] {
            self.start_extra_pair(private_seed);
        } else {
            self.finish_game(runs);
        }
    }

    fn start_extra_pair(&mut self, private_seed: u64) {
        let mut random = recycle_stream(self.recycle_random, private_seed);
        let before = random.state();
        for (seat, club) in SEATS.into_iter().zip(&mut self.clubs) {
            if club.hand.is_empty() {
                club.draw_extra_hand(seat, &mut random, &mut self.events);
            }
        }
        if random.state() != before {
            self.recycle_random = Some(random.state());
        }
        self.phase = Phase::ExtraInning { sealed: [None; 2] };
    }

    pub(super) fn finish_extra_pair(&mut self, private_seed: u64) {
        let field = self.opening.as_mut().expect("extra innings have a field");
        let runs = field.runs();
        if runs[0] == runs[1] {
            field.clear_extra_pair();
            self.start_extra_pair(private_seed);
        } else {
            self.finish_game(runs);
        }
    }

    fn finish_game(&mut self, runs: [u16; 2]) {
        debug_assert_ne!(runs[0], runs[1]);
        let winner = SEATS[usize::from(runs[1] > runs[0])];
        let game_events = self.current_game_events();
        let revenue = SEATS.map(|seat| {
            // The play history includes contributors that have since left In Play.
            let mut seen = std::collections::BTreeSet::new();
            let contributors: Vec<_> = game_events
                .iter()
                .filter_map(|event| match *event {
                    Event::CardPlayed {
                        seat: played_by,
                        card,
                    } if played_by == seat => Some(card),
                    Event::ExtraPairRevealed { cards } => Some(cards[seat.index()]),
                    _ => None,
                })
                .filter(|card| seen.insert(card.instance))
                .collect();
            Revenue::earned(seat, &contributors)
        });
        self.winner = Some(winner);
        self.revenue = revenue;
        self.events.push(Event::GameFinished { winner, runs });
        self.phase = Phase::Final;
    }

    pub(super) fn apply_post_final(
        &mut self,
        setup: StartingSetup,
        choice: ManagerChoice,
    ) -> Result<(), Refusal> {
        match self.post_final(setup) {
            PostFinal::Stopped => Err(Refusal::WrongDecision),
            PostFinal::PlaceOnDeck(on_deck) => {
                if on_deck[choice.seat.index()].is_none() {
                    return Err(Refusal::WrongSeat);
                }
                let Action::PlaceOnDeck { destination } = choice.action else {
                    return Err(Refusal::WrongDecision);
                };
                let club = &mut self.clubs[choice.seat.index()];
                let card = club
                    .on_deck
                    .take()
                    .expect("pending On Deck placement has an On Deck card");
                match destination {
                    OnDeckDestination::Lineup => club.lineup.push(card),
                    OnDeckDestination::Dugout => club.dugout.push(card),
                }
                Ok(())
            }
            PostFinal::OpenBuyRound(winner) => {
                if choice.seat != winner {
                    return Err(Refusal::WrongSeat);
                }
                let Action::OpenBuyRound = choice.action else {
                    return Err(Refusal::WrongDecision);
                };
                for club in &mut self.clubs {
                    club.dugout.append(&mut club.hand);
                }
                self.opening = None;
                self.balances = self.revenue.each_ref().map(|earned| earned.total);
                self.phase = Phase::Order;
                Ok(())
            }
        }
    }

    pub(super) fn commit_extra(
        &mut self,
        mut sealed: [Option<Action>; 2],
        choice: ManagerChoice,
        private_seed: u64,
    ) -> Result<(), Refusal> {
        let index = choice.seat.index();
        if sealed[index].is_some() {
            return Err(Refusal::WrongSeat);
        }
        self.clubs[index].play_selection(choice.action, true)?;
        sealed[index] = Some(choice.action);
        let [Some(sf), Some(ny)] = sealed else {
            // Keep the public zones and private draws untouched until both are sealed.
            self.phase = Phase::ExtraInning { sealed };
            return Ok(());
        };
        let cards = [
            self.take_play(
                ManagerChoice {
                    seat: SEATS[0],
                    action: sf,
                },
                private_seed,
                true,
            )?,
            self.take_play(
                ManagerChoice {
                    seat: SEATS[1],
                    action: ny,
                },
                private_seed,
                true,
            )?,
        ];
        self.phase = Phase::ExtraPair;
        let field = self.opening.as_mut().expect("extra innings have a field");
        field.reveal_extra_pair(cards, &mut self.events);
        if field.manager().is_none() {
            self.finish_extra_pair(private_seed);
        }
        Ok(())
    }

    pub(super) fn take_play(
        &mut self,
        choice: ManagerChoice,
        private_seed: u64,
        allow_ph: bool,
    ) -> Result<Card, Refusal> {
        let seat = choice.seat;
        let club = &mut self.clubs[seat.index()];
        let (index, source) = club.play_selection(choice.action, allow_ph)?;
        let card = if let Some(source) = source {
            let outgoing = club.hand[index];
            let mut random = recycle_stream(self.recycle_random, private_seed);
            let (incoming, recycled) = club.pinch_hit(index, source, &mut random)?;
            if recycled > 0 {
                self.recycle_random = Some(random.state());
            }
            self.events.push(Event::PinchHit {
                seat,
                outgoing,
                source,
                recycled,
            });
            incoming
        } else {
            club.hand.remove(index)
        };
        club.in_play.push(card);
        Ok(card)
    }

    pub(super) fn deal_opening_hands(&mut self, private_seed: u64) {
        let mut random = recycle_stream(self.recycle_random, private_seed);
        let before = random.state();
        for (seat, club) in SEATS.into_iter().zip(&mut self.clubs) {
            club.deal_opening(seat, &mut random, &mut self.events);
        }
        if random.state() != before {
            self.recycle_random = Some(random.state());
        }
    }

    pub(super) fn start_mini_game(&mut self, home: Seat, private_seed: u64) {
        self.first_buyer = None;
        self.buyer = None;
        self.winner = None;
        self.revenue = SEATS.map(|seat| Revenue::earned(seat, &[]));
        self.events.push(Event::GameStarted { home });
        self.deal_opening_hands(private_seed);
        self.opening = Some(Field::opening(home));
        self.phase = Phase::MiniGame { pending: [true; 2] };
    }

    pub(super) fn new_game_one(private_seed: u64) -> Self {
        let mut random = SeededRandom::new(private_seed);
        let home = SEATS[random.index(SEATS.len())];
        let physical = physical_cards(&mut random);
        let mut club = |starters: std::ops::RangeInclusive<u8>| {
            let mut lineup: Vec<_> = starters.map(&physical).collect();
            random.shuffle(&mut lineup);
            Club {
                lineup,
                ..Club::default()
            }
        };
        let clubs = [club(1..=15), club(46..=60)];
        let mut free_agent_deck: Vec<_> = CardId::ORIGINAL_FREE_AGENTS.map(physical).collect();
        random.shuffle(&mut free_agent_deck);
        let row =
            std::array::from_fn(|_| Some(free_agent_deck.pop().expect("original Free Agent Deck")));
        let mut position = Self {
            phase: Phase::MiniGame { pending: [true; 2] },
            first_buyer: None,
            buyer: None,
            winner: None,
            revenue: SEATS.map(|seat| Revenue::earned(seat, &[])),
            balances: [0; 2],
            row,
            free_agent_deck,
            clubs,
            events: vec![Event::GameStarted { home }],
            field_review: None,
            opening: Some(Field::opening(home)),
            recycle_random: None,
        };
        position.deal_opening_hands(private_seed);
        position
    }
}

impl Club {
    fn deal_opening(&mut self, seat: Seat, random: &mut SeededRandom, events: &mut Vec<Event>) {
        self.hand.clear();
        for drawn in 0..REGULATION_CARDS {
            let (card, recycled) = self
                .draw_response(ResponseSource::Lineup, random)
                .expect("opening deal has a Lineup or Dugout card");
            if recycled > 0 {
                events.push(Event::OpeningLineupRecycled {
                    seat,
                    count: recycled,
                    drawn,
                    needed: REGULATION_CARDS,
                });
            }
            self.hand.push(card);
        }
    }

    fn draw_extra_hand(&mut self, seat: Seat, random: &mut SeededRandom, events: &mut Vec<Event>) {
        for drawn in 0..EXTRA_HAND_SIZE {
            if self.lineup.is_empty() && self.dugout.is_empty() {
                self.lineup = self.in_play.split_off(REGULATION_CARDS);
                random.shuffle(&mut self.lineup);
                events.push(Event::ExtraLineupRecycled {
                    seat,
                    from: ExtraRecycleSource::PlayedExtraCards,
                    count: self.lineup.len(),
                    drawn,
                });
            }
            let (card, recycled) = self
                .draw_response(ResponseSource::Lineup, random)
                .expect("an extra-inning draw has a Lineup or a recyclable player");
            if recycled > 0 {
                events.push(Event::ExtraLineupRecycled {
                    seat,
                    from: ExtraRecycleSource::Dugout,
                    count: recycled,
                    drawn,
                });
            }
            self.hand.push(card);
        }
    }

    pub(super) fn play_decision(&self, allow_ph: bool) -> Decision {
        let hand: Vec<_> = self.hand.iter().copied().map(Player::public).collect();
        let sources = self.response_sources();
        let pinch_hit = (allow_ph
            && hand.iter().any(|player| player.pinch_hitter)
            && (sources.on_deck || sources.lineup))
            .then_some(sources);
        Decision::PlayCard { hand, pinch_hit }
    }

    fn play_selection(
        &self,
        action: Action,
        allow_ph: bool,
    ) -> Result<(usize, Option<ResponseSource>), Refusal> {
        let (card, source) = match action {
            Action::PlayCard { card } => (card, None),
            Action::PinchHit { card, source } if allow_ph => (card, Some(source)),
            _ => return Err(Refusal::WrongDecision),
        };
        let index = self
            .hand
            .iter()
            .position(|&candidate| candidate == card)
            .ok_or(Refusal::CardNotInHand)?;
        if let Some(source) = source {
            let sources = self.response_sources();
            let available = match source {
                ResponseSource::OnDeck => sources.on_deck,
                ResponseSource::Lineup => sources.lineup,
            };
            if !available || !Player::public(card).pinch_hitter {
                return Err(Refusal::PinchHitUnavailable);
            }
        }
        Ok((index, source))
    }

    pub(super) fn response_sources(&self) -> ResponseSources {
        ResponseSources {
            on_deck: self.on_deck.is_some(),
            lineup: !self.lineup.is_empty() || !self.dugout.is_empty(),
        }
    }

    pub(super) fn pinch_hit(
        &mut self,
        hand_index: usize,
        source: ResponseSource,
        random: &mut SeededRandom,
    ) -> Result<(Card, usize), Refusal> {
        if !Player::public(self.hand[hand_index]).pinch_hitter {
            return Err(Refusal::PinchHitUnavailable);
        }
        // The outgoing PH player cannot be drawn as their own replacement.
        let (incoming, recycled) = self
            .draw_response(source, random)
            .ok_or(Refusal::PinchHitUnavailable)?;
        self.dugout.push(self.hand.remove(hand_index));
        Ok((incoming, recycled))
    }

    fn draw_response(
        &mut self,
        source: ResponseSource,
        random: &mut SeededRandom,
    ) -> Option<(Card, usize)> {
        let mut recycled = 0;
        let incoming = match source {
            ResponseSource::OnDeck => self.on_deck.take(),
            ResponseSource::Lineup => {
                if self.lineup.is_empty() && !self.dugout.is_empty() {
                    self.lineup = std::mem::take(&mut self.dugout);
                    recycled = self.lineup.len();
                    random.shuffle(&mut self.lineup);
                }
                self.lineup.pop()
            }
        }?;
        Some((incoming, recycled))
    }

    pub(super) fn arrange_opening(
        &mut self,
        action: Action,
        random: &mut SeededRandom,
    ) -> Result<usize, Refusal> {
        match action {
            Action::KeepSix => Ok(0),
            Action::SetOnDeck { card } => {
                let index = self
                    .hand
                    .iter()
                    .position(|&held| held == card)
                    .ok_or(Refusal::CardNotInHand)?;
                let (replacement, recycled) = self
                    .draw_response(ResponseSource::Lineup, random)
                    .expect("opening replacement in Lineup or Dugout");
                self.on_deck = Some(std::mem::replace(&mut self.hand[index], replacement));
                Ok(recycled)
            }
            _ => Err(Refusal::WrongDecision),
        }
    }
}
