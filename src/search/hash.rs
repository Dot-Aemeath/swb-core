//! Cheap transposition key over the strategically relevant state. Used only
//! to merge permutations inside one turn search (attack orders etc.).

use std::hash::{Hash, Hasher};

use crate::env::Env;
use crate::state::*;

struct Fx(u64);

impl Hasher for Fx {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    #[inline]
    fn write_u64(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn write_i64(&mut self, x: i64) {
        self.write_u64(x as u64)
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

pub fn state_key(env: &Env) -> u64 {
    key(env, None)
}

/// Key over what `viewer` can see: the other player's unrevealed hand only
/// by size. Equal for the real state and any determinization of it.
pub fn public_key(env: &Env, viewer: i64) -> u64 {
    key(env, Some(viewer))
}

fn key(env: &Env, viewer: Option<i64>) -> u64 {
    let st = &env.core.state;
    let mut h = Fx(0xcbf2_9ce4_8422_2325);
    st.turn.hash(&mut h);
    st.active_player.hash(&mut h);
    st.winner.hash(&mut h);
    (st.phase as u8).hash(&mut h);
    match &st.pending_choice {
        None => 0u64.hash(&mut h),
        Some(r) => {
            r.request_id.hash(&mut h);
            r.options.len().hash(&mut h);
            r.selected_options.len().hash(&mut h);
        }
    }
    env.graveyard_page.hash(&mut h);
    for (pi, p) in st.players.iter().enumerate() {
        let hidden_hand = viewer.map_or(false, |v| v != pi as i64);
        p.health.hash(&mut h);
        p.mana.hash(&mut h);
        p.max_mana.hash(&mut h);
        p.evolution_points.hash(&mut h);
        p.super_evolution_points.hash(&mut h);
        p.evolved_this_turn.hash(&mut h);
        p.super_evolved_this_turn.hash(&mut h);
        p.extra_pp_available.hash(&mut h);
        p.extra_pp_pending.hash(&mut h);
        p.shadows.hash(&mut h);
        p.cooperation.hash(&mut h);
        p.cards_played_this_turn.hash(&mut h);
        p.leader_barrier_charges.hash(&mut h);
        p.deck.len().hash(&mut h);
        p.graveyard.len().hash(&mut h);
        p.banished.len().hash(&mut h);
        p.emblems.len().hash(&mut h);
        p.hand.len().hash(&mut h);
        for c in &p.hand {
            if hidden_hand && !c.public_known {
                continue;
            }
            c.definition.card_id.hash(&mut h);
            c.current_cost().hash(&mut h);
        }
        p.board.len().hash(&mut h);
        for b in &p.board {
            match b {
                BoardCard::Unit(u) => {
                    1u8.hash(&mut h);
                    u.definition.card_id.hash(&mut h);
                    u.attack.hash(&mut h);
                    u.health.hash(&mut h);
                    u.max_health.hash(&mut h);
                    u.can_attack.hash(&mut h);
                    u.attacks_remaining.hash(&mut h);
                    u.evolved.hash(&mut h);
                    u.super_evolved.hash(&mut h);
                    u.effective_rt().hash(&mut h);
                    u.barrier_charges.hash(&mut h);
                    u.ambush_active.hash(&mut h);
                    u.rush_only.hash(&mut h);
                }
                BoardCard::Amulet(a) => {
                    2u8.hash(&mut h);
                    a.definition.card_id.hash(&mut h);
                    a.countdown.hash(&mut h);
                    a.activated_turn.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}
