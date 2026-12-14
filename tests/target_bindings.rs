#![cfg(feature = "environment")]

//! Target eligibility is tested at selection. A later effect on "that
//! follower" follows the selected object, even if it lost an ability.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::{Env, CHOICE_OFFSET, END_TURN, EVOLVE_OFFSET, PLAY_OFFSET};
use swb_core::state::{CardOrigin, DeckEntry};
use swb_core::targeting::target_candidates;
use swb_core::types::{CandidateExtreme, EffectKind, TargetKind, Trigger};

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn game(pi: i64, hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![card(10001110); 40];
    let class = hand.first().map_or(4, |&id| card(id).class_id.max(1));
    let mut e = Env::new(deck.clone(), if pi == 0 { class } else { 6 }, deck, if pi == 0 { 6 } else { class }, 23);
    e.core.cfg.enable_mulligan = false;
    e.core.cfg.starting_player = Some(pi);
    e.reset(23).unwrap();
    let p = e.core.pm(pi);
    p.hand.clear();
    p.mana = 10;
    p.max_mana = 10;
    for &id in hand {
        e.core.append_hand_card(pi, DeckEntry::plain(card(id)), CardOrigin::Deck, None);
    }
    e
}

fn follower(e: &mut Env, owner: i64, id: i64) -> i64 {
    let uid = e.core.summon_follower_to_board(owner, card(id), "effect_summon", CardOrigin::Deck).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    uid
}

const LLOYD: i64 = 90074120;
const HIMEKA: i64 = 10364110;
const AMBUSH: i64 = 10122140;
const REAPER: i64 = 10151310;
const DEMON: i64 = 10651110;

