//! Bounded random choices and distribution rolls.
use super::*;

const MAX_RANDOM_DISTRIBUTION_TOTAL: i64 = 10_000;

impl Engine {
    pub(super) fn execute_random_choice(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let options = &effect.random_choice_options;
        let k = effect.amount;
        if options.len() < 2 || k < 1 || k > options.len() as i64 || options.iter().any(|o| o.operations.is_empty()) {
            return Err(EngineError::invariant("random_choice payload is invalid"));
        }
        let f = self.fr(fid)?.clone();
        // history holder: emblem or board unit
        enum H {
            None,
            Emblem(i64, usize),
            Unit(i64),
        }
        let mut holder = H::None;
        let mut previous: Vec<i64> = vec![];
        if let Some(hk) = &effect.random_choice_history_key {
            // An on_expire frame shares the history of the expiring emblem.
            let emblem = if f.emblem_activation_owner.is_some() {
                (f.emblem_activation_owner, f.emblem_activation_entity_id)
            } else {
                (f.expiring_emblem_owner, f.expiring_emblem_entity_id)
            };
            if let (Some(o), Some(eid)) = emblem {
                if let Some(i) = self.p(o).emblems.iter().position(|e| e.entity_id == eid) {
                    holder = H::Emblem(o, i);
                }
            } else if let Some(sid) = f.source_entity_id {
                if let Some(BoardCard::Unit(_)) = self.try_find_board_entity(sid) {
                    holder = H::Unit(sid);
                }
            }
            let hist: Option<&Vec<(Str, Vec<i64>)>> = match &holder {
                H::None => None,
                H::Emblem(o, i) => Some(&self.p(*o).emblems[*i].random_choice_history),
                H::Unit(id) => Some(&self.find_unit(*id)?.random_choice_history),
            };
            if let Some(h) = hist {
                previous = h.iter().find(|(kk, _)| kk == hk).map(|(_, v)| v.clone()).unwrap_or_default();
            }
        }
        let available: Vec<i64> = (0..options.len() as i64).filter(|i| !previous.contains(i)).collect();
        if (available.len() as i64) < k {
            return Ok(());
        }
        self.record_hand_keyword_options(&f, effect);
        let chosen_idx: Vec<i64> = self.rng.sample(&available, k as usize);
        let mut activated: Vec<i64> = previous.clone();
        activated.extend(chosen_idx.iter().copied());
        if let Some(hk) = &effect.random_choice_history_key {
            let hist: Option<&mut Vec<(Str, Vec<i64>)>> = match &holder {
                H::None => None,
                H::Emblem(o, i) => Some(&mut self.pm(*o).emblems[*i].random_choice_history),
                H::Unit(id) => Some(&mut self.find_unit_mut(*id)?.random_choice_history),
            };
            if let Some(h) = hist {
                crate::engine::effects::set_kv(h, hk, activated.clone());
            }
        }
        let chosen: Vec<&ChooseOneOption> = chosen_idx.iter().map(|&i| &options[i as usize]).collect();
        let mut ev = GameEvent::new(EventType::RandomChoicesSelected, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = k;
        ev.metadata = dict! {
            "source_card_id" => f.source_card_id,
            "option_ids" => Val::List(chosen.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
            "option_indices" => Val::ints(&chosen_idx),
            "option_count" => options.len() as i64,
            "history_key" => effect.random_choice_history_key.clone().map_or(Val::None, Val::Str),
            "previous_option_indices" => Val::ints(&previous),
            "activated_option_indices" => if effect.random_choice_history_key.is_none() { Val::List(vec![]) } else { Val::ints(&activated) },
        };
        self.emit(ev);
        let ops: Vec<OpRef> = chosen.iter().flat_map(|o| o.operations.iter().cloned()).collect();
        let ids: Vec<&str> = chosen.iter().map(|o| &*o.option_id).collect();
        let label = format!("{}/random/{}", f.label, ids.join("+"));
        self.queue_effects_from_frame(&f, Ops::from(ops), &label, None)?;
        Ok(())
    }

    pub(super) fn execute_random_distribute(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let counts = self.roll_distribution(effect, fid)?;
        self.queue_distribution(effect, fid, &counts)?;
        Ok(())
    }

    pub(in crate::engine) fn roll_distribution(&mut self, effect: &OpRef, fid: u64) -> RuleResult<Vec<i64>> {
        let faith_id = match &effect.faith_id {
            None => return Err(EngineError::invariant("random_distribute requires faith_id")),
            Some(f) => f.clone(),
        };
        let buckets = &effect.random_distribution_operations;
        if buckets.len() < 2 || buckets.iter().any(|b| b.is_empty()) {
            return Err(EngineError::invariant("random_distribute requires at least two non-empty buckets"));
        }
        let controller = self.fr(fid)?.controller;
        let inst = self.p(controller).faiths.iter().find(|x| *x.faith_id() == faith_id).map(|x| (x.entity_id, x.value));
        let total = inst.map_or(0, |x| x.1);
        if !(0..=MAX_RANDOM_DISTRIBUTION_TOTAL).contains(&total) {
            return Err(EngineError::invariant(format!("random_distribute total out of range: {total}")));
        }
        let mut counts = vec![0i64; buckets.len()];
        for _ in 0..total {
            let i = self.rng.randrange(buckets.len() as i64) as usize;
            counts[i] += 1;
        }
        let f = self.fr(fid)?;
        let mut ev = GameEvent::new(EventType::RandomDistributionResolved, controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = inst.map(|x| x.0);
        ev.amount = total;
        ev.metadata = dict! {
            "faith_id" => Val::Str(faith_id),
            "faith_entity_id" => inst.map(|x| x.0),
            "source_card_id" => f.source_card_id,
            "bucket_values" => Val::ints(&counts),
            "bucket_count" => buckets.len() as i64,
            "missing_faith" => inst.is_none(),
        };
        self.emit(ev);
        Ok(counts)
    }

    pub(in crate::engine) fn queue_distribution(&mut self, effect: &OpRef, fid: u64, counts: &[i64]) -> RuleResult {
        let buckets = &effect.random_distribution_operations;
        let f = self.fr(fid)?.clone();
        for bi in (0..buckets.len()).rev() {
            let dv = counts[bi];
            if dv == 0 {
                continue;
            }
            self.queue_effects_from_frame(&f, buckets[bi].clone(), &format!("随机分配:{bi}"), Some(dv))?;
        }
        Ok(())
    }
}
