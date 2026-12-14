//! Resolve the exact plan accepted by the mask. Payment precedes placement,
//! and each destination owns its ordering relative to the effect stack.
pub use super::frames::StartOpts;
use super::offers::PlayPlan;
use super::*;
use crate::dict;
use crate::forms::{PlayedAs, PlayedForm};
use crate::val::{ObjRef, Val};

mod amulet;
mod burst;
mod follower;
mod spell;
use burst::Burst;

/// Inputs fixed at payment. The removed hand card moves with the plan,
/// so there is no second look-up after public accounting changes its slot.
struct Play {
    plan: PlayPlan,
    hand: HandCard,
    origin: CardOrigin,
    source_origin: Option<CardOrigin>,
    burst: Burst,
    suppress_fanfare: bool,
    auto_evolve: bool,
}

impl Engine {
    pub(super) fn perform_play_card(&mut self, hand_index: i64, mode_id: &str) -> RuleResult {
        let cp = self.current_player();
        let i = hand_index as usize;
        let Some(hand) = self.p(cp).hand.get(i) else { return reject("Hand index is out of range") };
        let card = hand.definition;
        let Some(form) = PlayedForm::resolve(card, mode_id) else {
            if card.modes().is_empty() {
                return reject(format!("Card {} has no play modes; cannot use mode {:?}", card.card_id, mode_id));
            }
            return reject(format!("Unknown play mode {:?} for card {}", mode_id, card.card_id));
        };
        let Some(plan) = self.play_options(cp, i).and_then(|o| o.quote(form.mode)) else {
            return reject(format!("Play mode {:?} is not currently playable", form.mode_id()));
        };
        let destination = form.played_as();
        let follower = destination == PlayedAs::Follower;
        let suppress_fanfare = follower && self.player_has_emblem_passive(cp, EmblemPassive::SuppressFollowerFanfare);
        let auto_evolve = follower && self.player_has_emblem_passive(cp, EmblemPassive::AutoEvolvePlayedFollowers);
        let burst = if card.flags.burst && !suppress_fanfare && !form.is_alternate() {
            Burst::active(card, hand.union_burst_gauge(self.p(cp).turns_started))
        } else {
            Burst::default()
        };
        let source_origin = hand.source_origin;
        let paid = plan.payment();
        // Only normal play reveals a hand price. A mode has its own price.
        let origin = self.record_visible_hand_exit(cp, i, form.mode.is_none().then_some(paid));
        let p = self.pm(cp);
        p.cards_used_this_turn.push(card);
        let hand = p.hand.remove(i);
        self.commit_extra_pp_for_cost(cp, paid);
        self.pm(cp).mana -= paid;
        self.record_combo(cp, 1, Some(card.card_id), Some(hand.entity_id), "play");
        let play = Play { plan, hand, origin, source_origin, burst, suppress_fanfare, auto_evolve };
        match destination {
            PlayedAs::Follower => self.play_follower(play)?,
            PlayedAs::Amulet => self.play_amulet(play)?,
            PlayedAs::Spell => self.play_spell(play)?,
        }
        Ok(())
    }

    /// Preserve the observable event schema. Alternate modes record their
    /// own base cost and the original definition's current price in hand.
    fn capture_play(&mut self, plan: PlayPlan, eid: i64, source: Val) -> GameEvent {
        let form = plan.form;
        let card = form.card;
        let mut ev = GameEvent::new(EventType::CardPlayed, self.current_player());
        ev.source_id = Some(eid);
        let mut data = Vec::with_capacity(7);
        match form.played_as() {
            PlayedAs::Follower => {
                data.push(("source", source));
                data.push(("mode_id", Val::Str(form.mode_id())));
                data.push(("card_id", Val::Int(card.card_id)));
                data.push(("entity_id", Val::Int(eid)));
            }
            kind => {
                data.push(("card_id", Val::Int(card.card_id)));
                data.push((if kind == PlayedAs::Spell { "card" } else { "source" }, source));
                if form.is_alternate() {
                    if kind == PlayedAs::Spell {
                        data.push(("card_type", Val::from("法术")));
                    }
                    data.push(("mode_id", Val::Str(form.mode_id())));
                }
            }
        }
        data.push(("base_cost", Val::Int(form.base_cost())));
        data.push(("source_cost", Val::Int(plan.hand_cost)));
        data.push(("cost_changed", Val::Bool(plan.hand_cost != card.cost)));
        if form.played_as() != PlayedAs::Follower && form.kind() == Some(PlayModeKind::Enhance) {
            data.push(("mode_id", Val::Str(form.mode_id())));
        }
        ev.metadata = Dict(data);
        self.capture_event(ev)
    }
}

impl Play {
    fn resolved_ops(&self, base: Ops) -> Ops {
        let mode = self.plan.form.mode;
        let extra = mode.map_or_else(empty_ops, |m| m.operations.clone());
        let base =
            if self.burst.replaces_base || mode.is_some_and(|m| m.replace_base_operations) { empty_ops() } else { base };
        // The common one-part case shares the immutable rule operations.
        let parts = [&base, &self.burst.operations, &extra];
        let mut active = parts.iter().copied().filter(|ops| !ops.is_empty());
        let Some(first) = active.next() else { return empty_ops() };
        if active.next().is_none() {
            return first.clone();
        }
        let mut ops = Vec::with_capacity(base.len() + self.burst.operations.len() + extra.len());
        for part in parts {
            ops.extend(part.iter().cloned());
        }
        Ops::from(ops)
    }

    fn entry_label(&self, spell: bool) -> &'static str {
        match (spell, !self.burst.operations.is_empty(), self.plan.form.mode.is_some()) {
            (true, true, true) => "法术/奥义/强化",
            (true, true, false) => "法术/奥义",
            (true, false, true) => "法术/强化",
            (true, false, false) => "法术",
            (false, true, true) => "入场曲/奥义/强化",
            (false, true, false) => "入场曲/奥义",
            (false, false, true) => "入场曲/强化",
            (false, false, false) => "入场曲",
        }
    }
}
