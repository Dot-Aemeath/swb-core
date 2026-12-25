use super::*;
use swb_core::search::plan::{find_lethal, Stats};

extern "C" {
    fn swb_lethal(row: *const u64, n: usize, budget: u64, result: *mut u64, m: usize) -> u32;
}

fn public_row(env: &Env) -> [u64; 87] {
    let e = &env.core;
    let cp = e.current_player();
    let p = e.p(cp);
    let d = e.p(1 - cp);
    let mut row = [0; 87];
    row[86] = p.max_mana as u64;
    row[75] = p.cards_played_this_turn as u64;
    row[76] = (!p.extra_pp_pending && p.extra_pp_active_turn == Some(e.turn())) as u64
        | (((p.follower_leader_attacks_last_turn > 0) as u64) << 1);
    row[74] = p.deck.len() as u64;
    row[..13].copy_from_slice(&[
        (cp != e.state.first_player()) as u64,
        p.turns_started as u64,
        p.mana as u64,
        p.evolution_points as u64,
        p.super_evolution_points as u64,
        p.evolved_this_turn as u64,
        p.extra_pp_available as u64,
        p.extra_pp_pending as u64,
        p.extra_pp_uses as u64,
        p.health as u64,
        d.health as u64,
        d.deck.len() as u64,
        p.hand.len() as u64,
    ]);
    for (i, h) in p.hand.iter().enumerate() {
        row[13 + i] = h.definition.card_id as u64;
        row[77+i] = h.spellboost_count as u64;
    }
    for (seat, player) in [p, d].iter().enumerate() {
        row[22 + seat] = player.board.len() as u64;
        for (i, b) in player.board.iter().enumerate() {
            let u = b.as_unit().unwrap();
            let k = 24 + 25 * seat + 5 * i;
            let mut kw = u.effective_rt() as u64;
            if !u.ambush_active {
                kw &= !16
            }
            if u.barrier_charges == 0 {
                kw &= !64
            }
            let mut ban_units = false;
            let mut ban_leader = false;
            for r in &u.attack_restrictions {
                if r.restriction != swb_core::state::AttackRestriction::CannotAttackLeader {
                    ban_units = true;
                }
                if r.restriction != swb_core::state::AttackRestriction::CannotAttackUnits {
                    ban_leader = true;
                }
            }
            let flags = u.can_attack as u64
                | ((u.rush_only as u64) << 1)
                | (((u.attacks_remaining == 0) as u64) << 2)
                | ((u.evolved as u64) << 3)
                | ((u.super_evolved as u64) << 4)
                | ((u.barrier_charges.saturating_sub(1).max(0) as u64) << 5)
                | ((u.attacks_remaining.saturating_sub(1).max(0) as u64) << 13)
                | (((u.attacks_per_turn() - 1) as u64) << 15)
                | ((ban_units as u64) << 17)
                | ((ban_leader as u64) << 18)
                | ((u.printed_abilities_removed as u64) << 19);
            row[k..k + 5].copy_from_slice(&[
                u.definition.card_id as u64,
                u.attack as u64,
                u.health as u64,
                kw,
                flags,
            ]);
        }
    }
    row
}

