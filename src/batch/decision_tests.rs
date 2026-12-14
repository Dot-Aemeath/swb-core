use super::*;
use crate::bundle::load_bundle;
use crate::env::{END_TURN, PLAY_OFFSET};

fn slot() -> Slot {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![b.card(10001110).unwrap(); 40];
    let mut env = Env::new(deck.clone(), 2, deck, 3, 1);
    env.core.cfg.enable_mulligan = false;
    env.reset(1).unwrap();
    Slot::new(env, 1)
}

fn layout() -> Layout<'static> {
    Layout { oracle_format: OracleFormat::None, ..Layout::V3 }
}

fn rows<'a>(obs: &'a mut [u8], mask: &'a mut [u8], dp: &'a mut [u8]) -> Bufs<'a> {
    Bufs { layout: layout(), obs, mask, oracle: None, players: Some(dp) }
}

#[test]
fn a_change_visible_in_v3_does_not_reuse_tried_actions() {
    let mut s = slot();
    let me = s.env.decision_player();
    s.env.core.pm(me).mana = 2;
    s.env.core.pm(me).max_mana = 2;
    let mut obs = [0; OBS_V3_SIZE];
    let mut mask = [0; ACTION_SIZE];
    let format = layout();
    assert_eq!(write_obs_mask(&mut s, &format, &mut obs, None, &mut mask), Ok(()));
    assert_eq!(mask[PLAY_OFFSET], 1);
    let before = obs;
    let first = s.last_hash;
    bit_set(s.visited.entry(first).or_default(), PLAY_OFFSET);
    assert_eq!(write_obs_mask(&mut s, &format, &mut obs, None, &mut mask), Ok(()));
    assert_eq!(mask[PLAY_OFFSET], 0);
    assert_eq!(mask[END_TURN], 1);
    s.env.core.pm(me).hand[0].public_known = true;
    assert_eq!(write_obs_mask(&mut s, &format, &mut obs, None, &mut mask), Ok(()));
    assert_eq!(obs[..OBS_SIZE], before[..OBS_SIZE]);
    assert_ne!(obs[984], before[984]);
    assert_eq!(mask[PLAY_OFFSET], 1);
    assert_ne!(s.last_hash, first);
}

#[test]
fn negative_actions_are_illegal_even_when_end_turn_is_legal() {
    for action in [-1, i64::MIN, 112, i64::MAX, 0] {
        let pool = Pool::new(vec![slot()], 1);
        let mut obs = [0; OBS_V3_SIZE];
        let mut mask = [0; ACTION_SIZE];
        let (mut dp, mut done, mut reward) = ([0u8], [0u8], [0f32]);
        pool.reset(0..1, rows(&mut obs, &mut mask, &mut dp)).unwrap();
        assert_eq!(mask[END_TURN], 1);
        pool.step(
            0..1,
            rows(&mut obs, &mut mask, &mut dp),
            Step { actions: &[action], reward: &mut reward, done: &mut done },
        )
        .unwrap();
        let illegal = u8::from(action != 0);
        assert_eq!(pool.with_slot(0, |s| s.error).unwrap(), Some(illegal), "action {action}");
        assert_eq!(done[0], illegal);
        assert_eq!(reward[0], 0.);
    }
}

#[test]
fn truncation_survives_auto_reset_but_not_the_next_step_or_explicit_reset() {
    let mut limited = slot();
    limited.env.max_agent_steps = Some(1);
    let pool = Pool::new(vec![limited, slot(), slot()], 2);
    let mut obs = [0; OBS_V3_SIZE * 3];
    let mut mask = [0; ACTION_SIZE * 3];
    let (mut dp, mut done, mut reward) = ([0u8; 3], [0u8; 3], [0f32; 3]);
    let mut actions = [END_TURN as i64, END_TURN as i64, -1];
    let flags = || {
        let mut out = vec![];
        pool.each_slot(|s| out.push((s.last_truncated, s.error, s.env.truncated))).unwrap();
        out
    };
    pool.reset(0..3, rows(&mut obs, &mut mask, &mut dp)).unwrap();
    pool.step(0..3, rows(&mut obs, &mut mask, &mut dp), Step { actions: &actions, reward: &mut reward, done: &mut done })
        .unwrap();
    assert_eq!(done, [1, 0, 1]);
    assert_eq!(reward, [0.; 3]);
    assert_eq!(flags(), [(true, 0, false), (false, 0, false), (false, 1, false)]);
    pool.each_slot(|s| assert_eq!(s.terminal_turn, None)).unwrap();
    actions[0] = -1;
    pool.step(0..3, rows(&mut obs, &mut mask, &mut dp), Step { actions: &actions, reward: &mut reward, done: &mut done })
        .unwrap();
    assert_eq!(flags()[0], (false, 1, false));
    actions[0] = END_TURN as i64;
    pool.step(0..3, rows(&mut obs, &mut mask, &mut dp), Step { actions: &actions, reward: &mut reward, done: &mut done })
        .unwrap();
    assert!(flags()[0].0);
    pool.reset(0..3, rows(&mut obs, &mut mask, &mut dp)).unwrap();
    assert_eq!(flags(), [(false, 0, false); 3]);
}

