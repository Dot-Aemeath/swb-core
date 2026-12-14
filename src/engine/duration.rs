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
            for &ds in durs {
                p.expire_leader_damage_modifiers(ds, pi);
            }
            for e in p.board.iter_mut() {
                if let BoardCard::Unit(u) = e {
                    for &ds in durs {
                        u.expire_keywords(ds, pi);
                        u.expire_stat_modifiers(ds, pi);
                        u.expire_attack_capacity(ds, pi);
                        u.expire_attack_restrictions(ds, pi);
                        u.expire_targeting_restrictions(ds, pi);
                    }
                }
            }
            for c in p.hand.iter_mut() {
                if let Some(source) = c.copy_source.as_mut().filter(|s| !s.candidate_runtime.is_empty()) {
                    std::sync::Arc::make_mut(source).expire_candidates(durs, pi);
                }
                for &ds in durs {
                    c.expire_cost_modifiers(ds, pi);
                    c.expire_stat_modifiers(ds, pi);
                    c.expire_keywords(ds, pi);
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
