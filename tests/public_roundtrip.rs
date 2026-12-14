#![cfg(feature = "search")]

//! Synthetic constructed games. Check the real decision against public
//! resampling and compare transitions with identical external inputs.
use std::collections::HashSet;
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::Engine;
use swb_core::env::{validate_constructed_deck, Env, END_TURN, MAX_BOARD, MAX_HAND};
use swb_core::obs::{encode_v3_with_page, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::live::{build, view};
use swb_core::search::rng::Rng;
use swb_core::state::{origin_for_added_card, CardOrigin, ChoiceKind, DeckEntry, Phase};

#[path = "public_roundtrip/branches.rs"]
mod branches;
#[path = "public_roundtrip/continuation.rs"]
mod continuation;
#[path = "public_roundtrip/deck.rs"]
mod deck;
#[path = "public_roundtrip/events.rs"]
mod events;
#[path = "public_roundtrip/graves.rs"]
mod graves;
#[path = "public_roundtrip/interaction.rs"]
mod interaction;
#[path = "public_roundtrip/points.rs"]
mod points;
#[path = "public_roundtrip/seats.rs"]
mod seats;
#[path = "public_roundtrip/zones.rs"]
mod zones;

fn rotation_only() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SWB_AUDIT_ROTATION").is_some())
}

fn legal_set(card: Card) -> bool {
    !rotation_only() || matches!(card.card_set_id, 10000 | 10005..=10010)
}

fn verify_both_views() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("SWB_AUDIT_BOTH").is_some())
}

fn constructed(class: i64, rng: &mut Rng) -> Vec<Card> {
    let mut ids = vec![];
    let copies = std::env::var("SWB_AUDIT_COPIES").map_or(1, |s| s.parse::<usize>().unwrap());
    assert!((1..=3).contains(&copies));
    for (group, count) in [(class, 34), (0, 6)] {
        let mut pool: Vec<_> = bundle()
            .cards
            .iter()
            .filter(|c| c.is_collectible && c.class_id == group && legal_set(c))
            .map(|c| c.card_id)
            .collect();
        rng.shuffle(&mut pool);
        if copies > 1 {
            let mut names = HashSet::new();
            pool.retain(|&id| names.insert(&*bundle().card(id).unwrap().name));
        }
        ids.extend(pool.iter().flat_map(|&id| std::iter::repeat_n(id, copies)).take(count));
    }
    validate_constructed_deck(&ids, class).unwrap()
}

fn actions(e: &mut Env) -> Vec<usize> {
    e.action_mask().unwrap().into_iter().enumerate().filter_map(|(i, ok)| ok.then_some(i)).collect()
}

