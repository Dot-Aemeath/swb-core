//! Match initialization and the initial leader area.
use super::*;
use crate::dict;
use crate::val::Val;

impl Engine {
    pub fn reset(&mut self, seed: Option<u64>) -> Result<(), EngineError> {
        self.try_reset(seed).map_err(|e| *e)
    }

    pub(crate) fn try_reset(&mut self, seed: Option<u64>) -> RuleResult {
        // Custom games and live snapshots may have only a partial deck.
        // Check both sides before reseeding, clearing history or dealing.
        if !matches!(self.cfg.starting_player, None | Some(0 | 1)) {
            return reject("starting player must be 0 or 1");
        }
        if self.cfg.starting_hand > self.cfg.max_hand {
            return reject("starting hand exceeds hand capacity");
        }
        if self.cfg.enable_mulligan && self.cfg.starting_hand > MAX_HAND {
            return reject("mulligan exceeds the maximum hand size");
        }
        for (i, deck) in self.deck_lists.iter().enumerate() {
            if self.player_classes[i] as usize >= CLASS_NAMES.len() {
                return reject(format!("invalid class for player {i}"));
            }
            if deck.len() < self.cfg.starting_hand {
                return reject(format!("player {i} has too few cards for the starting hand"));
            }
        }
        if let Some(s) = seed {
            self.rng.seed(s);
        }
        let first_player = match self.cfg.starting_player {
            None => self.rng.randrange(2),
            Some(p) => p,
        };
        let mut decks: [Vec<DeckEntry>; 2] = [
            self.deck_lists[0].iter().copied().map(DeckEntry::plain).collect(),
            self.deck_lists[1].iter().copied().map(DeckEntry::plain).collect(),
        ];
        for d in decks.iter_mut() {
            self.rng.shuffle(d);
        }
        let mut st = GameState::opening(first_player);
        for (index, deck) in decks.into_iter().enumerate() {
            let cls = self.player_classes[index];
            let mut p = PlayerState::new(deck, cls, CLASS_NAMES[cls as usize].into());
            p.health = self.cfg.starting_health;
            p.max_health = self.cfg.starting_health;
            p.evolution_points = self.cfg.starting_evolution_points;
            p.super_evolution_points = self.cfg.starting_super_evolution_points;
            p.extra_pp_available = index as i64 != first_player;
            st.players[index] = p;
        }
        self.state = st;
        self.resolution = Resolution::default();
        self.next_fid = 1;
        self.next_oid = 1;
        self.entity_check_version = -1;
        self.next_modifier_id = 1;
        self.next_choice_request_id = 1;
        self.departed.clear();
        self.public_log = Default::default();
        self.public_tutors = Default::default();
        self.public_banished = Default::default();
        self.recorded_events.clear();
        self.next_event_seq = 0;
        self.turn_end_invocation_turn = None;
        self.initialize_faiths();
        for pi in 0..2i64 {
            for _ in 0..self.cfg.starting_hand {
                let card = self.pm(pi).deck.pop_card().ok_or_else(|| EngineError::invariant("Missing opening draw"))?;
                self.append_hand_card(pi, card, CardOrigin::Deck, None);
            }
        }
        if self.cfg.enable_mulligan {
            self.request_mulligan()?;
        } else {
            self.perform_start_turn(first_player)?;
            self.resolve_event_queue()?;
        }
        self.state_version += 1;
        Ok(())
    }

    pub(in crate::engine) fn initialize_faiths(&mut self) {
        for pi in 0..2i64 {
            // Fast path: most decks contain no Faith cards.
            if !self.deck_lists[pi as usize].iter().any(|c| c.flags.has_faith) {
                continue;
            }
            // dict {source_card_id: definition} in first-seen order
            let mut cands: Vec<&'static FaithDefinition> = vec![];
            for card in self.deck_lists[pi as usize].iter() {
                if card.flags.has_faith {
                    if let Some(d) = rb().faith_for(card.card_id) {
                        if let Some(slot) = cands.iter_mut().find(|x| x.source_card_id == d.source_card_id) {
                            *slot = *d;
                        } else {
                            cands.push(*d);
                        }
                    }
                }
            }
            cands.sort_by(|a, b| (&*a.faith_id, a.source_card_id).cmp(&(&*b.faith_id, b.source_card_id)));
            let mut seen: Vec<Str> = vec![];
            for d in cands {
                if seen.contains(&d.faith_id) {
                    continue;
                }
                seen.push(d.faith_id.clone());
                if !self.leader_area_has_capacity(pi) {
                    continue;
                }
                let seq = self.p(pi).next_faith_sequence;
                self.pm(pi).next_faith_sequence += 1;
                let eid = self.state.allocate_entity_id();
                let inst = FaithInstance {
                    definition: d,
                    entity_id: eid,
                    controller: pi,
                    created_sequence: seq,
                    value: d.initial_value,
                    granted_abilities: vec![],
                    next_granted_ability_sequence: 1,
                    mode_selection_bonus: 0,
                };
                let value = inst.value;
                self.pm(pi).faiths.push(inst);
                let mut ev = GameEvent::new(EventType::FaithPlaced, pi);
                ev.source_id = Some(eid);
                ev.amount = value;
                ev.metadata = dict! {
                    "faith_id" => Val::Str(d.faith_id.clone()),
                    "source_card_id" => d.source_card_id,
                    "initial_value" => value,
                };
                self.emit(ev);
            }
        }
    }

    pub(in crate::engine) fn leader_area_has_capacity(&self, pi: i64) -> bool {
        let p = self.p(pi);
        p.faiths.len() + p.emblems.len() < self.cfg.leader_area_limit
    }
}
