//! Deck mutation, insertion, filtering and exhaustion policy.
use super::*;

impl Engine {
    pub(super) fn execute_change_deck_cost(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let mode = match effect.mode {
            None => return Err(EngineError::invariant("CHANGE_DECK_COST requires a mode")),
            Some(m) => m,
        };
        let df = match &effect.deck_filter {
            None => return Err(EngineError::invariant("CHANGE_DECK_COST requires a deck filter")),
            Some(d) => d.clone(),
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Cost {
            filter: df.clone(),
            mode,
            amount: effect.amount,
        });
        let n = self.p(controller).deck.len();
        for i in 0..n {
            let def = self.p(controller).deck[i].card;
            if !deck_filter_matches(&df, def) {
                continue;
            }
            let mid = self.allocate_modifier_id();
            let entry = &mut self.pm(controller).deck[i];
            let before = entry.cost();
            entry.mods.get_or_insert_with(Default::default).cost_modifiers.push(CostModifier {
                modifier_id: mid,
                mode,
                amount: effect.amount,
                lifetime: ModifierLifetime::PERMANENT,
            });
            let after = entry.cost();
            let mut ev = GameEvent::new(EventType::DeckCardCostChanged, controller);
            ev.source_id = seid;
            ev.amount = after - before;
            ev.metadata = dict! {
                "source_card_id" => scid,
                "target_card_id" => def.card_id,
                "before" => before,
                "after" => after,
                "mode" => mode.as_str(),
                "requested_amount" => effect.amount,
            };
            self.emit(ev);
        }
        Ok(())
    }

