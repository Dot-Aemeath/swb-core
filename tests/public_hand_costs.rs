#![cfg(feature = "search")]

//! Public hand-cost changes affect the next turn even on face-down cards.
//! Never use private prices or names to infer which cards were affected.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::Engine;
use swb_core::env::{Env, ATTACK_OFFSET, CHOICE_OFFSET, END_TURN, PLAY_OFFSET};
use swb_core::obs::{encode_v3, OBS_V3_SIZE};
use swb_core::obs_v4::{encode_v4, OBS_V4_SIZE};
use swb_core::search::live::{build, view};
use swb_core::state::{CardOrigin, CostModifier};

fn choice(hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut env = build(
        &serde_json::from_value(json!({
            "turn":10,"first":1,
            "me":{"class_id":4,"turns_started":5,"hp":3,"max_pp":7,"pp":5,"hand":[10244110],
                  "evo":0,"super_evo":0,"extra_pp_available":false,"deck":[10001110,10001110]},
            "opp":{"class_id":5,"turns_started":5,"max_pp":5,"hand_hidden":hand.len(),"deck_count":18}
        }))
        .unwrap(),
    )
    .unwrap();
    for (h, &id) in env.core.pm(1).hand.iter_mut().zip(hand) {
        *h = Engine::make_hand_card(bundle().card(id).unwrap(), h.entity_id, CardOrigin::Deck, None, &[]);
    }
    env.step(PLAY_OFFSET).unwrap();
    assert_eq!(env.core.p(0).hand[0].card_id(), 90044310);
    env.step(PLAY_OFFSET).unwrap();
    env
}

fn encode(env: &mut Env) -> (Vec<u8>, Vec<u8>) {
    let mut v3 = vec![0; OBS_V3_SIZE];
    let mut v4 = vec![0; OBS_V4_SIZE];
    encode_v3(&env.core, 0, &mut v3).unwrap();
    encode_v4(env, 0, &mut v4).unwrap();
    (v3, v4)
}

fn check(env: &mut Env, up: u8, down: u8) {
    let (v3, v4) = encode(env);
    assert_eq!((v3[23] >> 3, v3[24] >> 3), (up.min(31), down.min(31)));
    assert_eq!(v4[1675..1677], [up, down]);
}

#[test]
fn the_cost_mode_stops_a_storm_lethal_even_with_no_damaged_followers() {
    let mut tax = choice(&[10051110, 10001130]);
    let mut no_tax = tax.clone();
    no_tax.step(CHOICE_OFFSET).unwrap();
    tax.step(CHOICE_OFFSET + 1).unwrap();
    assert_eq!(tax.action_mask().unwrap(), no_tax.action_mask().unwrap());
    let mut win = no_tax.clone();
    let mut blocked = tax.clone();
    win.step(END_TURN).unwrap();
    blocked.step(END_TURN).unwrap();
    assert!(win.action_mask().unwrap()[PLAY_OFFSET]);
    assert!(!blocked.action_mask().unwrap()[PLAY_OFFSET]);
    win.step(PLAY_OFFSET).unwrap();
    win.step(ATTACK_OFFSET).unwrap();
    assert_eq!(win.core.state.winner(), Some(1));
    let old = encode(&mut no_tax);
    let new = encode(&mut tax);
    assert!(old.0 != new.0, "v3 omits a public cost increase");
    assert!(old.1 != new.1, "v4 omits a public cost increase");
    check(&mut tax, 2, 0);
    check(&mut no_tax, 0, 0);
    check(&mut blocked, 2, 0); // the next draw does not pay for the prior hand
    blocked.step(END_TURN).unwrap();
    check(&mut blocked, 0, 0);
}

#[test]
fn the_public_surcharge_does_not_identify_private_cards_or_private_discounts() {
    let mut first = choice(&[10051110, 10001130]);
    let mut other = choice(&[10001110, 10051130]);
    other.core.pm(1).hand[0].cost_modifiers.push(CostModifier {
        modifier_id: 777,
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 6,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    for env in [&mut first, &mut other] {
        env.step(CHOICE_OFFSET + 1).unwrap();
        let spec = view(env, 0, 7).unwrap();
        assert!(spec.opp.known_hand.is_empty());
        assert_eq!(spec.opp.hidden_costs.len(), 2);
        check(env, 2, 0);
        check(&mut build(&spec).unwrap(), 2, 0);
    }
    assert!(encode(&mut first) == encode(&mut other));
}

#[test]
fn public_cost_changes_aggregate_without_exposing_hand_order_or_final_costs() {
    let mut e = choice(&[10001110, 10051130]);
    e.step(CHOICE_OFFSET + 1).unwrap();
    let h = &mut e.core.pm(1).hand[0];
    h.cost_modifiers.push(CostModifier {
        modifier_id: 778,
        mode: swb_core::types::CostChangeMode::Subtract,
        amount: 8,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    h.public_runtime_mut().modifier_ids.push(778);
    check(&mut e, 2, 8);
    let h = &mut e.core.pm(1).hand[1];
    h.cost_modifiers.push(CostModifier {
        modifier_id: 779,
        mode: swb_core::types::CostChangeMode::Add,
        amount: 34,
        lifetime: swb_core::state::ModifierLifetime::PERMANENT,
    });
    h.public_runtime_mut().modifier_ids.push(779);
    check(&mut e, 36, 8);
    check(&mut build(&view(&e, 0, 19).unwrap()).unwrap(), 36, 8);
}
