#![cfg(feature = "search")]

//! Milteo & Luzen applies to follower Fanfare and Enhance, including their subeffects.
use serde_json::json;
use swb_core::bundle::{bundle, load_bundle};
use swb_core::env::Env;
use swb_core::kw::Rt;
use swb_core::search::live::build;
use swb_core::state::Command;

fn position(card: i64, pp: i64, crest: bool) -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let emblems = if crest { json!([{"id":"milteo_luzen_truth"}]) } else { json!([]) };
    let spec = serde_json::from_value(json!({
        "turn": 29, "first": 0,
        "me": {"class_id": 5, "hp": 20, "pp": pp, "max_pp": 10, "turns_started": 15,
               "hand": [card], "deck": [10001110,10001110], "emblems":emblems},
        "opp": {"class_id": 2, "hp": 20, "turns_started": 14, "deck_count": 10}
    }))
    .unwrap();
    build(&spec).unwrap()
}

fn play(e: &mut Env, mode_id: &'static str) {
    let cmd = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: mode_id.into() };
    assert!(e.core.legal_commands().unwrap().contains(&cmd), "expected mode {mode_id}");
    e.core.apply(&cmd).unwrap();
}

#[test]
fn suppressed_enhance_uses_the_normal_cost_and_still_auto_evolves() {
    let mut e = position(10152110, 4, true);
    play(&mut e, "normal");
    let p = e.core.p(0);
    assert_eq!(p.mana, 2);
    let u = p.board[0].as_unit().unwrap();
    assert!(u.evolved);
    assert!(!u.has_rt(Rt::Bane));
    let mut normal = position(10152110, 4, false);
    play(&mut normal, "enhance_4");
    assert_eq!(normal.core.p(0).mana, 0);
    assert!(normal.core.p(0).board[0].as_unit().unwrap().has_rt(Rt::Bane));
}

#[test]
fn only_followers_lose_enhance_modes() {
    let mut env = position(10152110, 10, true);
    for (&cid, modes) in &bundle().play_modes {
        let Some(c) = bundle().card(cid) else { continue };
        if !modes.iter().any(|m| m.is_enhance()) {
            continue;
        }
        env.core.pm(0).hand[0].definition = c;
        let mut plain = env.clone();
        plain.core.pm(0).emblems.clear();
        let normal = plain.core.selected_enhance_mode(0, 0).map(|m| m.mode_id.as_str());
        let actual = env.core.selected_enhance_mode(0, 0).map(|m| m.mode_id.as_str());
        assert_eq!(actual, if c.is_follower { None } else { normal }, "{cid}");
    }
}

#[test]
fn suppressed_fanfare_cannot_activate_sandalphons_super_skybound_art() {
    for crest in [true, false] {
        let mut e = position(10404110, 10, crest);
        play(&mut e, "normal");
        assert_eq!(e.core.p(1).health, if crest { 20 } else { 10 });
        assert_eq!(e.core.p(0).board[0].as_unit().unwrap().evolved, crest);
    }
}

#[test]
fn suppressed_belial_fanfare_cannot_grant_its_crest() {
    for crest in [true, false] {
        let mut e = position(10454120, 10, crest);
        play(&mut e, "normal");
        assert_eq!(e.core.p(0).emblems.iter().any(|m| m.emblem_id.as_str() == "belial_archangel_of_cunning"), !crest);
    }
}