fn invariants(e: &mut Env, at: &str) {
    e.core.validate_boundary().unwrap_or_else(|err| panic!("{at}: {err}"));
    let mut live = HashSet::new();
    for (seat, p) in e.core.state.players.iter().enumerate() {
        let destroyed = e
            .core
            .state
            .destroyed_followers
            .iter()
            .filter(|r| r.owner == seat as i64 && r.destroyed_turn == e.core.turn())
            .count();
        assert_eq!(p.followers_destroyed_this_turn, destroyed as i64, "{at}: follower death count for side {seat}");
        assert!(p.hand.len() <= MAX_HAND && p.board.len() <= MAX_BOARD, "{at}");
        assert!(
            p.hand_span.is_none_or(|[lo, hi]| hi <= p.hand.len() && hi.saturating_sub(lo) > 1),
            "{at}: invalid interval {:?} in hand of {}",
            p.hand_span,
            p.hand.len()
        );
        let cost_mask = p.plays.base_costs().filter(|c| (1..=8).contains(c)).fold(0u8, |mask, c| mask | (1 << (c - 1)));
        assert_eq!(cost_mask, p.plays.cost_mask(), "{at}: base cost history");
        assert!(p.shadows >= 0 && p.evolution_points >= 0 && p.super_evolution_points >= 0, "{at}: negative resource");
        assert!(p.health <= p.max_health && p.mana >= 0 && p.mana <= p.max_mana + 1, "{at}: hp or PP outside limits");
        for u in p.board.iter().filter_map(|b| b.as_unit()) {
            assert!(u.attack >= 0 && u.health <= u.max_health, "{at}: illegal stats on {}", u.definition.card_id);
            let attack = u.base_attack + u.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>();
            let health = u.base_health + u.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>();
            assert_eq!(
                (u.attack, u.max_health),
                (attack.max(0), health.max(1)),
                "{at}: stale displayed stats on {} (raw {attack}/{health})",
                u.definition.card_id
            );
            assert!(!u.super_evolved || u.evolved, "{at}: inconsistent evolution");
            assert!(
                (0..=u.attacks_per_turn()).contains(&u.attacks_remaining) && (!u.can_attack || u.attacks_remaining > 0),
                "{at}: attack budget on {} ({}/{}, can_attack={})",
                u.definition.card_id,
                u.attacks_remaining,
                u.attacks_per_turn(),
                u.can_attack
            );
        }
        assert!(
            p.hand.iter().enumerate().all(|(i, h)| e.core.find_hand_card(seat as i64, h.entity_id) == Some(i)),
            "{at}: hand ids"
        );
        for id in p
            .hand
            .iter()
            .map(|h| h.entity_id)
            .chain(p.board.iter().map(|b| b.entity_id()))
            .chain(p.graveyard.iter().map(|g| g.entity_id))
            .chain(p.fusion_materials.iter().map(|m| m.entity_id))
            .chain(p.emblems.iter().map(|g| g.entity_id))
            .chain(p.faiths.iter().map(|g| g.entity_id))
        {
            assert!(live.insert(id), "{at}: entity {id} in multiple zones");
        }
    }
    if e.core.state.phase() == Phase::Main && e.core.state.pending_choice().is_none() {
        assert!(
            e.core.state.event_queue().is_empty() && e.core.state.effect_stack().is_empty(),
            "{at}: unresolved effects"
        );
        assert!(
            e.core.suspended_action().is_none() && e.core.suspended_event_count() == 0,
            "{at}: unresolved continuations"
        );
        assert!(e.core.resolution().death_causes.is_empty(), "{at}: pending deaths {:?}", e.core.resolution().death_causes);
        assert!(
            e.core.resolution().emblem_batches.is_empty()
                && e.core.resolution().emblem_expiration_batches.is_empty()
                && e.core.resolution().listener_batches.is_empty()
                && e.core.resolution().pending_boost().is_none(),
            "{at}: deferred trigger"
        );
        assert!(e.core.state.players.iter().all(|p| p.board.iter().all(|b| !b.pending_death())), "{at}: dead board card");
        assert!(
            e.core.resolution().suspended_batch.is_none()
                && e.core.suspended_record().is_none()
                && e.core.remaining_last_words().next().is_none()
                && e.core.resolution().deferred_death_batches.is_empty()
                && e.core.resolution().deferred_departures.is_empty()
                && !e.core.resolution().defer_last_words
                && !e.core.resolution().stabilizing,
            "{at}: unresolved death batch"
        );
    }
}

fn observation(e: &mut Env, seat: i64) -> Vec<u8> {
    let mut data = vec![0; OBS_V3_SIZE + OBS_V4_SIZE];
    encode_v3_with_page(&e.core, seat, e.graveyard_page, &mut data[..OBS_V3_SIZE]).unwrap();
    encode_v4(e, seat, &mut data[OBS_V3_SIZE..]).unwrap();
    data
}

