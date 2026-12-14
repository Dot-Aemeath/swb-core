#![cfg(feature = "search")]

//! Unified visibility across `public_known`, `hash::public_key`, and
//! `determinize`:
//! - Bounced deck followers (`origin == Deck, public_known == true`) keep
//!   their identity under determinization and hash into `public_key`.
//! - Fused deck cards (`public_known == true`) hash into `public_key`.
//! - Private non-deck copies/transforms (`origin != Deck, public_known == false`)
//!   stay hidden from `public_key`, are redrawn from what the viewer knows about
//!   them (`copy_source` candidates, else the class pool), keep only modifiers
//!   made after the copy (inherited source runtime would reveal the source), and
//!   never pollute `revealed()` or the opponent's deck pool.
//! - `public_key(env, viewer) == public_key(determinize(env, viewer, ...), viewer)`.

use std::collections::HashMap;

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::env::Env;
use swb_core::search::determinize::{determinize, hidden_hand_indices, private_non_deck_hand_indices, revealed, Belief};
use swb_core::search::hash::public_key;
use swb_core::search::rng::Rng;
use swb_core::state::*;
use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};

const SAVIOR_SPELL: i64 = 10802310; // 救世的英姿: CopyToHand(RandomEnemyHand)
const FUSER: i64 = 10933110;
const MAT_A: i64 = 10032120;
const KEEP: i64 = 10031110;
const MAMMOTH: i64 = 10002120;
const FOREST_CARD: i64 = 10111110; // Forestcraft card (distinct from Runecraft deck)

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn make_env(seed: u64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck_a = vec![card(KEEP); 40];
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut core = Engine::new(deck_a.clone(), deck_b.clone(), 3, 1, seed, cfg);
    core.reset(Some(seed)).unwrap();
    core.pm(0).mana = 10;
    core.pm(0).max_mana = 10;
    let mut env = Env::new(deck_a, 3, deck_b, 1, seed);
    env.core = core;
    env
}

fn rune_pool() -> Belief {
    let pool: Vec<Card> =
        bundle().cards.iter().filter(|c| c.class_id == 3 && c.is_collectible).flat_map(|c| [c, c, c]).collect();
    Belief::Pool(HashMap::from([(3, pool)]))
}

#[test]
fn bounced_deck_follower_stays_public_in_determinize_and_hash() {
    let mut env = make_env(31);
    let uid = env.core.summon_follower_to_board(0, card(MAT_A), "play", CardOrigin::Deck).unwrap();
    // Bounce deck-origin follower back to p0's hand.
    env.core.execute_return_to_hand(Some(uid), 0).unwrap();
    let bounced = env.core.p(0).hand.last().unwrap();
    assert_eq!(bounced.card_id(), MAT_A);
    assert_eq!(bounced.origin, CardOrigin::Deck);
    assert!(bounced.public_known, "bounced card must be public_known");
    let bounced_idx = env.core.p(0).hand.len() - 1;
    let bounced_eid = bounced.entity_id;

    // Must NOT be treated as hidden in determinize.
    assert!(!hidden_hand_indices(&env, 0).contains(&bounced_idx));
    assert!(!private_non_deck_hand_indices(&env, 0).contains(&bounced_idx));

    let belief = rune_pool();
    let mut rng = Rng::new(77);
    for _ in 0..20 {
        let w = determinize(&env, 1, &belief, &mut rng).unwrap();
        let c = w.core.p(0).hand.iter().find(|h| h.entity_id == bounced_eid).unwrap();
        assert_eq!(c.card_id(), MAT_A, "bounced card must keep identity after determinize");
        assert_eq!(public_key(&env, 1), public_key(&w, 1), "public_key invariant under determinize");
    }

    // Mutating the bounced (public) card changes viewer 1's public_key.
    let mut env2 = env.clone();
    env2.core.pm(0).hand[bounced_idx].definition = card(FUSER);
    assert_ne!(public_key(&env, 1), public_key(&env2, 1));
}

