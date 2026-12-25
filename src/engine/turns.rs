//! Turn clock. Immediate execution and resumption use the same driver.
//! A step owns exactly the data its successor needs. No input command or
//! effect handler may advance the turn outside this loop.
mod ending;
mod invocation;
mod opening;
mod snapshot;

use super::*;
use crate::dict;
use crate::eval::{evaluate_conditions_without_target, Partial};
use crate::val::{ObjRef, Val};
use ending::End;
use opening::Start;

#[derive(Clone)]
pub(super) struct Turn {
    owner: i64,
    window: Window,
}

#[derive(Clone)]
enum Window {
    End(End),
    Start(Start),
}

impl Turn {
    pub(super) fn owner(&self) -> i64 {
        self.owner
    }

    pub(super) fn action(&self) -> &'static str {
        match self.window {
            Window::End(_) => "turn_end",
            Window::Start(_) => "turn_start",
        }
    }
}

/// A source can already have left play by the time this ability runs.
#[derive(Clone)]
struct Frozen {
    card: Card,
    entity: i64,
    owner: i64,
    ops: Ops,
    source: SourceStateSnapshot,
}

impl Frozen {
    fn run(self, e: &mut Engine, label: &'static str) -> RuleResult {
        let opts = StartOpts { source_snapshot: Some(self.source), ..Default::default() };
        e.start_effects(self.card, Some(self.entity), self.ops, self.owner, label, opts)?;
        Ok(())
    }
}

impl Engine {
    pub(super) fn perform_end_turn(&mut self) -> RuleResult {
        debug_assert_eq!(self.state.phase(), Phase::Main);
        self.run_turn(Turn { owner: self.current_player(), window: Window::End(End::Begin) })?;
        Ok(())
    }

    pub(super) fn perform_start_turn(&mut self, owner: i64) -> RuleResult {
        if self.state.phase() != Phase::Main || owner != self.current_player() {
            return reject("the opening player must own the current turn");
        }
        self.run_turn(Turn { owner, window: Window::Start(Start::Begin) })?;
        Ok(())
    }

    pub(super) fn run_turn(&mut self, mut frame: Turn) -> RuleResult {
        loop {
            // Choices may end the game, even *after* expiry. Check this
            // before looking at the next instruction, including handoff.
            if self.terminated() {
                self.abort_last_words_deferral();
                return Ok(());
            }
            if self.state.pending_choice().is_some() {
                self.pause_action(Continuation::Turn(Box::new(frame)))?;
                return Ok(());
            }
            if frame.owner != self.current_player() {
                return Err(EngineError::invariant("turn continuation belongs to the other player"));
            }
            frame.window = match frame.window {
                Window::End(phase) => match self.advance_end(frame.owner, phase)? {
                    Some(next) => Window::End(next),
                    None => {
                        self.finish_end_turn_switch(frame.owner)?;
                        frame.owner = self.current_player();
                        Window::Start(Start::Begin)
                    }
                },
                Window::Start(phase) => match self.advance_start(frame.owner, phase)? {
                    Some(next) => Window::Start(next),
                    None => return Ok(()),
                },
            };
        }
    }

    pub(in crate::engine) fn source_snapshot_from_board_card(e: &BoardCard, owner: i64) -> SourceStateSnapshot {
        let d = e.definition();
        let u = e.as_unit();
        SourceStateSnapshot {
            entity_id: e.entity_id(),
            controller: owner,
            card_id: d.card_id,
            card_type: d.card_type.clone(),
            attack: u.map(|u| u.attack),
            health: u.map(|u| u.health),
            evolved: u.is_some_and(|u| u.evolved),
            super_evolved: u.is_some_and(|u| u.super_evolved),
            effective_keywords: u.map_or_else(Vec::new, |u| u.effective_keywords().into_iter().map(Str::from).collect()),
        }
    }

    fn freeze_timing_operations(&self, ops: &[OpRef], controller: i64, sid: i64, snap: &SourceStateSnapshot) -> Ops {
        let mut c = self.ectx(controller);
        c.source_entity_id = Some(sid);
        c.source_card_id = Some(snap.card_id);
        c.source_snapshot = Some(snap);
        let mut out: Vec<OpRef> = vec![];
        for op in ops {
            if op.conditions.is_empty() || super::effects::is_meta(op.kind) {
                out.push(op.clone());
                continue;
            }
            match evaluate_conditions_without_target(&op.conditions, &c) {
                Partial::False => continue,
                Partial::True => {
                    let mut o = (**op).clone();
                    o.conditions = vec![];
                    out.push(OpRef::new(o));
                }
                Partial::DependsOnTarget => out.push(op.clone()),
            }
        }
        Ops::from(out)
    }

    fn finish_end_turn_switch(&mut self, pi: i64) -> RuleResult {
        // Enforce in optimized builds as well. A delayed trigger must never
        // observe next turn's protection, counters or resources.
        if self.current_player() != pi
            || self.terminated()
            || self.state.pending_choice().is_some()
            || self.pending_work().is_some()
        {
            return Err(EngineError::invariant(format!(
                "invalid turn handoff at turn {}, ending player {}, active {}, queued {}, frames {}, paused {}, unfinished {:?}",
                self.turn(),
                pi,
                self.current_player(),
                self.state.event_queue.len(),
                self.state.effect_stack.len(),
                self.suspended_event_count(), self.pending_work()
            )));
        }
        let p = self.pm(pi);
        p.cards_played_this_turn = 0;
        p.follower_attacks_this_turn = 0;
        p.cards_used_this_turn.clear();
        p.attackers_this_turn.clear();
        p.amulets_activated_this_turn.clear();
        p.follower_leader_attacks_last_turn = p.follower_leader_attacks_this_turn;
        p.follower_leader_attacks_this_turn = 0;
        p.mana = p.mana.min(p.max_mana);
        p.extra_pp_active_turn = None;
        self.state.players[0].leader_damaged_this_turn = false;
        self.state.players[1].leader_damaged_this_turn = false;
        self.state.advance_turn(pi)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::load_bundle;

    #[test]
    fn handoff_refuses_to_change_the_context_of_a_queued_event() {
        let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let filler = b.card(10002120).unwrap();
        for owner in [0, 1] {
            let cfg = GameConfig { starting_player: Some(owner), enable_mulligan: false, ..GameConfig::official() };
            let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
            e.reset(Some(41)).unwrap();
            e.pm(owner).cards_played_this_turn = 3;
            e.emit(GameEvent::new(EventType::TurnEnded, owner));
            let turn = e.turn();
            let err = e.finish_end_turn_switch(owner).unwrap_err();
            assert!(matches!(*err, EngineError::Internal(_)));
            assert_eq!(e.current_player(), owner);
            assert_eq!(e.turn(), turn);
            assert_eq!(e.p(owner).cards_played_this_turn, 3);
            assert_eq!(e.state.event_queue.len(), 1);
            e.settle().unwrap();
            e.finish_end_turn_switch(owner).unwrap();
            assert_eq!(e.current_player(), 1 - owner);
            assert_eq!(e.turn(), turn + 1);
        }
    }
}
