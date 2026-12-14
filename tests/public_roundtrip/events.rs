//! Reconstruct counters from the replay stream, without calling the
//! engine's trigger, cost, combat or death bookkeeping functions.
use super::*;
use swb_core::env::{EVOLVE_OFFSET, SUPER_EVOLVE_OFFSET, USE_EXTRA_PP};
use swb_core::fingerprint::replay_fingerprint;
use swb_core::kw::Rt;

#[derive(Default)]
struct Totals {
    entries: Vec<(i64, i64)>,
    played_costs: Vec<i64>,
    used: Vec<i64>,
    combo_bonus: i64,
    death_turn: i64,
    turn_deaths: i64,
    evolves: i64,
    deaths: usize,
    banished: Vec<i64>,
    played: Vec<i64>,
    attacks: Vec<i64>,
    activations: Vec<i64>,
    face: i64,
    previous_face: i64,
}

impl Totals {
    fn handoff(&mut self) {
        self.used.clear();
        self.combo_bonus = 0;
        self.attacks.clear();
        self.activations.clear();
        self.previous_face = std::mem::take(&mut self.face);
    }

    fn check(&self, env: &Env, seat: i64, at: &str) {
        let p = env.core.p(seat);
        assert_eq!(p.cooperation, self.entries.len() as i64, "{at}: seat {seat} summons");
        let entered = env
            .core
            .state
            .follower_entries
            .iter()
            .filter(|r| r.owner == seat)
            .map(|r| (r.entered_turn, r.definition.card_id));
        assert!(entered.eq(self.entries.iter().copied()), "{at}: seat {seat} entry identities");
        let dead = if self.death_turn == env.core.turn() { self.turn_deaths } else { 0 };
        assert_eq!(p.followers_destroyed_this_turn, dead, "{at}: seat {seat} deaths this turn");
        assert_eq!(p.followers_evolved_this_match, self.evolves, "{at}: seat {seat} evolutions");
        let dead = env.core.state.destroyed_followers.iter().filter(|r| r.owner == seat).count();
        assert_eq!(dead, self.deaths, "{at}: seat {seat} destroyed followers");
        let same = |a: &[Card], b: &[i64]| a.iter().map(|c| c.card_id).eq(b.iter().copied());
        assert!(same(&p.banished, &self.banished), "{at}: seat {seat} banished, events {:?}", self.banished);
        assert!(p.plays.cards().map(|c| c.card_id).eq(self.played.iter().copied()), "{at}: seat {seat} plays");
        assert_eq!(p.plays.base_costs().collect::<Vec<_>>(), self.played_costs, "{at}: seat {seat} base costs");
        assert!(same(&p.cards_used_this_turn, &self.used), "{at}: seat {seat} names used");
        // A pending play or game-ending interruption might not have reached
        // the add-combo operation yet. The card itself already counted.
        if env.core.state.phase() == Phase::Main && env.core.state.pending_choice().is_none() {
            assert_eq!(
                p.cards_played_this_turn,
                self.used.len() as i64 + self.combo_bonus,
                "{at}: seat {seat} combo, plays {:?}",
                self.used
            );
        }
        assert!(same(&p.amulets_activated_this_turn, &self.activations), "{at}: seat {seat} activations");
        assert!(same(&p.attackers_this_turn, &self.attacks), "{at}: seat {seat} attackers");
        assert_eq!(p.follower_attacks_this_turn, self.attacks.len() as i64, "{at}: seat {seat} attacks");
        assert_eq!(
            (p.follower_leader_attacks_this_turn, p.follower_leader_attacks_last_turn),
            (self.face, self.previous_face),
            "{at}: seat {seat} leader attacks"
        );
    }
}