#[test]
fn terminal_clock_includes_the_incoming_draw_and_is_local_to_a_slot() {
    let mut draw_loss = slot();
    let next = 1 - draw_loss.env.decision_player();
    draw_loss.env.core.pm(next).deck.clear();
    let last = draw_loss.env.core.turn() + 1;
    let mut current_loss = slot();
    let me = current_loss.env.decision_player();
    let deck = vec![crate::engine::rb().card(10001110).unwrap(); 40];
    let hand = current_loss.env.core.pm(me);
    hand.deck.clear();
    hand.hand.clear();
    hand.mana = 1;
    let spell = crate::engine::rb().card(10031310).unwrap();
    current_loss.env.core.append_hand_card(me, crate::state::DeckEntry::plain(spell), crate::state::CardOrigin::Deck, None);
    let now = current_loss.env.core.turn();
    let pool = Pool::new(vec![draw_loss, slot(), current_loss], 2);
    let mut obs = [0; OBS_V3_SIZE * 3];
    let mut mask = [0; ACTION_SIZE * 3];
    let (mut dp, mut done, mut reward) = ([0u8; 3], [0u8; 3], [0f32; 3]);
    let actions = [END_TURN as i64, END_TURN as i64, PLAY_OFFSET as i64];
    let clocks = || {
        let mut out = vec![];
        pool.each_slot(|s| out.push(s.terminal_turn)).unwrap();
        out
    };
    pool.step(0..3, rows(&mut obs, &mut mask, &mut dp), Step { actions: &actions, reward: &mut reward, done: &mut done })
        .unwrap();
    assert_eq!(done, [1, 0, 1]);
    assert_eq!(reward, [1., 0., -1.]);
    assert_eq!(clocks(), [Some(last), None, Some(now)]);
    pool.step(
        0..1,
        rows(&mut obs[..OBS_V3_SIZE], &mut mask[..ACTION_SIZE], &mut dp[..1]),
        Step { actions: &actions[..1], reward: &mut reward[..1], done: &mut done[..1] },
    )
    .unwrap();
    assert_eq!(clocks(), [None, None, Some(now)]);
    assert!(pool.reconfigure_slot(2, deck.clone(), 2, deck, 2, 517).unwrap());
    assert_eq!(clocks(), [None, None, None]);
    pool.reset(0..3, rows(&mut obs, &mut mask, &mut dp)).unwrap();
    assert_eq!(clocks(), [None, None, None]);
}

#[test]
fn invalid_columns_and_ranges_fail_before_the_first_write() {
    let pool = Pool::new((0..7).map(|_| slot()).collect(), 3);
    let mut obs = [213; OBS_V3_SIZE * 3];
    let mut mask = [213; ACTION_SIZE * 3];
    let mut dp = [213; 3];
    let mut done = [213; 3];
    let mut reward = [213.; 3];
    let acts = [END_TURN as i64; 3];
    let before = pool.with_slot(3, |s| s.env.core.turn()).unwrap();
    for bad in 0..10 {
        let n = |column| if bad == column { 2 } else { 3 };
        let range = match bad {
            7 => 5..8,
            8 => std::ops::Range { start: 2, end: 1 },
            _ => 2..5,
        };
        let mut out = rows(&mut obs[..OBS_V3_SIZE * n(0)], &mut mask[..ACTION_SIZE * n(1)], &mut dp[..n(2)]);
        if bad == 6 {
            out.players = None;
        }
        if bad == 9 {
            out.layout = Layout::V3;
        }
        let step = Step { actions: &acts[..n(3)], reward: &mut reward[..n(4)], done: &mut done[..n(5)] };
        assert!(pool.step(range, out, step).is_err(), "bad column {bad}");
    }
    assert!(pool.reset(2..5, rows(&mut obs, &mut mask[..2], &mut dp)).is_err());
    pool.step(7..7, rows(&mut [], &mut [], &mut []), Step { actions: &[], reward: &mut [], done: &mut [] }).unwrap();
    pool.each_slot(|s| {
        assert_eq!(Some(s.env.core.turn()), before);
        assert_eq!((s.env.agent_steps, s.seed, s.episodes), (0, 1, 0));
    })
    .unwrap();
    assert!(obs.iter().chain(&mask).chain(&dp).chain(&done).all(|&v| v == 213));
    assert_eq!(reward, [213.; 3]);
}

