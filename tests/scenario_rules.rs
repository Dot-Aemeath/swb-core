#![cfg(feature = "search")]

//! Probe positions use the same card initialization as regular games.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::engine::Engine;
use swb_core::env::Env;
use swb_core::kw::Rt;
use swb_core::search::scenario;
use swb_core::state::{CardOrigin, Command, Unit};

fn bundle() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

fn position(board: serde_json::Value, hand: &[i64]) -> Env {
    bundle();
    let spec = serde_json::from_value(serde_json::json!({
        "turn": 13,
        "me": {"class_id": 7, "pp": 10, "evo": 1, "super_evo": 1, "hand": hand, "board": board},
        "opp": {"class_id": 4, "board": [{"atk": 1, "hp": 1}]}
    }))
    .unwrap();
    scenario::build(&spec).unwrap()
}

#[test]
fn probe_hand_matches_regular_draws_for_every_card() {
    let mut missed = vec![];
    for cards in bundle().cards.chunks(9) {
        let hand: Vec<_> = cards.iter().map(|c| c.card_id).collect();
        let env = position(serde_json::json!([]), &hand);
        for h in &env.core.p(0).hand {
            let drawn = Engine::make_hand_card(h.definition, h.entity_id, CardOrigin::Deck, None, &[]);
            if (h.spellboost_cost_reduction(), h.cannot_be_played(), h.effective_rt())
                != (drawn.spellboost_cost_reduction(), drawn.cannot_be_played(), drawn.effective_rt())
            {
                missed.push(h.card_id());
            }
        }
    }
    assert!(missed.is_empty(), "affected hand cards: {} {:?}", missed.len(), &missed[..missed.len().min(6)]);
}

#[test]
fn fresh_probe_units_match_regular_summons_for_every_follower() {
    let cards: Vec<_> = bundle().cards.iter().filter(|c| c.is_follower).collect();
    let mut missed = vec![];
    for group in cards.chunks(5) {
        let units: Vec<_> = group
            .iter()
            .map(|c| {
                serde_json::json!({
                    "card": c.card_id, "atk": c.attack, "hp": c.life, "can_attack": false
                })
            })
            .collect();
        let env = position(units.into(), &[]);
        for b in &env.core.p(0).board {
            let u = b.as_unit().unwrap();
            let mut natural = Unit::summon(u.definition, u.entity_id, CardOrigin::Deck, None).with_oid(u.oid);
            Engine::apply_initial_keyword_overrides(&mut natural);
            Engine::apply_initial_passives(&mut natural);
            if *u != natural {
                missed.push(u.definition.card_id);
            }
        }
    }
    assert!(
        missed.is_empty(),
        "affected followers: {} of {} {:?}",
        missed.len(),
        cards.len(),
        &missed[..missed.len().min(6)]
    );
}

#[test]
fn super_evolved_probe_cannot_evolve_again_and_ignores_ability_destruction() {
    let mut env = position(serde_json::json!([{"card": 90071110, "atk": 4, "hp": 4, "super_evolved": true}]), &[]);
    let id = env.core.p(0).board[0].entity_id();
    let commands = env.core.legal_commands().unwrap();
    assert!(!commands.contains(&Command::Evolve { player_index: 0, unit_id: id }));
    assert!(!commands.contains(&Command::SuperEvolve { player_index: 0, unit_id: id }));
    assert!(!env.core.attempt_effect_destroy_unit(id, 0, None, None).unwrap());
}

#[test]
fn explicit_keywords_override_printed_exclusions_regardless_of_order() {
    for kw in [["疾驰", "突进", "屏障"], ["屏障", "突进", "疾驰"]] {
        let env = position(serde_json::json!([{"card": 10434110, "atk": 3, "hp": 4, "can_attack": false, "kw": kw}]), &[]);
        let u = env.core.p(0).board[0].as_unit().unwrap();
        assert!(u.can_attack_leader());
        assert!(u.has_rt(Rt::Barrier));
        assert_eq!(u.barrier_charges, 1);
    }
}

#[test]
fn scenario_spellboost_changes_what_can_be_played() {
    let mut env = position(serde_json::json!([]), &[10031310, 10032120, 90071210, 90071220]);
    let play = |hand_index| Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() };
    env.core.apply(&play(0)).unwrap();
    let cmds = env.core.legal_commands().unwrap();
    assert_eq!(env.core.p(0).mana, 9);
    assert!(cmds.contains(&play(0)));
    assert!(!cmds.contains(&play(1)));
    assert!(!cmds.contains(&play(2)));
}
