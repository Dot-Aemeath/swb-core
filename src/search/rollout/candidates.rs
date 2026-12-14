//! Candidate generation includes verified wins, action ordering choices,
//! paid evolutions and explicit mode alternatives. All prefixes share
//! the public information of the same prepared root.
use super::*;
use sequencing::play_risks_attacks;

/// Penalize a spent card only if no other usable state was gained. In
/// particular a lower opposing HP cap matters even when HP stayed put.
/// Forest and Abyss can intentionally build combo or shadow counters.
fn vacuous_in_all(worlds: &mut [Env], a: u16) -> Result<bool, String> {
    let Some(slot) = play_hand_slot(a) else { return Ok(false) };
    for env in worlds {
        let p = env.core.p(0);
        if matches!(p.class_id, 1 | 5) || slot >= p.hand.len() {
            return Ok(false);
        }
        let sim = sequencing::branch(env, a)?;
        if !is_vacuous_play(env, &sim, slot) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_vacuous_play(env: &Env, sim: &Env, slot: usize) -> bool {
    let bp0 = env.core.p(0);
    if sim.core.terminated() || sim.truncated || sim.decision_player() != 0 || sim.core.state.pending_choice().is_some() {
        return false;
    }
    let sp0 = sim.core.p(0);
    let bp1 = env.core.p(1);
    let sp1 = sim.core.p(1);
    if sp0.hand.len() + 1 != bp0.hand.len()
        || sp0.deck != bp0.deck
        || sp0.mana > bp0.mana
        || sp1.hand.len() != bp1.hand.len()
        || sp1.deck.len() != bp1.deck.len()
    {
        return false;
    }
    for (before, after) in [(bp0, sp0), (bp1, sp1)] {
        if before.health != after.health
            || before.max_health != after.max_health
            || before.max_mana != after.max_mana
            || before.evolution_points != after.evolution_points
            || before.super_evolution_points != after.super_evolution_points
            || before.board != after.board
            || before.leader_barrier_charges != after.leader_barrier_charges
            || before.leader_damage_modifiers != after.leader_damage_modifiers
            || before.cooperation != after.cooperation
            || !before
                .emblems
                .iter()
                .map(|e| (e.entity_id, e.countdown, &e.activation_counts, &e.once_per_turn_used))
                .eq(after.emblems.iter().map(|e| (e.entity_id, e.countdown, &e.activation_counts, &e.once_per_turn_used)))
            || !before
                .faiths
                .iter()
                .map(|f| (f.entity_id, f.value, f.granted_abilities.len(), f.mode_selection_bonus))
                .eq(after.faiths.iter().map(|f| (f.entity_id, f.value, f.granted_abilities.len(), f.mode_selection_bonus)))
        {
            return false;
        }
    }
    for (i, after) in sp0.hand.iter().enumerate() {
        let before = &bp0.hand[i + usize::from(i >= slot)];
        if before != after {
            return false;
        }
    }
    true
}

/// All legal face-attack actions at root, sorted by attacker's attack descending.
pub(super) fn select(mut p: Root, lg: &[f32], cfg: &M1Cfg) -> Result<Decision, String> {
    let n_worlds = p.worlds.len();
    if p.acts.is_empty() {
        return Ok(Decision::Complete(M1Result {
            action: 0,
            candidates: vec![],
            lethal_worlds: 0,
            worlds: 0,
            skipped: true,
            rollout_steps: 0,
            gpu_rows: 0,
        }));
    }
    if p.acts.len() == 1 {
        return Ok(Decision::Complete(M1Result {
            action: p.acts[0],
            candidates: vec![(p.acts[0], 0.0, 0.0, 0.0)],
            lethal_worlds: 0,
            worlds: 0,
            skipped: true,
            rollout_steps: 0,
            gpu_rows: 0,
        }));
    }
    if let Some(best_a) = p.shared_win {
        let mut candidates = vec![(best_a, 1.0, 1.0, 0.0)];
        for &(action, n) in &p.support {
            if n == n_worlds && !candidates.iter().any(|c| c.0 == action) {
                candidates.push((action, 1.0, 1.0, 0.0));
            }
        }
        return Ok(Decision::Complete(M1Result {
            action: best_a,
            candidates,
            lethal_worlds: n_worlds,
            worlds: n_worlds,
            skipped: true,
            rollout_steps: 0,
            gpu_rows: 0,
        }));
    }

    let ranked = masked_log_softmax(lg, &p.acts);
    let top1_a = ranked[0].0;
    let top1_lp = ranked[0].1;
    let top1_p = ranked[0].2;

    // Never allow skip_prob to bypass Evo/Super-Evo, self-board-wipe with ready face attackers,
    // root ChoiceKind::Mode decisions, or vacuous zero-gain card burns!
    let top1_is_evo = paid_evolution(&p.worlds[0], 0, top1_a);
    let top1_is_wipe_with_face =
        !p.face_acts.is_empty() && !p.worlds.is_empty() && play_risks_attacks(&mut p.worlds[0], top1_a);
    let root_is_mode = !p.worlds.is_empty()
        && matches!(
            p.worlds[0].core.state.pending_choice(),
            Some(r) if r.choice_kind == ChoiceKind::Mode && r.player_index == 0
        );
    let top1_is_vacuous = vacuous_in_all(&mut p.worlds, top1_a)?;
    let combos = if cfg.combo_prefixes { combo::propose(&mut p.worlds[0], &p.acts, &ranked)? } else { Vec::new() };
    let alternate_order = combos.iter().any(|c| c.prefix.last() == Some(&top1_a));

    if p.support.is_empty()
        && top1_p >= cfg.skip_prob
        && !top1_is_evo
        && !top1_is_wipe_with_face
        && !root_is_mode
        && !top1_is_vacuous
        && !alternate_order
    {
        return Ok(Decision::Complete(M1Result {
            action: top1_a,
            candidates: vec![(top1_a, 0.0, prior_score(cfg.prior_coef, top1_lp), top1_lp)],
            lethal_worlds: 0,
            worlds: n_worlds,
            skipped: true,
            rollout_steps: 0,
            gpu_rows: 1,
        }));
    }

    let mut cands: Vec<CandSpec> = Vec::new();
    let max_root_cands = if root_is_mode { cfg.top_k.max(6) } else { cfg.top_k };
    for (idx, &(a, lp, pr)) in ranked.iter().enumerate() {
        if cands.len() >= max_root_cands {
            break;
        }
        if root_is_mode || idx < 2 || pr >= cfg.min_cand_prob {
            let vac = if idx == 0 { top1_is_vacuous } else { vacuous_in_all(&mut p.worlds, a)? };
            cands.push(CandSpec {
                slots: Slots::PerStep,
                root_action: a,
                prefix: vec![a],
                log_pi: lp,
                priority: lp,
                vacuous: vac,
            });
        }
    }
    if p.acts.contains(&(END_TURN as u16)) && !cands.iter().any(|c| c.root_action == END_TURN as u16) {
        if let Some(&(_, lp, pr)) = ranked.iter().find(|x| x.0 == END_TURN as u16) {
            if pr >= cfg.min_cand_prob * 0.5 || cands.len() < cfg.top_k || top1_is_evo || top1_is_vacuous {
                cands.push(CandSpec {
                    root_action: END_TURN as u16,
                    prefix: vec![END_TURN as u16],
                    slots: Slots::PerStep,
                    log_pi: lp,
                    priority: lp,
                    vacuous: false,
                });
            }
        }
    }
    for lf in p.paths.keys() {
        if p.acts.contains(lf) && !cands.iter().any(|c| c.root_action == *lf) {
            let lp = ranked.iter().find(|x| x.0 == *lf).map_or(-6.0, |x| x.1);
            cands.push(CandSpec {
                slots: Slots::PerStep,
                root_action: *lf,
                prefix: vec![*lf],
                log_pi: lp,
                priority: lp,
                vacuous: false,
            });
        }
    }

    // A face-then-wipe sequence can borrow the priority of its intended
    // follow-up for ranking. The reported log probability still belongs
    // to the attack. Retain the original play: a surviving attacker,
    // a target or a mode can change the best continuation.
    if let Some(&face) = p.face_acts.first() {
        let face_lp = ranked.iter().find(|x| x.0 == face).ok_or("missing face attack prior")?.1;
        let mut extra = Vec::new();
        let swings = sequencing::all_swings(&p.worlds[0], &p.face_acts)?;
        for c in &cands {
            if c.prefix.len() != 1 || !play_risks_attacks(&mut p.worlds[0], c.root_action) {
                continue;
            }
            for attacks in std::iter::once(&p.face_acts).chain((swings != p.face_acts).then_some(&swings)) {
                let mut prefix = attacks.clone();
                prefix.push(c.root_action);
                extra.push(CandSpec {
                    root_action: face,
                    slots: Slots::AtRoot,
                    prefix,
                    log_pi: face_lp,
                    priority: c.log_pi.max(face_lp),
                    vacuous: false,
                });
            }
        }
        cands.extend(extra);
    }

    cands.extend(combos);

    // When a face attack leaves only evolution and ending the turn, score
    // both choices explicitly so the policy cannot force spending a point.
    if (cfg.evo_val > 0.0 || cfg.sevo_val > 0.0) && !p.face_acts.is_empty() && !p.worlds.is_empty() {
        let mut save_evo_extras: Vec<CandSpec> = Vec::new();
        for c in &cands {
            if c.prefix.len() == 1 && p.face_acts.contains(&c.root_action) {
                let mut sim = sequencing::branch(&mut p.worlds[0], c.root_action)?;
                if terminal_value(&sim.core, 0, 1.0).is_none() && sim.decision_player() == 0 {
                    let acts_after = decision_actions(&mut sim)?;
                    let has_end = acts_after.contains(&(END_TURN as u16));
                    let has_evo = acts_after.iter().any(|&a| paid_evolution(&sim, 0, a));
                    let only_end_or_evo = acts_after.iter().all(|&a| a == END_TURN as u16 || paid_evolution(&sim, 0, a));
                    if has_end && has_evo && only_end_or_evo {
                        save_evo_extras.push(CandSpec {
                            root_action: c.root_action,
                            prefix: vec![c.root_action, END_TURN as u16],
                            slots: Slots::PerStep,
                            log_pi: c.log_pi,
                            priority: c.priority,
                            vacuous: false,
                        });
                    }
                }
            }
        }
        cands.extend(save_evo_extras);
    }

    // Evaluate immediate mode choices on the same sampled worlds.
    if !root_is_mode && !p.worlds.is_empty() {
        let mut expanded: Vec<CandSpec> = Vec::with_capacity(cands.len() + 6);
        for c in cands {
            let mut did_expand = false;
            if !c.vacuous {
                let (mut sim, complete) = sequencing::replay(&mut p.worlds[0], &c.prefix, c.slots)?;
                if complete
                    && !sim.core.terminated()
                    && !sim.truncated
                    && sim.decision_player() == 0
                    && matches!(
                        sim.core.state.pending_choice(),
                        Some(r) if r.choice_kind == ChoiceKind::Mode && r.player_index == 0
                    )
                {
                    let mode_acts = decision_actions(&mut sim)?;
                    if mode_acts.len() >= 2 && mode_acts.len() <= 6 {
                        for ma in mode_acts {
                            let mut seq = c.prefix.clone();
                            seq.push(ma);
                            expanded.push(CandSpec {
                                root_action: c.root_action,
                                prefix: seq,
                                slots: c.slots,
                                log_pi: c.log_pi,
                                priority: c.priority,
                                vacuous: false,
                            });
                        }
                        did_expand = true;
                    }
                }
            }
            if !did_expand {
                expanded.push(c);
            }
        }
        cands = expanded;
    }

    // Neutralize prior handicaps:
    // - top1_is_vacuous (C5): zero prior weight so OOD zero-gain spell priors cannot bury END_TURN;
    // - top1_is_evo (C2/C6): tiny prior 0.005 so bare Evo spam prior cannot flip true Q > END_TURN;
    // - root_is_mode (C4): light prior 0.015 so rare tactical modes win on true Q.
    let cand_prior_coef = if top1_is_vacuous {
        0.0
    } else if top1_is_evo && (cfg.evo_val > 0.0 || cfg.sevo_val > 0.0) {
        cfg.prior_coef.min(0.008)
    } else if root_is_mode {
        cfg.prior_coef.min(0.015)
    } else {
        cfg.prior_coef
    };
    Ok(Decision::Search(Contest::new(p, cands, cand_prior_coef)))
}