#[test]
fn private_enemy_copy_hidden_from_hash_and_does_not_pollute_revealed_or_deck() {
    let mut env = make_env(32);
    // Give p1 a unique Forestcraft card in hand, and let p0 copy it via 救世的英姿.
    env.core.pm(1).hand.clear();
    let f_eid = env.core.state.allocate_entity_id();
    let f_def = bundle()
        .cards
        .iter()
        .find(|c| c.is_collectible && c.class_id == 1 && c.is_follower)
        .unwrap_or_else(|| card(FOREST_CARD));
    let mut f_hc = Engine::make_hand_card(f_def, f_eid, CardOrigin::Deck, None, &[]);
    f_hc.stat_modifiers.push(StatModifier {
        modifier_id: env.core.allocate_modifier_id(),
        attack_delta: 4,
        health_delta: 4,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    env.core.pm(1).hand.push(f_hc);

    env.core.pm(0).hand.clear();
    let s_eid = env.core.state.allocate_entity_id();
    let s_hc = Engine::make_hand_card(card(SAVIOR_SPELL), s_eid, CardOrigin::Deck, None, &[]);
    env.core.pm(0).hand.push(s_hc);

    env.core.play_card(0, "normal").unwrap();
    // Hand slot 0 is the private copy of f_def; slot 1 is the drawn deck card.
    let copy_idx = 0;
    assert_eq!(env.core.p(0).hand[copy_idx].card_id(), f_def.card_id);
    assert!(!env.core.p(0).hand[copy_idx].public_known);
    assert!(!hidden_hand_indices(&env, 0).contains(&copy_idx), "non-deck copy must not enter deck multiset");
    assert!(private_non_deck_hand_indices(&env, 0).contains(&copy_idx));

    // revealed(p0) must NOT be distorted by the non-deck copied Forestcraft card.
    let rev = revealed(&env, 0);
    assert_eq!(rev.get(&f_def.card_id), None);

    // The face-down identity and any private cost changes are hidden.
    // Savior's printed -1 is independently known to both players.
    let mut env_alt = env.clone();
    env_alt.core.pm(0).hand[copy_idx].definition = card(FUSER);
    let mid = env_alt.core.allocate_modifier_id();
    env_alt.core.pm(0).hand[copy_idx].cost_modifiers.push(CostModifier {
        modifier_id: mid,
        mode: swb_core::types::CostChangeMode::Add,
        amount: 2,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    assert_eq!(public_key(&env, 1), public_key(&env_alt, 1), "private copy must not leak into public_key");
    let mut no_discount = env.clone();
    assert_eq!(no_discount.core.p(0).hand[copy_idx].public_cost_modifiers().count(), 1);
    no_discount.core.pm(0).hand[copy_idx].cost_modifiers.clear();
    assert_ne!(public_key(&env, 1), public_key(&no_discount, 1), "the public -1 cost is evidence");

    // Determinizing from viewer 1's perspective:
    // 1. keeps public_key identical,
    // 2. never shuffles the Forestcraft copy into p0's Runecraft deck in Oracle mode,
    // 3. redraws the private copy from viewer 1's own hand at copy time (its only
    //    card), not from p0's Runecraft pool, and keeps the public -1 cost change.
    let mut rng = Rng::new(88);
    for _ in 0..20 {
        let w_oracle = determinize(&env, 1, &Belief::Oracle, &mut rng).unwrap();
        assert_eq!(public_key(&env, 1), public_key(&w_oracle, 1));
        assert!(
            w_oracle.core.p(0).deck.iter().all(|d| d.card.card_id == KEEP),
            "non-deck copy must never be shuffled into opponent deck"
        );
    }
    let belief = rune_pool();
    let cost = env.core.p(0).hand[copy_idx].current_cost();
    for _ in 0..20 {
        let w_pool = determinize(&env, 1, &belief, &mut rng).unwrap();
        assert_eq!(public_key(&env, 1), public_key(&w_pool, 1));
        let c = &w_pool.core.p(0).hand[copy_idx];
        assert_eq!(c.card_id(), f_def.card_id, "the copy can only be viewer 1's own card");
        assert_eq!(c.current_cost(), cost, "public cost change stays");
        assert_eq!(c.public_stat_modifiers().count(), 0, "the source's +4/+4 is not public slot runtime");
        let original = &env.core.p(1).hand[0];
        assert_eq!((c.attack(), c.life()), (original.attack(), original.life()), "the only possible source has +4/+4");
    }

    // Without candidates (e.g. 星辉女神 copying an unseen card) the class pool is used.
    let mut env_unknown = env.clone();
    env_unknown.core.pm(0).hand[copy_idx].copy_source = None;
    for _ in 0..20 {
        let w = determinize(&env_unknown, 1, &belief, &mut rng).unwrap();
        assert_eq!(w.core.p(0).hand[copy_idx].definition.class_id, 3, "drawn from the Runecraft pool");
    }
}

/// Regression: a world drawn for a private copy must not depend on which
/// candidate was really copied. Only the buffed candidate should have +4/+4
/// when sampled, regardless of which card was present in the private slot.
#[test]
fn private_copy_world_independent_of_true_source() {
    let mut env = make_env(35);
    env.core.pm(1).hand.clear();
    let followers: Vec<Card> =
        bundle().cards.iter().filter(|c| c.is_collectible && c.class_id == 1 && c.is_follower).take(2).collect();
    let (buffed, plain) = (followers[0], followers[1]);
    for (def, buff) in [(buffed, true), (plain, false)] {
        let eid = env.core.state.allocate_entity_id();
        let mut hc = Engine::make_hand_card(def, eid, CardOrigin::Deck, None, &[]);
        if buff {
            hc.stat_modifiers.push(StatModifier {
                modifier_id: env.core.allocate_modifier_id(),
                attack_delta: 4,
                health_delta: 4,
                lifetime: swb_core::state::ModifierLifetime::PERMANENT,
            });
        }
        env.core.pm(1).hand.push(hc);
    }
    env.core.pm(0).hand.clear();
    let s_eid = env.core.state.allocate_entity_id();
    env.core.pm(0).hand.push(Engine::make_hand_card(card(SAVIOR_SPELL), s_eid, CardOrigin::Deck, None, &[]));
    env.core.play_card(0, "normal").unwrap();
    let idx = 0;
    let slot = env.core.p(0).hand[idx].clone();
    assert!(!slot.public_known);
    let cands: Vec<i64> = slot.copy_source.as_ref().unwrap().candidates.iter().map(|c| c.card_id).collect();
    assert_eq!(cands, vec![buffed.card_id, plain.card_id]);

    // The same slot as if the other candidate had been copied.
    let mut env_alt = env.clone();
    {
        let floor = slot.copy_source.as_ref().unwrap().modifier_floor;
        let hc = &mut env_alt.core.pm(0).hand[idx];
        let other = if slot.card_id() == buffed.card_id { plain } else { buffed };
        hc.definition = other;
        hc.stat_modifiers.retain(|m| m.modifier_id >= floor);
        if other.card_id == buffed.card_id {
            hc.stat_modifiers.push(StatModifier {
                modifier_id: 1,
                attack_delta: 4,
                health_delta: 4,
                lifetime: swb_core::state::ModifierLifetime::PERMANENT,
            });
        }
    }
    assert_eq!(public_key(&env, 1), public_key(&env_alt, 1));
    let belief = rune_pool();
    let mut seen = [false; 2];
    for seed in 0..20 {
        let w = determinize(&env, 1, &belief, &mut Rng::new(seed)).unwrap();
        let w_alt = determinize(&env_alt, 1, &belief, &mut Rng::new(seed)).unwrap();
        assert_eq!(w.core.p(0).hand[idx], w_alt.core.p(0).hand[idx], "seed {seed}");
        let c = &w.core.p(0).hand[idx];
        let i = cands.iter().position(|&id| c.card_id() == id).unwrap();
        seen[i] = true;
        let original = &env.core.p(1).hand[i];
        assert_eq!(c.public_stat_modifiers().count(), 0, "the sampled result stays private");
        assert_eq!((c.attack(), c.life()), (original.attack(), original.life()), "seed {seed}");
        assert_eq!(c.stat_modifiers.len(), usize::from(i == 0), "only the first source was buffed");
    }
    assert!(seen.into_iter().all(|hit| hit));
}

#[test]
fn private_deck_copy_and_transform_redraw_from_viewer_deck() {
    let mut env = make_env(34);
    // p0 copies a random card from p1's deck (罗弗拉德-style): p1 knows its deck
    // contents only, so the copy is redrawn from them.
    let mut op = Op::new(EffectKind::CopyRandomEnemyDeckToHand, TargetKind::OwnLeader);
    op.amount = 1;
    let n_before = env.core.p(0).hand.len();
    env.core.start_effects(card(KEEP), None, Ops::from(vec![OpRef::new(op)]), 0, "test", Default::default()).unwrap();
    let idx = n_before;
    let c = &env.core.p(0).hand[idx];
    assert_eq!(c.card_id(), MAMMOTH);
    assert!(!c.public_known);
    assert!(private_non_deck_hand_indices(&env, 0).contains(&idx));
    let mut rng = Rng::new(5);
    for _ in 0..10 {
        let w = determinize(&env, 1, &rune_pool(), &mut rng).unwrap();
        assert_eq!(w.core.p(0).hand[idx].card_id(), MAMMOTH, "p1's deck is all Mammoth");
        assert_eq!(public_key(&env, 1), public_key(&w, 1));
    }
}

#[test]
fn transformed_private_hand_card_hidden_from_public_key() {
    let mut env = make_env(33);
    let idx = 0;
    env.core.transform_hand_card(0, idx, card(FUSER), false);
    assert_eq!(env.core.p(0).hand[idx].origin, CardOrigin::Transformed);
    assert!(!env.core.p(0).hand[idx].public_known);

    let mut env_alt = env.clone();
    env_alt.core.pm(0).hand[idx].definition = card(MAT_A);
    assert_eq!(public_key(&env, 1), public_key(&env_alt, 1));
}
