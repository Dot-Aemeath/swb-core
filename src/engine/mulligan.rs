//! Opening exchanges. Option positions are bit masks of the initial hand.
//! Check identity, turn and deck size before allocating replacement IDs.
use super::*;

impl Engine {
    pub(super) fn request_mulligan(&mut self) -> RuleResult {
        let pi = self.current_player();
        let n = self.p(pi).hand.len();
        let mut options = Vec::with_capacity(1 << n);
        for mask in 0..(1usize << n) {
            let names: Vec<&str> = self
                .p(pi)
                .hand
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, c)| &*c.definition.name)
                .collect();
            let label =
                if names.is_empty() { "保留全部".to_string() } else { format!("更换：{}", names.join("、")) };
            options.push(ChoiceOption::simple(format!("mulligan:{mask}"), label));
        }
        let rid = self.allocate_choice_request_id();
        self.state.present_choice(ChoiceRequest {
            player_index: pi,
            prompt: "选择要重新抽取的起手牌".into(),
            options,
            continuation_id: ChoiceOrigin::Mulligan,
            choice_kind: ChoiceKind::Generic,
            request_id: rid,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        })?;
        Ok(())
    }

    /// The direct Rust API uses the same authorization, choice and
    /// settlement path as a policy command, including cache invalidation.
    pub fn resolve_mulligan_choice(&mut self, player_index: i64, option_id: &str) -> Result<(), EngineError> {
        if self.state.phase() != Phase::Mulligan {
            return Err(*EngineError::illegal_box("There is no pending mulligan"));
        }
        self.choose(player_index, option_id)?;
        Ok(())
    }

    pub(super) fn mulligan_available(&self, seat: i64, mask: usize) -> bool {
        if seat != self.state.active_player() || !matches!(seat, 0 | 1) || self.state.phase() != Phase::Mulligan {
            return false;
        }
        let p = self.p(seat);
        p.hand.len() <= MAX_HAND && mask < (1usize << p.hand.len()) && mask.count_ones() as usize <= p.deck.len()
    }

    /// Called only after matching the exact option and its issuing seat.
    pub(super) fn answer_mulligan(&mut self, player_index: i64, mask: usize) -> RuleResult {
        if !self.mulligan_available(player_index, mask) {
            return reject("Invalid mulligan exchange");
        }
        // Draw all replacements in hand order before returning anything.
        let mut returned = Vec::with_capacity(mask.count_ones() as usize);
        let mut picks = mask;
        while picks != 0 {
            let index = picks.trailing_zeros() as usize;
            picks &= picks - 1;
            let src = self.pm(player_index).deck.pop().ok_or_else(|| EngineError::invariant("Missing mulligan draw"))?;
            let replacement = self.hand_from_deck_entry(src, CardOrigin::Deck, None, &[]);
            let original = std::mem::replace(&mut self.pm(player_index).hand[index], replacement);
            returned.push(DeckEntry::plain(original.definition));
        }
        self.pm(player_index).deck.extend(returned);
        self.rng.shuffle(&mut self.state.players[player_index as usize].deck);
        if self.state.finish_mulligan_seat()? {
            self.perform_start_turn(self.current_player())?;
        } else {
            self.request_mulligan()?;
        }
        Ok(())
    }
}
