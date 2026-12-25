#![cfg(feature = "search")]

//! Model actions, descriptions, public keys and the underlying engine command
//! must name the same target, including when the UI has several pages.
use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::env::*;
use swb_core::obs::{encode_v3_with_page, OBS_V3_SIZE};
use swb_core::obs_v4::*;
use swb_core::search::hash::{public_key, state_key};
use swb_core::search::live::describe;
use swb_core::state::{hist_mut, CardOrigin, ChoiceKind, GraveyardCard};
use swb_core::types::Trigger;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn game(seat: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let deck = vec![card(10001110); 40];
    let mut env = Env::new(deck.clone(), 4, deck, 5, 33);
    env.core.cfg.enable_mulligan = false;
    env.core.cfg.starting_player = Some(seat);
    env.reset(33).unwrap();
    assert_eq!(env.decision_player(), seat);
    env
}

fn graveyard_prompt(seat: i64) -> Env {
    let mut e = game(seat);
    // A real effect stack with the bundle's synthetic graveyard return rule.
    for (i, c) in bundle().cards.iter().filter(|c| c.is_collectible).take(35).enumerate() {
        let eid = e.core.state.allocate_entity_id();
        hist_mut(&mut e.core.pm(seat).graveyard).push(GraveyardCard::new(
            c,
            eid,
            seat,
            i as i64 + 1,
            "effect",
            false,
            CardOrigin::Deck,
            false,
            None,
        ));
    }
    let ops = bundle().operations_for(999101, Trigger::Fanfare).clone();
    e.core.start_effects(card(10001110), None, ops, seat, "test", Default::default()).unwrap();
    e.core.stabilize().unwrap();
    let r = e.core.state.pending_choice().unwrap();
    assert_eq!(r.choice_kind, ChoiceKind::Graveyard);
    assert_eq!(r.options.len(), 35);
    e
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

// Exercise the visibility contract even for synthetic requests. A choice
// may address an opponent's slot, never the identity held there.
fn opposing_choice(seat: i64, grave: bool) -> Env {
    use swb_core::state::{ChoiceOption, ChoiceRequest};
    let mut env = game(seat);
    let other = 1 - seat;
    let (id, kind, zone) = if grave {
        let eid = env.core.state.allocate_entity_id();
        hist_mut(&mut env.core.pm(other).graveyard).push(GraveyardCard::new(
            card(10001110),
            eid,
            other,
            1,
            "overdraw",
            false,
            CardOrigin::Deck,
            false,
            None,
        ));
        (eid, ChoiceKind::Graveyard, "graveyard")
    } else {
        (env.core.p(other).hand[0].entity_id, ChoiceKind::Hand, "hand")
    };
    env.core
        .state
        .install_scenario_choice(ChoiceRequest {
            player_index: seat,
            prompt: "private name".into(),
            choice_kind: kind,
            request_id: 1,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
            continuation_id: swb_core::state::ChoiceOrigin::Scenario("test"),
            options: vec![ChoiceOption {
                entity_id: Some(id),
                leader_player_index: None,
                option_id: format!("{zone}:{id}").into(),
                label: "private name".into(),
            }],
        })
        .unwrap();
    env
}

#[test]
fn choices_address_an_opposing_slot_without_describing_the_card() {
    for seat in 0..=1 {
        for grave in [false, true] {
            let mut env = opposing_choice(seat, grave);
            let a = if grave { GRAVEYARD_SLOT_OFFSET } else { CHOICE_OFFSET };
            let d = describe(&mut env, a);
            let zone = if grave { "graveyard" } else { "hand" };
            assert_eq!(d["option"], serde_json::json!({"target":{"zone":zone,"slot":0,"owner":"opponent"}}));
            assert!(!d.to_string().contains("private name"));
        }
    }
}

#[test]
fn opposing_choice_identity_does_not_reenter_policy_inputs() {
    for seat in 0..=1 {
        for grave in [false, true] {
            let mut env = opposing_choice(seat, grave);
            let mut row = [0; OBS_V3_SIZE];
            encode_v3_with_page(&env.core, seat, 0, &mut row).unwrap();
            assert_eq!(u16_at(&row, 226), 0, "seat {seat}, grave {grave}");
            let mut v4 = [0; OBS_V4_SIZE];
            encode_v4(&mut env, seat, &mut v4).unwrap();
            assert_eq!(u16_at(&v4, V4_CHOICE_OFF + 2), V4_VOCAB_PAD);
            assert_eq!(v4[V4_CHOICE_OFF + 4], 255);
        }
    }
}

#[test]
fn teacher_policy_and_value_rows_follow_the_page_and_the_decider() {
    use std::sync::Mutex;
    use swb_core::search::determinize::Belief;
    use swb_core::search::eval::{EvalPosition, Evaluator};
    use swb_core::search::teacher::{analyze, TeacherCfg};
    struct Probe(Mutex<Vec<(&'static str, usize, u16)>>);
    impl Probe {
        fn inspect(&self, at: &'static str, p: EvalPosition<'_>) {
            let mut row = vec![0; OBS_V3_SIZE];
            let seat = p.engine.decision_player();
            assert_eq!(seat, p.perspective);
            p.encode_policy(&mut row).unwrap();
            let target = u16_at(&row, 226);
            for width in [swb_core::obs::OBS_SIZE, OBS_V3_SIZE] {
                let mut own = vec![0; width];
                let mut opponent = vec![0; width];
                assert!(!p.encode_value(&mut own).unwrap());
                assert!(EvalPosition { perspective: 1 - seat, ..p }.encode_value(&mut opponent).unwrap());
                assert_eq!(own, opponent);
                assert_eq!(own, row[..width]);
            }
            let mut policy = [0; OBS_V4_SIZE];
            let mut value = [0; OBS_V4_SIZE];
            p.encode_policy(&mut policy).unwrap();
            assert!(EvalPosition { perspective: 1 - seat, ..p }.encode_value(&mut value).unwrap());
            assert_eq!(policy, value);
            assert_eq!(value[V4_GLOBALS_OFF], OBS_V4_VERSION);
            assert!(p.encode_policy(&mut [0; OBS_V4_SIZE - 1]).is_err());
            self.0.lock().unwrap().push((at, p.page, target));
        }
        fn logits(&self) -> Vec<f32> {
            let mut lg = vec![0.; ACTION_SIZE];
            lg[GRAVEYARD_NEXT_PAGE] = 1.;
            lg
        }
    }
    impl Evaluator for Probe {
        fn win_value(&self) -> f32 {
            1.0
        }
        fn eval_batch(&self, _: &[(&swb_core::engine::Engine, i64)], _: &mut [f32]) {
            panic!("lost the environment page")
        }
        fn policy_position(&self, p: EvalPosition<'_>) -> Option<Vec<f32>> {
            self.inspect("root", p);
            Some(self.logits())
        }
        fn policy_positions(&self, ps: &[EvalPosition<'_>]) -> Option<Vec<f32>> {
            for &p in ps {
                self.inspect("step", p);
            }
            Some(self.logits().repeat(ps.len()))
        }
        fn eval_positions(&self, ps: &[EvalPosition<'_>], out: &mut [f32], leaves: bool) {
            for &p in ps {
                self.inspect(if leaves { "leaf" } else { "beam" }, p);
            }
            out.fill(0.25);
        }
    }
    for seat in [0, 1] {
        let mut e = graveyard_prompt(seat);
        // The decision and the turn need not belong to the same player.
        e.core.state.set_scenario_order(e.core.state.first_player(), 1 - seat, e.core.state.turn()).unwrap();
        assert_eq!(e.decision_player(), seat);
        e.step(GRAVEYARD_NEXT_PAGE).unwrap();
        let mut cfg = TeacherCfg { prior_k: 1, worlds: 1, reply: false, lethal_budget: 0, ..Default::default() };
        cfg.plan.max_depth = 1;
        cfg.plan.step_prior_k = 1;
        let probe = Probe(Mutex::new(vec![]));
        let result = analyze(&mut e, &cfg, &Belief::Cheat, &probe, 42);
        assert_eq!(result.action, GRAVEYARD_NEXT_PAGE as u16);
        let tok = |page| {
            let mut buf = vec![0; OBS_V3_SIZE];
            encode_v3_with_page(&e.core, seat, page, &mut buf).unwrap();
            u16_at(&buf, 226)
        };
        assert_ne!(tok(0), tok(1));
        assert_ne!(tok(1), tok(2));
        assert_eq!(
            *probe.0.lock().unwrap(),
            vec![("root", 1, tok(1)), ("step", 1, tok(1)), ("beam", 2, tok(2)), ("leaf", 2, tok(2))]
        );
    }
}

#[test]
fn replay_fingerprint_distinguishes_pages_even_if_the_engine_did_not_step() {
    use swb_core::fingerprint::{replay_fingerprint, Fp};
    for seat in [0, 1] {
        let mut e = graveyard_prompt(seat);
        let first = replay_fingerprint(&e);
        let engine = Fp { e: &e.core }.fingerprint();
        e.step(GRAVEYARD_NEXT_PAGE).unwrap();
        assert!(engine == Fp { e: &e.core }.fingerprint());
        assert!(first != replay_fingerprint(&e));
        e.step(GRAVEYARD_PREV_PAGE).unwrap();
        assert!(first == replay_fingerprint(&e));
    }
}

#[test]
fn all_graveyard_pages_refer_to_the_card_delivered_to_the_hand() {
    for seat in [0, 1] {
        let mut e = graveyard_prompt(seat);
        let public = public_key(&e, 1 - seat);
        let first = public_key(&e, seat);
        let initial = state_key(&e);
        let mut seen = std::collections::HashSet::new();
        for page in 0..3 {
            if page > 0 {
                e.step(GRAVEYARD_NEXT_PAGE).unwrap();
                assert_ne!(initial, state_key(&e));
                assert_ne!(first, public_key(&e, seat));
            }
            assert_eq!(page, e.graveyard_page);
            assert_eq!(public, public_key(&e, 1 - seat));
            let mask = e.action_mask().unwrap();
            assert_eq!(mask[GRAVEYARD_PREV_PAGE], page > 0);
            assert_eq!(mask[GRAVEYARD_NEXT_PAGE], page < 2);
            assert!(!mask[..GRAVEYARD_CHOICE_OFFSET].iter().any(|&b| b));
            assert!(!mask[MODE_PLAY_OFFSET..].iter().any(|&b| b));
            let mut v3 = vec![0; OBS_V3_SIZE];
            let mut v4 = vec![0; OBS_V4_SIZE];
            encode_v3_with_page(&e.core, seat, page, &mut v3).unwrap();
            encode_v4(&mut e, seat, &mut v4).unwrap();
            for i in 0..GRAVEYARD_PAGE_SIZE {
                let a = GRAVEYARD_SLOT_OFFSET + i;
                let option = page * GRAVEYARD_PAGE_SIZE + i;
                let b = V4_CHOICE_OFF + i * V4_CHOICE_STRIDE;
                let tok3 = u16_at(&v3, 224 + i * 4 + 2);
                let tok4 = u16_at(&v4, b + 2);
                assert_eq!(mask[a], option < 35);
                if !mask[a] {
                    assert_eq!((tok3, tok4), (0, 0));
                    continue;
                }
                let d = describe(&mut e, a);
                assert_eq!(d["option_index"], option);
                let target = &d["option"]["target"];
                assert_eq!(target["zone"], "graveyard");
                let g = &e.core.p(seat).graveyard[target["slot"].as_u64().unwrap() as usize];
                assert_eq!(target["card"], g.definition.card_id);
                assert_eq!(tok3, g.definition.index as u16 + 1);
                assert_eq!(tok4, card_token_v4_checked(g.definition).unwrap());
                assert_eq!((v4[b], v4[b + 1], v4[b + 4]), (5, i as u8, g.definition.cost as u8));
                assert!(seen.insert(g.entity_id));
                let mut branch = e.clone();
                branch.step(a).unwrap();
                assert_eq!(branch.graveyard_page, 0);
                assert!(branch.core.state.pending_choice().is_none());
                let p = branch.core.p(seat);
                assert_eq!(p.graveyard.len(), 34);
                let returned = p.hand.last().unwrap();
                assert_eq!((returned.card_id(), returned.entity_id), (g.definition.card_id, g.entity_id));
                assert!(returned.public_known);
            }
            encode_v3_with_page(&e.core, 1 - seat, page, &mut v3).unwrap();
            encode_v4(&mut e, 1 - seat, &mut v4).unwrap();
            assert!(v3[224..224 + 16 * 4].iter().all(|&b| b == 0));
            assert!(v4[V4_CHOICE_OFF..V4_ACTIONS_OFF].iter().all(|&b| b == 0));
        }
        assert_eq!(seen.len(), 35);
        for _ in 0..2 {
            e.step(GRAVEYARD_PREV_PAGE).unwrap();
        }
        assert_eq!(e.graveyard_page, 0);
        assert_eq!(state_key(&e), initial);
        assert_eq!(public_key(&e, seat), first);
    }
}

// Start from the documented action layout, independently of Env::encode /
// decode. Verify both cached and uncached masks, then execute both routes.
fn verify_commands(mut env: Env, focus: usize, coverage: &mut [usize; 9]) {
    use swb_core::state::Command::*;
    let seat = env.decision_player();
    env.core.record_events = true;
    env.core.recorded_events.clear();
    let legal = env.core.legal_commands().unwrap();
    let mask = env.action_mask().unwrap();
    assert_eq!(env.legal_commands_cached().unwrap(), legal);
    assert_eq!(env.clone().action_mask().unwrap(), mask);
    let mut encoded = [false; ACTION_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v4(&mut env, seat, &mut v4).unwrap();
    let mut bare = vec![0; OBS_V4_SIZE];
    encode_v4_from_engine(&env.core, seat, env.graveyard_page, &Default::default(), &mut bare).unwrap();
    assert_eq!(bare, v4, "engine and Env metadata must agree, seat {seat}, hand {focus}");
    let p = env.core.p(seat);
    let pos = |side: i64, id: i64| env.core.p(side).board.iter().position(|b| b.entity_id() == id).unwrap();
    let mut next_special = [0usize; MAX_HAND];
    let mut special = |slot: usize| {
        let a = MODE_PLAY_OFFSET + slot * MAX_SPECIAL_MODES + next_special[slot];
        next_special[slot] += 1;
        assert!(next_special[slot] <= MAX_SPECIAL_MODES);
        a
    };
    for cmd in &legal {
        let mut cost = 0;
        let mut flags = 0;
        let mut event = None;
        let (a, kind, check) = match cmd {
            PlayCard { hand_index, mode_id, .. } => {
                let i = *hand_index as usize;
                let h = &p.hand[i];
                event = Some(("card_played", h.card_id()));
                if mode_id.as_str() == "normal" {
                    cost = h.current_cost();
                    (PLAY_OFFSET + i, "play", i == focus)
                } else {
                    let m = bundle().modes_for(h.card_id()).iter().find(|m| m.mode_id == *mode_id).unwrap();
                    cost = m.cost;
                    flags = match m.mode_type.as_str() {
                        "accelerate" => ACT_FLAG_ACCELERATE,
                        "crystallize" => ACT_FLAG_CRYSTALLIZE,
                        "enhance" => ACT_FLAG_ENHANCE,
                        _ => panic!("unknown mode {}", m.mode_type),
                    };
                    (special(i), "play_special", i == focus)
                }
            }
            BeginFusion { fusion_entity_id, .. } => {
                let i = p.hand.iter().position(|c| c.entity_id == *fusion_entity_id).unwrap();
                flags = ACT_FLAG_FUSION;
                (special(i), "begin_fusion", i == focus)
            }
            ActivateAmulet { amulet_id, .. } => {
                let i = pos(seat, *amulet_id);
                let id = p.board[i].definition().card_id;
                cost = bundle().activation_for(id).unwrap().cost;
                flags = ACT_FLAG_ACTIVATE;
                event = Some(("amulet_activated", id));
                (EVOLVE_OFFSET + i, "activate", true)
            }
            Evolve { unit_id, .. } => (EVOLVE_OFFSET + pos(seat, *unit_id), "evolve", false),
            SuperEvolve { unit_id, .. } => (SUPER_EVOLVE_OFFSET + pos(seat, *unit_id), "super_evolve", false),
            Attack { attacker_id, target_id, .. } => (
                ATTACK_OFFSET
                    + pos(seat, *attacker_id) * TARGETS_PER_ATTACKER
                    + target_id.map_or(0, |id| 1 + pos(1 - seat, id)),
                "attack",
                false,
            ),
            UseExtraPP { .. } => {
                flags = ACT_FLAG_USES_EXTRA_PP;
                (USE_EXTRA_PP, "use_extra_pp", true)
            }
            EndTurn { .. } => (END_TURN, "end_turn", false),
            Choose { .. } => panic!("pending choice at main decision"),
        };
        assert!(!encoded[a], "collision for {cmd:?}");
        encoded[a] = true;
        let spent = p.extra_pp_pending && cost == p.mana;
        if spent {
            flags |= ACT_FLAG_USES_EXTRA_PP;
        }
        let b = V4_ACTIONS_OFF + 2 * a;
        assert_eq!((v4[b], v4[b + 1]), (cost as u8, flags), "{cmd:?} at {a}");
        if !check {
            continue;
        }
        let mut by_action = env.clone();
        let d = describe(&mut by_action, a);
        assert_eq!(d["type"], kind, "{cmd:?} at {a}");
        if let PlayCard { hand_index, mode_id, .. } = cmd {
            assert_eq!(d["mode"], mode_id.as_str());
            assert_eq!(d["hand_slot"], *hand_index);
        }
        by_action.step(a).unwrap_or_else(|err| panic!("{d} failed: {err:?}"));
        let mut direct = env.clone();
        direct.core.apply(cmd).unwrap();
        assert_eq!(state_key(&by_action), state_key(&direct), "{d}");
        let events = &by_action.core.recorded_events;
        assert_eq!(*events, direct.core.recorded_events, "{d}");
        if let Some((ty, id)) = event {
            assert_eq!(d["card"], id);
            let paid = events.iter().find(|r| r.kind == ty).unwrap_or_else(|| panic!("missing {ty} for {d}"));
            assert_eq!((paid.seat, paid.card_id), (seat, Some(id)), "{d}");
            if ty == "card_played" {
                assert_eq!(d["mode"], paid.mode.as_deref().unwrap_or("normal"), "{d}");
            }
            assert_eq!(spent, events.iter().any(|e| e.kind == "extra_pp_used"), "{d}");
        }
        assert_eq!(by_action.action_mask().unwrap(), direct.action_mask().unwrap(), "{d}");
        coverage[match flags & !ACT_FLAG_USES_EXTRA_PP {
            ACT_FLAG_ENHANCE => 1,
            ACT_FLAG_ACCELERATE => 2,
            ACT_FLAG_CRYSTALLIZE => 3,
            ACT_FLAG_FUSION => 4,
            ACT_FLAG_ACTIVATE => 5,
            _ if kind == "use_extra_pp" => 6,
            _ => 0,
        }] += 1;
        coverage[7] += spent as usize;
        coverage[8] += 1;
    }
    assert_eq!(encoded, mask);
    for (a, &legal) in mask.iter().enumerate() {
        if !legal {
            let b = V4_ACTIONS_OFF + 2 * a;
            assert_eq!(&v4[b..b + 2], &[0, 0]);
        }
    }
    encode_v4(&mut env, 1 - seat, &mut v4).unwrap();
    assert!(v4[V4_ACTIONS_OFF..V4_HISTORY_OFF].iter().all(|&b| b == 0));
}

#[test]
fn catalog_actions_agree_with_direct_commands_at_cost_boundaries() {
    use swb_core::state::{Amulet, BoardCard, DeckEntry};
    let mut coverage = [0usize; 9];
    let mut n = 0;
    for seat in [0, 1] {
        let mut base = game(seat);
        base.core.state.set_scenario_order(1 - seat, base.core.state.active_player(), 16).unwrap();
        let p = base.core.pm(seat);
        p.turns_started = 8;
        p.extra_pp_available = seat == 0;
        p.max_mana = 10;
        for side in [0, 1] {
            base.core.summon_follower_to_board(side, card(10002120), "effect_summon", CardOrigin::Deck).unwrap();
        }
        base.core.stabilize().unwrap();
        while base.core.p(seat).hand.len() < MAX_HAND {
            base.core.append_hand_card(seat, DeckEntry::plain(card(10001110)), CardOrigin::Deck, None);
        }
        let slot = if seat == 0 { 0 } else { MAX_HAND - 1 };
        for c in &bundle().cards {
            n += 1;
            let mut setup = base.clone();
            let id = setup.core.p(seat).hand[slot].entity_id;
            setup.core.pm(seat).hand[slot] = swb_core::engine::Engine::make_hand_card(c, id, CardOrigin::Deck, None, &[]);
            let mut thresholds = vec![c.cost.min(10), 10];
            for mode in bundle().modes_for(c.card_id) {
                thresholds.push(mode.cost);
                thresholds.push((mode.cost - 1).max(0));
            }
            thresholds.sort_unstable();
            thresholds.dedup();
            for pp in thresholds {
                let mut env = setup.clone();
                let p = env.core.pm(seat);
                p.mana = pp;
                p.extra_pp_pending = seat == 1 && pp > 0;
                p.extra_pp_active_turn = p.extra_pp_pending.then_some(16);
                verify_commands(env, slot, &mut coverage);
            }
            if let Some(act) = bundle().activation_for(c.card_id) {
                let eid = setup.core.state.allocate_entity_id();
                let a = Amulet::new(c, eid, CardOrigin::Deck).with_oid(setup.core.new_oid());
                let p = setup.core.pm(seat);
                p.board.push(BoardCard::Amulet(a));
                p.mana = act.cost;
                p.extra_pp_pending = seat == 1 && p.mana > 0;
                p.extra_pp_active_turn = p.extra_pp_pending.then_some(16);
                verify_commands(setup, MAX_HAND, &mut coverage);
            }
        }
    }
    eprintln!("{n} catalog entries across both seats, normal/enhance/accelerate/crystallize/fuse/activate/extra/spent/total {coverage:?}");
    assert!(coverage.iter().all(|&n| n > 0));
}

// An oracle transcribed from the 13 printed Fusion clauses. This deliberately
// does not read the bundle's material_filter or the engine's matching code.
fn printed_material(source: i64, c: Card) -> bool {
    match source {
        10213310 => c.class_id == 1,
        90071220 | 90071210 => c.tribe_id == 14 && c.is_amulet,
        90072120 | 90072110 => c.tribe_id == 14,
        90073110 => matches!(c.card_id, 90073120 | 90073130),
        10324110 | 10323310 => c.tribe_id == 18,
        11073310 | 11074110 | 11072310 => c.is_amulet,
        10934110 | 10933110 => true,
        _ => panic!("missing Fusion clause for {source}"),
    }
}

#[test]
fn fusion_candidates_confirmation_and_cancel_match_printed_materials() {
    use swb_core::engine::Engine;
    let mut pairs = 0;
    let mut confirmed = 0;
    for seat in [0, 1] {
        let mut base = game(seat);
        let p = base.core.pm(seat);
        p.hand.truncate(2);
        p.mana = 2;
        p.max_mana = 2;
        let src_id = p.hand[0].entity_id;
        let mat_id = p.hand[1].entity_id;
        for source in bundle().cards.iter().filter(|c| bundle().fusion_for(c.card_id).is_some()) {
            let mut env = base.clone();
            env.core.pm(seat).hand[0] = Engine::make_hand_card(source, src_id, CardOrigin::Deck, None, &[]);
            let mut covered = false;
            for mat in &bundle().cards {
                env.core.pm(seat).hand[1] = Engine::make_hand_card(mat, mat_id, CardOrigin::Deck, None, &[]);
                let yes = printed_material(source.card_id, mat);
                let cands = env.core.fusion_material_candidates(seat, src_id);
                assert_eq!(cands, if yes { vec![1] } else { vec![] }, "{} + {}", source.card_id, mat.card_id);
                assert_eq!(env.core.can_begin_fusion(seat, 0), yes);
                pairs += 1;
                if !yes || covered {
                    continue;
                }
                let mut branch = env.clone();
                let initial = state_key(&branch);
                branch.step(MODE_PLAY_OFFSET).unwrap();
                let mut v4 = vec![0; OBS_V4_SIZE];
                encode_v4(&mut branch, seat, &mut v4).unwrap();
                assert_eq!(u16_at(&v4, 68), card_token_v4_checked(source).unwrap());
                assert_eq!(u16_at(&v4, V4_CHOICE_OFF + 2), card_token_v4_checked(mat).unwrap());
                assert_eq!(v4[73], 2);
                let mut cancel = branch.clone();
                cancel.step(CHOICE_OFFSET + 1).unwrap();
                assert_eq!(initial, state_key(&cancel));
                branch.step(CHOICE_OFFSET).unwrap();
                encode_v4(&mut branch, seat, &mut v4).unwrap();
                assert_eq!((v4[72], v4[73]), (1, 2));
                assert_eq!(u16_at(&v4, 68), card_token_v4_checked(source).unwrap());
                let mut cancel = branch.clone();
                cancel.step(CHOICE_OFFSET + 1).unwrap();
                assert_eq!(initial, state_key(&cancel));
                branch.step(CHOICE_OFFSET).unwrap();
                let p = branch.core.p(seat);
                assert_eq!(p.fusion_materials.len(), 1);
                assert_eq!(p.fusion_materials[0].entity_id, mat_id);
                let h = p.hand.iter().find(|h| h.entity_id == src_id).unwrap();
                assert!(h.public_known);
                assert_eq!(h.fused_material_ids, [mat_id]);
                if h.card_id() == source.card_id {
                    assert!(!branch.core.can_begin_fusion(seat, 0));
                    assert_eq!(h.fusion_used_turn, Some(branch.core.turn()));
                }
                if source.card_id == 10934110 {
                    assert_eq!(p.mana, 0);
                    assert_eq!(p.board.len(), 1);
                }
                covered = true;
                confirmed += 1;
            }
            assert!(covered, "{}", source.card_id);
        }
    }
    eprintln!("{pairs} subject/material pairs, {confirmed} confirmed fusions across both seats");
    assert_eq!(confirmed, 26);
}

fn prepare_hand(seat: i64, ids: &[i64]) -> Env {
    use swb_core::state::DeckEntry;
    let mut e = game(seat);
    let p = e.core.pm(seat);
    p.hand.clear();
    p.max_mana = 10;
    p.mana = 10;
    for &id in ids {
        e.core.append_hand_card(seat, DeckEntry::plain(card(id)), CardOrigin::Deck, None);
    }
    e
}

#[test]
fn discard_a_spell_checks_the_other_card_before_play_and_when_choosing() {
    const SOURCE: i64 = 10521310;
    for seat in [0, 1] {
        let base = prepare_hand(seat, &[SOURCE, 10001110]);
        let uid = base.core.p(seat).hand[1].entity_id;
        for c in &bundle().cards {
            let mut e = base.clone();
            e.core.pm(seat).hand[1] = swb_core::engine::Engine::make_hand_card(c, uid, CardOrigin::Deck, None, &[]);
            assert_eq!(e.action_mask().unwrap()[PLAY_OFFSET], c.is_spell, "seat {seat}, other card {}", c.card_id);
        }
        assert!(!prepare_hand(seat, &[SOURCE]).action_mask().unwrap()[PLAY_OFFSET]);
        let mut e = prepare_hand(seat, &[10001110, 10021310, SOURCE, 10002210, SOURCE]);
        let target = e.core.summon_follower_to_board(1 - seat, card(10001110), "effect_summon", CardOrigin::Deck).unwrap();
        e.core.stabilize().unwrap();
        let unit = e.core.find_unit_mut(target).unwrap();
        unit.max_health = 8;
        unit.health = 8;
        let allowed = [1, 4].map(|i| e.core.p(seat).hand[i].entity_id);
        e.step(PLAY_OFFSET + 2).unwrap();
        let r = e.core.state.pending_choice().unwrap();
        assert_eq!(r.choice_kind, ChoiceKind::Hand);
        assert_eq!(r.options.iter().map(|o| o.entity_id.unwrap()).collect::<Vec<_>>(), allowed);
        for (slot, uid) in allowed.into_iter().enumerate() {
            let mut run = e.clone();
            run.step(CHOICE_OFFSET + slot).unwrap();
            assert!(run.core.find_hand_card(seat, uid).is_none());
            assert_eq!(run.core.p(seat).hand.len(), 3);
            assert_eq!(run.core.find_unit(target).unwrap().health, 2);
            assert_eq!(run.core.p(seat).mana, 8);
        }
    }
}

#[test]
fn remi_rami_selects_a_golem_even_when_only_the_buff_can_apply() {
    for seat in [0, 1] {
        let mut e = prepare_hand(seat, &[90014330]);
        e.core.state.set_scenario_order(e.core.state.first_player(), e.core.state.active_player(), 15).unwrap();
        e.core.pm(seat).turns_started = 8;
        let mut add = |cid| e.core.summon_follower_to_board(seat, card(cid), "effect_summon", CardOrigin::Token).unwrap();
        let normal = add(90031110);
        let evolved = add(90031120);
        let supered = add(90031120);
        let non_golem = add(90021110);
        let source = e.core.summon_follower_to_board(seat, card(10032110), "play", CardOrigin::Deck).unwrap();
        e.core.apply_evolution_state(evolved, seat, false, "effect", false).unwrap();
        e.core.apply_evolution_state(supered, seat, true, "effect", false).unwrap();
        e.core.resolve_event_queue().unwrap();
        e.core.stabilize().unwrap();
        // 90014330 explicitly restricts selection to unevolved followers.
        let mut control = e.clone();
        control.step(PLAY_OFFSET).unwrap();
        let targets = |env: &Env| {
            env.core.state.pending_choice().unwrap().options.iter().map(|o| o.entity_id.unwrap()).collect::<Vec<_>>()
        };
        assert_eq!(targets(&control), [normal, non_golem, source]);
        e.step(SUPER_EVOLVE_OFFSET + 4).unwrap();
        assert_eq!(targets(&e), [normal, evolved, supered]);
        for (slot, id) in [normal, evolved, supered].into_iter().enumerate() {
            let mut run = e.clone();
            let count = run.core.p(seat).followers_evolved_this_match;
            run.step(CHOICE_OFFSET + slot).unwrap();
            let u = run.core.find_unit(id).unwrap();
            let expected = [7, 8, 9][slot];
            assert_eq!((u.attack, u.health, u.max_health), (expected, expected, expected));
            assert!(u.evolved);
            assert_eq!(u.super_evolved, id == supered);
            assert_eq!(run.core.p(seat).followers_evolved_this_match, count + i64::from(id == normal));
        }
    }
}

fn follower(e: &mut Env, seat: i64, cid: i64) -> i64 {
    let uid = e.core.summon_follower_to_board(seat, card(cid), "effect_summon", CardOrigin::Deck).unwrap();
    e.core.resolve_event_queue().unwrap();
    e.core.stabilize().unwrap();
    uid
}

#[test]
fn leftmost_counts_eligible_followers_not_physical_slots() {
    use swb_core::state::{Amulet, BoardCard};
    for seat in [0, 1] {
        let mut e = prepare_hand(seat, &[10423310, 11043310]);
        let neutral = follower(&mut e, seat, 10001110);
        let aid = e.core.state.allocate_entity_id();
        let a = Amulet::new(card(10002210), aid, CardOrigin::Deck).with_oid(e.core.new_oid());
        e.core.pm(seat).board.push(BoardCard::Amulet(a));
        let first = follower(&mut e, seat, 90021110);
        let second = follower(&mut e, seat, 90021110);
        let ids = [neutral, first, second];
        let atk = ids.map(|id| e.core.find_unit(id).unwrap().attack);
        let mut knight = e.clone();
        knight.step(PLAY_OFFSET).unwrap();
        knight.step(CHOICE_OFFSET).unwrap();
        assert_eq!(ids.map(|id| knight.core.find_unit(id).unwrap().attacks_per_turn()), [1, 2, 1]);
        e.step(PLAY_OFFSET + 1).unwrap();
        e.step(CHOICE_OFFSET + 1).unwrap();
        e.step(CHOICE_OFFSET + 1).unwrap(); // original third mode: add three cards
        assert_eq!(ids.map(|id| e.core.find_unit(id).unwrap().attack), [atk[0] + 1, atk[1] + 1, atk[2]]);
    }
}

#[test]
fn two_other_allies_exclude_the_source_and_previous_pick() {
    for seat in [0, 1] {
        for n in 0..=4 {
            let mut e = prepare_hand(seat, &[10902110]);
            let ids = (0..n).map(|_| follower(&mut e, seat, 10001110)).collect::<Vec<_>>();
            e.step(PLAY_OFFSET).unwrap();
            let source = e.core.p(seat).board[n].entity_id();
            let before = card(10902110).attack.unwrap();
            for taken in 0..n.min(2) {
                let r = e.core.state.pending_choice().unwrap();
                assert_eq!(r.options.iter().map(|o| o.entity_id.unwrap()).collect::<Vec<_>>(), ids[taken..]);
                assert_eq!(r.target_count, n.min(2) as i64);
                e.step(CHOICE_OFFSET).unwrap();
            }
            assert!(e.core.state.pending_choice().is_none());
            assert_eq!(e.core.find_unit(source).unwrap().attack, before);
            for (i, id) in ids.into_iter().enumerate() {
                assert_eq!(e.core.find_unit(id).unwrap().attack, if i < 2 { 5 } else { 2 });
            }
        }
    }
}

#[test]
fn spells_requiring_full_target_counts_check_distinct_other_cards() {
    for seat in [0, 1] {
        for n in 0..=3 {
            for (spell, material) in [(10172320, 90072110), (10711310, 10001110), (10942310, 10001110)] {
                let mut hand = vec![material; n];
                hand.push(spell);
                let mut e = prepare_hand(seat, &hand);
                assert_eq!(e.action_mask().unwrap()[PLAY_OFFSET + n], n >= 2, "card {spell}, materials {n}");
                if n >= 2 {
                    e.step(PLAY_OFFSET + n).unwrap();
                    e.step(CHOICE_OFFSET).unwrap();
                    let r = e.core.state.pending_choice().unwrap();
                    assert_eq!(r.options.len(), n - 1);
                    e.step(CHOICE_OFFSET).unwrap();
                    assert!(e.core.state.pending_choice().is_none());
                }
            }
            let mut e = prepare_hand(seat, &[10751310]);
            for _ in 0..n {
                follower(&mut e, seat, 10001110);
            }
            assert_eq!(e.action_mask().unwrap()[PLAY_OFFSET], n >= 2);
        }
    }
}

fn mode_choice(seat: i64, cid: i64) -> Env {
    let mut e = game(seat);
    e.core.pm(seat).mana = 3;
    e.core.pm(seat).max_mana = 3;
    let id = e.core.p(seat).hand[0].entity_id;
    e.core.pm(seat).hand[0] = swb_core::engine::Engine::make_hand_card(card(cid), id, CardOrigin::Deck, None, &[]);
    e.core.pm(1 - seat).health = 1;
    e.step(PLAY_OFFSET).unwrap();
    let r = e.core.state.pending_choice().unwrap();
    assert_eq!(r.choice_kind, ChoiceKind::Mode);
    assert_eq!((r.options.len(), r.target_count), (4, 2));
    e
}

fn observations(e: &mut Env, seat: i64) -> (Vec<u8>, Vec<u8>) {
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v3_with_page(&e.core, seat, e.graveyard_page, &mut v3).unwrap();
    encode_v4(e, seat, &mut v4).unwrap();
    (v3, v4)
}

#[test]
fn different_first_modes_can_change_whether_the_same_next_button_wins() {
    let mut face = mode_choice(0, 10852310);
    let mut heal = face.clone();
    face.step(CHOICE_OFFSET).unwrap();
    heal.step(CHOICE_OFFSET + 1).unwrap();
    let x = observations(&mut face, 0);
    let y = observations(&mut heal, 0);
    assert_eq!(face.action_mask().unwrap(), heal.action_mask().unwrap());
    assert_eq!(observations(&mut face, 1), observations(&mut heal, 1));
    for e in [&mut face, &mut heal] {
        e.step(CHOICE_OFFSET + 1).unwrap();
    }
    assert_eq!(face.core.state.winner(), Some(0));
    assert_eq!(heal.core.state.winner(), None);
    assert!(x.0 != y.0, "V3 aliases the two first modes");
    assert!(x.1 != y.1, "V4 aliases the two first modes");
}

#[test]
fn choosing_which_copy_receives_a_second_treasure_can_change_lethal() {
    use swb_core::engine::Engine;
    for seat in [0, 1] {
        let mut env = game(seat);
        let p = env.core.pm(seat);
        p.max_mana = 5;
        p.mana = 5;
        for (i, cid) in [10324110, 10324110, 90021320, 90021330].into_iter().enumerate() {
            p.hand[i] = Engine::make_hand_card(card(cid), p.hand[i].entity_id, CardOrigin::Deck, None, &[]);
        }
        env.core.pm(1 - seat).health = 2;
        // First turn: fuse just the Chalice into the left copy.
        for a in [MODE_PLAY_OFFSET, CHOICE_OFFSET, CHOICE_OFFSET + 1, END_TURN, END_TURN] {
            env.step(a).unwrap();
        }
        assert_eq!(env.core.p(seat).mana, 6);
        assert_eq!(env.core.p(seat).hand[0].fused_material_ids.len(), 1);
        let mut same = env.clone();
        let mut split = env;
        same.step(MODE_PLAY_OFFSET).unwrap();
        split.step(MODE_PLAY_OFFSET + MAX_SPECIAL_MODES).unwrap();
        let mut distinguishable = Vec::new();
        for _ in 0..2 {
            let s = observations(&mut same, seat);
            let t = observations(&mut split, seat);
            distinguishable.push((s.0 != t.0, s.1 != t.1));
            assert_eq!(observations(&mut same, 1 - seat), observations(&mut split, 1 - seat));
            assert_ne!(state_key(&same), state_key(&split));
            assert_eq!(public_key(&same, 1 - seat), public_key(&split, 1 - seat));
            assert_eq!(same.action_mask().unwrap(), split.action_mask().unwrap());
            same.step(CHOICE_OFFSET).unwrap();
            split.step(CHOICE_OFFSET).unwrap();
        }
        for e in [&mut same, &mut split] {
            e.step(PLAY_OFFSET).unwrap();
        }
        assert_eq!(same.core.state.winner(), Some(seat));
        assert_eq!(split.core.p(1 - seat).health, 1);
        assert_eq!(split.core.state.winner(), None);
        assert_eq!(distinguishable, [(true, true); 2], "the same source name can refer to different hand slots");
    }
}

#[test]
fn branching_selections_agree_with_a_fresh_step_and_leave_the_parent_intact() {
    use swb_core::fingerprint::replay_fingerprint;
    for seat in [0, 1] {
        let mut middle = graveyard_prompt(seat);
        middle.step(GRAVEYARD_NEXT_PAGE).unwrap();
        for mut env in [game(seat), mode_choice(seat, 10353310), graveyard_prompt(seat), middle] {
            let mask = env.action_mask().unwrap();
            let before = replay_fingerprint(&env);
            for (a, &legal) in mask.iter().enumerate() {
                if !legal {
                    assert!(env.fork_step(a).is_err());
                    continue;
                }
                let mut expected = env.clone();
                let direct = expected.step(a).unwrap();
                let (mut child, forked) = env.fork_step(a).unwrap();
                assert_eq!(
                    (direct.reward, direct.terminated, direct.truncated),
                    (forked.reward, forked.terminated, forked.truncated)
                );
                assert_eq!(expected.action_mask().unwrap(), child.action_mask().unwrap());
                assert_eq!(replay_fingerprint(&expected), replay_fingerprint(&child));
                assert_eq!(expected.agent_steps, child.agent_steps);
            }
            assert!(env.fork_step(usize::MAX).is_err());
            assert_eq!(mask, env.action_mask().unwrap());
            assert_eq!(before, replay_fingerprint(&env));
        }
    }
}

#[test]
fn every_action_can_be_the_consuming_beam_branch() {
    use swb_core::fingerprint::replay_fingerprint;
    use swb_core::search::eval::Heuristic;
    use swb_core::search::plan::{legal, plan, PlanCfg, Stats};

    let ev = Heuristic { w: Default::default() };
    for seat in [0, 1] {
        let mut middle = graveyard_prompt(seat);
        middle.step(GRAVEYARD_NEXT_PAGE).unwrap();
        for mut root in [game(seat), mode_choice(seat, 10353310), graveyard_prompt(seat), middle] {
            // Force every child to become a leaf, including a page turn.
            root.max_agent_steps = Some(root.agent_steps + 1);
            let actions = legal(&mut root);
            let before = replay_fingerprint(&root);
            for count in 0..=actions.len() {
                let keep = &actions[..count];
                let cfg = PlanCfg {
                    root_only: Some(std::sync::Arc::new(keep.iter().copied().collect())),
                    max_depth: 1,
                    ..Default::default()
                };
                let mut stats = Stats::default();
                let leaves = plan(&root, seat, &ev, &cfg, &mut stats);
                assert_eq!((stats.errors, stats.expanded, leaves.len()), (0, count as u64, count));
                for (leaf, &a) in leaves.iter().zip(keep) {
                    let (expected, _) = root.fork_step(a as usize).unwrap();
                    assert_eq!((leaf.first, leaf.seq.as_slice()), (a, &[a][..]));
                    assert_eq!(replay_fingerprint(&leaf.env), replay_fingerprint(&expected));
                    assert_eq!(state_key(&leaf.env), state_key(&expected));
                    for viewer in [0, 1] {
                        assert_eq!(public_key(&leaf.env, viewer), public_key(&expected, viewer));
                    }
                }
                assert_eq!(before, replay_fingerprint(&root));
            }
        }
    }
}

#[test]
fn stale_effect_answers_do_not_consume_the_real_request() {
    use swb_core::engine::EngineError;
    for mut env in [mode_choice(0, 10353310), graveyard_prompt(1)] {
        let req = env.core.state.pending_choice().unwrap().clone();
        for wrong_frame in [true, false] {
            let mut broken = env.clone();
            let pending = broken.core.state.pending_choice_mut().unwrap();
            let swb_core::state::ChoiceOrigin::Effect { frame, operation, .. } = &mut pending.continuation_id else {
                panic!("fixture must have a live effect");
            };
            if wrong_frame {
                *frame += 1;
            } else {
                *operation += 1;
            }
            let stale = pending.clone();
            let fail = broken.core.choose(req.player_index, &req.options[0].option_id);
            assert!(matches!(fail, Err(EngineError::Internal(_))));
            assert_eq!(broken.core.state.pending_choice(), Some(&stale));
        }
        env.core.choose(req.player_index, &req.options[0].option_id).unwrap();
    }
}

#[test]
fn choose_two_preserves_the_original_mode_index_in_each_remaining_option() {
    for seat in [0, 1] {
        for cid in [10353310, 10852310, 11043310] {
            let root = mode_choice(seat, cid);
            let options = &root.core.state.pending_choice().unwrap().options;
            for first in 0..4 {
                let mut env = root.clone();
                env.step(CHOICE_OFFSET + first).unwrap();
                let (v3, v4) = observations(&mut env, seat);
                for (i, mode) in (0..4).filter(|&j| j != first).enumerate() {
                    let action = CHOICE_OFFSET + i;
                    let d = describe(&mut env, action);
                    assert_eq!(d["option"]["option_id"], options[mode].option_id.as_str());
                    assert_eq!(d["option_index"], i);
                    let b = V4_CHOICE_OFF + i * V4_CHOICE_STRIDE;
                    assert_eq!(
                        (v3[224 + i * 4 + 1], v4[b + 1]),
                        (mode as u8, mode as u8),
                        "{cid} first {first}, action {action}"
                    );
                }
            }
        }
    }
}

/// Adventure Guild's activation is public but the chosen recipient may be
/// absent in a single-seat replay. Test both choices from the same position.
#[test]
fn adventure_guild_rush_grants_only_follower_attacks_to_the_selected_new_unit() {
    use serde_json::json;
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "first": 1, "turn": 14,
        "me": {"class_id":7, "turns_started":7, "hp":8, "pp":0, "max_pp":7, "board":[
            {"kind":"unit","card":11071120,"atk":7,"hp":7,"evolved":true,"super_evolved":true},
            {"kind":"unit","card":10072120,"atk":4,"hp":4,"summoned_this_turn":true,"kw":["守护"]},
            {"kind":"amulet","card":10002210}
        ]},
        "opp": {"class_id":4, "turns_started":7, "hp":20, "board":[
            {"kind":"unit","card":90041130,"atk":2,"hp":2},
            {"kind":"unit","card":10644110,"atk":7,"hp":6,"evolved":true},
            {"kind":"unit","card":90041130,"atk":2,"hp":2}
        ]}
    }))
    .unwrap();
    let mut start = swb_core::search::live::build(&spec).unwrap();
    let first = ATTACK_OFFSET;
    let rider = first + TARGETS_PER_ATTACKER;
    let before = start.action_mask().unwrap();
    assert!(before[first]);
    assert!(before[rider..rider + TARGETS_PER_ATTACKER].iter().all(|&legal| !legal));
    let activate = EVOLVE_OFFSET + 2;
    assert!(before[activate]);
    start.step(activate).unwrap();
    for target in 0..=1 {
        let mut game = start.clone();
        let select = CHOICE_OFFSET + target;
        assert!(game.action_mask().unwrap()[select]);
        assert_eq!(swb_core::search::live::describe(&mut game, select)["option"]["target"]["slot"], target);
        game.step(select).unwrap();
        assert_eq!(game.core.p(0).board.len(), 2);
        let mask = game.action_mask().unwrap();
        assert!(mask[first]);
        assert!(!mask[rider], "Rush must not unlock the leader");
        assert_eq!(&mask[rider + 1..rider + 4], &[target == 1; 3]);
        assert!(!mask[rider + 4] && !mask[rider + 5]);
        if target == 1 {
            game.step(rider + 1).unwrap();
            assert_eq!(game.core.p(1).board.len(), 2);
        }
    }
}