#[test]
fn the_second_reaper_target_is_chosen_before_any_last_words() {
    for pi in [0, 1] {
        for hp in [20, 1] {
            let mut e = game(pi, &[REAPER]);
            e.core.pm(pi).health = hp;
            let demon = follower(&mut e, pi, DEMON);
            follower(&mut e, pi, 10001110);
            follower(&mut e, 1 - pi, 10001110);
            let foe = follower(&mut e, 1 - pi, 10001110);
            e.step(PLAY_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            assert!(e.core.p(pi).hand.is_empty(), "the second choice leaked the draw");
            assert_eq!(e.core.p(pi).health, hp);
            assert!(e.core.try_find_board_entity(demon).is_some());
            assert!(e.core.state.death_queue.is_empty());
            let req = e.core.state.pending_choice().unwrap();
            assert_eq!(req.options[1].entity_id, Some(foe));
            e.step(CHOICE_OFFSET + 1).unwrap();
            assert_eq!(e.core.p(pi).health, hp - 1);
            assert_eq!(e.core.p(pi).hand.len(), 1);
            assert_eq!(e.core.state.winner(), if hp == 1 { Some(1 - pi) } else { None });
            assert_eq!(e.core.state.death_queue.len(), 1);
            let batch = &e.core.state.death_queue[0];
            assert_eq!(batch.records.len(), 2);
            for id in [demon, foe] {
                assert!(batch.records.iter().any(|r| r.entity_id == id));
            }
        }
    }
}

#[test]
fn reaper_requires_one_target_each_but_individual_immunity_is_respected() {
    for pi in [0, 1] {
        for immune in [pi, 1 - pi] {
            let mut e = game(pi, &[REAPER]);
            assert!(!e.clone().action_mask().unwrap()[PLAY_OFFSET]);
            let a = follower(&mut e, pi, 10001110);
            follower(&mut e, 1 - pi, AMBUSH);
            assert!(!e.clone().action_mask().unwrap()[PLAY_OFFSET]);
            let b = follower(&mut e, 1 - pi, 10001110);
            let protected = if immune == pi { a } else { b };
            e.core.find_unit_mut(protected).unwrap().effect_destroy_immunity = true;
            e.step(PLAY_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            e.step(CHOICE_OFFSET).unwrap();
            for id in [a, b] {
                assert_eq!(e.core.try_find_board_entity(id).is_some(), protected == id);
            }
        }
    }
}

#[test]
fn the_second_reaper_choice_keeps_the_first_pick_visible_only_to_its_chooser() {
    use swb_core::obs::{encode_v3, OBS_V3_SIZE};
    use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE, V4_ACTIONS_OFF, V4_CHOICE_OFF, V4_CHOICE_STRIDE};
    let obs = |e: &mut Env, seat: i64| {
        let mut a = vec![0; OBS_V3_SIZE];
        let mut b = vec![0; OBS_V4_SIZE];
        encode_v3(&e.core, seat, &mut a).unwrap();
        encode_v4(e, seat, &mut b).unwrap();
        (a, b)
    };
    for pi in [0, 1] {
        let mut a = game(pi, &[REAPER]);
        a.core.pm(pi).health = 1;
        follower(&mut a, pi, DEMON);
        follower(&mut a, pi, 10001110);
        follower(&mut a, 1 - pi, 10001110);
        follower(&mut a, 1 - pi, 10001110);
        a.step(PLAY_OFFSET).unwrap();
        let mut b = a.clone();
        a.step(CHOICE_OFFSET).unwrap();
        b.step(CHOICE_OFFSET + 1).unwrap();
        let x = obs(&mut a, pi);
        let y = obs(&mut b, pi);
        assert_eq!(obs(&mut a, 1 - pi), obs(&mut b, 1 - pi));
        let mask = a.action_mask().unwrap();
        assert_eq!(mask, b.action_mask().unwrap());
        assert_eq!(mask.iter().filter(|&&v| v).count(), 2);
        assert!(!mask[CHOICE_OFFSET + 2]);
        for (v3, v4) in [&x, &y] {
            assert_eq!(v3[30], 2);
            assert_eq!(v4[67], 2);
            assert_eq!(v4[V4_ACTIONS_OFF + 2 * (CHOICE_OFFSET + 2)], 0);
        }
        a.step(CHOICE_OFFSET).unwrap();
        b.step(CHOICE_OFFSET).unwrap();
        assert_eq!(a.core.state.winner(), Some(1 - pi));
        assert_eq!(b.core.state.winner(), None);
        assert_eq!((x.0 != y.0, x.1 != y.1), (true, true), "v3/v4 must show the prior selection");
        assert_eq!((x.0[224 + 2 * 4 + 1], y.0[224 + 2 * 4 + 1]), (0, 1));
        let off = V4_CHOICE_OFF + 2 * V4_CHOICE_STRIDE;
        assert_eq!((x.1[off + 1], y.1[off + 1]), (0, 1));
        assert_eq!(x.1[off + 5] & 1, 1);
    }
}

#[test]
fn istyndet_destroys_the_pair_before_resolving_either_last_words() {
    for pi in [0, 1] {
        for (own, enemy, immune) in [(true, true, false), (true, false, false), (false, true, false), (true, true, true)] {
            let mut e = game(pi, &[]);
            let def = bundle().emblem_def("istyndet_vs_mitilykket").unwrap();
            e.core.add_emblem_to_player(pi, def, card(10954110)).unwrap();
            if own {
                follower(&mut e, pi, DEMON);
            }
            if enemy {
                let id = follower(&mut e, 1 - pi, 10001110);
                e.core.find_unit_mut(id).unwrap().effect_destroy_immunity = immune;
            }
            e.step(END_TURN).unwrap();
            assert_eq!(e.core.state.death_queue.len(), usize::from(own));
            if own {
                assert_eq!(e.core.state.death_queue[0].records.len(), 1 + usize::from(enemy && !immune));
            }
            assert!(e.core.p(pi).board.is_empty());
            assert_eq!(e.core.p(1 - pi).board.len(), usize::from(enemy && (!own || immune)));
            assert_eq!(e.core.p(pi).hand.len(), usize::from(own));
            assert_eq!(e.core.p(pi).health, 20 - i64::from(own));
        }
    }
}

#[test]
fn silencing_one_forced_target_does_not_redirect_the_follow_up_damage() {
    for pi in [0, 1] {
        for (cid, damage) in [(10433110, 3), (10861110, 2)] {
            for pick in [0, 1] {
                let mut e = game(pi, &[cid]);
                e.core.pm(pi).turns_started = 8;
                let first = follower(&mut e, 1 - pi, LLOYD);
                let filler = follower(&mut e, 1 - pi, 10001110);
                let last = follower(&mut e, 1 - pi, LLOYD);
                let ids = [first, last];
                e.step(PLAY_OFFSET).unwrap();
                if cid == 10861110 {
                    e.step(EVOLVE_OFFSET).unwrap();
                }
                let offered = &e.core.state.pending_choice().unwrap().options;
                assert_eq!(offered.iter().map(|o| o.entity_id.unwrap()).collect::<Vec<_>>(), ids);
                e.step(CHOICE_OFFSET + pick).unwrap();
                let target = e.core.find_unit(ids[pick]).unwrap();
                assert!(target.printed_abilities_removed && !target.has_guard());
                assert_eq!(target.health, 6 - damage, "{cid}, pick {pick}, player {pi}");
                let other = e.core.find_unit(ids[1 - pick]).unwrap();
                assert!(other.forces_enemy_ability_target());
                assert_eq!(other.health, 6);
                assert!(e.core.try_find_board_entity(filler).is_some());
            }
        }
    }
}

#[test]
fn a_third_lloyd_cannot_intercept_beelzebubs_two_bound_targets() {
    for pi in [0, 1] {
        let mut e = game(pi, &[10474120]);
        let ids = [follower(&mut e, 1 - pi, LLOYD), follower(&mut e, 1 - pi, LLOYD), follower(&mut e, 1 - pi, LLOYD)];
        e.step(PLAY_OFFSET).unwrap();
        e.step(CHOICE_OFFSET).unwrap();
        assert_eq!(e.core.state.pending_choice().unwrap().options[0].entity_id, Some(ids[1]));
        e.step(CHOICE_OFFSET).unwrap();
        assert_eq!(e.core.p(1 - pi).board.len(), 1);
        assert_eq!(e.core.find_unit(ids[2]).unwrap().health, 6);
        assert!(e.core.find_unit(ids[2]).unwrap().forces_enemy_ability_target());
    }
}

#[test]
fn himeka_binds_random_ambush_for_both_the_ban_and_end_of_turn_banish() {
    for pi in [0, 1] {
        for cid in [AMBUSH, 10001110] {
            let mut e = game(pi, &[HIMEKA]);
            let target = follower(&mut e, 1 - pi, cid);
            e.step(PLAY_OFFSET).unwrap();
            e.step(END_TURN).unwrap();
            let t = e.core.find_unit(target).unwrap();
            assert!(t.can_attack);
            assert!(!t.can_attack_leader() && !t.can_attack_units(), "target {cid}");
            assert_eq!(t.ambush_active, cid == AMBUSH);
            e.step(END_TURN).unwrap();
            assert!(e.core.p(1 - pi).board.is_empty());
            assert_eq!(e.core.p(1 - pi).banished.len(), 1);
        }
    }
}

#[test]
fn only_manual_candidates_exclude_enemy_ambush_before_ranking() {
    for pi in [0, 1] {
        let mut e = game(pi, &[]);
        let hidden = follower(&mut e, 1 - pi, AMBUSH);
        let open = follower(&mut e, 1 - pi, 10001110);
        let mut op = (**bundle()
            .operations_for(10433110, Trigger::Fanfare)
            .iter()
            .find(|op| op.kind == EffectKind::RemoveAllAbilities)
            .unwrap())
        .clone();
        op.candidate_extreme = Some(CandidateExtreme::Leftmost);
        for (who, kind, want) in [
            (pi, TargetKind::EnemyUnit, open),
            (pi, TargetKind::RandomEnemyUnit, hidden),
            (1 - pi, TargetKind::OwnUnit, hidden),
        ] {
            op.target = kind;
            assert_eq!(target_candidates(&op, who, &e.core.state.players, None), vec![want]);
            assert_eq!(e.core.target_options(&op, who, None)[0].entity_id, Some(want));
        }
    }
}
