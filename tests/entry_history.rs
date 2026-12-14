#![cfg(feature = "search")]

//! Entry counters are public even if the original followers have
//! left play and their individual history slots have rolled over.
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, PLAY_OFFSET, SUPER_EVOLVE_OFFSET};
use swb_core::kw::Rt;
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view, LiveBoard, LiveSide, LiveSpec, LiveUnit};

const ARTIFACTS: [i64; 11] =
    [90071130, 90071140, 90071150, 90071160, 90072110, 90072120, 90073110, 90073120, 90073130, 90074110, 90074150];
const MIU: i64 = 10774120;
const SUBJECT: i64 = 10931110;
const DRACHE: i64 = 10844110;
const ANCIENT: i64 = 90071140;
const FILLER: i64 = 10001110;

fn position(card: i64, mut history: Vec<i64>, target: bool) -> Env {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    history.extend([FILLER; 10]);
    let me = LiveSide {
        class_id: b.card(card).unwrap().class_id,
        turns_started: 10,
        hp: 20,
        pp: 10,
        max_pp: 10,
        evo: 0,
        super_evo: 1,
        hand: vec![card],
        cooperation: Some(history.len() as i64),
        entered: history,
        deck: vec![FILLER; 5],
        ..Default::default()
    };
    let mut opp = LiveSide {
        class_id: 7,
        hp: 20,
        turns_started: 9,
        deck_count: 7,
        entered: ARTIFACTS.to_vec(),
        ..Default::default()
    };
    if target {
        opp.board.push(LiveBoard::from(LiveUnit { card: FILLER, atk: 1, hp: 20, ..Default::default() }));
    }
    build(&LiveSpec { me, opp, ..Default::default() }).unwrap()
}

fn inputs(e: &mut Env, seat: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v3(&e.core, seat, &mut v3).unwrap();
    encode_v4(e, seat, &mut v4).unwrap();
    (v3, v4)
}

#[test]
fn the_third_name_arrives_between_evolve_and_super_evolve() {
    // Both histories contain two distinct names. Only the second adds a
    // new one when Miu evolves. The opponent's entries do not contribute.
    let mut a = position(MIU, vec![90071130, ANCIENT], false);
    let mut b = position(MIU, vec![90071130, 90071150], false);
    for e in [&mut a, &mut b] {
        e.step(PLAY_OFFSET).unwrap();
        assert!(!e.action_mask().unwrap()[ATTACK_OFFSET]);
    }
    assert_eq!(a.action_mask().unwrap(), b.action_mask().unwrap());
    let before = [0, 1].map(|s| (inputs(&mut a, s), inputs(&mut b, s)));
    for (e, storm) in [(&mut a, false), (&mut b, true)] {
        let mut restored = build(&view(e, 0, 17).unwrap()).unwrap();
        for g in [e, &mut restored] {
            g.step(SUPER_EVOLVE_OFFSET).unwrap();
            let board = &g.core.p(0).board;
            assert_eq!(board[1].definition().card_id, ANCIENT);
            assert_eq!(board[0].as_unit().unwrap().has_rt(Rt::Storm), storm);
            assert_eq!(g.action_mask().unwrap()[ATTACK_OFFSET], storm);
        }
    }
    for (side, (left, right)) in before.into_iter().enumerate() {
        assert!(
            left.0 != right.0 && left.1 != right.1,
            "seat {side}: same V3 {}, same V4 {}",
            left.0 == right.0,
            left.1 == right.1
        );
    }
}

#[test]
fn ten_later_followers_must_not_erase_the_fifth_subject_or_second_drache() {
    for (card, count) in [(SUBJECT, 5), (DRACHE, 2)] {
        let mut full = position(card, vec![card; count], false);
        let mut history = vec![card; count];
        history[0] = FILLER;
        let mut fewer = position(card, history, false);
        assert_eq!(full.action_mask().unwrap(), fewer.action_mask().unwrap());
        let a = inputs(&mut full, 0);
        let b = inputs(&mut fewer, 0);
        for (e, met) in [(&mut full, true), (&mut fewer, false)] {
            e.step(PLAY_OFFSET).unwrap();
            let u = e.core.p(0).board[0].as_unit().unwrap();
            if card == SUBJECT {
                assert_eq!((u.attack, u.health), if met { (5, 5) } else { (2, 2) });
            } else {
                assert_eq!(u.evolved, met);
                assert_eq!(u.attack, bundle().card(card).unwrap().attack.unwrap() + if met { 4 } else { 1 });
            }
        }
        assert!(a.0 != b.0 && a.1 != b.1, "card {card}: same V3 {}, same V4 {}", a.0 == b.0, a.1 == b.1);
    }
}

