use super::*;
use swb_core::{engine::Engine, search::eval::heuristic, state::*, types::EmptyDeckOutcome};

extern "C" {
    fn swb_masks(input: *const u64, n: usize, result: *mut u64, m: usize) -> u32;
    fn swb_evaluate(input: *const i64, n: usize, result: *mut f32, m: usize) -> u32;
}

// Serialize primitive board facts separately from the reference mask.
// Complex card-specific play and activation predicates still come from Rust.
fn position(env: &Env) -> [u64; 24] {
    let e = &env.core;
    let cp = e.current_player();
    let p = e.p(cp);
    let mut a = [0; 24];
    if e.terminated() || env.truncated {
        return a;
    }
    if let Some(req) = e.state.pending_choice() {
        if e.state.phase() == Phase::Mulligan {
            a[..3].copy_from_slice(&[3, p.hand.len() as u64, p.deck.len() as u64]);
        } else {
            a[..3].copy_from_slice(&[
                if req.choice_kind == ChoiceKind::Graveyard {
                    2
                } else {
                    1
                },
                req.options.len() as u64,
                env.graveyard_page as u64,
            ]);
        }
        return a;
    }
    a[..10].copy_from_slice(&[
        4,
        (cp != e.state.first_player()) as u64,
        p.turns_started as u64,
        p.evolution_points as u64,
        p.super_evolution_points as u64,
        p.evolved_this_turn as u64,
        p.super_evolved_this_turn as u64,
        p.extra_pp_available as u64,
        p.extra_pp_active_turn.is_some() as u64,
        p.extra_pp_uses as u64,
    ]);
    for (i, h) in p.hand.iter().enumerate() {
        if e.is_card_playable(cp, i) {
            a[10] |= 1 << i
        }
        let modes = h
            .definition
            .modes()
            .iter()
            .filter(|m| e.is_mode_playable(cp, i, Some(*m)))
            .count()
            + e.can_begin_fusion(cp, i) as usize;
        a[11] |= ((1 << modes.min(3)) - 1) << (3 * i);
    }
    for (i, b) in p.board.iter().enumerate() {
        let bit = 1 << i;
        match b {
            BoardCard::Amulet(x) => {
                if e.can_activate_amulet(x.entity_id, cp) {
                    a[12] |= bit
                }
            }
            BoardCard::Unit(u) => {
                a[13] |= bit;
                if u.evolved {
                    a[14] |= bit
                }
                if u.can_attack
                    && u.attacks_remaining > 0
                    && !reached_name_limit(&p.attackers_this_turn, u.definition)
                {
                    a[15] |= bit
                }
                if u.rush_only {
                    a[16] |= bit
                }
                for m in &u.attack_restrictions {
                    if m.restriction != AttackRestriction::CannotAttackUnits {
                        a[17] |= bit
                    }
                    if m.restriction != AttackRestriction::CannotAttackLeader {
                        a[18] |= bit
                    }
                }
                if e.unit_ignores_ward(u) {
                    a[19] |= bit
                }
            }
        }
    }
    for (i, b) in e.p(1 - cp).board.iter().enumerate() {
        if let BoardCard::Unit(u) = b {
            a[20] |= 1 << i;
            if u.has_guard() {
                a[21] |= 1 << i
            }
            if u.ambush_active {
                a[22] |= 1 << i
            }
            if u.has_intimidate() {
                a[23] |= 1 << i
            }
        }
    }
    a
}

fn side(e: &Engine, seat: i64) -> [i64; 21] {
    let p = e.p(seat);
    let mut a = [0; 21];
    let empty = if !p.deck.is_empty() {
        0
    } else if p.empty_deck_outcome == EmptyDeckOutcome::Victory {
        1
    } else {
        -1
    };
    a[..6].copy_from_slice(&[
        p.health,
        p.hand.len() as i64,
        p.evolution_points,
        p.super_evolution_points,
        empty,
        p.board.len() as i64,
    ]);
    for (i, b) in p.board.iter().enumerate() {
        let k = 6 + 3 * i;
        if let BoardCard::Unit(u) = b {
            let mut flags = (u.effective_rt() as i64) & !(16 | 64);
            if u.ambush_active {
                flags |= 16
            }
            if u.barrier_charges > 0 {
                flags |= 64
            }
            if u.attack_restrictions.iter().any(|r| {
                r.lifetime == ModifierLifetime::PERMANENT
                    && r.restriction != AttackRestriction::CannotAttackUnits
            }) {
                flags |= 1024
            }
            if e.unit_ignores_ward(u) {
                flags |= 2048
            }
            a[k..k + 3].copy_from_slice(&[u.attack, u.health, flags]);
        } else {
            a[k + 2] = 512
        }
    }
    a
}

pub fn check() {
    let mut cases = vec![];
    let mut facts = vec![];
    let mut expected = vec![];
    let mut values = vec![];
    let mut kinds = [0; 5];
    let mut events = 0;
    for i in 0..490 {
        let seed = 42_000_127 + i;
        let (a, b) = ((i % 7 + 1) as i64, ((i / 7) % 7 + 1) as i64);
        let mut r = Rng::new(seed ^ 0x09fd_0ba4);
        let mut env = Env::new(
            pool::deck(a, true, 3, &mut r),
            a,
            pool::deck(b, true, 3, &mut r),
            b,
            seed,
        );
        env.reset(seed).unwrap();
        loop {
            let mask = env.action_mask().unwrap();
            let mut words = [0u64; 2];
            for (j, &on) in mask.iter().enumerate() {
                if on {
                    words[j / 64] |= 1 << (j % 64)
                }
            }
            expected.push(words);
            let state = position(&env);
            kinds[state[0] as usize] += 1;
            cases.extend(state);
            let cp = env.core.current_player();
            facts.extend(side(&env.core, cp));
            facts.extend(side(&env.core, 1 - cp));
            values.push(heuristic(&env.core, cp, &Default::default()));
            if env.core.terminated() || env.truncated {
                break;
            }
            let count = mask.iter().filter(|&&v| v).count();
            let skip = usize::from(count > 1 && mask[0] && r.below(20) != 0);
            let index = skip + r.below(count - skip);
            let action = mask
                .iter()
                .enumerate()
                .filter(|(_, v)| **v)
                .nth(index)
                .unwrap()
                .0;
            env.step(action).unwrap();
        }
        events += env.core.events_emitted;
    }
    let mut actual = vec![0; expected.len() * 2];
    let mut scores = vec![0.0; values.len()];
    unsafe {
        checked(swb_masks(
            cases.as_ptr(),
            cases.len(),
            actual.as_mut_ptr(),
            actual.len(),
        ));
        checked(swb_evaluate(
            facts.as_ptr(),
            facts.len(),
            scores.as_mut_ptr(),
            scores.len(),
        ));
    }
    for (i, (row, want)) in actual.chunks_exact(2).zip(&expected).enumerate() {
        assert_eq!(row, want, "mask {i} {:?}", &cases[24 * i..24 * i + 24]);
        assert_eq!(
            scores[i].to_bits(),
            values[i].to_bits(),
            "score {i}: {} vs {} {:?}",
            scores[i],
            values[i],
            &facts[42 * i..42 * i + 42]
        );
    }
    println!(
        "matched masks and raw heuristic bits {} rows, {events} events, by phase {kinds:?}",
        expected.len()
    );
}
