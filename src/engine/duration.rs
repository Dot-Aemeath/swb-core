//! Compute the player boundary that releases a temporary modifier.
use super::*;

/// Concrete duration tags that expire together at the requested boundary.
pub fn expire_duration_values(d: ModifierDuration) -> &'static [ModifierDuration] {
    use ModifierDuration::*;
    match d {
        ModifierDuration::UntilEndOfTurn => &[UntilEndOfTurn, UntilEndOfControllerTurn, UntilEndOfOpponentTurn],
        ModifierDuration::UntilStartOfNextTurn => &[UntilStartOfNextTurn, UntilStartOfControllerNextTurn],
        ModifierDuration::Permanent => &[Permanent],
        ModifierDuration::UntilEndOfControllerTurn => &[UntilEndOfControllerTurn],
        ModifierDuration::UntilEndOfOpponentTurn => &[UntilEndOfOpponentTurn],
        ModifierDuration::UntilStartOfControllerNextTurn => &[UntilStartOfControllerNextTurn],
        ModifierDuration::WhileSourceInPlay => &[WhileSourceInPlay],
    }
}

impl Engine {
    pub fn expire_modifiers(&mut self, d: ModifierDuration, pi: i64) {
        let durs = expire_duration_values(d);
        for p in self.state.players.iter_mut() {
            if !p.leader_damage_modifiers.is_empty() {
                p.leader_damage_modifiers.retain(|m| !m.lifetime.expires_in(durs, pi));
            }
            for e in p.board.iter_mut() {
                if let BoardCard::Unit(u) = e {
                    if !u.temporary_keywords.is_empty()
                        || !u.temporary_keyword_removals.is_empty()
                        || u.restore_removed_keywords != 0
                    {
                        u.expire_keywords_in(durs, pi);
                    } else if u.summoned_this_turn || u.barrier_charges > 0 || u.ambush_active {
                        u.synchronize_keyword_state();
                    }
                    if !u.stat_modifiers.is_empty() {
                        u.expire_stat_modifiers_in(durs, pi);
                    }
                    if !u.attack_capacity_modifiers.is_empty() {
                        u.expire_attack_capacity_in(durs, pi);
                    }
                    if !u.attack_restrictions.is_empty() {
                        u.attack_restrictions.retain(|r| !r.lifetime.expires_in(durs, pi));
                    }
                    if !u.targeting_restrictions.is_empty() {
                        u.targeting_restrictions.retain(|r| !r.lifetime.expires_in(durs, pi));
                    }
                }
            }
            for c in p.hand.iter_mut() {
                if let Some(source) = c.copy_source.as_mut().filter(|s| !s.candidate_runtime.is_empty()) {
                    std::sync::Arc::make_mut(source).expire_candidates(durs, pi);
                }
                if !c.cost_modifiers.is_empty() {
                    c.cost_modifiers.retain(|m| !m.lifetime.expires_in(durs, pi));
                }
                if !c.stat_modifiers.is_empty() {
                    c.stat_modifiers.retain(|m| !m.lifetime.expires_in(durs, pi));
                }
                if !c.temporary_keywords.is_empty()
                    || !c.temporary_keyword_removals.is_empty()
                    || c.restore_removed_keywords != 0
                {
                    c.expire_keywords_in(durs, pi);
                }
            }
            // Returning a hand card to the deck preserves its modifiers,
            // including their original expiration boundary.
            if !p.deck.iter().any(|e| e.mods.is_some()) {
                continue;
            }
            for entry in &mut p.deck {
                if let Some(m) = &mut entry.mods {
                    m.cost_modifiers.retain(|x| !x.lifetime.expires_in(durs, pi));
                    m.stat_modifiers.retain(|x| !x.lifetime.expires_in(durs, pi));
                    if m.cost_modifiers.is_empty() && m.stat_modifiers.is_empty() && m.spellboost_count == 0 {
                        entry.mods = None;
                    }
                }
            }
        }
    }
}
