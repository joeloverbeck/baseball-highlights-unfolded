use super::{
    Action, Card, CardId, Club, Event, Field, Phase, PinchHitOptions, PinchHitSource, Player,
    Position, Refusal, Revenue, SEATS, Seat, SeededRandom, physical_cards,
};

#[cfg(test)]
pub(super) mod tests;

pub(super) fn recycle_stream(saved: Option<u64>, private_seed: u64) -> SeededRandom {
    // Recycles use a private stream independent of the initial deal.
    SeededRandom::new(saved.unwrap_or(private_seed ^ 0x2d42_4769_1f64_a3eb))
}

impl Position {
    pub(super) fn visitor_save_pending(&self) -> bool {
        self.phase
            == (Phase::GameOne {
                pending: [false; 2],
            })
            && self.clubs.iter().all(|club| club.hand.is_empty())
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
        let field = self.opening.as_mut().expect("game one has a field");
        if field.manager().is_some() {
            match action {
                Action::CancelHit { target } => field.cancel_hit(target, &mut self.events)?,
                Action::RemoveRunners { bases } => field.remove_runners(bases, &mut self.events)?,
                _ => return Err(Refusal::WrongDecision),
            }
        } else {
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
        }
        if field.manager().is_none() {
            if let Some(card) = field.visitor_save_card() {
                self.clubs[seat.index()].dugout.push(card);
            }
            self.finish_visitor_save();
        }
        Ok(())
    }

    fn finish_visitor_save(&mut self) {
        let field = self.opening.as_mut().expect("game one has a field");
        let runs = field.finish_visitor_save(&mut self.events);
        self.winner = match runs[0].cmp(&runs[1]) {
            std::cmp::Ordering::Greater => Some(SEATS[0]),
            std::cmp::Ordering::Less => Some(SEATS[1]),
            std::cmp::Ordering::Equal => None,
        };
        if let Some(winner) = self.winner {
            self.events.push(Event::GameFinished { winner, runs });
        }
        self.phase = Phase::GameOneEnded;
    }

    pub(super) fn new_game_one(private_seed: u64) -> Self {
        let mut random = SeededRandom::new(private_seed);
        let home = SEATS[random.index(SEATS.len())];
        let physical = physical_cards(&mut random);
        let mut club = |starters: std::ops::RangeInclusive<u8>| {
            let mut lineup: Vec<_> = starters.map(&physical).collect();
            random.shuffle(&mut lineup);
            let mut club = Club {
                lineup,
                ..Club::default()
            };
            club.deal_six();
            club
        };
        let clubs = [club(1..=15), club(46..=60)];
        let mut free_agent_deck: Vec<_> = CardId::ORIGINAL_FREE_AGENTS.map(physical).collect();
        random.shuffle(&mut free_agent_deck);
        let row = std::array::from_fn(|_| free_agent_deck.pop().expect("original Free Agent Deck"));
        Self {
            phase: Phase::GameOne { pending: [true; 2] },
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
        }
    }
}

impl Club {
    pub(super) fn pinch_hit_options(&self) -> PinchHitOptions {
        PinchHitOptions {
            on_deck: self.on_deck.is_some(),
            lineup: !self.lineup.is_empty() || !self.dugout.is_empty(),
        }
    }

    pub(super) fn pinch_hit(
        &mut self,
        hand_index: usize,
        source: PinchHitSource,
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
        source: PinchHitSource,
        random: &mut SeededRandom,
    ) -> Option<(Card, usize)> {
        let mut recycled = 0;
        let incoming = match source {
            PinchHitSource::OnDeck => self.on_deck.take(),
            PinchHitSource::Lineup => {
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

    pub(super) fn arrange_opening(&mut self, action: Action) -> Result<(), Refusal> {
        match action {
            Action::KeepSix => Ok(()),
            Action::SetOnDeck { card } => {
                let index = self
                    .hand
                    .iter()
                    .position(|&held| held == card)
                    .ok_or(Refusal::CardNotInHand)?;
                let replacement = self.lineup.pop().expect("opening replacement in Lineup");
                self.on_deck = Some(std::mem::replace(&mut self.hand[index], replacement));
                Ok(())
            }
            _ => Err(Refusal::WrongDecision),
        }
    }
}
