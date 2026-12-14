#![cfg(feature = "search")]

//! Replay fingerprints must distinguish continuations that can change
//! a future command or its visible inputs. They are not a public view.
use serde_json::{json, Value};
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{Env, END_TURN};
use swb_core::fingerprint::{cond_fp, hand_fp, op_fp, Fp};
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::search::live::build;
use swb_core::state::*;
use swb_core::types::*;
use swb_core::val::ObjRef;

fn scene() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(
        &serde_json::from_value(json!({
            "first":0,"turn":15,
            "me":{"class_id":1,"turns_started":8,"max_pp":8,"pp":8,"deck":[10904110,10001110],
                  "hand":[10001110],"board":[{"kind":"unit","card":11021120,"atk":2,"hp":2}]},
            "opp":{"class_id":1,"turns_started":7,"deck_count":8,"played":[10001110]}
        }))
        .unwrap(),
    )
    .unwrap()
}

fn stamp(g: &Env) -> Value {
    Fp { e: &g.core }.fingerprint()
}

#[test]
fn observational_evidence_is_part_of_the_environment_replay_check() {
    use swb_core::fingerprint::replay_fingerprint;
    use swb_core::obs_v4::ObsV4Unknown;
    let a = scene();
    let mut variants = vec![a.clone(); 5];
    hist_mut(&mut variants[0].core.public_log)[0].turn = 1;
    variants[1].core.record_public_tutor(1, &DeckFilter { cost_min: Some(3), ..DeckFilter::default() });
    variants[2].core.record_public_banish(0, bundle().card(10001110).unwrap(), "banish", true);
    variants[3].v4_unknown = Some(ObsV4Unknown { global_unknown: 2, ..ObsV4Unknown::default() });
    variants[4].truncated = true;
    let fp = replay_fingerprint(&a);
    for (i, b) in variants.iter().enumerate() {
        assert!(stamp(&a) == stamp(b), "observer evidence changed the underlying simulation {i}");
        assert!(fp != replay_fingerprint(b), "replay context {i}");
    }
    let mut clone = a.clone();
    clone.action_mask().unwrap();
    clone.core.record_events = true;
    assert!(fp == replay_fingerprint(&clone));
}

#[test]
fn compare_operands_and_operator_affect_nested_rules() {
    let make = |left: i64, op: &str, right: i64| -> Condition {
        serde_json::from_value(json!({"type":"compare","left":{"type":"constant","value":left},
                                  "operator":op,"right":{"type":"constant","value":right}}))
        .unwrap()
    };
    let first = cond_fp(&make(2, ">=", 2));
    for changed in [make(1, ">=", 2), make(2, ">", 2), make(2, ">=", 3)] {
        assert_ne!(first, cond_fp(&changed));
    }
}

#[test]
fn selection_exclusions_damage_timing_and_cost_basis_affect_effects() {
    let mut op = Op::new(EffectKind::SelectTargets, TargetKind::EnemyUnit);
    op.deck_filter = Some(Default::default());
    let a = op_fp(&op);
    let mut changed = vec![op.clone(); 3];
    changed[0].exclude_target_key = Some("first".into());
    changed[1].simultaneous_with_next = true;
    changed[2].deck_filter.as_mut().unwrap().base_cost = true;
    for b in changed {
        assert!(a != op_fp(&b), "different operation {b:?}");
    }
}

#[test]
fn hidden_target_bounds_and_before_copy_evidence_are_preserved() {
    let g = scene();
    let mut h = g.core.p(0).hand[0].clone();
    h.public_runtime = Some(Default::default());
    let prior = hand_fp(&h);
    std::sync::Arc::make_mut(h.public_runtime.as_mut().unwrap()).uncertainty.discount = 1;
    assert!(prior != hand_fp(&h));
    let mut src = CopySource {
        selection: CopySelection::Independent,
        candidates: vec![h.definition],
        candidate_owner: None,
        candidate_runtime: vec![],
        candidate_exits: vec![],
        folded_discount: None,
        exact_enemy_copy: false,
        anonymous_slot: true,
        anonymous_width: Some(2),
        known_before: vec![],
        modifier_floor: 1,
        public_boosts: 0,
        evolutions_base: 0,
    };
    h.copy_source = Some(src.clone().into());
    let prior = hand_fp(&h);
    src.known_before.push((0, 10001110));
    h.copy_source = Some(src.into());
    assert!(prior != hand_fp(&h));
}

#[test]
fn only_the_current_form_counts_prior_fusion_costs() {
    let mut g = scene();
    let m = FusionMaterial {
        definition: bundle().card(90071220).unwrap(),
        entity_id: 57,
        owner: 0,
        consumed_sequence: 1,
        fused_into_entity_id: 42,
        fused_into_card_id: 90071210,
        origin: CardOrigin::Token,
        source_origin: None,
        inherited_material_ids: vec![],
        public_known: false,
        copy_source: None,
    };
    swb_core::state::hist_mut(&mut g.core.pm(0).fusion_materials).push(m);
    let old = stamp(&g);
    swb_core::state::hist_mut(&mut g.core.pm(0).fusion_materials)[0].fused_into_card_id = 90072110;
    assert!(old != stamp(&g));
}

