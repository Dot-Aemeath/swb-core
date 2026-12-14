//! A leader at 0 health has lost: the game ends at the first resolution
//! boundary after the damage (user-confirmed game behaviour, no replay capture:
//! "死人是不会复活的"). Remaining effect text, triggers and last words do not run.
//! Damage inside one operation counts as simultaneous; the both-dead tie rule
//! (turn player loses) is inherited from upstream and not verified.

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{leader_target_id, DamageType, Engine, GameConfig, StartOpts};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, Unit};
use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};

const GOLIATH: i64 = 10001130;
const HEAVEN_BLADE_ABYSS: i64 = 90044330; // 天刀深渊: 1 to the enemy leader, then heal own leader 1
const BRUTAL_BURST: i64 = 10552310; // 残虐的炸裂: 3 to both leaders in one operation
const LIA: i64 = 10001120; // 叮当天使·莉亚 0/2: last words draw 1
const LILIM: i64 = 10851120; // 可爱恶魔·莉莉姆 1/1: on attack, 1 to both leaders
const RINO: i64 = 10162120; // 煌翼羽人·莉诺 3/5: clash, 1 to the enemy leader
const BLACK_CHAPTER: i64 = 90074220; // 新约·黑之章: last words, 1 to the enemy leader
const WHITE_CHAPTER: i64 = 90074210; // 新约·白之章: last words, heal own leader 1

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn make_engine(seed: u64) -> Engine {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = card(GOLIATH);
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, seed, cfg);
    e.reset(Some(seed)).unwrap();
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    e
}

fn ready_unit(e: &mut Engine, pi: i64, id: i64) -> i64 {
    let eid = e.state.allocate_entity_id();
    let mut u = Unit::summon(card(id), eid, CardOrigin::Deck, None).with_oid(eid as u64);
    u.can_attack = true;
    u.rush_only = false;
    u.summoned_this_turn = false;
    u.attacks_remaining = 1;
    e.pm(pi).board.push(BoardCard::Unit(u));
    eid
}

fn play(e: &mut Engine, id: i64) {
    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card(id), hid, CardOrigin::Deck, None, &[]));
    let hand_index = (e.p(0).hand.len() - 1) as i64;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() }).unwrap();
}

#[test]
fn a_missing_follower_or_an_amulet_is_not_a_leader_damage_target() {
    for owner in 0..=1 {
        let mut e = make_engine(831);
        let stale = ready_unit(&mut e, owner, GOLIATH);
        e.pm(owner).board.pop();
        let eid = e.state.allocate_entity_id();
        let amulet = Amulet::new(card(WHITE_CHAPTER), eid, CardOrigin::Deck).with_oid(eid as u64);
        e.pm(owner).board.push(BoardCard::Amulet(amulet));
        e.pm(0).leader_barrier_charges = 1;
        e.pm(1).leader_barrier_charges = 1;
        let old = e.state.event_queue().len();
        for target in [stale, eid, 0, -3] {
            let r = e.apply_damage(None, Some(target), 7, DamageType::Effect, 1 - owner, None).unwrap();
            assert_eq!((r.requested_amount, r.actual_amount), (7, 0));
            assert!(!r.barrier_consumed, "invalid target {target}");
            assert_eq!(e.state.event_queue().len(), old);
        }
        for pi in 0..=1 {
            assert_eq!((e.p(pi).health, e.p(pi).leader_barrier_charges), (20, 1));
        }
    }
}

#[test]
fn a_leader_target_id_preserves_the_selected_side() {
    for owner in 0..=1 {
        let mut e = make_engine(832);
        let id = leader_target_id(owner);
        assert_eq!(e.apply_damage(None, Some(id), 3, DamageType::Effect, owner, None).unwrap().actual_amount, 3);
        assert_eq!((e.p(owner).health, e.p(1 - owner).health), (17, 20));
        e.apply_damage(None, None, 2, DamageType::Effect, owner, None).unwrap();
        e.apply_damage(None, None, 1, DamageType::Effect, owner, Some(owner)).unwrap();
        assert_eq!((e.p(owner).health, e.p(1 - owner).health), (16, 18));
        e.pm(owner).leader_barrier_charges = 1;
        assert!(e.apply_damage(None, Some(id), 0, DamageType::Effect, 1 - owner, None).unwrap().barrier_consumed);
    }
}