fn check_sample(e: &mut Env, seat: i64, restored: &Env, seed: u64, at: &str, constructed_game: bool) -> (Env, Env) {
    let prior = deck::prior();
    let mut world = determinize(e, seat, prior, &mut Rng::new(seed)).unwrap();
    deck::check(&world, 1 - seat, at);
    if constructed_game {
        if rotation_only() {
            for c in world.core.deck_lists[(1 - seat) as usize].iter() {
                assert!(legal_set(c), "{at}: sampled card {} out of format", c.card_id);
            }
        }
        let ids: Vec<_> = world.core.deck_lists[(1 - seat) as usize].iter().map(|c| c.card_id).collect();
        let p = world.core.p(1 - seat);
        validate_constructed_deck(&ids, p.class_id).unwrap_or_else(|err| {
            let real = e.core.p(1 - seat);
            eprintln!(
                "deck {}, {} reveals {:?}, private graves {:?}, {} banished",
                real.deck.len(),
                real.revealed_cards.len(),
                real.revealed_cards.iter().map(|c| c.card_id).collect::<Vec<_>>(),
                real.graveyard
                    .iter()
                    .filter(|g| !g.identity_public())
                    .map(|g| (g.definition.card_id, g.entry_cause))
                    .collect::<Vec<_>>(),
                real.banished.len()
            );
            eprintln!(
                "synthetic hand {:?}, fusions {:?}",
                real.hand
                    .iter()
                    .map(|h| (h.card_id(), h.public_known, h.origin, h.copy_source.is_some()))
                    .collect::<Vec<_>>(),
                real.fusion_materials
                    .iter()
                    .map(|m| (m.definition.card_id, m.public_known, m.origin, m.copy_source.is_some()))
                    .collect::<Vec<_>>()
            );
            panic!("{at}: invalid hypothetical starting deck: {err}, changes {:?}", p.deck_changes);
        });
    }
    compare_view(e, seat, &world, seat, at);
    assert_eq!(public_key(e, seat), public_key(&world, seat), "{at}: sampled public key");
    compare_encoding(e, seat, &mut world, seat, at);
    // Only compare two synthetic hands drawn from public evidence. The
    // actual hidden hand never enters the expected distribution.
    let mut other = determinize(restored, 0, prior, &mut Rng::new(seed)).unwrap();
    deck::check(&other, 1, at);
    if verify_both_views() {
        compare_view(&world, 1 - seat, &other, 1, &format!("{at}: sampled reverse view"));
        // A prior hypothetical assignment must not become additional
        // evidence when sampling the same information set a second time.
        let previous = determinize(e, seat, prior, &mut Rng::new(!seed)).unwrap();
        let mut resampled = determinize(&previous, seat, prior, &mut Rng::new(seed)).unwrap();
        for i in [seat, 1 - seat] {
            let res = format!("{at}: resampled seat {i}");
            compare_view(&world, i, &resampled, i, &res);
            compare_encoding(&mut world, i, &mut resampled, i, &res);
            let draws = |w: &Env| w.core.p(i).deck.iter().map(|d| d.card.card_id).collect::<Vec<_>>();
            assert_eq!(draws(&world), draws(&resampled), "{res}: draw order");
        }
    }
    let left = view(&world, 1 - seat, 0).unwrap();
    let right = view(&other, 1, 0).unwrap();
    let (x, y) = (left.me, right.me);
    if x.hand != y.hand
        || x.deck != y.deck
        || x.fusions != y.fusions
        || x.deck_list != y.deck_list
        || world.core.rng.clone().randint(0, i32::MAX as i64) != other.core.rng.clone().randint(0, i32::MAX as i64)
    {
        for (s, owner) in [(&world, 1 - seat), (&other, 1)] {
            let p = s.core.p(owner);
            eprintln!(
                "public reveals {:?}, changes {:?}",
                p.revealed_cards.iter().map(|c| c.card_id).collect::<Vec<_>>(),
                p.deck_changes
            );
            eprintln!(
                "hand sources {:?}, {} deck, {} burns, {} banished",
                p.hand
                    .iter()
                    .map(|h| (h.origin, h.copy_source.as_ref().map(|c| (c.selection, c.candidates.len()))))
                    .collect::<Vec<_>>(),
                p.deck.len(),
                p.graveyard.iter().filter(|g| !g.identity_public()).count(),
                p.banished.len()
            );
            eprintln!(
                "materials {:?}, evidence {:?}",
                p.fusion_materials
                    .iter()
                    .map(|m| (
                        m.fused_into_card_id,
                        m.definition.card_id,
                        m.public_known,
                        m.origin,
                        m.copy_source.as_ref().map(|c| (c.selection, c.candidates.len()))
                    ))
                    .collect::<Vec<_>>(),
                s.core.public_tutors
            );
        }
    }
    assert_eq!(x.hand, y.hand, "{at}: sampled opponent hand");
    for (i, (u, v)) in x.hand_info.iter().zip(&y.hand_info).enumerate() {
        assert_eq!(u, v, "{at}: sampled opponent hand_info[{i}]");
    }
    assert_eq!(x.deck, y.deck, "{at}: sampled opponent deck");
    assert_eq!(x.copy_constraints, y.copy_constraints, "{at}: sampled copy constraints");
    assert_eq!(x.hidden_costs, y.hidden_costs, "{at}: sampled hidden costs");
    assert_eq!(x.known_runtime, y.known_runtime, "{at}: sampled known hand changes");
    assert_eq!(x.fusions, y.fusions, "{at}: sampled opponent fusions");
    assert_eq!(x.spent_materials, y.spent_materials, "{at}: sampled spent materials");
    assert_eq!(x.deck_list, y.deck_list, "{at}: sampled starting deck");
    assert_eq!(x.revealed, y.revealed, "{at}: sampled public evidence");
    assert_eq!(left.opp.revealed, right.opp.revealed, "{at}: public evidence after switching sides");
    assert_eq!(x.graveyard, y.graveyard, "{at}: sampled graveyard");
    assert_eq!(x.board, y.board, "{at}: sampled board");
    assert_eq!(x.destroyed, y.destroyed, "{at}: sampled destroyed");
    for (i, j) in [(seat, 0), (1 - seat, 1)] {
        let order = |env: &Env, seat| env.core.p(seat).deck.iter().map(|e| e.card.card_id).collect::<Vec<_>>();
        assert_eq!(order(&world, i), order(&other, j), "{at}: simulated draws for relative seat {j}");
        compare_encoding(&mut world, i, &mut other, j, &format!("{at}: simulated observation for relative seat {j}"));
    }
    assert_eq!(
        world.core.rng.clone().randint(0, i32::MAX as i64),
        other.core.rng.clone().randint(0, i32::MAX as i64),
        "{at}: sampled RNG"
    );
    (world, other)
}