#[test]
fn replay_events_agree_with_rules() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let first = std::env::var("SWB_AUDIT_SEED").map_or(226301, |s| s.parse::<u64>().unwrap());
    let games = std::env::var("SWB_AUDIT_EVENTS").map_or(14, |s| s.parse::<u64>().unwrap());
    let trace = std::env::var_os("SWB_AUDIT_TRACE_GAME").is_some();
    let paired = std::env::var_os("SWB_AUDIT_RECORDING_PARITY").is_some();
    let (mut bonus, mut changed_form, mut enhanced) = (0, 0, 0);
    let mut resources = points::Coverage::default();
    let mut shadow_coverage = graves::Coverage::default();
    let mut zone_coverage = zones::Coverage::default();
    let mut max_changes = std::collections::BTreeMap::new();
    let (mut heals, mut overheals, mut full) = (0, 0, 0);
    let (mut steps, mut events, mut finished, mut checks) = (0, 0, 0, 0);
    let (mut below, mut overlap, mut can_evolve, mut previous_max) = (0, 0, 0, 0);
    for seed in first..first + games {
        let mut rng = Rng::new(seed);
        let (c1, c2) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let mut e = Env::new(constructed(c1, &mut rng), c1, constructed(c2, &mut rng), c2, seed);
        e.reset(seed).unwrap();
        let mut unrecorded = paired.then(|| e.clone());
        let mut accounts = points::Accounts::new(&e);
        let mut grave = graves::Ledger::new(&e);
        let mut zones = zones::Ledger::new(&e);
        e.core.record_events = true;
        let mut totals = [Totals::default(), Totals::default()];
        let mut seq = e.core.next_event_seq;
        while !e.truncated && !e.core.terminated() {
            let turn = e.core.turn();
            let actor = e.decision_player();
            let active = e.core.current_player();
            let legal = actions(&mut e);
            assert!(!legal.is_empty(), "seed {seed} step {}: no action", e.agent_steps);
            let act = legal[rng.below(legal.len())];
            let at = format!("seed {seed} step {} action {act} seat {actor}", e.agent_steps);
            invariants(&mut e, &at);
            let mut hp = [0; 2];
            let mut cap = [0; 2];
            for (s, p) in e.core.state.players.iter().enumerate() {
                hp[s] = p.health;
                cap[s] = p.max_health;
                for (slot, b) in p.board.iter().enumerate() {
                    let Some(u) = b.as_unit() else { continue };
                    assert!(!u.ambush_active || u.has_rt(Rt::Ambush), "{at}: ambush on {}", u.definition.card_id);
                    assert!(
                        u.barrier_charges >= 0 && (u.barrier_charges == 0 || u.has_rt(Rt::Barrier)),
                        "{at}: barrier on {}",
                        u.definition.card_id
                    );
                    let raw = u.base_attack + u.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>();
                    if raw < 0 && s == actor as usize && legal.contains(&END_TURN) {
                        below += 1;
                        previous_max = previous_max.max(-raw);
                        if legal.contains(&(EVOLVE_OFFSET + slot)) || legal.contains(&(SUPER_EVOLVE_OFFSET + slot)) {
                            if can_evolve == 0 {
                                eprintln!(
                                    "{at}: follower {} slot {slot} raw attack {raw} can evolve",
                                    u.definition.card_id
                                );
                            }
                            can_evolve += 1;
                        }
                    }
                    if u.temporary_keywords.iter().any(|m| u.permanent_keywords & m.keyword.bit() != 0) {
                        overlap += 1;
                    }
                }
            }
            let me = e.core.p(actor);
            let suppressed = me.emblems.iter().any(|em| em.source_card_id() == 10554110);
            let evo_slot = if (EVOLVE_OFFSET..EVOLVE_OFFSET + MAX_BOARD).contains(&act) {
                Some(act - EVOLVE_OFFSET)
            } else if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&act) {
                Some(act - SUPER_EVOLVE_OFFSET)
            } else {
                None
            };
            if e.core.state.phase() == Phase::Main
                && evo_slot
                    .and_then(|slot| me.board.get(slot))
                    .and_then(|b| b.as_unit())
                    .is_some_and(|u| !u.printed_abilities_removed && u.definition.card_id == 10712120)
            {
                totals[actor as usize].combo_bonus += 1;
                bonus += 1;
            }
            accounts.before(&mut e, act, &at);
            e.core.recorded_events.clear();
            let result = e.step(act).unwrap_or_else(|err| panic!("{at}: {err:?}"));
            if let Some(other) = &mut unrecorded {
                assert_eq!(actions(other), legal, "{at}: mask");
                let out = other.step(act).unwrap();
                assert_eq!(
                    (out.reward, out.terminated, out.truncated),
                    (result.reward, result.terminated, result.truncated),
                    "{at}: step"
                );
                assert!(replay_fingerprint(&e) == replay_fingerprint(other), "{at}: recording affects replay");
                checks += 1;
            }
            let mut winner = None;
            if trace {
                eprintln!(
                    "{at}: {:?}",
                    e.core
                        .recorded_events
                        .iter()
                        .map(|r| (r.kind, r.seat, r.card_id, r.amount, r.target_seat))
                        .collect::<Vec<_>>()
                );
            }
            accounts.after(&e, &mut resources, &at);
            grave.after(&e, &mut shadow_coverage, &at);
            zones.after(&e, &mut zone_coverage, &at);
            for r in &e.core.recorded_events {
                seq += 1;
                assert_eq!(r.seq, seq, "{at}: replay order");
                // The same hit can leave simultaneous casualties to clean up.
                assert!(
                    winner.is_none() || matches!(r.kind, "follower_destroyed" | "amulet_destroyed" | "card_banished"),
                    "{at}: {} after game_ended",
                    r.kind
                );
                let t = &mut totals[r.seat as usize];
                match r.kind {
                    "card_played" => {
                        let card = r.card_id.unwrap();
                        t.played.push(card);
                        t.used.push(card);
                        if !suppressed && matches!(card, 10011120 | 10712120 | 10714110) {
                            t.combo_bonus += 1;
                            bonus += 1;
                        }
                        let base = bundle().card(card).unwrap().cost;
                        let cost = match r.mode.as_deref() {
                            None | Some("normal") => base,
                            Some(id) => {
                                let m = bundle().modes_for(card).iter().find(|m| &*m.mode_id == id).unwrap();
                                if m.is_enhance() {
                                    enhanced += 1;
                                    base
                                } else {
                                    changed_form += 1;
                                    m.cost
                                }
                            }
                        };
                        t.played_costs.push(cost);
                    }
                    "amulet_activated" => t.activations.push(r.card_id.unwrap()),
                    "follower_summoned" => t.entries.push((r.turn, r.card_id.unwrap())),
                    "follower_evolved" | "follower_super_evolved" => t.evolves += 1,
                    "follower_destroyed" => {
                        if r.turn != t.death_turn {
                            t.death_turn = r.turn;
                            t.turn_deaths = 0;
                        }
                        t.turn_deaths += 1;
                        t.deaths += 1;
                    }
                    "card_banished" => t.banished.push(r.card_id.unwrap()),
                    "attack_declared" => {
                        t.attacks.push(r.card_id.unwrap());
                        if r.target_zone == Some("leader") {
                            t.face += 1;
                        }
                    }
                    "damage_applied" if r.target_zone == Some("leader") => {
                        hp[r.target_seat.unwrap() as usize] -= r.amount.unwrap()
                    }
                    "leader_max_health_changed" => {
                        let s = r.seat as usize;
                        let source = r.card_id.expect("public cause for leader maximum change");
                        let next = match source {
                            10444120 | 90004310 => 1,
                            10534110 => (cap[s] - 2).max(1),
                            11074110 => (cap[s] + 1) / 2,
                            _ => panic!("{at}: unexpected max health source {source}"),
                        };
                        assert_eq!(r.amount, Some(next - cap[s]), "{at}: max health change");
                        cap[s] = next;
                        hp[s] = hp[s].min(next);
                        *max_changes.entry(source).or_insert(0) += 1;
                    }
                    "leader_healed" => {
                        let s = r.seat as usize;
                        let requested = r.requested_amount.expect("heal before cap");
                        let applied = requested.min(cap[s] - hp[s]);
                        assert_eq!(r.amount, Some(applied), "{at}: leader heal");
                        hp[s] += applied;
                        heals += 1;
                        overheals += usize::from(applied < requested);
                        full += usize::from(applied == 0);
                    }
                    "game_ended" => winner = Some(r.target_seat.expect("winner")),
                    _ => {}
                }
                events += 1;
            }
            // A paid super evolution emits both evolution triggers for one unit.
            if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&act) {
                totals[actor as usize].evolves -= 1;
            }
            if turn != e.core.turn() {
                totals[active as usize].handoff();
            }
            for (seat, t) in totals.iter().enumerate() {
                t.check(&e, seat as i64, &at);
                let p = e.core.p(seat as i64);
                assert_eq!((p.health, p.max_health), (hp[seat], cap[seat]), "{at}: seat {seat} leader HP");
            }
            assert_eq!(winner, e.core.state.winner(), "{at}: missing or wrong game_ended");
            assert_eq!(result.terminated, winner.is_some(), "{at}: termination");
            if let Some(w) = winner {
                assert_eq!(result.reward, if w == actor { 1.0 } else { -1.0 }, "{at}: reward");
                finished += 1;
            }
            steps += 1;
        }
    }
    eprintln!("{bonus} bonus combo, {changed_form} other forms, {enhanced} enhanced");
    eprintln!("max health {max_changes:?}, {heals} heals, {overheals} capped, {full} applied zero");
    eprintln!("{resources:?}");
    eprintln!("graveyard {shadow_coverage:?}");
    eprintln!("zones {zone_coverage:?}");
    eprintln!("{games} games, {steps} steps, {events} events, {finished} wins, {checks} paired recording checks");
    eprintln!("{below} active follower slots below zero ({can_evolve} evolvable, max deficit {previous_max}), {overlap} overlapping keyword slots");
}
