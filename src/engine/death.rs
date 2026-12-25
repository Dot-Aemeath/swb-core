//! Resolve departures to quiescence. A nested effect can remove a card
//! immediately. Its Last Words wait behind the current window.
mod window;
pub use window::DeathWindow;

use super::combat::death_cause_get;
use super::*;
use crate::dict;
use crate::kw::AbilityKeyword;
use crate::val::ObjRef;
use crate::val::{Dict, Val};

impl Engine {
    pub(in crate::engine) fn event_trigger_batch_active(&self) -> bool {
        if self.resolution.suspended_event_stack.is_empty() {
            return false;
        }
        self.state.effect_stack.iter().any(|f| f.emblem_batch_id.is_some() || f.listener_batch_id.is_some())
    }

    #[inline]
    pub(in crate::engine) fn has_active_effect_ops(&self) -> bool {
        self.state.effect_stack.iter().any(|f| (f.next_index as usize) < f.operations.len())
    }

    pub fn begin_last_words_deferral(&mut self) -> RuleResult {
        if self.resolution.defer_last_words || !self.resolution.deferred_death_batches.is_empty() {
            return Err(EngineError::invariant("last-words deferral is already active"));
        }
        self.resolution.defer_last_words = true;
        Ok(())
    }
    pub(in crate::engine) fn abort_last_words_deferral(&mut self) {
        self.resolution.defer_last_words = false;
        self.resolution.deferred_death_batches.clear();
        self.resolution.deferred_departures.clear();
        self.resolution.deferred_start_summons = None;
    }
    /// Close the deferral window even if a later choice interrupts delivery.
    pub fn end_last_words_deferral(&mut self) -> RuleResult<bool> {
        self.resolution.defer_last_words = false;
        self.flush_deferred_death_batches()
    }

    /// Scenario hook. Grants are attached to the next waiting record only.
    pub fn grant_next_deferred_last_words(&mut self, ops: Ops) -> bool {
        self.resolution.deferred_death_batches.front_mut().is_some_and(|window| window.grant_next(ops))
    }

    fn flush_deferred_death_batches(&mut self) -> RuleResult<bool> {
        while self.resolution.suspended_batch.is_some() || !self.resolution.deferred_death_batches.is_empty() {
            if self.resolution.suspended_batch.is_none() {
                self.resolution.suspended_batch = self.resolution.deferred_death_batches.pop_front();
            }
            self.stabilize()?;
            if self.state.pending_choice().is_some() {
                return Ok(false);
            }
            if self.resolution.suspended_batch.is_some() {
                return Err(EngineError::invariant("deferred last-words batch did not make progress"));
            }
        }
        Ok(true)
    }

    pub fn stabilize(&mut self) -> RuleResult {
        self.stabilize_after_combat(None)?;
        Ok(())
    }

    pub(super) fn stabilize_after_combat(&mut self, combat: Option<super::combat::AfterCombat>) -> RuleResult {
        self.check_leader_death()?;
        if self.state.pending_choice().is_some() || self.event_trigger_batch_active() {
            return Ok(());
        }
        if self.resolution.stabilizing {
            // An effect inside a death batch has the same leave-play boundaries
            // as an ordinary effect. A destroyed listener cannot see the next
            // summon, occupy a slot or receive a later buff. Never resume or
            // replace the outer batch here. Its nested last words wait in FIFO.
            if !self.terminated()
                && !self.state.effect_stack.is_empty()
                && !self.state.effect_stack.iter().any(|f| f.defer_stabilize)
                && self.state.players.iter().any(|p| p.board.iter().any(BoardCard::pending_death))
            {
                self.do_stabilize(true, None)?;
            }
            return Ok(());
        }
        self.resolution.stabilizing = true;
        while let Some(window) = self.resolution.suspended_batch.take() {
            self.run_last_words(window)?;
            if self.state.pending_choice().is_some() {
                self.resolution.stabilizing = false;
                return Ok(());
            }
        }
        self.do_stabilize(false, combat)?;
        self.resolution.stabilizing = false;
        if !self.terminated()
            && !self.resolution.defer_last_words
            && self.state.effect_stack.is_empty()
            && self.state.pending_choice().is_none()
            && !self.event_trigger_batch_active()
            && !self.resolution.deferred_death_batches.is_empty()
        {
            self.flush_deferred_death_batches()?;
        }
        Ok(())
    }