    pub(super) fn execute_buff_deck_cards(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let df = match &effect.deck_filter {
            None => return Err(EngineError::invariant("BUFF_DECK_CARDS requires a deck filter")),
            Some(d) => d.clone(),
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Buff {
            filter: df.clone(),
            attack: effect.amount,
            health: effect.secondary_amount,
        });
        let n = self.p(controller).deck.len();
        let mut changed = 0;
        for i in 0..n {
            let def = self.p(controller).deck[i].card;
            if !deck_filter_matches(&df, def) {
                continue;
            }
            let mid = self.allocate_modifier_id();
            let entry = &mut self.pm(controller).deck[i];
            entry.mods.get_or_insert_with(Default::default).stat_modifiers.push(StatModifier {
                modifier_id: mid,
                attack_delta: effect.amount,
                health_delta: effect.secondary_amount,
                lifetime: ModifierLifetime::PERMANENT,
            });
            changed += 1;
        }
        let mut ev = GameEvent::new(EventType::DeckFollowersBuffed, controller);
        ev.source_id = seid;
        ev.amount = changed;
        ev.metadata = dict! {
            "source_card_id" => scid,
            "attack_delta" => effect.amount,
            "health_delta" => effect.secondary_amount,
            "changed_count" => changed,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_replace_deck(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        if effect.card_ids.is_empty() {
            return Err(EngineError::invariant("REPLACE_DECK requires card_ids"));
        }
        let mut defs: Vec<Card> = effect
            .card_ids
            .iter()
            .map(|&c| {
                rb().card(c).ok_or_else(|| EngineError::invariant(format!("REPLACE_DECK could not resolve card {c}")))
            })
            .collect::<RuleResult<Vec<_>>>()?;
        if effect.shuffle {
            self.rng.shuffle(&mut defs);
        }
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let prev = self.p(ti).deck.len() as i64;
        hist_mut(&mut self.pm(ti).deck_changes).push(DeckChange::Replace(effect.card_ids.clone()));
        let ids: Vec<i64> = defs.iter().map(|d| d.card_id).collect();
        self.pm(ti).deck = defs.into_iter().map(DeckEntry::plain).collect();
        let mut ev = GameEvent::new(EventType::DeckReplaced, ti);
        ev.source_id = seid;
        ev.amount = ids.len() as i64;
        ev.metadata = dict! {
            "source_card_id" => scid,
            "previous_count" => prev,
            "new_count" => ids.len() as i64,
            "card_ids" => Val::ints(&ids),
            "shuffled" => effect.shuffle,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_banish_deck_duplicates(&mut self, fid: u64) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let mut seen = vec![];
        let mut kept: Vec<DeckEntry> = vec![];
        let mut banished: Vec<Card> = vec![];
        for e in &self.p(controller).deck {
            if !seen.contains(&e.card.name_index) {
                seen.push(e.card.name_index);
                kept.push(e.clone());
            } else {
                banished.push(e.card);
            }
        }
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Unique { removed: banished.len() });
        if banished.is_empty() {
            return Ok(());
        }
        self.pm(controller).deck = kept.into();
        for d in &banished {
            hist_mut(&mut self.pm(controller).banished).push(d);
            let mut ev = GameEvent::new(EventType::CardBanished, controller);
            ev.source_id = seid;
            ev.metadata = dict! {"source_card_id" => scid, "card_id" => d.card_id, "definition" => Val::Card(d), "from_zone" => "deck"};
            self.emit(ev);
        }
        let remaining = self.p(controller).deck.len() as i64;
        let mut ev = GameEvent::new(EventType::DeckDuplicatesBanished, controller);
        ev.source_id = seid;
        ev.amount = banished.len() as i64;
        ev.metadata = dict! {
            "source_card_id" => scid,
            "banished_card_ids" => Val::List(banished.iter().map(|d| Val::Int(d.card_id)).collect()),
            "remaining_count" => remaining,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_banish_deck_filtered(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let df = match &effect.deck_filter {
            None => return Err(EngineError::invariant("BANISH_DECK_FILTERED requires a deck filter")),
            Some(d) => d.clone(),
        };
        let f = self.fr(fid)?.clone();
        let controller = f.controller;
        let mut kept = vec![];
        let mut banished: Vec<(Card, i64)> = vec![];
        for e in &self.p(controller).deck {
            if !deck_filter_matches_entry(&df, e) {
                kept.push(e.clone());
            } else {
                banished.push((e.card, e.cost()));
            }
        }
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Banish { filter: df, removed: banished.len() });
        self.pm(controller).deck = kept.into();
        for (d, c) in &banished {
            hist_mut(&mut self.pm(controller).banished).push(d);
            let mut ev = GameEvent::new(EventType::CardBanished, controller);
            ev.source_id = f.source_entity_id;
            ev.metadata = dict! {
                "source_card_id" => f.source_card_id,
                "card_id" => d.card_id,
                "definition" => Val::Card(d),
                "from_zone" => "deck",
                "current_cost" => *c,
            };
            self.emit(ev);
        }
        let count = banished.len() as i64;
        if !effect.then_operations.is_empty() {
            let label = format!("{}/banished×{}", f.label, count);
            self.queue_effects_from_frame(&f, effect.then_operations.clone(), &label, Some(count))?;
        }
        Ok(())
    }

    pub(super) fn execute_set_empty_deck_outcome(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let outcome = match effect.empty_deck_outcome {
            None => return Err(EngineError::invariant("SET_EMPTY_DECK_OUTCOME requires empty_deck_outcome")),
            Some(o) => o,
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let prev = self.p(ti).empty_deck_outcome;
        self.pm(ti).empty_deck_outcome = outcome;
        let mut ev = GameEvent::new(EventType::EmptyDeckOutcomeChanged, ti);
        ev.source_id = seid;
        ev.metadata = dict! {"source_card_id" => scid, "previous" => prev.as_str(), "current" => outcome.as_str()};
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_add_card_to_deck(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        self.insert_deck_card(effect, fid, effect.card_id.into_iter().collect(), true)?;
        Ok(())
    }

    pub(super) fn insert_deck_card(
        &mut self,
        effect: &OpRef,
        fid: u64,
        candidates: Vec<i64>,
        revealed: bool,
    ) -> RuleResult {
        let cid = match effect.card_id {
            None => return Err(EngineError::invariant("ADD_CARD_TO_DECK requires a card_id")),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => return Err(EngineError::invariant(format!("Card {cid} not found for ADD_CARD_TO_DECK"))),
            Some(d) => d,
        };
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let n = self.p(controller).deck.len() as i64;
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Insert { before: n as usize, candidates });
        let pos = self.rng.randint(0, n) as usize;
        self.pm(controller).deck.insert(pos, DeckEntry::plain(def));
        let mut ev = GameEvent::new(EventType::CardAddedToDeck, controller);
        ev.source_id = seid;
        ev.metadata = dict! {
            "card_id" => def.card_id, "card" => Val::Card(def), "source_card_id" => scid,
            "derived" => true, "revealed" => revealed,
        };
        self.emit(ev);
        Ok(())
    }
}
