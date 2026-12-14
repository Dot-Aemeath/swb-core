#![cfg(feature = "search")]

//! The leader HP ledger must include max-defense changes and the
//! distinction between the requested restoration and the applied amount.
use serde_json::json;
use swb_core::bundle::load_bundle;
use swb_core::env::{Env, PLAY_OFFSET};
use swb_core::search::live::build;
use swb_core::state::Command;

fn game(class: i64, hand: &[i64], ours: i64, theirs: i64) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut e = build(
        &serde_json::from_value(json!({
            "turn":19,"first":0,
            "me":{"class_id":class,"hp":ours,"pp":10,"max_pp":10,"turns_started":10,"hand":hand,
                  "deck":[10001110,10001110]},
            "opp":{"class_id":3,"hp":theirs,"deck_count":8,"turns_started":9}
        }))
        .unwrap(),
    )
    .unwrap();
    e.core.record_events = true;
    e
}

fn changes(e: &Env) -> Vec<(i64, i64, i64)> {
    e.core
        .recorded_events
        .iter()
        .filter(|r| r.kind == "leader_max_health_changed")
        .map(|r| {
            assert!(r.card_public);
            (r.seat, r.card_id.unwrap(), r.amount.unwrap())
        })
        .collect()
}

fn hp(e: &Env, seat: i64) -> (i64, i64) {
    let p = e.core.p(seat);
    (p.health, p.max_health)
}

#[test]
fn setting_either_maximum_to_one_does_not_deal_damage() {
    for (seat, class, card, mode) in [(0, 4, 10444120, "enhance_10"), (1, 3, 90004310, "normal")] {
        let mut e = game(class, &[card], 14, 14);
        let cmd = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: mode.into() };
        assert!(e.core.legal_commands().unwrap().contains(&cmd));
        e.core.apply(&cmd).unwrap();
        assert_eq!(hp(&e, seat), (1, 1));
        assert_eq!(hp(&e, 1 - seat), (14, 20));
        assert!(!e.core.recorded_events.iter().any(|r| r.kind == "damage_applied"));
        assert_eq!(changes(&e), [(seat, card, -19)]);
    }
}

#[test]
fn a_fused_rampage_reduces_the_cap_even_without_an_enemy_follower() {
    for fused in [false, true] {
        for cap in [1, 2, 9, 19, 20] {
            for life in [1, cap] {
                let mut e = game(7, &[11074110, 90001210], 12, life);
                e.core.pm(1).max_health = cap;
                if fused {
                    let id = e.core.p(0).hand[0].entity_id;
                    let mat = e.core.p(0).hand[1].entity_id;
                    e.core.apply(&Command::BeginFusion { player_index: 0, fusion_entity_id: id }).unwrap();
                    for option in [format!("hand:{mat}"), "fusion:confirm".into()] {
                        e.core.apply(&Command::Choose { player_index: 0, option_id: option.into() }).unwrap();
                    }
                }
                e.step(PLAY_OFFSET).unwrap();
                let limit = if fused { (cap + 1) / 2 } else { cap };
                assert_eq!(hp(&e, 1), (life.min(limit), limit));
                assert_eq!(changes(&e), if fused { vec![(1, 11074110, limit - cap)] } else { vec![] });
            }
        }
    }
}

#[test]
fn the_unique_fool_crest_reduces_maximum_health_once_per_later_entry() {
    // Duplicate names never occupy another leader slot. The first Fanfare
    // grants the crest after this follower's entry has been captured.
    for life in [8, 20] {
        let mut e = game(3, &[10534110; 3], 20, life);
        for (i, limit) in [20, 18, 16].into_iter().enumerate() {
            e.core.recorded_events.clear();
            e.step(PLAY_OFFSET).unwrap();
            assert_eq!(hp(&e, 1), (life.min(limit), limit));
            assert_eq!(e.core.p(0).emblems.len(), 1);
            assert_eq!(changes(&e), vec![(1, 10534110, -2); usize::from(i > 0)]);
        }
    }
}

#[test]
fn leader_heal_records_the_positive_request_even_at_full_health() {
    for life in [10, 18, 19, 20] {
        let mut e = game(4, &[10742310], life, 20);
        e.step(PLAY_OFFSET).unwrap();
        let event = e.core.recorded_events.iter().find(|r| r.kind == "leader_healed").unwrap();
        assert_eq!((event.seat, event.requested_amount, event.amount), (0, Some(3), Some((20 - life).min(3))));
        assert_eq!(hp(&e, 0), ((life + 3).min(20), 20));
    }
}
