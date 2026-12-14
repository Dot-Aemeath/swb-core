//! Leave-play invariants during a trigger batch and between games.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, DeathCause};
use swb_core::types::{Ops, Trigger};

const WILBERT: i64 = 10264120;
const KNIGHT: i64 = 90064110;
const TRAP: i64 = 10911210;
const FILLER: i64 = 10001110;
const ASSASSIN: i64 = 10171140;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn game(active: i64) -> Engine {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let cfg = GameConfig { starting_player: Some(active), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![card(FILLER); 40], vec![card(FILLER); 40], 6, 1, 23, cfg);
    e.reset(Some(23)).unwrap();
    e
}

fn summon(e: &mut Engine, owner: i64, cid: i64) -> i64 {
    let id = e.summon_follower_to_board(owner, card(cid), "effect_summon", CardOrigin::Deck).unwrap();
    e.resolve_event_queue().unwrap();
    e.stabilize().unwrap();
    id
}

fn trap(e: &mut Engine, owner: i64) {
    let id = e.state.allocate_entity_id();
    let a = Amulet::new(card(TRAP), id, CardOrigin::Deck).with_oid(e.new_oid());
    e.pm(owner).board.push(BoardCard::Amulet(a));
}

#[test]
fn amulet_activation_cannot_buff_a_lethally_hit_listener_back_to_life() {
    // Cross-class stress case from late_positions seed 836917. The same
    // activation hits one lethal and one surviving listener simultaneously.
    for pi in [0, 1] {
        let mut e = game(pi);
        let lethal = summon(&mut e, pi, 11031110);
        let survivor = summon(&mut e, pi, 11031110);
        e.find_unit_mut(lethal).unwrap().health = 1;
        e.find_unit_mut(survivor).unwrap().health = 2;
        let atk = e.find_unit(survivor).unwrap().attack;
        let aid = e.state.allocate_entity_id();
        let mut a = Amulet::new(card(10342210), aid, CardOrigin::Deck).with_oid(e.new_oid());
        a.countdown = Some(4);
        e.pm(pi).board.push(BoardCard::Amulet(a));
        e.activate_amulet(aid).unwrap();
        e.resolve_event_queue().unwrap();
        e.stabilize().unwrap();
        assert!(e.try_find_board_entity(lethal).is_none(), "dead listener at seat {pi} was buffed");
        assert_eq!(e.state.destroyed_followers.len(), 1);
        assert_eq!(e.state.destroyed_followers[0].cause, DeathCause::ZeroHealth);
        let u = e.find_unit(survivor).unwrap();
        assert_eq!((u.health, u.attack), (2, atk + 1));
        assert!(e.resolution().death_causes.is_empty());
    }
}

fn emblem(e: &mut Engine, owner: i64) {
    e.add_emblem_to_player(owner, bundle().emblem_def("weeping_paladin_wilbert").unwrap(), card(WILBERT)).unwrap();
    e.resolve_event_queue().unwrap();
    e.stabilize().unwrap();
}

#[test]
fn trigger_buff_cannot_revive_a_destroyed_event_source() {
    for owner in [0, 1] {
        for active in [1 - owner, owner] {
            let mut e = game(active);
            emblem(&mut e, owner);
            trap(&mut e, 1 - owner);
            let ops = bundle().operations_for(WILBERT, Trigger::LastWords);
            e.start_effects(card(WILBERT), None, Ops::from(vec![ops[0].clone()]), owner, "test", Default::default())
                .unwrap();
            e.resolve_event_queue().unwrap();
            e.stabilize().unwrap();
            assert!(
                e.p(owner).board.is_empty(),
                "owner {owner}, active {active}, causes {:?}",
                e.resolution().death_causes
            );
            assert!(e.p(1 - owner).board.is_empty());
            assert_eq!(e.state.destroyed_followers.len(), 1);
            assert_eq!(e.state.destroyed_followers[0].cause, DeathCause::EffectDestroy);
            assert!(e.resolution().death_causes.is_empty());
        }
    }
}