#[test]
fn every_subset_and_both_count_limits_leave_all_history_events_intact() {
    use swb_core::state::{hist_mut, PubCard};
    let mut env = position(MIU, vec![], false);
    for i in 0..45 {
        for side in 0..2u8 {
            hist_mut(&mut env.core.public_log).push(PubCard {
                owner: side,
                kind: 1 + (i + side) % 5,
                turn: i / 3 + 1,
                card: 1 + (i + side) as u16,
            });
        }
    }
    for bits in 0..2048u16 {
        hist_mut(&mut env.core.state.follower_entries).clear();
        let mut expected = [(0, 0, 0); 2];
        for (s, item) in expected.iter_mut().enumerate() {
            let mask = if s == 0 { bits } else { bits ^ 2047 };
            let subjects = mask as usize % 7;
            let drache = if mask == 2047 { 260 } else { mask as usize % 21 };
            *item = (mask, subjects.min(5) as u8, drache.min(255) as u8);
            let ids = ARTIFACTS.into_iter().enumerate().filter_map(|(i, x)| (mask >> i & 1 == 1).then_some(x));
            for card in ids
                .clone()
                .chain(ids)
                .chain(std::iter::repeat_n(SUBJECT, subjects))
                .chain(std::iter::repeat_n(DRACHE, drache))
            {
                env.core.record_follower_entry(s as i64, bundle().card(card).unwrap(), "effect_summon");
            }
        }
        for viewer in [0, 1] {
            let (v3, v4) = inputs(&mut env, viewer);
            for s in 0..2 {
                let owner = viewer as usize ^ s;
                let off = 634 + 160 * s;
                let [a, b, c, n, d, e]: [u8; 6] = std::array::from_fn(|i| v3[off + 4 * i] >> 4);
                assert_eq!((a as u16 + 16 * b as u16 + 256 * c as u16, n, d + 16 * e), expected[owner]);
                let off = 1718 + 4 * s;
                assert_eq!((u16::from_le_bytes([v4[off], v4[off + 1]]), v4[off + 2], v4[off + 3]), expected[owner]);
                for i in 0..40 {
                    let off = 496 + 160 * s + 4 * i;
                    let turn = 44 - i as u8;
                    let card = turn + owner as u8;
                    assert_eq!(
                        (v3[off], v3[off + 1], v3[off + 2] & 15, v3[off + 3]),
                        (card + 1, 0, 1 + card % 5, turn / 3 + 1)
                    );
                }
            }
        }
    }
}

#[test]
fn distinct_artifacts_include_all_eleven_names_and_ignore_duplicates() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let ids: Vec<_> = bundle().cards.iter().filter(|c| c.is_follower && c.tribe_id == 14).map(|c| c.card_id).collect();
    assert_eq!(ids, ARTIFACTS);
    for n in 0..=ids.len() {
        let history: Vec<_> = ids[..n].iter().copied().cycle().take(n * 2).collect();
        for card in [10773310, 10774110, 10771310, 10771120, 10772120, 10873310] {
            let mut e = position(card, history.clone(), true);
            e.step(PLAY_OFFSET).unwrap();
            if card == 10771310 {
                assert_eq!(e.core.state.pending_choice().is_none(), n >= 3);
                if n < 3 {
                    e.step(CHOICE_OFFSET).unwrap();
                }
                assert_eq!(e.core.p(0).hand.len(), if n < 3 { 1 } else { 2 });
                continue;
            }
            if e.core.state.pending_choice().is_some() {
                e.step(CHOICE_OFFSET).unwrap();
            }
            match card {
                10773310 | 10774110 => {
                    assert_eq!(e.core.p(1).board[0].as_unit().unwrap().health, 20 - n as i64);
                    assert_eq!(e.core.p(1).health, if card == 10773310 { 19 } else { 20 });
                }
                10771120 => assert_eq!(e.core.p(0).board.len(), if n >= 3 { 3 } else { 2 }),
                10772120 => assert_eq!(e.core.p(0).board.len(), if n >= 3 { 3 } else { 1 }),
                10873310 => assert_eq!(e.core.p(0).evolution_points, i64::from(n >= 3)),
                _ => unreachable!(),
            }
        }
    }
}