#[test]
fn uneven_middle_slice_writes_each_row_once_at_local_offset() {
    for t in [1, 2, 3, 6, 32] {
        let pool = Pool::new((0..17).map(|_| slot()).collect(), t);
        let mut obs = [0; OBS_V3_SIZE * 11];
        let mut mask = [0; ACTION_SIZE * 11];
        let mut dp = [2; 11];
        let mut done = [2; 11];
        let mut reward = [1.; 11];
        let mut acts = [END_TURN as i64; 11];
        acts[0] = -1;
        acts[8] = -1;
        pool.step(3..14, rows(&mut obs, &mut mask, &mut dp), Step { actions: &acts, reward: &mut reward, done: &mut done })
            .unwrap();
        for i in 0..17 {
            let bad = i == 3 || i == 11;
            let touched = (3..14).contains(&i);
            pool.with_slot(i, |s| {
                assert_eq!(s.error, u8::from(bad));
                assert_eq!(s.episodes, u64::from(bad));
                assert_eq!(s.seed, if bad { 18 } else { 1 });
                assert_eq!(s.env.agent_steps, if touched && !bad { 1 } else { 0 });
                if touched {
                    let row = i - 3;
                    assert_eq!(dp[row], s.env.decision_player() as u8);
                    assert_eq!(done[row], u8::from(bad));
                    assert_eq!(reward[row], 0.);
                    assert_eq!(mask[row * ACTION_SIZE + END_TURN], 1);
                }
            })
            .unwrap()
            .unwrap();
        }
    }
}

#[test]
fn failing_inspection_cannot_poison_a_batch() {
    let pool = Pool::try_new(vec![slot(), slot()], 2).unwrap();
    assert!(pool.with_slot(0, |_| panic!("failed inspection")).is_err());
    assert!(pool.each_slot(|_| panic!("failed iteration")).is_err());
    assert_eq!(pool.with_slot(0, |s| s.seed), Ok(Some(1)));
    assert_eq!(pool.with_slot(2, |s| s.seed), Ok(None));
    let mut seen = 0;
    pool.each_slot(|_| seen += 1).unwrap();
    assert_eq!(seen, 2);
}

#[test]
fn invalid_history_quarantines_only_one_row_until_reset() {
    use crate::state::{hist_mut, PubCard};
    for threads in [1, 2] {
        let mut bad = slot();
        hist_mut(&mut bad.env.core.public_log).push(PubCard { owner: 0, kind: 1, turn: 1, card: u16::MAX });
        let pool = Pool::try_new(vec![slot(), bad], threads).unwrap();
        for _ in 0..2 {
            let mut obs = [234; 2 * OBS_V4_SIZE];
            let mut oracle = [234; 2 * ORACLE_V4_SIZE];
            let mut mask = [234; 2 * ACTION_SIZE];
            let mut dp = [234; 2];
            let mut reward = [123.0; 2];
            let mut done = [234; 2];
            pool.step(
                0..2,
                Bufs {
                    layout: Layout::V4,
                    obs: &mut obs,
                    oracle: Some(&mut oracle),
                    mask: &mut mask,
                    players: Some(&mut dp),
                },
                Step { actions: &[END_TURN as i64; 2], reward: &mut reward, done: &mut done },
            )
            .unwrap();
            assert_eq!(done, [0, 1]);
            assert_eq!(reward[1], 0.0);
            assert_eq!(dp[1], 0);
            assert_eq!(mask[END_TURN], 1);
            assert!(obs[OBS_V4_SIZE..]
                .iter()
                .chain(&oracle[ORACLE_V4_SIZE..])
                .chain(&mask[ACTION_SIZE..])
                .all(|&v| v == 0));
            assert_eq!(pool.with_slot(0, |s| (s.error, s.is_quarantined())), Ok(Some((0, false))));
            assert_eq!(
                pool.with_slot(1, |s| (s.error, s.terminal_turn, s.last_truncated, s.is_quarantined())),
                Ok(Some((3, None, false, true)))
            );
        }
        let mut mask = [0; ACTION_SIZE];
        pool.reset(1..2, rows(&mut [0; OBS_V3_SIZE], &mut mask, &mut [0])).unwrap();
        assert_eq!(mask[END_TURN], 1);
        assert_eq!(pool.with_slot(1, |s| (s.error, s.is_quarantined())), Ok(Some((0, false))));
        assert_eq!(pool.with_slot(0, |s| s.env.agent_steps), Ok(Some(2)));
    }
}