fn last_words(with_emblem: bool) {
    for owner in [0, 1] {
        for active in [1 - owner, owner] {
            for with_trap in [false, true] {
                let mut e = game(active);
                let id = summon(&mut e, owner, WILBERT);
                if with_emblem {
                    emblem(&mut e, owner);
                }
                if with_trap {
                    trap(&mut e, 1 - owner);
                }
                assert!(e.attempt_effect_destroy_unit(id, 1 - owner, None, None).unwrap());
                e.stabilize().unwrap();
                assert_eq!(
                    e.p(owner).board.len(),
                    2 - with_trap as usize,
                    "owner {owner}, active {active}, trap {with_trap}, causes {:?}",
                    e.resolution().death_causes
                );
                for b in &e.p(owner).board {
                    let u = b.as_unit().unwrap();
                    assert_eq!(u.definition.card_id, KNIGHT);
                    assert_eq!((u.attack, u.health), if with_emblem { (2, 4) } else { (1, 2) });
                }
                assert!(e.p(1 - owner).board.is_empty());
                assert_eq!(e.p(1 - owner).shadows, with_trap as i64);
                assert_eq!(e.p(owner).shadows, 1 + with_trap as i64);
                assert_eq!(e.state.destroyed_followers.len(), 1 + with_trap as usize);
                assert!(e
                    .state
                    .destroyed_followers
                    .iter()
                    .all(|d| d.owner == owner && d.cause == DeathCause::EffectDestroy));
                assert!(e.resolution().death_causes.is_empty());
            }
        }
    }
}

#[test]
fn a_trap_cannot_trigger_on_a_later_summon_after_destroying_itself() {
    last_words(false);
}

#[test]
fn last_words_with_both_listeners_leave_the_second_knight_buffed() {
    last_words(true);
}

#[test]
fn last_words_respect_the_same_slot_limit_as_the_identical_effects_outside_a_death_batch() {
    for owner in [0, 1] {
        for nested in [false, true] {
            let mut e = game(1 - owner);
            for _ in 0..4 {
                summon(&mut e, owner, FILLER);
            }
            let id = nested.then(|| summon(&mut e, owner, WILBERT));
            trap(&mut e, 1 - owner);
            if let Some(id) = id {
                e.attempt_effect_destroy_unit(id, 1 - owner, None, None).unwrap();
            } else {
                e.start_effects(
                    card(WILBERT),
                    None,
                    bundle().operations_for(WILBERT, Trigger::LastWords).clone(),
                    owner,
                    "test",
                    Default::default(),
                )
                .unwrap();
            }
            e.resolve_event_queue().unwrap();
            e.stabilize().unwrap();
            assert_eq!(e.p(owner).board.len(), 5, "nested {nested}");
            assert_eq!(e.p(owner).board[4].definition().card_id, KNIGHT);
            assert_eq!(e.state.destroyed_followers.iter().filter(|d| d.definition.card_id == KNIGHT).count(), 1);
        }
    }
}

#[test]
fn board_wide_buff_in_last_words_cannot_revive_a_trapped_summon() {
    let mut e = game(1);
    let id = summon(&mut e, 0, FILLER);
    e.attempt_effect_destroy_unit(id, 1, None, None).unwrap();
    e.stabilize().unwrap();
    trap(&mut e, 1);
    let prison = e.state.allocate_entity_id();
    let mut a = Amulet::new(card(10903210), prison, CardOrigin::Deck).with_oid(e.new_oid());
    a.pending_destroy = true;
    e.pm(0).board.push(BoardCard::Amulet(a));
    e.stabilize().unwrap();
    assert!(e.p(0).board.is_empty());
    assert!(e.p(1).board.is_empty());
    assert_eq!(e.state.destroyed_followers.len(), 2);
    assert!(e.resolution().death_causes.is_empty());
}