#[test]
fn completed_spell_credits_one_shadow_on_lethal_without_post_game_resolution() {
    // 5b7d6ce/144, bcdadbf/101 and 9adab11/114 end on the overflow hit.
    for (hp, shadows) in [(2, 25), (2, 18), (1, 17), (3, 25)] {
        let mut e = make_engine(77);
        e.pm(0).shadows = shadows;
        e.pm(1).health = hp;
        e.record_events = true;
        play(&mut e, 10543310);
        assert_eq!(e.p(0).shadows, shadows + 1);
        assert_eq!(e.terminated(), hp <= 2);
        assert_eq!(e.recorded_events.iter().filter(|r| r.kind == "spell_resolved").count(), usize::from(hp > 2));
        assert!(e.state.effect_stack().is_empty());
        assert!(e.state.event_queue().is_empty());
    }
}

#[test]
fn remaining_text_after_lethal_does_not_run() {
    let mut e = make_engine(71);
    e.pm(0).health = 10;
    e.pm(1).health = 1;
    play(&mut e, HEAVEN_BLADE_ABYSS);
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(0));
    assert_eq!(e.p(0).health, 10, "the heal after the lethal damage must not run");
    assert!(
        !e.p(0).graveyard.iter().any(|g| g.definition.card_id == HEAVEN_BLADE_ABYSS),
        "the spell does not resolve into the graveyard after the game ended"
    );
}

#[test]
fn self_damage_to_zero_loses_before_remaining_text() {
    let mut e = make_engine(72);
    e.pm(0).health = 1;
    let hand = e.p(0).hand.len();
    let mut pay = Op::new(EffectKind::DamageLeader, TargetKind::OwnLeader);
    pay.amount = 1;
    let mut draw = Op::new(EffectKind::Draw, TargetKind::OwnLeader);
    draw.amount = 1;
    e.queue_effects(
        card(GOLIATH),
        None,
        Ops::from(vec![OpRef::new(pay), OpRef::new(draw)]),
        0,
        "test",
        StartOpts::default(),
    )
    .unwrap();
    e.continue_effects().unwrap();
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(1));
    assert_eq!(e.p(0).hand.len(), hand, "the draw after the self-lethal damage must not run");
}

#[test]
fn followers_dying_with_the_leader_skip_last_words() {
    let mut e = make_engine(73);
    let lia = e.state.allocate_entity_id();
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(card(LIA), lia, CardOrigin::Deck, None).with_oid(lia as u64)));
    e.pm(1).health = 3;
    let enemy_hand = e.p(1).hand.len();
    let mut sweep = Op::new(EffectKind::DamageUnit, TargetKind::AllEnemyUnitsAndLeader);
    sweep.amount = 3;
    e.queue_effects(card(GOLIATH), None, Ops::from(vec![OpRef::new(sweep)]), 0, "test", StartOpts::default()).unwrap();
    e.continue_effects().unwrap();
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(0));
    assert_eq!(e.p(1).hand.len(), enemy_hand, "莉亚's last words must not run after its leader died");
}

#[test]
fn both_leaders_in_one_operation_is_simultaneous() {
    let mut e = make_engine(74);
    e.pm(0).health = 3;
    e.pm(1).health = 3;
    play(&mut e, BRUTAL_BURST);
    assert!(e.terminated());
    assert_eq!((e.p(0).health, e.p(1).health), (0, 0), "both leaders take the damage");
    assert_eq!(e.state.winner(), Some(1), "inherited tie rule: the turn player loses");
}

#[test]
fn on_attack_trigger_killing_own_leader_stops_the_attack() {
    let mut e = make_engine(75);
    e.pm(0).health = 1;
    e.pm(1).health = 5;
    let lilim = ready_unit(&mut e, 0, LILIM);
    e.apply(&Command::Attack { player_index: 0, attacker_id: lilim, target_id: None }).unwrap();
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(1));
    // fe846d1/33, seq 148-150: both leaders in one SkillDamage, then Attack.
    assert_eq!((e.p(0).health, e.p(1).health), (0, 4), "the entire Strike lands, but no combat damage");
}

#[test]
fn a_single_hit_to_both_leaders_cannot_stop_at_the_first_target() {
    for source in [LILIM, 10153140] {
        let mut e = make_engine(751);
        e.pm(0).health = 1;
        e.pm(1).health = 1;
        if source == LILIM {
            let attacker_id = ready_unit(&mut e, 0, source);
            e.apply(&Command::Attack { player_index: 0, attacker_id, target_id: None }).unwrap();
        } else {
            play(&mut e, source);
            e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        }
        assert_eq!((e.p(0).health, e.p(1).health), (0, 0), "card {source}");
        assert_eq!(e.state.winner(), Some(1));
    }
}

