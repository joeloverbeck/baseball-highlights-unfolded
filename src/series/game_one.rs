use super::{
    Action, CardId, Club, Event, Field, Phase, Position, Refusal, Revenue, SEATS, SeededRandom,
    physical_cards,
};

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
        }
    }
}

impl Club {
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
