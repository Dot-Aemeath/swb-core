//! A suspended command is one value, consumed exactly once. The old
//! string labels exist only for inspection and replay compatibility.
use super::turns::Turn;
use super::*;
use crate::dict;
use crate::val::{ObjRef, Val};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttackPhase {
    Declared,
    Combat,
}
impl AttackPhase {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Declared => "declared",
            Self::Combat => "combat",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct AttackFrame {
    pub attacker: ObjRef,
    pub target: Option<ObjRef>,
    pub phase: AttackPhase,
}

#[derive(Clone)]
pub(super) enum Continuation {
    Turn(Box<Turn>),
    Attack(AttackFrame),
    Evolved { unit_id: i64, super_evolved: bool },
}

impl Engine {
    pub(super) fn pause_action(&mut self, action: Continuation) -> RuleResult {
        if self.state.pending_choice().is_none() || self.resolution.continuation.is_some() {
            return Err(EngineError::invariant("suspension requires one choice and no previous continuation"));
        }
        self.resolution.continuation = Some(action);
        Ok(())
    }

    pub(in crate::engine) fn resume_suspended_action(&mut self) -> RuleResult {
        while self.state.pending_choice().is_none() {
            let Some(action) = self.resolution.continuation.take() else { break };
            if self.terminated() {
                if matches!(action, Continuation::Turn(_)) {
                    self.abort_last_words_deferral();
                }
                break;
            }
            match action {
                Continuation::Attack(attack) => self.continue_attack(attack.attacker, attack.target, attack.phase)?,
                Continuation::Evolved { .. } => {}
                Continuation::Turn(turn) => self.run_turn(*turn)?,
            }
            self.settle()?;
        }
        Ok(())
    }

    pub(crate) fn suspended_attack(&self) -> Option<&AttackFrame> {
        match &self.resolution.continuation {
            Some(Continuation::Attack(frame)) => Some(frame),
            _ => None,
        }
    }

    /// A diagnostic label; never used to decide which operation runs next.
    pub fn suspended_action(&self) -> Option<&'static str> {
        Some(match self.resolution.continuation.as_ref()? {
            Continuation::Turn(t) => t.action(),
            Continuation::Attack(_) => "attack",
            Continuation::Evolved { super_evolved: true, .. } => "super_evolve",
            Continuation::Evolved { super_evolved: false, .. } => "evolve",
        })
    }

    pub fn suspended_phase(&self) -> Option<&'static str> {
        match self.resolution.continuation.as_ref()? {
            Continuation::Turn(t) => Some(t.label()),
            Continuation::Attack(frame) => Some(frame.phase.label()),
            Continuation::Evolved { .. } => None,
        }
    }

    pub fn suspended_event_count(&self) -> usize {
        self.resolution.suspended_event_stack.len()
    }

    pub(crate) fn action_snapshot(&self) -> Option<Dict> {
        Some(match self.resolution.continuation.as_ref()? {
            Continuation::Turn(t) => t.snapshot(),
            Continuation::Attack(a) => dict! {
                "attacker"=>Val::Board(a.attacker),
                "target"=>a.target.map_or(Val::None,Val::Board),
                "phase"=>a.phase.label(),
            },
            Continuation::Evolved { unit_id, .. } => dict! {"unit_id"=>*unit_id},
        })
    }

    pub(super) fn visit_continuation_refs(&self, mut visit: impl FnMut(&Val)) {
        match &self.resolution.continuation {
            Some(Continuation::Attack(a)) => {
                visit(&Val::Board(a.attacker));
                if let Some(t) = a.target {
                    visit(&Val::Board(t));
                }
            }
            // Turn snapshots and evolution ids never retain live objects.
            Some(Continuation::Turn(_) | Continuation::Evolved { .. }) | None => {}
        }
        for suspended in &self.resolution.suspended_event_stack {
            suspended.visit_refs(&mut visit);
        }
    }
}