fn compare_encoding(a: &mut Env, who: i64, b: &mut Env, other: i64, at: &str) {
    let x = observation(a, who);
    let y = observation(b, other);
    if let Some(i) = x.iter().zip(&y).position(|(a, b)| a != b) {
        let (version, offset) = if i < OBS_V3_SIZE { (3, i) } else { (4, i - OBS_V3_SIZE) };
        panic!("{at}: v{version} offset {offset}: {} vs {}", x[i], y[i]);
    }
}

fn compare_view(a: &Env, who: i64, b: &Env, other: i64, at: &str) {
    let left = view(a, who, 17).unwrap();
    let right = view(b, other, 17).unwrap();
    if left == right {
        return;
    }
    let x = serde_json::to_value(left).unwrap();
    let y = serde_json::to_value(right).unwrap();
    for side in ["me", "opp"] {
        for key in x[side].as_object().unwrap().keys().chain(y[side].as_object().unwrap().keys()) {
            if let (Some(l), Some(r)) = (x[side][key].as_array(), y[side][key].as_array()) {
                for (i, (u, v)) in l.iter().zip(r).enumerate() {
                    if u != v {
                        let zone = if key == "hand_info" { "hand" } else { key };
                        eprintln!("card or item: {}", x[side][zone][i]);
                        assert_eq!(u, v, "{at}: {side}.{key}[{i}]");
                    }
                }
            }
            assert_eq!(x[side][key], y[side][key], "{at}: {side}.{key}");
        }
    }
    panic!("{at}: turn or first player");
}