#[test]
fn invocation_guard_distinguishes_end_turn_results() {
    let mut a = scene();
    let p = a.core.pm(0);
    p.plays = [10201110, 10001110, 10002110, 10001130, 10101310, 10404110, 10002120, 10504110]
        .into_iter()
        .map(|id| bundle().card(id).unwrap())
        .zip(1..=8)
        .collect();
    let mut b = a.clone();
    b.core.turn_end_invocation_turn = Some(b.core.turn());
    let different = stamp(&a) != stamp(&b);
    for g in [&mut a, &mut b] {
        g.step(END_TURN).unwrap();
    }
    assert_eq!((a.core.p(0).board.len(), b.core.p(0).board.len()), (2, 1));
    assert!(different);
}

#[test]
fn visible_history_is_not_just_a_cost_list() {
    let a = scene();
    let mut b = a.clone();
    let c = bundle().card(10011120).unwrap();
    let first = *b.core.p(1).plays.iter().next().unwrap();
    assert_eq!(c.cost, first.definition.cost);
    assert_eq!(b.core.p(1).plays.len(), 1);
    b.core.pm(1).plays = [(c, first.base_cost)].into_iter().collect();
    hist_mut(&mut b.core.public_log)[0].card = (c.index + 1) as u16;
    let obs = |g: &Env| {
        let mut v = vec![0; OBS_V3_SIZE];
        encode_v3(&g.core, 0, &mut v).unwrap();
        v
    };
    assert_ne!(obs(&a), obs(&b));
    assert!(stamp(&a) != stamp(&b));
}

#[test]
fn separate_public_evidence_for_private_world_sampling() {
    let a = scene();
    let mut variants = vec![a.clone(); 5];
    variants[0].core.pm(1).initial_deck_size = Some(30);
    variants[1].core.pm(1).revealed_cards = vec![bundle().card(10011120).unwrap()].into();
    variants[2].core.pm(1).unplaced_copy_discounts = vec![1].into();
    variants[3].core.pm(0).hand_span = Some([0, 1]);
    variants[4].core.pm(0).hand_links = vec![vec![HandLink::Shown(10001110)]].into();
    for (i, g) in variants.iter().enumerate() {
        assert!(stamp(&a) != stamp(g), "public evidence {i}");
    }
}

#[test]
fn references_distinguish_a_live_object_from_a_departed_copy() {
    let g = scene();
    let f = Fp { e: &g.core };
    let b = &g.core.p(0).board[0];
    let obj = ObjRef::of(b);
    let def = b.definition();
    let mut a = EffectFrame::new(0, def, None, empty_ops());
    let s = BoundTargetSnapshot {
        entity_id: obj.eid,
        board_object: None,
        controller: 0,
        zone: "board".into(),
        card_id: def.card_id,
        card_type: "随从".into(),
        card_name: "sample".into(),
        cost: def.cost,
        definition: def,
        attack: Some(2),
    };
    let op = bundle().operations_for(999101, Trigger::Fanfare)[0].clone();
    a.target_bindings.bind("copy".into(), op.clone(), vec![s.clone()]);
    let mut c = a.clone();
    c.target_bindings.bind("copy".into(), op, vec![BoundTargetSnapshot { board_object: Some(obj), ..s }]);
    assert!(f.frame(&a) != f.frame(&c));
    c = a.clone();
    c.event_source_object = Some(obj);
    assert!(f.frame(&a) != f.frame(&c));
}

#[test]
fn a_captured_listener_is_bound_to_one_generation_of_a_permanent() {
    let g = scene();
    let f = Fp { e: &g.core };
    let b = &g.core.p(0).board[0];
    let mut e = GameEvent::new(EventType::CardPlayed, 0);
    e.listener_sources = Some(vec![ListenerSource::board(0, b)]);
    let live = f.event(&e);
    e.listener_sources.as_mut().unwrap()[0].oid += 222;
    assert!(live != f.event(&e));
    let deferred = f.event(&e);
    e.faith_sources = Some(vec![]);
    assert!(deferred != f.event(&e));
}

#[test]
fn a_same_card_transform_cannot_take_over_a_paused_listener_or_its_child() {
    let mut g = scene();
    let core = &mut g.core;
    let mut replacement = core.p(0).board[0].clone();
    let captured = ListenerSource::board(0, &replacement);
    let opts = swb_core::engine::StartOpts {
        listener: Some(ListenerActivation { source: captured, index: 0 }),
        ..Default::default()
    };
    let slot = core.queue_effects(captured.card, Some(captured.entity), empty_ops(), 0, "listener", opts).unwrap();
    let frame = core.state.effect_stack()[slot].clone();
    let child = core.queue_effects_from_frame(&frame, empty_ops(), "nested", None).unwrap();
    let child_id = core.state.effect_stack()[child].fid;
    assert!(core.source_entity_in_play(frame.fid).unwrap());
    assert!(core.source_entity_in_play(child_id).unwrap());
    let BoardCard::Unit(unit) = &mut replacement else { panic!("fixture must be a unit") };
    unit.oid += 132;
    core.replace_board_at(0, 0, replacement);
    assert_eq!(core.p(0).board[0].entity_id(), captured.entity);
    assert_eq!(core.p(0).board[0].definition(), captured.card);
    assert!(!core.source_entity_in_play(frame.fid).unwrap());
    assert!(!core.source_entity_in_play(child_id).unwrap());
}
