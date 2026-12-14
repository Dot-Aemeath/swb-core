#![cfg(feature = "search")]

use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::{CHOICE_OFFSET, END_TURN, PLAY_OFFSET};
use swb_core::search::live::build;

#[test]
fn repeated_earth_rite_discounts_outlast_the_turn_for_both_hand_listeners() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    for rites in 0..=2 {
        let spec = serde_json::from_value(json!({
            "turn": 13, "first": 0,
            "me": {"class_id": 3, "hp": 20, "pp": 7, "max_pp": 7, "turns_started": 7,
                   "hand": [10732310, 10732310, 10731310, 10733310, 10914120],
                   "board": [{"kind":"amulet", "card":90031210, "stack":4}], "deck": [10001110,10001110]},
            "opp": {"class_id": 1, "hp": 20, "turns_started": 6, "deck_count": 10}
        }))
        .unwrap();
        let mut env = build(&spec).unwrap();
        for i in 0..2 {
            env.step(PLAY_OFFSET).unwrap();
            env.step(CHOICE_OFFSET + usize::from(i < rites)).unwrap();
        }
        let temporary = bundle().card(10914120).unwrap().cost;
        assert_eq!(env.core.p(0).hand[2].current_cost(), temporary - 2);
        for half in 0..=2 {
            for card in &env.core.p(0).hand[..2] {
                assert_eq!(card.current_cost(), 4 - rites, "card {} after {half} end turns", card.card_id());
            }
            if half < 2 {
                env.step(END_TURN).unwrap();
            }
        }
        assert_eq!(env.core.p(0).hand[2].current_cost(), temporary);
    }
}