    fn do_stabilize(&mut self, nested: bool, mut combat: Option<super::combat::AfterCombat>) -> RuleResult {
        loop {
            self.step()?;
            let (batch, banish_replacements) = self.collect_death_batch()?;
            let Some(batch) = batch else {
                if let Some(drain) = combat.take().and_then(|c| c.drain) {
                    self.resolve_drain(drain);
                }
                if banish_replacements > 0 {
                    self.resolve_event_queue()?;
                    if self.state.pending_choice().is_some() {
                        return Ok(());
                    }
                    continue;
                }
                break;
            };
            hist_mut(&mut self.state.death_queue).push(batch.clone());
            let window = DeathWindow::new(batch, self.current_player());
            let mut ev = GameEvent::new(EventType::DeathBatchStart, self.current_player());
            if self.record_events || rb().has_listener_event(EventType::DeathBatchStart) {
                ev.metadata = window.summary();
            }
            self.emit(ev);
            for (index, r) in window.ordered().enumerate() {
                let mut md = window.metadata(index);
                md.set("definition", Val::Card(r.definition));
                if &*r.card_type == "护符" {
                    let mut ev = GameEvent::new(EventType::AmuletDestroyed, r.owner);
                    ev.source_id = Some(r.entity_id);
                    ev.metadata = md.clone();
                    self.emit(ev);
                } else {
                    self.pm(r.owner).followers_destroyed_this_turn += 1;
                    let mut ev = GameEvent::new(EventType::FollowerDestroyed, r.owner);
                    ev.source_id = Some(r.entity_id);
                    ev.metadata = md.clone();
                    self.emit(ev);
                }
                let mut ev = GameEvent::new(EventType::EntityLeftPlay, r.owner);
                ev.source_id = Some(r.entity_id);
                ev.metadata = md;
                self.emit(ev);
            }
            if let Some(after) = combat.take() {
                // Removal, super-evolution blow, Drain, then triggered effects.
                // Pre-combat kills still resolve via the FollowerDestroyed
                // event. The attack context awards its blow only once.
                if window.ordered().any(|r| r.entity_id == after.target) {
                    self.resolve_super_evolution_attack_bonus(Some(after.target))?;
                }
                if let Some(drain) = after.drain {
                    self.resolve_drain(drain);
                }
            }
            // Take the place in the queue before reactions run. Any batch they
            // cause waits behind this one, and a later banish waits for it too.
            let place = self.resolution.deferred_death_batches.len();
            let mut window = Some(window);
            if nested || self.resolution.defer_last_words || !self.state.effect_stack.is_empty() {
                self.resolution.deferred_death_batches.extend(window.take());
            }
            self.resolve_event_queue()?;
            if self.terminated() {
                return Ok(());
            }
            let Some(window) = window else {
                if self.state.pending_choice().is_some() {
                    return Ok(());
                }
                continue;
            };
            if !self.state.effect_stack.is_empty() {
                self.resolution.deferred_death_batches.insert(place, window);
                if self.state.pending_choice().is_some() {
                    return Ok(());
                }
                continue;
            }
            if self.state.pending_choice().is_some() {
                self.resolution.suspended_batch = Some(window);
                return Ok(());
            }
            self.run_last_words(window)?;
            if self.state.pending_choice().is_some() {
                return Ok(());
            }
        }
        if !self.has_active_effect_ops() {
            self.check_game_over()?;
        }
        Ok(())
    }

