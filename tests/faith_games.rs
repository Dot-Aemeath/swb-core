#![cfg(feature = "search")]

//! Starting with valid decks, repeatedly pay for each faith. The ordinary
//! mixed-deck corpus seldom gets to five Enhances or ten evolutions.
use swb_core::bundle::load_bundle;
use swb_core::env::*;
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::rng::Rng;
use swb_core::state::{ChoiceKind, Phase};

const SOURCES: [i64; 5] = [10614120, 10624120, 10634120, 10354110, 10664120];
const CLASSES: [i64; 5] = [1, 2, 3, 5, 6];
const CARDS: [[i64; 14]; 5] = [
    [
        10614120, 11011310, 10401120, 10403110, 10414110, 10414120, 10801120, 10611120, 10203120, 10011130, 10112130,
        10411310, 10702110, 10212120,
    ],
    [
        10624120, 10001110, 10621110, 10622110, 10622310, 10623310, 10421110, 10522310, 10223110, 10203120, 10923310,
        11021110, 10121140, 10123120,
    ],
    [
        10634120, 10631110, 10631310, 10632110, 10632310, 10633110, 10633310, 10634110, 10031310, 10031210, 10131310,
        10231120, 10334110, 10531310,
    ],
    [
        10354110, 10051310, 10351110, 10352110, 10352210, 10353110, 10353310, 10403110, 10452130, 10653310, 10803310,
        10852310, 10854110, 10954120,
    ],
    [
        10664120, 10661310, 10663210, 10664110, 10161210, 10163210, 10362210, 10362220, 10062210, 10162210, 10703210,
        10661210, 10462210, 10961210,
    ],
];

fn setup(which: usize, seed: u64) -> Env {
    let ids = CARDS[which].iter().flat_map(|&x| [x; 3]).take(40).collect::<Vec<_>>();
    let class = CLASSES[which];
    let pile = validate_constructed_deck(&ids, class).unwrap();
    let mut env = Env::new(pile.clone(), class, pile, class, seed);
    env.reset(seed).unwrap();
    env.core.record_events = true;
    env
}

// Keep the game going, exchange followers and prioritize the faith
// whenever it is payable. Use only the acting seat's own cards.
fn pick(e: &mut Env, which: usize, rng: &mut Rng) -> usize {
    let mask = e.action_mask().unwrap();
    let p = e.core.p(e.decision_player());
    let faith = p.faiths[0].value;
    let mut options = mask.iter().enumerate().filter_map(|(a, &ok)| ok.then_some(a)).collect::<Vec<_>>();
    if e.core.state.phase() != Phase::Main || !mask[END_TURN] {
        return options[rng.below(options.len())];
    }
    rng.shuffle(&mut options);
    let rank = |a: usize| -> i32 {
        if a == END_TURN {
            return 5;
        }
        if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&a) {
            return if (a - ATTACK_OFFSET).is_multiple_of(TARGETS_PER_ATTACKER) { 0 } else { 90 };
        }
        if let Some(i) = if (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a) {
            Some(a - EVOLVE_OFFSET)
        } else if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) {
            Some(a - SUPER_EVOLVE_OFFSET)
        } else {
            None
        } {
            let cid = p.board[i].definition().card_id;
            if which == 1 {
                return if cid == SOURCES[which] && faith >= 5 { 120 } else { 0 };
            }
            if which == 0 && a >= SUPER_EVOLVE_OFFSET && cid == 10414120 {
                return 115;
            }
            return if which == 0 && a >= SUPER_EVOLVE_OFFSET && p.super_evolution_points == 1 { 4 } else { 65 };
        }
        let (i, alt) = if (PLAY_OFFSET..ATTACK_OFFSET).contains(&a) {
            (a - PLAY_OFFSET, false)
        } else if (MODE_PLAY_OFFSET..SUPER_EVOLVE_OFFSET).contains(&a) {
            ((a - MODE_PLAY_OFFSET) / MAX_SPECIAL_MODES, true)
        } else {
            return 0;
        };
        let Some(c) = p.hand.get(i) else {
            return 0;
        };
        let cid = c.card_id();
        if cid == SOURCES[which] {
            return match which {
                0 | 3 if faith < 10 => 0,
                1 if faith < 5 => 0,
                4 if faith < 7 => 0,
                _ => 110,
            };
        }
        if which == 1 && alt {
            return 80;
        }
        if which == 1 && !alt && c.definition.is_follower && p.max_mana < 5 {
            return 0;
        }
        if which == 0 && cid == 10414120 && p.super_evolution_points > 0 && p.turns_started >= 6 {
            return 81;
        }
        if which == 0 && cid == 11011310 && !alt {
            return 0;
        }
        if which == 0 && cid == 10401120 && p.turns_started < 7 {
            return 0;
        }
        if which == 0 && matches!(cid, 10403110 | 11011310 | 10401120) {
            return 74;
        }
        if which == 3 && matches!(cid, 10051310 | 10803310 | 10852310 | 10452130 | 10653310) {
            return 61;
        }
        40
    };
    options.into_iter().max_by_key(|&a| rank(a)).unwrap()
}