pub fn check(env: &mut Env, scripted: bool) {
    let mut count = 0;
    let mut wins = 0;
    let mut limited = 0;
    let mut mismatches = 0;
    const BUDGET: usize = 512;
    for seed in 20000..20128 {
        let mut rng = Rng::new(seed ^ 0x09fd0ba4);
        env.reset(seed).unwrap();
        for _ in 0..2 {
            env.step(45 + rng.below(16)).unwrap();
        }
        while !env.core.terminated() {
            let mask = env.action_mask().unwrap();
            let n = mask.iter().filter(|&&x| x).count();
            // The compact public root has no stack. Paused roots are exercised
            // by the stateful world-search and replay checks instead.
            let compact_ok = (0..2).all(|s| {
                let p = env.core.p(s);
                p.board.iter().all(|b| b.as_unit().is_some_and(|u| !u.ignores_ward))
                    && p.emblems.is_empty()
                    && p.faiths.is_empty()
                    && p.leader_barrier_charges == 0
                    && p.leader_damage_modifiers.is_empty()
            }) && env.core.p(env.core.current_player()).hand.iter().all(|h| {
                ((h.evolutions_while_in_hand == 0 && h.union_burst_gauge_bonus == 0)
                    || swb_core::bundle::bundle().union_bursts_for(h.card_id()).is_empty())
                    && h.cost_modifiers.is_empty()
                    && h.stat_modifiers.is_empty()
                    && h.permanent_keywords == 0
                    && h.temporary_keywords.is_empty()
            });
            if compact_ok && env.core.state.pending_choice().is_none() && env.core.turn() >= 10 && n >= 2 && rng.below(5) == 0 {
                let row = public_row(env);
                let mut result = [0; 34];
                unsafe {
                    checked(swb_lethal(
                        row.as_ptr(),
                        row.len(),
                        BUDGET as u64,
                        result.as_mut_ptr(),
                        result.len(),
                    ))
                }
                let me = env.core.current_player();
                let mut stats = Stats::default();
                // For scripted positions a perfect-information reference could search
                // through unseen draws. Only replay the public witness in that case.
                let rust = if scripted {
                    None
                } else {
                    find_lethal(env, me, BUDGET, Some(&Default::default()), &mut stats)
                };
                assert_eq!(stats.errors, 0);
                count += 1;
                if result[0] > 0 {
                    let mut replay = env.clone();
                    for &a in &result[2..2 + result[0] as usize] {
                        assert_eq!(replay.decision_player(), me);
                        replay.step(a as usize).unwrap_or_else(|err|panic!("{err:?} seed={seed} step={a} line={result:?} row={row:?}"));
                    }
                    assert_eq!(
                        replay.core.state.winner(),
                        Some(me),
                        "seed={seed} me={me} line={:?} opp_hp={} barrier={} dmg_mods={:?} hand={:?}",
                        &result[..2 + result[0] as usize],
                        replay.core.p(1 - me).health,
                        env.core.p(1 - me).leader_barrier_charges,
                        env.core.p(1 - me).leader_damage_modifiers.len(),
                        env.core.p(me).hand.iter().map(|h| (h.card_id(), h.current_cost(), h.definition.cost, h.stat_modifiers.len())).collect::<Vec<_>>()
                    );
                    wins += 1;
                }
                if scripted {
                    limited += usize::from(result[1] == BUDGET as u64);
                } else if result[1] == BUDGET as u64 || stats.lethal_nodes == BUDGET as u64 {
                    limited += 1;
                    mismatches += usize::from(rust.is_some() != (result[0] > 0));
                    if rust.is_some() != (result[0] > 0) {
                        let mut retry = Stats::default();
                        let more =
                            find_lethal(env, me, 8192, Some(&Default::default()), &mut retry);
                        assert_eq!(retry.errors, 0);
                        assert_eq!(more.is_some(), result[0] > 0, "unresolved seed={seed}");
                        println!("limited seed={seed} rust={rust:?} blood={:?} rust_retry={more:?} retry_nodes={}",&result[..2+result[0] as usize],retry.lethal_nodes);
                    }
                } else {
                    assert_eq!(rust.is_some(), result[0] > 0, "seed {seed} {row:?}");
                }
            }
            let skip = usize::from(n > 1 && rng.below(20) != 0);
            let j = skip + rng.below(n - skip);
            let a = mask
                .iter()
                .enumerate()
                .filter(|(_, v)| **v)
                .nth(j)
                .unwrap()
                .0;
            env.step(a).unwrap();
        }
    }
    assert!(wins > 0 || (scripted && count == 0), "scripted={scripted} count={count} wins={wins}");
    if scripted {
        println!(
            "public search tested {count}, replayed {wins} Blood wins, {limited} budget-limited"
        );
        return;
    }
    println!("lethal tested {count}, replayed {wins} Blood wins, {limited} budget-limited, {mismatches} limited disagreements");
}