    fn collect_death_batch(&mut self) -> RuleResult<(Option<DeathBatch>, i64)> {
        let mut records = vec![];
        let mut banish_replacements = 0;
        let batch_id = self.state.death_queue.len() as i64 + 1;
        for pi in 0..2i64 {
            // Keep the original board positions while snapshotting only entities that will leave.
            let snapshot: Vec<_> = self
                .p(pi)
                .board
                .iter()
                .enumerate()
                .filter(|(_, entity)| entity.pending_death())
                .map(|(pos, entity)| (pos, entity.clone()))
                .collect();
            for &(pos, ref entity) in &snapshot {
                match entity {
                    BoardCard::Unit(u) if u.health <= 0 => {
                        let cause =
                            death_cause_get(&self.resolution.death_causes, u.entity_id).unwrap_or(DeathCause::ZeroHealth);
                        if self.banishes_on_leave(entity) {
                            self.banish_board_entity(u.entity_id, pi, Some(cause))?;
                            banish_replacements += 1;
                            continue;
                        }
                        let allows_printed_lw = !(u.printed_abilities_removed || u.last_words_removed);
                        let record = DeathRecord {
                            owner: pi,
                            entity_id: u.entity_id,
                            card_id: u.definition.card_id,
                            card_name: u.definition.name.clone(),
                            card_type: "随从".into(),
                            definition: u.definition,
                            cause,
                            source_player: None,
                            source_entity_id: None,
                            board_position: pos as i64,
                            allows_last_words: allows_printed_lw || !u.granted_last_words.is_empty(),
                            allows_printed_last_words: allows_printed_lw,
                            effective_keywords: u.effective_keywords().into_iter().map(Str::from).collect(),
                            attack: Some(u.attack),
                            health: Some(u.health),
                            evolved: u.evolved,
                            super_evolved: u.super_evolved,
                            granted_last_words: if u.granted_last_words.is_empty() {
                                vec![]
                            } else {
                                vec![u.granted_last_words.iter().flat_map(|o| o.iter().cloned()).collect::<Vec<_>>().into()]
                            },
                        };
                        let origin = u.origin;
                        let so = u.source_origin;
                        let derived = origin.is_derived();
                        let token = is_token(u.definition, Some(origin)) || so == Some(CardOrigin::Token);
                        let idx = self.board_index(pi, u.entity_id).unwrap();
                        self.remove_board_at(pi, idx);
                        self.send_to_graveyard_full(
                            pi,
                            u.definition,
                            cause.as_str(),
                            Some(u.entity_id),
                            derived,
                            origin,
                            token,
                            so,
                        );
                        self.record_destroyed_follower(pi, u.definition, cause, derived, token, origin, so);
                        records.push(record);
                    }
                    BoardCard::Amulet(a) if a.pending_destroy => {
                        let cause = if Self::is_earth_sigil_amulet(entity) && a.earth_sigil_count == 0 {
                            DeathCause::EarthSigilDepleted
                        } else if a.countdown.is_some_and(|c| c <= 0) {
                            DeathCause::CountdownExpired
                        } else {
                            DeathCause::EffectDestroy
                        };
                        let record = DeathRecord {
                            owner: pi,
                            entity_id: a.entity_id,
                            card_id: a.definition.card_id,
                            card_name: a.definition.name.clone(),
                            card_type: "护符".into(),
                            definition: a.definition,
                            cause,
                            source_player: None,
                            source_entity_id: None,
                            board_position: pos as i64,
                            allows_last_words: true,
                            allows_printed_last_words: true,
                            effective_keywords: vec![],
                            attack: None,
                            health: None,
                            evolved: false,
                            super_evolved: false,
                            granted_last_words: vec![],
                        };
                        let origin = a.origin;
                        let so = a.source_origin;
                        let derived = origin.is_derived();
                        let token = is_token(a.definition, Some(origin)) || so == Some(CardOrigin::Token);
                        let idx = self.board_index(pi, a.entity_id).unwrap();
                        self.remove_board_at(pi, idx);
                        self.send_to_graveyard_full(
                            pi,
                            a.definition,
                            cause.as_str(),
                            Some(a.entity_id),
                            derived,
                            origin,
                            token,
                            so,
                        );
                        let mode = rb()
                            .modes_for(a.definition.card_id)
                            .iter()
                            .find(|m| Some(&m.mode_id) == a.play_mode_id.as_ref());
                        let sc = match mode {
                            Some(m) => m.countdown,
                            None => rb().countdown_for(a.definition.card_id),
                        };
                        self.record_destroyed_amulet(
                            pi,
                            a.definition,
                            cause,
                            derived,
                            token,
                            origin,
                            so,
                            a.play_mode_id.clone(),
                            sc,
                        );
                        records.push(record);
                    }
                    _ => {}
                }
            }
        }
        Ok(((!records.is_empty()).then(|| DeathBatch { records: records.into(), batch_id }), banish_replacements))
    }

