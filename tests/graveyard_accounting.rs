#![cfg(feature = "search")]

//! Check the distinction between shadow points and physical graveyard entries.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::engine::RecordedEvent;
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::kw::Rt;
use swb_core::search::live::{build, view};
use swb_core::state::CardOrigin;
use swb_core::types::EventType;

fn position(shadows: i64, hand: &[i64]) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spec = serde_json::from_value(json!({
        "turn":15, "first":0,
        "me":{"class_id":5,"hp":17,"pp":10,"max_pp":10,"shadows":shadows,"turns_started":8,
              "deck":[10001110,10001110,10001110],"hand":hand},
        "opp":{"class_id":5,"hp":20,"turns_started":7,"deck_count":15}
    }))
    .unwrap();
    let mut e = build(&spec).unwrap();
    e.core.record_events = true;
    e
}

fn changes(events: &[RecordedEvent]) -> Vec<(&'static str, i64)> {
    events
        .iter()
        .filter(|r| matches!(r.kind, "shadows_gained" | "necromancy_activated"))
        .map(|r| (r.kind, r.amount.unwrap()))
        .collect()
}

#[test]
fn generated_spells_report_the_same_provenance_to_listeners_and_the_graveyard() {
    for (id, origin, source) in [
        (90044320, CardOrigin::Token, None),
        (10753310, CardOrigin::Generated, None),
        (10753310, CardOrigin::Deck, None),
        (10753310, CardOrigin::Returned, Some(CardOrigin::Generated)),
    ] {
        let mut e = position(0, &[]);
        let card = bundle().card(id).unwrap();
        let g = e.core.send_to_graveyard(0, card, "spell_resolved", None, origin, source);
        let ev = e.core.state.event_queue().iter().find(|ev| ev.etype == EventType::GraveyardEntered).unwrap();
        assert_eq!(ev.metadata.getv("derived").as_bool(), Some(g.derived));
        assert_eq!(ev.metadata.getv("token").as_bool(), Some(g.token));
        assert_eq!(ev.metadata.int("entity_id"), Some(g.entity_id));
    }
}

#[test]
fn a_shadow_gain_can_fund_the_next_fanfare_without_creating_graveyard_cards() {
    for initial in [1, 2, 3] {
        let mut e = position(initial, &[10152210, 10051130]);
        e.step(PLAY_OFFSET).unwrap();
        assert_eq!(e.core.p(0).shadows, initial + 2);
        e.step(PLAY_OFFSET).unwrap();
        let spent = initial >= 2;
        let p = e.core.p(0);
        assert_eq!(p.shadows, initial + 2 - 4 * i64::from(spent));
        assert_eq!(p.board[1].as_unit().unwrap().has_rt(Rt::Storm), spent);
        assert!(p.graveyard.is_empty());
        let mut expected = vec![("shadows_gained", 2)];
        if spent {
            expected.push(("necromancy_activated", 4));
        }
        assert_eq!(changes(&e.core.recorded_events), expected);
    }
}

#[test]
fn a_draw_burn_can_pay_for_necromancy_but_the_spell_still_resolving_cannot() {
    for full in [false, true] {
        let mut hand = vec![10651310];
        if full {
            hand.extend([10001110; 8]);
        }
        let mut e = position(3, &hand);
        e.step(PLAY_OFFSET).unwrap();
        let p = e.core.p(0);
        assert_eq!(p.shadows, if full { 1 } else { 4 });
        assert_eq!(p.health, if full { 19 } else { 17 });
        assert_eq!(p.graveyard.len(), if full { 2 } else { 1 });
        assert_eq!(p.graveyard.last().unwrap().entry_cause, "spell_resolved");
        let opponent = view(&e, 1, 75).unwrap().opp;
        assert_eq!(opponent.graveyard_burns.len(), usize::from(full));
        assert_eq!(opponent.graveyard, [10651310]);
        let expected = if full { vec![("necromancy_activated", 4)] } else { vec![] };
        assert_eq!(changes(&e.core.recorded_events), expected);
    }
}