// A synthetic intervention on *both* branches. No original hidden card,
// opponent list, draw order or game RNG state enters the reconstruction.
fn control(a: &mut Env, who: i64, b: &mut Env, seed: u64) {
    let other_class = b.core.p(1).class_id;
    for (e, me) in [(&mut *a, who), (&mut *b, 0)] {
        e.core.rng.seed(seed);
        let mut rng = Rng::new(seed);
        // Keep each engine's own modifier ids and absolute expiry seats.
        let deck = &mut e.core.pm(me).deck;
        deck.sort_by_cached_key(|d| {
            (
                d.card.card_id,
                d.mods.clone().map(|mut mods| {
                    for m in &mut mods.cost_modifiers {
                        m.modifier_id = 0;
                        m.lifetime = swb_core::state::ModifierLifetime::new(
                            m.lifetime.duration(),
                            m.lifetime.player().map(|p| p ^ me),
                        )
                        .unwrap();
                    }
                    for m in &mut mods.stat_modifiers {
                        m.modifier_id = 0;
                        m.lifetime = swb_core::state::ModifierLifetime::new(
                            m.lifetime.duration(),
                            m.lifetime.player().map(|p| p ^ me),
                        )
                        .unwrap();
                    }
                    mods
                }),
            )
        });
        rng.shuffle(deck);
        let pool = constructed(other_class, &mut rng);
        let opp = e.core.pm(1 - me);
        // Inside an ambiguous span only the public subsequences are known.
        // Replace the hidden slots in the same order on both sides, so a
        // random hand pick addresses the same synthetic card. The original
        // physical positions are not observable, even for revealed cards.
        if let Some([lo, hi]) = opp.hand_span {
            let materials = &opp.fusion_materials;
            opp.hand[lo..hi].sort_by_key(|h| {
                h.public_known.then(|| {
                    h.fused_material_ids.last().map(|id| {
                        let seq = materials.iter().find(|m| m.entity_id == *id).map_or(0, |m| m.consumed_sequence);
                        (seq, h.card_id())
                    })
                })
            });
        }
        for (i, h) in opp.hand.iter_mut().enumerate() {
            if h.public_known {
                // Public identity and confirmed fusion, private hand buffs.
                let mut known = Engine::make_hand_card(
                    h.definition,
                    h.entity_id,
                    origin_for_added_card(h.definition),
                    None,
                    &h.fused_material_ids,
                );
                known.public_known = true;
                known.fusion_used_turn = h.fusion_used_turn;
                if let Some(r) = &h.public_runtime {
                    known.public_runtime = Some(r.clone());
                    known.spellboost_count = r.spellboost;
                    known.evolutions_while_in_hand = r.evolutions;
                    known.union_burst_gauge_bonus = r.union_bonus;
                    known.cost_modifiers = h.public_cost_modifiers().cloned().collect();
                    known.stat_modifiers = h.public_stat_modifiers().cloned().collect();
                }
                *h = known;
            } else {
                *h = Engine::make_hand_card(pool[i], h.entity_id, CardOrigin::Deck, None, &[]);
            }
        }
        for (i, d) in opp.deck.iter_mut().enumerate() {
            *d = DeckEntry::plain(pool[(i + opp.hand.len()) % pool.len()]);
        }
        e.invalidate_decision();
    }
    let ids = |s: &Env, i: i64| s.core.p(i).hand.iter().map(|h| (h.card_id(), h.public_known)).collect::<Vec<_>>();
    assert_eq!(ids(a, 1 - who), ids(b, 1), "synthetic opponent hand for {seed}");
}

