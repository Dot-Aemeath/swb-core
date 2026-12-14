//! Decide once which forms a hand card offers. Command enumeration and
//! payment use the same checks, including mandatory Enhance and targets.
use super::*;
use crate::eval::{evaluate_conditions_without_target, Partial};
use crate::forms::{Mode, PlayedAs, PlayedForm};

#[derive(Clone, Copy, Debug)]
pub(super) struct PlayPlan {
    pub form: PlayedForm,
    pub hand_cost: i64,
}

impl PlayPlan {
    pub(super) fn payment(self) -> i64 {
        self.form.payment(self.hand_cost)
    }
}

/// Borrowed for one mask or command only. It must not outlive an action.
pub(super) struct PlayOptions<'a> {
    engine: &'a Engine,
    hand: &'a HandCard,
    selected: Option<Mode>,
    mana: i64,
    hand_cost: i64,
    full: bool,
}

impl Engine {
    pub fn selected_enhance_mode(&self, pi: i64, hand_index: usize) -> Option<Mode> {
        let card = self.p(pi).hand[hand_index].definition;
        if !card.flags.has_enhance
            || (card.is_follower && self.player_has_emblem_passive(pi, EmblemPassive::SuppressFollowerEnhance))
        {
            return None;
        }
        let modes = card.modes();
        let mut best: Option<Mode> = None;
        for m in modes {
            if !m.is_enhance() || m.cost > self.p(pi).mana || best.is_some_and(|prev| prev.cost >= m.cost) {
                continue;
            }
            // A tie keeps the first matching declaration.
            if self.mode_conditions(m) {
                best = Some(m);
            }
        }
        best
    }

    fn mode_conditions(&self, m: Mode) -> bool {
        m.conditions.is_empty()
            || evaluate_conditions_without_target(&m.conditions, &self.ectx(self.current_player())) == Partial::True
    }

    pub(super) fn play_options(&self, pi: i64, index: usize) -> Option<PlayOptions<'_>> {
        let player = self.p(pi);
        let hand = player.hand.get(index)?;
        if hand.cannot_be_played() || reached_name_limit(&player.cards_used_this_turn, hand.definition) {
            return None;
        }
        Some(PlayOptions {
            engine: self,
            hand,
            selected: self.selected_enhance_mode(pi, index),
            mana: player.mana,
            hand_cost: hand.current_cost(),
            full: player.board.len() >= self.cfg.max_board,
        })
    }

    pub fn is_mode_playable(&self, pi: i64, index: usize, mode: Option<Mode>) -> bool {
        self.play_options(pi, index).is_some_and(|options| options.quote(mode).is_some())
    }

    pub fn is_card_playable(&self, pi: i64, hand_index: usize) -> bool {
        self.is_mode_playable(pi, hand_index, None)
    }

    fn has_play_targets(&self, sid: i64, spell: bool, base: &[OpRef], additional: &[OpRef]) -> bool {
        let ops = base.iter().chain(additional);
        if ops.clone().any(|op| op.requires_target && !self.has_candidates(op, Some(sid))) {
            return false;
        }
        // 10763210 can enter like a follower. Only spells need a candidate
        // when all the operations consume targets.
        !spell
            || (base.is_empty() && additional.is_empty())
            || !ops.clone().all(|op| Self::operation_consumes_target(op))
            || ops.clone().any(|op| self.has_candidates(op, Some(sid)))
    }
}

impl PlayOptions<'_> {
    #[inline]
    pub(super) fn has_selected_enhance(&self) -> bool {
        self.selected.is_some()
    }

    pub(super) fn quote(&self, mode: Option<Mode>) -> Option<PlayPlan> {
        let card = self.hand.definition;
        let offered = match mode {
            None => self.selected.is_none(),
            Some(m) if m.is_enhance() => self.selected.is_some_and(|selected| std::ptr::eq(selected, m)),
            Some(m) => {
                self.mana < self.hand_cost
                    && m.cost <= self.mana
                    && card.modes().iter().any(|decl| std::ptr::eq(decl, m))
                    && self.engine.mode_conditions(m)
            }
        };
        if !offered {
            return None;
        }
        let form = PlayedForm { card, mode };
        let plan = PlayPlan { form, hand_cost: self.hand_cost };
        if plan.payment() > self.mana {
            return None;
        }
        let kind = form.played_as();
        if self.full && kind != PlayedAs::Spell {
            return None;
        }
        // 10412110 may Enhance even if its Fanfare cannot find a target.
        if kind == PlayedAs::Follower {
            return Some(plan);
        }
        let base: &[OpRef] = if mode.is_none_or(|m| m.is_enhance() && !m.replace_base_operations) {
            card.operations(Trigger::Play)
        } else {
            &[]
        };
        if mode.is_none() && base.is_empty() && !card.flags.burst && !(card.is_amulet && card.has_amulet_text()) {
            return None;
        }
        let additional: &[OpRef] = mode.map_or(&[][..], |m| &m.operations[..]);
        self.engine.has_play_targets(self.hand.entity_id, kind == PlayedAs::Spell, base, additional).then_some(plan)
    }
}
