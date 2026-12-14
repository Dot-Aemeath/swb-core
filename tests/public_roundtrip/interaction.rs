//! Deliberately constructed edge cases, including cross-class interactions.
//! These fixtures need not be reachable from a single constructed deck.
use super::*;
use swb_core::state::{Amulet, BoardCard};
use swb_core::types::{ListenerZone, Trigger};

const TRAP: i64 = 10911210;
const KNIGHT: i64 = 90064110;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn setup(active: i64, seed: u64) -> Env {
    let deck = vec![card(10001110); 40];
    prepare(Env::new(deck.clone(), 6, deck, 1, seed), active, seed)
}

fn prepare(mut e: Env, active: i64, seed: u64) -> Env {
    e.core.cfg.starting_player = Some(active);
    e.core.cfg.enable_mulligan = false;
    e.reset(seed).unwrap();
    e.core.state.set_scenario_order(e.core.state.first_player(), e.core.state.active_player(), 17).unwrap();
    for pi in [0, 1] {
        let p = e.core.pm(pi);
        p.turns_started = 8 + i64::from(pi == active);
        p.extra_pp_refresh_done = pi != active;
        p.mana = p.turns_started;
        p.max_mana = p.turns_started;
        p.health = 14;
        p.shadows = 10;
    }
    e
}

fn add_board(e: &mut Engine, pi: i64, id: i64, crystal: bool) -> i64 {
    let c = card(id);
    if c.is_follower && !crystal {
        return e.summon_follower_to_board(pi, c, "effect_summon", CardOrigin::Deck).unwrap();
    }
    assert!(c.is_amulet || crystal, "unexpected {id}");
    let eid = e.state.allocate_entity_id();
    let mut am = Amulet::new(c, eid, CardOrigin::Deck).with_oid(e.new_oid());
    am.countdown = bundle().countdown_for(id);
    if crystal {
        let m = bundle().modes_for(id).iter().find(|m| m.is_crystallize()).unwrap();
        am.countdown = m.countdown;
        am.play_mode_id = Some(m.mode_id.clone());
    }
    am.entered_turn = e.turn() - 1;
    e.pm(pi).board.push(BoardCard::Amulet(am));
    e.initialize_earth_sigil(eid, pi).unwrap();
    eid
}

fn run_to_boundary(e: &mut Engine) {
    e.continue_effects().unwrap();
    e.resolve_event_queue().unwrap();
    e.stabilize().unwrap();
}

fn kill(e: &mut Env, owner: i64, slot: usize) {
    let b = &e.core.p(owner).board[slot];
    let eid = b.entity_id();
    if b.is_unit() {
        e.core.attempt_effect_destroy_unit(eid, 1 - owner, None, None).unwrap();
    } else {
        e.core.destroy_amulet(eid, Some(owner)).unwrap();
    }
    e.core.stabilize().unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
}

fn check_pair(mut a: Env, owner: i64, slot: usize, seed: u64, label: &str) {
    let who = a.decision_player();
    invariants(&mut a, label);
    let mut b = build(&view(&a, who, seed).unwrap()).unwrap_or_else(|err| panic!("{label}: {err}"));
    compare_view(&a, who, &b, 0, label);
    compare_encoding(&mut a, who, &mut b, 0, label);
    control(&mut a, who, &mut b, seed);
    kill(&mut a, owner, slot);
    kill(&mut b, owner ^ who, slot);
    for stage in 0..32 {
        let at = format!("{label}, decision {stage}");
        invariants(&mut a, &at);
        invariants(&mut b, &at);
        assert_eq!(a.core.state.winner().map(|p| p ^ who), b.core.state.winner(), "{at}: outcome");
        compare_view(&a, who, &b, 0, &at);
        compare_encoding(&mut a, who, &mut b, 0, &at);
        if a.core.terminated() {
            return;
        }
        assert_eq!(a.decision_player() ^ who, b.decision_player(), "{at}");
        let choices = actions(&mut a);
        assert_eq!(choices, actions(&mut b), "{at}");
        assert!(!choices.is_empty(), "{at}: empty mask");
        if choices.contains(&END_TURN) {
            return;
        }
        let act = choices[seed as usize % choices.len()];
        a.step(act).unwrap_or_else(|err| panic!("{at} action {act}: {err:?}"));
        b.step(act).unwrap_or_else(|err| panic!("{at} action {act} rebuilt: {err:?}"));
    }
    panic!("{label}: unresolved");
}