#[test]
fn a_skeleton_cannot_heal_its_leader_between_targets_of_one_hit() {
    // 5e0e84d/82 seq 548-549: the enemy leader and followers are in a single
    // SkillDamage. Removing the dying follower happens afterwards.
    for (source, hp) in [(10512310, 1), (10473310, 3), (10852120, 1), (10953110, 3)] {
        let mut e = make_engine(752);
        e.pm(1).health = hp;
        ready_unit(&mut e, 1, 10553110); // heals 1 on Skeleton destruction
        ready_unit(&mut e, 1, 90051110);
        play(&mut e, source);
        if source == 10953110 {
            // Two separate sentences. Followers die, then leaders take 3.
            assert!(!e.terminated());
            assert_eq!(e.p(1).health, 1);
        } else {
            assert_eq!(e.state.winner(), Some(0), "card {source}, enemy HP {}", e.p(1).health);
            assert_eq!(e.p(1).health, 0);
        }
    }
}

#[test]
fn a_single_hit_can_also_have_random_or_selected_followers() {
    for (source, hp) in [(10351310, 2), (10942310, 3), (90004130, 6), (90004330, 5)] {
        // Exercise a missing target, a single random hit and several targets.
        for seed in 0..12 {
            let mut e = make_engine(seed);
            e.pm(1).health = hp;
            if seed != 0 {
                ready_unit(&mut e, 1, 10553110);
                ready_unit(&mut e, 1, 90051110);
            }
            play(&mut e, source);
            for _ in 0..4 {
                if e.state.pending_choice().is_none() {
                    break;
                }
                let pick = e.legal_commands().unwrap().remove(0);
                e.apply(&pick).unwrap();
            }
            assert_eq!(e.state.winner(), Some(0), "card {source}, seed {seed}, HP {}", e.p(1).health);
        }
    }
}

#[test]
fn clash_trigger_lethal_stops_combat() {
    let mut e = make_engine(76);
    e.pm(1).health = 1;
    let rino = ready_unit(&mut e, 0, RINO);
    let target = ready_unit(&mut e, 1, GOLIATH);
    let target_hp = e.p(1).board.iter().find(|c| c.entity_id() == target).unwrap().as_unit().unwrap().health;
    e.apply(&Command::Attack { player_index: 0, attacker_id: rino, target_id: Some(target) }).unwrap();
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(0));
    let hp = e.p(1).board.iter().find(|c| c.entity_id() == target).unwrap().as_unit().unwrap().health;
    assert_eq!(hp, target_hp, "combat damage is not dealt after the game ended");
    assert!(e.p(0).board.iter().any(|c| c.entity_id() == rino));
}

#[test]
fn countdown_ticks_stop_once_a_leader_dies() {
    // P1's turn start ticks its amulets in board order. A test emblem of P1 deals
    // 1 to the enemy leader whenever one of P1's amulets is destroyed (not
    // deferred like last words), so 黑之章 expiring kills P0 at once; 白之章 must
    // not tick or expire afterwards.
    let mut e = make_engine(77);
    e.pm(0).health = 1;
    let mut def = (*bundle().emblem_def("max_act_emblem").unwrap()).clone();
    def.source_card_id = GOLIATH;
    def.triggers[0].trigger = "amulet_destroyed".into();
    let mut ping = Op::new(EffectKind::DamageLeader, TargetKind::EnemyLeader);
    ping.amount = 1;
    def.triggers[0].operations = Ops::from(vec![OpRef::new(ping)]);
    e.add_emblem_to_player(1, Box::leak(Box::new(def)), card(GOLIATH)).unwrap();
    e.resolve_event_queue().unwrap();
    for id in [BLACK_CHAPTER, WHITE_CHAPTER] {
        let eid = e.state.allocate_entity_id();
        let mut a = Amulet::new(card(id), eid, CardOrigin::Deck).with_oid(eid as u64);
        a.countdown = Some(1);
        e.pm(1).board.push(BoardCard::Amulet(a));
    }
    e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
    assert!(e.terminated());
    assert_eq!(e.state.winner(), Some(1));
    let white = e.p(1).board.iter().filter_map(|c| c.as_amulet()).find(|a| a.definition.card_id == WHITE_CHAPTER);
    assert_eq!(white.map(|a| a.countdown), Some(Some(1)), "白之章 is untouched after the game ended");
}