fn branch(mut a: Env, who: i64, mut b: Env, act: usize, seed: u64, at: &str) -> usize {
    let mut rng = Rng::new(seed);
    let mut path = vec![act];
    loop {
        let act = *path.last().unwrap();
        let tag = format!("{at} path {path:?}");
        let x = a.step(act).unwrap_or_else(|err| panic!("{tag}: original {err:?}"));
        let y = b.step(act).unwrap_or_else(|err| panic!("{tag}: rebuilt {err:?}"));
        invariants(&mut a, &tag);
        invariants(&mut b, &tag);
        assert_eq!((x.terminated, x.reward), (y.terminated, y.reward), "{tag}: outcome");
        compare_view(&a, who, &b, 0, &tag);
        compare_encoding(&mut a, who, &mut b, 0, &tag);
        if verify_both_views() && std::env::var_os("SWB_AUDIT_INTERVENE").is_none() {
            let reverse = format!("{tag}: sampled reverse successor");
            compare_view(&a, 1 - who, &b, 1, &reverse);
            compare_encoding(&mut a, 1 - who, &mut b, 1, &reverse);
        }
        if who == 0 {
            assert_eq!(public_key(&a, 0), public_key(&b, 0), "{tag}: successor public key");
        }
        if x.terminated {
            return path.len();
        }
        assert_eq!(a.decision_player() ^ who, b.decision_player(), "{tag}: control");
        if a.decision_player() != who {
            return path.len();
        }
        let next = actions(&mut a);
        assert_eq!(next, actions(&mut b), "{tag}: next mask");
        if next.contains(&END_TURN) {
            return path.len();
        }
        assert!(!next.is_empty() && path.len() < 64, "{tag}: unresolved choice");
        path.push(next[rng.below(next.len())]);
    }
}

/// Check the original position, the public reconstruction and all root
/// decisions under matched private draws and rolls. Returns branches/steps.
fn check_main(e: &mut Env, legal: &[usize], case: u64, at: &str, constructed_game: bool) -> (usize, usize) {
    let who = e.decision_player();
    let mut a = e.clone();
    let mut b = build(&view(e, who, case).unwrap()).unwrap_or_else(|err| panic!("{at}: {err}"));
    let sampled = check_sample(e, who, &b, case, at, constructed_game);
    if std::env::var("SWB_AUDIT_TRACE_STEP").is_ok_and(|s| s == e.agent_steps.to_string()) {
        for (s, i) in [(&sampled.0, who), (&sampled.1, 0)] {
            eprintln!(
                "own {:?}",
                s.core
                    .p(i)
                    .hand
                    .iter()
                    .map(|h| (
                        h.card_id(),
                        h.copy_source.as_ref().map(|x| (x.selection, x.candidates.len(), x.candidate_owner)),
                        h.public_cost_modifiers().count()
                    ))
                    .collect::<Vec<_>>()
            );
        }
    }
    compare_view(&a, who, &b, 0, at);
    assert_eq!(legal, actions(&mut b), "{at}: main mask");
    compare_encoding(&mut a, who, &mut b, 0, &format!("{at} rebuilt"));
    if who == 0 {
        assert_eq!(public_key(&a, 0), public_key(&b, 0), "{at}: rebuilt public key");
    }
    if std::env::var_os("SWB_AUDIT_INTERVENE").is_some() {
        control(&mut a, who, &mut b, case);
    } else {
        (a, b) = sampled;
    }
    let mut b = b.clone(); // Clear the cached mask after the intervention.
    let next = actions(&mut a);
    assert_eq!(next, legal, "{at}: sampled mask");
    assert_eq!(next, actions(&mut b), "{at}: controlled mask");
    let mut steps = 0;
    for &act in &next {
        steps += branch(a.clone(), who, b.clone(), act, case ^ act as u64, at);
    }
    (next.len(), steps)
}