    pub(in crate::engine) fn check_leader_death(&mut self) -> RuleResult {
        if !self.terminated() && (self.p(0).health <= 0 || self.p(1).health <= 0) {
            self.check_game_over()?;
        }
        Ok(())
    }

    pub(in crate::engine) fn check_game_over(&mut self) -> RuleResult {
        let winner = match (self.p(0).health <= 0, self.p(1).health <= 0) {
            (true, true) => Some(1 - self.state.active_player()),
            (true, false) => Some(1),
            (false, true) => Some(0),
            (false, false) => None,
        };
        if let Some(winner) = winner {
            self.state.finish(winner)?;
        }
        // Upstream checks `not self.logs[-1].startswith(...)`; with text logs
        // disabled (training mode) that is always true, so GAME_ENDED is
        // emitted on every call once the match is over.
        if self.terminated() {
            let mut ev = GameEvent::new(EventType::GameEnded, self.current_player());
            ev.metadata = dict! {"winner" => self.state.winner()};
            self.emit(ev);
            self.resolve_event_queue()?;
        }
        Ok(())
    }

    pub(in crate::engine) fn is_earth_sigil_amulet(e: &BoardCard) -> bool {
        matches!(e, BoardCard::Amulet(a) if a.definition.has_ability(AbilityKeyword::EarthSigil))
    }

    pub(in crate::engine) fn banishes_on_leave(&self, e: &BoardCard) -> bool {
        e.definition().passive.banish_on_leave && !matches!(e, BoardCard::Unit(u) if u.printed_abilities_removed)
    }

    pub fn banish_board_entity(&mut self, eid: i64, owner: i64, replaced: Option<DeathCause>) -> RuleResult {
        self.banish_board_entity_with_cause(eid, owner, replaced, None)?;
        Ok(())
    }

    pub(in crate::engine) fn banish_board_entity_with_cause(
        &mut self,
        eid: i64,
        owner: i64,
        replaced: Option<DeathCause>,
        banish_cause: Option<&'static str>,
    ) -> RuleResult {
        let idx = match self.board_index(owner, eid) {
            None => return Ok(()),
            Some(i) => i,
        };
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        hist_mut(&mut self.pm(owner).banished).push(def);
        let snap = Val::Board(ObjRef::of(&entity));
        let mut md = dict! {"source" => snap.clone()};
        if let Some(c) = replaced {
            md.set("replaced_leave_cause", c.as_str());
        }
        if let Some(cause) = banish_cause {
            md.set("cause", cause);
        }
        let mut ev = GameEvent::new(EventType::CardBanished, owner);
        ev.source_id = Some(eid);
        ev.metadata = md;
        self.emit(ev);
        let mut lm = dict! {
            "source" => snap,
            "definition" => Val::Card(def),
            "card_id" => def.card_id,
            "card_type" => entity.effective_card_type(),
            "base_cost" => entity.effective_base_cost(),
            "owner" => owner,
            "cause" => "banish",
        };
        if let Some(c) = replaced {
            lm.set("replaced_leave_cause", c.as_str());
        }
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = lm;
        self.emit(ev);
        // `banished` trigger: "when this card is banished from the field".
        let ops = rb().operations_for(def.card_id, Trigger::Banished).clone();
        let removed = matches!(&entity, BoardCard::Unit(u) if u.printed_abilities_removed);
        if !ops.is_empty() && !removed {
            self.queue_effects(def, Some(eid), ops, owner, "消失时", StartOpts::default())?;
        }
        Ok(())
    }

    pub(in crate::engine) fn execute_banish(&mut self, target_id: Option<i64>, _fid: u64) -> RuleResult {
        let eid = self.find_board_entity(target_id)?.entity_id();
        let owner = self.entity_owner(eid)?;
        self.banish_board_entity(eid, owner, None)?;
        Ok(())
    }
}