#[derive(Default, Debug)]
struct Stats {
    games: usize,
    steps: usize,
    points: i64,
    spends: i64,
    upgraded_positions: usize,
    stacked: usize,
    max_points: i64,
}

fn audit(which: usize, seed: u64, counts: &mut Stats) {
    let mut e = setup(which, seed);
    let mut rng = Rng::new(seed);
    let mut expected = [0i64; 2];
    let mut paid = [0i64; 2];
    counts.games += 1;
    while !e.truncated && !e.core.terminated() {
        let a = pick(&mut e, which, &mut rng);
        let seat = e.decision_player() as usize;
        let at = format!("class {} seed {seed} step {} action {a} by {seat}", CLASSES[which], e.agent_steps);
        // Tome can replace itself when it destroys a friendly amulet.
        // Only the end-of-turn creation is paid for with faith.
        let ending = a == END_TURN || e.core.suspended_action() == Some("turn_end");
        let completed = e.core.state.pending_choice().is_some_and(|p| {
            p.choice_kind == ChoiceKind::Mode
                && p.selected_options.len() as i64 + 1 == p.target_count
                && p.options.iter().all(|o| o.option_id.starts_with("choose_one:"))
        });
        if which == 3 && completed {
            expected[seat] += 1;
            counts.points += 1;
        }
        e.core.recorded_events.clear();
        e.step(a).unwrap_or_else(|x| panic!("{at}: {x:?}"));
        counts.steps += 1;
        // A terminal effect may end the game before entry reactions.
        if e.core.terminated() || e.truncated {
            break;
        }
        for r in &e.core.recorded_events {
            let s = r.seat as usize;
            let point = match which {
                0 => matches!(r.kind, "follower_evolved" | "follower_super_evolved"),
                1 => r.kind == "card_played" && r.mode.as_deref().is_some_and(|id| id.starts_with("enhance_")),
                2 => r.kind == "follower_summoned" && r.card_id == Some(10631110),
                4 => r.kind == "amulet_destroyed",
                _ => false,
            };
            if point {
                expected[s] += 1;
                counts.points += 1;
            }
            if which == 4 && ending && matches!(r.kind, "card_added_to_hand" | "card_burned") && r.card_id == Some(90064320)
            {
                paid[s] += 1;
                counts.spends += 1;
            }
        }
        if which == 0 && (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) {
            expected[seat] -= 1;
            counts.points -= 1;
        }
        if e.core.state.phase() != Phase::Main || e.core.state.pending_choice().is_some() {
            continue;
        }
        let owner = e.decision_player();
        let mut obs = [0; OBS_V3_SIZE];
        let mut full = [0; OBS_V4_SIZE];
        encode_v3(&e.core, owner, &mut obs).unwrap();
        encode_v4(&mut e, owner, &mut full).unwrap();
        for s in 0..2 {
            let f = &e.core.p(s as i64).faiths[0];
            let side = s ^ owner as usize;
            let grants = f.mode_selection_bonus + f.granted_abilities.len() as i64;
            let pos = 512 + side * 24;
            assert_eq!(obs[290 + side] & 7, 1, "{at}");
            assert_eq!((obs[290 + side] >> 3) as i64, grants, "{at}");
            assert_eq!(obs[864 + side * 12] as i64, f.value, "{at}");
            assert_eq!(full[pos + 2] as i64, f.value, "{at}");
            assert_eq!(full[pos + 3] as i64 + full[pos + 4] as i64, grants, "{at}");
            counts.upgraded_positions += usize::from(grants > 0);
            counts.stacked += usize::from(grants > 1);
            counts.max_points = counts.max_points.max(f.value);
            if which != 4 {
                assert!(grants >= paid[s], "{at}: lost a grant");
                counts.spends += grants - paid[s];
                paid[s] = grants;
            }
            let cost = [10, 5, 0, 10, 10][which];
            assert_eq!(
                f.value + cost * paid[s],
                expected[s],
                "{at}: side {s}, grants {grants}, paid {paid:?}, events {:?}",
                e.core.recorded_events.iter().map(|x| (x.kind, x.seat, x.card_id, x.mode.as_deref())).collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn constructed_games_pay_for_upgrades_from_actual_triggers() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let n = std::env::var("SWB_FAITH_GAMES").map_or(6, |s| s.parse::<u64>().unwrap());
    let first = std::env::var("SWB_AUDIT_SEED").map_or(19243, |s| s.parse::<u64>().unwrap());
    for (which, &class) in CLASSES.iter().enumerate() {
        let mut counts = Stats::default();
        for seed in first..first + n {
            audit(which, seed, &mut counts);
        }
        eprintln!("{} {counts:?}", class);
        assert!(counts.points > 0);
        if first == 19243 && n >= 6 {
            if class != 3 {
                assert!(counts.spends > 0, "no paid upgrades or tokens for class {}", class);
            }
            if matches!(class, 1 | 2 | 5) {
                assert!(counts.stacked > 0, "no stacked upgrades for class {}", class);
            }
        }
    }
}
