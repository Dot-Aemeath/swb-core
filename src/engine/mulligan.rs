//! Opening exchanges. Option positions are bit masks of the initial hand.
//! Check identity, turn and deck size before allocating replacement IDs.
use super::*;

const MULLIGAN_IDS: [&str; 16] = [
    "mulligan:0",
    "mulligan:1",
    "mulligan:2",
    "mulligan:3",
    "mulligan:4",
    "mulligan:5",
    "mulligan:6",
    "mulligan:7",
    "mulligan:8",
    "mulligan:9",
    "mulligan:10",
    "mulligan:11",
    "mulligan:12",
    "mulligan:13",
    "mulligan:14",
    "mulligan:15",
];

impl Engine {
    pub(super) fn request_mulligan(&mut self) -> RuleResult {
        let pi = self.current_player();
        let hand = &self.p(pi).hand;
        let n = hand.len();
        let mut options = Vec::with_capacity(1 << n);
        for mask in 0..(1usize << n) {
            let opt_id: Str = match MULLIGAN_IDS.get(mask) {
                Some(&id) => Str::S(id),
                None => format!("mulligan:{mask}").into(),
            };
            let label: Str = if mask == 0 {
                Str::S("保留全部")
            } else {
                let mut s = String::with_capacity(48);
                s.push_str("更换：");
                let mut first = true;
                for (i, c) in hand.iter().enumerate() {
                    if mask & (1 << i) != 0 {
                        if !first {
                            s.push('、');
                        }
                        s.push_str(&c.definition.name);
                        first = false;
                    }
                }
                s.into()
            };
            options.push(ChoiceOption::simple(opt_id, label));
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