#[test]
fn mixed_public_roundtrip() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let first = std::env::var("SWB_AUDIT_SEED").map_or(501600, |s| s.parse::<u64>().unwrap());
    let games = std::env::var("SWB_AUDIT_GAMES").map_or(7, |s| s.parse::<u64>().unwrap());
    let (mut positions, mut branches, mut steps) = (0, 0, 0);
    let mut changed_decks = 0usize;
    for seed in first..first + games {
        let mut rng = Rng::new(seed);
        let (c1, c2) = (1 + (seed % 7) as i64, 1 + ((seed / 7) % 7) as i64);
        let mut e = Env::new(constructed(c1, &mut rng), c1, constructed(c2, &mut rng), c2, seed);
        e.reset(seed).unwrap();
        while !e.truncated && !e.core.terminated() {
            let who = e.decision_player();
            let at = format!("seed {seed} step {} seat {who}", e.agent_steps);
            invariants(&mut e, &at);
            let legal = actions(&mut e);
            assert!(!legal.is_empty(), "{at}: no legal decision");
            if !e.core.state.pending_choice().is_some_and(|r| r.choice_kind == ChoiceKind::Graveyard) {
                assert_eq!(legal.len(), e.legal_commands_cached().unwrap().len(), "{at}: command coverage");
            }
            if legal.contains(&END_TURN) {
                positions += 1;
                changed_decks += usize::from(!e.core.p(1 - who).deck_changes.is_empty());
                let case = seed ^ (e.agent_steps as u64).rotate_left(32);
                if std::env::var("SWB_AUDIT_TRACE_STEP").is_ok_and(|s| s == e.agent_steps.to_string()) {
                    eprintln!(
                        "causes {:?} emblems {:?}",
                        e.core.resolution().death_causes,
                        view(&e, who, 0).unwrap().opp.emblems
                    );
                    for seat in [who, 1 - who] {
                        let v = view(&e, seat, case).unwrap();
                        for b in &e.core.p(seat).board {
                            let state = b
                                .as_unit()
                                .map(|u| (u.effective_rt(), u.evolved, u.can_attack, u.rush_only, u.attacks_remaining));
                            eprintln!(
                                "#{} {} hp {:?} {:?} from {:?}, (kw, evo, can, rush, left) {state:?}",
                                b.entity_id(),
                                b.definition().card_id,
                                b.as_unit().map(|u| u.health),
                                b.origin(),
                                b.source_origin()
                            );
                        }
                        eprintln!(
                            "seat {seat}: board {:?}, hand {:?}, known {:?}",
                            e.core.p(seat).board.iter().map(|b| b.definition().card_id).collect::<Vec<_>>(),
                            v.me.hand,
                            v.me.known_hand
                        );
                    }
                }
                let (n, total) = check_main(&mut e, &legal, case, &at, true);
                branches += n;
                steps += total;
            }
            let act = legal[rng.below(legal.len())];
            if std::env::var_os("SWB_AUDIT_TRACE_GAME").is_some() {
                let units = e
                    .core
                    .state
                    .players
                    .iter()
                    .flat_map(|p| p.board.iter())
                    .map(|b| (b.entity_id(), b.definition().card_id, b.as_unit().map_or(0, |u| u.health)))
                    .collect::<Vec<_>>();
                let card = act.checked_sub(1).and_then(|i| e.core.p(who).hand.get(i)).map(|h| h.card_id());
                eprintln!(
                    "{} seat {who} act {act} {card:?}, deaths {:?}, {units:?}",
                    e.agent_steps,
                    e.core.resolution().death_causes
                );
            }
            e.step(act).unwrap_or_else(|err| panic!("{at} action {act}: {err:?}"));
            if e.core.terminated() {
                assert_eq!(e.core.state.phase(), Phase::Finished, "{at}: terminal phase");
                assert!(actions(&mut e).is_empty(), "{at}: terminal actions");
            }
        }
    }
    eprintln!("{games} games, {positions} main decisions, {branches} branches, {steps} steps including continuations");
    eprintln!(
        "{changed_decks} decisions with opposing deck changes, library {}",
        std::env::var_os("SWB_AUDIT_LIBRARY").is_some()
    );
}