// Seed 193494, decision 48. The first five slots moved after a hidden
// exit. Only the relative order of the revealed artifacts is public.
#[test]
fn controlled_random_copy_uses_the_same_ambiguous_hand() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let seed = 193494 ^ 48u64.rotate_left(32);
    for who in [0, 1] {
        let mut a = setup(who, seed);
        a.core.pm(who).hand.clear();
        a.core.pm(1 - who).hand.clear();
        a.core.append_hand_card(who, DeckEntry::plain(card(10912120)), CardOrigin::Deck, None);
        for (id, shown) in [
            (90071130, true),
            (10471120, false),
            (90001210, true),
            (10104110, false),
            (10472110, false),
            (90071120, true),
            (90071140, true),
        ] {
            let c = card(id);
            a.core.append_hand_card(1 - who, DeckEntry::plain(c), origin_for_added_card(c), None);
            a.core.pm(1 - who).hand.last_mut().unwrap().public_known = shown;
        }
        a.core.pm(1 - who).hand_span = Some([0, 5]);
        a.invalidate_decision();
        let mut b = build(&view(&a, who, seed).unwrap()).unwrap();
        compare_view(&a, who, &b, 0, "before control");
        assert!(a.core.p(1 - who).hand[0].public_known);
        assert!(!b.core.p(1).hand[0].public_known);
        control(&mut a, who, &mut b, seed);
        let pick = a.core.rng.clone().choice_index(7);
        assert_eq!(pick, 0);
        let expected = a.core.p(1 - who).hand[pick].card_id();
        for (env, me) in [(&mut a, who), (&mut b, 0)] {
            env.step(swb_core::env::PLAY_OFFSET).unwrap();
            assert_eq!(env.core.p(me).hand.len(), 1);
            assert_eq!(env.core.p(me).hand[0].card_id(), expected);
        }
        compare_view(&a, who, &b, 0, "random copy");
    }
}

#[test]
fn last_words_pairs() {
    let rb = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let full = std::env::var_os("SWB_AUDIT_PAIRS").is_some();
    let mut victims = vec![];
    let mut supports = vec![];
    for c in &rb.cards {
        let id = c.card_id;
        if rb.has_rule(id, Trigger::LastWords) {
            let crystal = rb.modes_for(id).iter().any(|m| m.is_crystallize());
            if crystal {
                victims.push((id, true));
            }
            if !crystal || id == 10952110 {
                victims.push((id, false));
            }
        }
        if rb.listeners_for(id).iter().any(|d| d.zone == ListenerZone::Board) {
            supports.push((id, None));
        }
    }
    for key in &rb.emblem_order {
        let d = *rb.emblem_def(key).unwrap();
        if rb.card(d.source_card_id).is_some() {
            supports.push((d.source_card_id, Some(d)));
        }
    }
    victims.sort();
    supports.sort_by_key(|(cid, d)| (*cid, d.is_some()));
    let mut cases = 0;
    for (cid, crystal) in victims.iter().copied() {
        if !full && !matches!(cid, 10264120 | 10952110 | 10951120 | 90051140) {
            continue;
        }
        for &(support, emblem) in &supports {
            if !full && !matches!(support, 10264120 | 10314110 | 10022210 | 10911210) {
                continue;
            }
            for layout in 0..8 {
                let owner = layout & 1;
                let active = (layout >> 1) & 1;
                let other = (layout >> 2) & 1;
                let seed = ((cid as u64) << 32) ^ (support as u64) << 4 ^ layout as u64;
                let label =
                    format!("victim={cid} crystal={crystal} support={support} emblem={} layout={layout}", emblem.is_some());
                let mut e = setup(active, seed);
                if let Some(d) = emblem {
                    e.core.add_emblem_to_player(owner ^ other, d, card(support)).unwrap();
                } else {
                    add_board(&mut e.core, owner ^ other, support, false);
                }
                if support != TRAP {
                    add_board(&mut e.core, 1 - owner, TRAP, false);
                }
                add_board(&mut e.core, 1 - owner, KNIGHT, false);
                if other == 1 {
                    // Exercise the last free slot, including when a trapped
                    // summon leaves between two instructions in one ability.
                    while e.core.p(owner).board.len() < 4 {
                        add_board(&mut e.core, owner, KNIGHT, false);
                    }
                }
                add_board(&mut e.core, owner, cid, crystal);
                run_to_boundary(&mut e.core);
                let slot = e.core.p(owner).board.len() - 1;
                assert_eq!(e.core.p(owner).board[slot].definition().card_id, cid, "{label}");
                check_pair(e, owner, slot, seed, &label);
                cases += 1;
            }
        }
    }
    assert!(cases > 0);
    eprintln!("{cases} synthetic cases from {} last words forms and {} supports", victims.len(), supports.len());
}