#[test]
fn a_pending_death_cannot_follow_an_entity_number_into_the_next_game() {
    let mut e = game(0);
    let id = summon(&mut e, 0, FILLER);
    assert!(e.attempt_effect_destroy_unit(id, 1, None, None).unwrap());
    e.reset(Some(23)).unwrap();
    assert_eq!(id, summon(&mut e, 0, FILLER));
    e.find_unit_mut(id).unwrap().health = 0;
    e.stabilize().unwrap();
    assert_eq!(e.state.destroyed_followers[0].cause, DeathCause::ZeroHealth);
}

#[test]
fn a_replaced_death_leaves_no_stale_cause() {
    let mut e = game(0);
    let id = summon(&mut e, 0, FILLER);
    assert!(e.attempt_effect_destroy_unit(id, 1, None, None).unwrap());
    e.banish_board_entity(id, 0, Some(DeathCause::EffectDestroy)).unwrap();
    e.stabilize().unwrap();
    assert!(e.state.destroyed_followers.is_empty());
    assert!(e.resolution().death_causes.is_empty());
}

#[test]
fn automaton_assassin_only_grants_bane_when_a_puppet_enters_on_its_owners_turn() {
    for owner in [0, 1] {
        for active in [owner, 1 - owner] {
            for cid in [90071110, 90071120, 90072130, 90074120, 90074130] {
                let mut e = game(active);
                let id = summon(&mut e, owner, cid);
                // Isolate the prison's summon, including puppets that have
                // their own last words when put into the destruction list.
                e.find_unit_mut(id).unwrap().last_words_removed = true;
                e.attempt_effect_destroy_unit(id, 1 - owner, None, None).unwrap();
                e.stabilize().unwrap();
                summon(&mut e, owner, ASSASSIN);
                let prison = e.state.allocate_entity_id();
                let mut a = Amulet::new(card(10903210), prison, CardOrigin::Deck).with_oid(e.new_oid());
                a.pending_destroy = true;
                e.pm(owner).board.push(BoardCard::Amulet(a));
                e.stabilize().unwrap();
                let puppet = e.p(owner).board[1].as_unit().unwrap();
                assert_eq!(puppet.definition.card_id, cid);
                assert_eq!(puppet.has_keyword("必杀"), owner == active, "owner {owner}, active {active}, card {cid}");
                assert_eq!(e.state.listener_once_per_turn_used.len(), usize::from(active == owner));
            }
        }
    }
}

#[test]
fn listener_limits_belong_to_the_board_object_not_a_reused_graveyard_id() {
    for owner in [0, 1] {
        let mut e = game(owner);
        let assassin = summon(&mut e, owner, ASSASSIN);
        let old_oid = e.find_unit(assassin).unwrap().oid;
        for pass in 0..2 {
            let start = e.p(owner).board.len();
            let pair = bundle().operations_for(10174120, Trigger::SuperEvolve).clone();
            e.start_effects(card(10174120), None, pair, owner, "test", Default::default()).unwrap();
            e.stabilize().unwrap();
            for i in 0..2 {
                let puppet = e.p(owner).board[start + i].as_unit().unwrap();
                assert_eq!(puppet.has_keyword("必杀"), i == 0, "pass {pass}, puppet {i}");
            }
            if pass == 0 {
                e.attempt_effect_destroy_unit(assassin, 1 - owner, None, None).unwrap();
                e.stabilize().unwrap();
                // 999102 is a synthetic rule for a move from the graveyard.
                let resummon = bundle().operations_for(999102, Trigger::Fanfare).clone();
                e.start_effects(card(FILLER), None, resummon, owner, "test", Default::default()).unwrap();
                e.stabilize().unwrap();
                let revived = e.p(owner).board.last().unwrap();
                assert_eq!(revived.definition().card_id, ASSASSIN);
                assert_ne!(revived.oid(), old_oid);
            }
        }
    }
}

