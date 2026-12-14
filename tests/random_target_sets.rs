//! One random group is sampled without replacement. Repeated effects re-roll.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{CardOrigin, Command};

const MARLON: i64 = 10811110;
const AXIA: i64 = 10374110;
const FILLER: i64 = 10001110;

fn card(cid: i64) -> Card {
    bundle().card(cid).unwrap()
}

fn game(active: i64) -> Engine {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let cfg = GameConfig { starting_player: Some(active), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(
        vec![card(FILLER); 40],
        vec![card(FILLER); 40],
        if active == 0 { 1 } else { 7 },
        if active == 0 { 7 } else { 1 },
        42,
        cfg,
    );
    e.reset(Some(42)).unwrap();
    e.pm(active).max_mana = 10;
    e.pm(active).mana = 10;
    e
}

fn summon(e: &mut Engine, owner: i64, cid: i64) -> i64 {
    let id = e.summon_follower_to_board(owner, card(cid), "effect_summon", CardOrigin::Deck).unwrap();
    e.resolve_event_queue().unwrap();
    e.stabilize().unwrap();
    id
}

fn play(e: &mut Engine, cid: i64) {
    let pi = e.state.active_player();
    let id = e.state.allocate_entity_id();
    let hand_index = e.p(pi).hand.len() as i64;
    e.pm(pi).hand.push(Engine::make_hand_card(card(cid), id, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: pi, hand_index, mode_id: "normal".into() }).unwrap();
}

#[test]
fn one_protected_follower_cannot_absorb_two_slots_in_a_random_group() {
    for pi in [0, 1] {
        let mut e = game(pi);
        let protected = summon(&mut e, 1 - pi, AXIA);
        summon(&mut e, 1 - pi, FILLER);
        summon(&mut e, 1 - pi, FILLER);
        let mut outcomes = [0; 4];
        // Three enemy followers minus Marlon = two distinct targets.
        for seed in 0..64 {
            let mut run = e.clone();
            run.rng.seed(seed);
            play(&mut run, MARLON);
            assert!(run.try_find_board_entity(protected).is_some());
            let destroyed = run.state.destroyed_followers.len();
            assert!((1..=2).contains(&destroyed), "seat {pi}, seed {seed}, destroyed {destroyed}");
            outcomes[destroyed] += 1;
        }
        assert!(outcomes[1] > 0 && outcomes[2] > 0, "the protected unit must still be eligible");
    }
}

#[test]
fn marlon_counts_followers_including_himself_and_clamps_negative_counts() {
    for pi in [0, 1] {
        for ally in 0..=4 {
            for enemy in 0..=5 {
                let mut e = game(pi);
                for _ in 0..ally {
                    summon(&mut e, pi, FILLER);
                }
                for _ in 0..enemy {
                    summon(&mut e, 1 - pi, FILLER);
                }
                play(&mut e, MARLON);
                assert_eq!(e.p(1 - pi).board.len(), enemy.min(ally + 1));
                assert_eq!(e.p(pi).board.len(), ally + 1);
            }
        }
    }
}

#[test]
fn two_explicit_random_hits_can_both_damage_the_only_follower() {
    for pi in [0, 1] {
        let mut e = game(pi);
        let id = summon(&mut e, 1 - pi, AXIA);
        let u = e.find_unit_mut(id).unwrap();
        u.health = 10;
        u.max_health = 10;
        play(&mut e, 10414120);
        assert_eq!(e.find_unit(id).unwrap().health, 2);
    }
}
