use super::{
    Action, Card, CardId, Club, Event, Field, Phase, PinchHitOptions, PinchHitSource, Player,
    Position, Refusal, Revenue, SEATS, SeededRandom, physical_cards,
};

#[cfg(test)]
pub(super) mod tests;

impl Position {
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
        let mut recycled = 0;
        // The outgoing PH player cannot be drawn as their own replacement.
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
        }
        .ok_or(Refusal::PinchHitUnavailable)?;
        self.dugout.push(self.hand.remove(hand_index));
        Ok((incoming, recycled))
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