#[test]
fn replacements_lose_last_words_before_any_on_entry_kill() {
    let mut ids = Vec::new();
    let _ = game(0);
    for c in &bundle().cards {
        let ops = bundle().operations_for(c.card_id, Trigger::LastWords);
        if ops.iter().any(|op| {
            op.kind == swb_core::types::EffectKind::Summon
                && op.card_id == Some(c.card_id)
                && op.target_key.is_some()
                && ops
                    .iter()
                    .any(|o| o.kind == swb_core::types::EffectKind::RemoveLastWords && o.target_key == op.target_key)
        }) {
            ids.push(c.card_id);
        }
    }
    ids.sort();
    assert_eq!(ids, [10321120, 10862110, 10871110, 10951120, 90051140]);
    for cid in ids {
        for owner in [0, 1] {
            let mut e = game(1 - owner);
            let id = summon(&mut e, owner, cid);
            trap(&mut e, 1 - owner);
            e.attempt_effect_destroy_unit(id, 1 - owner, None, None).unwrap();
            e.stabilize().unwrap();
            assert!(e.p(owner).board.is_empty() && e.p(1 - owner).board.is_empty(), "card {cid}");
            assert_eq!(e.state.destroyed_followers.len(), 2);
            assert!(e.resolution().death_causes.is_empty());
        }
    }
}

#[test]
fn kururu_does_not_create_a_last_words_loop_with_the_lieutenant() {
    for owner in [0, 1] {
        let mut e = game(owner);
        e.add_emblem_to_player(owner, bundle().emblem_def("krulle_heir_to_unkilling").unwrap(), card(10314110)).unwrap();
        let hand = e.state.allocate_entity_id();
        e.pm(owner).hand.push(Engine::make_hand_card(card(10951120), hand, CardOrigin::Deck, None, &[]));
        e.pm(owner).mana = 2;
        e.play_card(e.p(owner).hand.len() as i64 - 1, "normal").unwrap();
        e.resolve_event_queue().unwrap();
        e.stabilize().unwrap();
        assert!(e.p(owner).board.is_empty());
        assert_eq!(e.state.destroyed_followers.len(), 2);
        assert!(e.state.destroyed_followers.iter().all(|d| d.cause == DeathCause::ZeroHealth));
        assert!(e.state.resolution_steps < 500);
    }
}

#[test]
fn nested_death_and_a_choice_resume_once_after_the_outer_last_words() {
    for owner in [0, 1] {
        let mut e = game(owner);
        let colonel = summon(&mut e, owner, 10952110);
        let wilbert = summon(&mut e, owner, WILBERT);
        let other = summon(&mut e, 1 - owner, FILLER);
        // Synthetic choose-one grant exercises both continuations of a
        // real destroy effect, without relying on an RNG choice of victim.
        let grant = bundle().operations_for(999956, Trigger::LastWords).clone();
        e.find_unit_mut(other).unwrap().granted_last_words.push(grant);
        e.pm(owner).health = 15;
        e.pm(1 - owner).health = 15;
        let hand = e.p(1 - owner).hand.len();
        for id in [colonel, wilbert] {
            e.attempt_effect_destroy_unit(id, 1 - owner, None, None).unwrap();
        }
        e.stabilize().unwrap();
        assert_eq!(e.p(owner).health, 17);
        assert_eq!(e.p(owner).board.len(), 2);
        assert!(e.p(1 - owner).board.is_empty());
        assert_eq!(e.state.pending_choice().unwrap().player_index, 1 - owner);
        for opt in ["heal", "draw"] {
            let mut branch = e.clone();
            branch
                .apply(&swb_core::state::Command::Choose {
                    player_index: 1 - owner,
                    option_id: format!("choose_one:{opt}").into(),
                })
                .unwrap();
            assert_eq!(branch.p(1 - owner).hand.len(), hand + usize::from(opt == "draw"));
            assert_eq!(branch.p(1 - owner).health, 15 + i64::from(opt == "heal"));
            assert_eq!(branch.state.destroyed_followers.len(), 3);
            assert_eq!(branch.p(owner).board.len(), 2);
            assert!(branch.resolution().suspended_batch.is_none() && branch.resolution().deferred_death_batches.is_empty());
            assert!(
                branch.state.pending_choice().is_none()
                    && branch.state.effect_stack().is_empty()
                    && branch.state.event_queue().is_empty()
            );
        }
    }
}