/// Put class-legal hands opposite arbitrary combinations of damaged followers,
/// countdowns, traps and emblems, without conditioning on surviving until T9.
#[test]
fn late_positions() {
    let rb = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let count = std::env::var("SWB_AUDIT_LATE").map_or(14, |n| n.parse::<u64>().unwrap());
    let first = std::env::var("SWB_AUDIT_SEED").map_or(9150, |n| n.parse::<u64>().unwrap());
    let mut board = vec![];
    for c in &rb.cards {
        if c.is_follower || c.is_amulet {
            board.push((c.card_id, false));
        }
        if rb.modes_for(c.card_id).iter().any(|m| m.is_crystallize()) {
            board.push((c.card_id, true));
        }
    }
    board.sort();
    let emblems = rb
        .emblem_order
        .iter()
        .filter_map(|k| rb.emblem_def(k).copied())
        .filter(|d| rb.card(d.source_card_id).is_some())
        .collect::<Vec<_>>();
    let (mut branches, mut steps) = (0, 0);
    for seed in first..first + count {
        let mut rng = Rng::new(seed);
        let (c1, c2) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let who = (seed % 2) as i64;
        let mut e = prepare(Env::new(constructed(c1, &mut rng), c1, constructed(c2, &mut rng), c2, seed), who, seed);
        let mut at = format!("late {seed} seat {who}");
        for pi in [who, 1 - who] {
            let hand = 6 + rng.below(4);
            while e.core.p(pi).hand.len() < hand {
                e.core.draw(pi).unwrap();
            }
            e.core.pm(pi).health = 1 + rng.below(20) as i64;
            for _ in 0..1 + rng.below(5) {
                let (id, crystal) = board[rng.below(board.len())];
                add_board(&mut e.core, pi, id, crystal);
            }
            for b in &mut e.core.pm(pi).board {
                match b {
                    BoardCard::Unit(u) => {
                        if rng.below(2) == 0 {
                            u.health = 1;
                        }
                        u.summoned_this_turn = false;
                        u.can_attack = true;
                        u.rush_only = false;
                        u.attacks_remaining = u.attacks_per_turn();
                    }
                    BoardCard::Amulet(a) if a.countdown.is_some() && rng.below(2) == 0 => a.countdown = Some(1),
                    _ => {}
                }
            }
            let d = emblems[rng.below(emblems.len())];
            e.core.add_emblem_to_player(pi, d, card(d.source_card_id)).unwrap();
            let ids = e.core.p(pi).board.iter().map(|b| b.definition().card_id).collect::<Vec<_>>();
            at.push_str(&format!(" p{pi} {ids:?} emblem {}", d.source_card_id));
        }
        run_to_boundary(&mut e.core);
        invariants(&mut e, &at);
        let legal = actions(&mut e);
        assert!(legal.contains(&END_TURN), "{at}: initial mask {legal:?}");
        if std::env::var_os("SWB_AUDIT_TRACE_GAME").is_some() {
            eprintln!("{at} hand {:?} legal {legal:?}", e.core.p(who).hand.iter().map(|h| h.card_id()).collect::<Vec<_>>());
        }
        let (n, total) = check_main(&mut e, &legal, seed, &at, false);
        branches += n;
        steps += total;
    }
    eprintln!("{count} synthetic late positions, {branches} branches, {steps} steps including continuations");
}
