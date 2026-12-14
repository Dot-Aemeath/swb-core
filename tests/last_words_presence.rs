//! Presence checks must agree with the abilities available on the current form.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::engine::{Engine, GameConfig};
use swb_core::eval::entity_has_last_words;
use swb_core::state::{CardOrigin, Command};

const LIEUTENANT: i64 = 10951120;
const COLONEL: i64 = 10952110;
const REAPER: i64 = 10953310;
const FILLER: i64 = 10001110;

fn bundle() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

fn game() -> Engine {
    let filler = bundle().card(FILLER).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 5, 5, 15, cfg);
    e.reset(Some(15)).unwrap();
    let def = bundle().emblem_def("istyndet_vs_mitilykket").unwrap();
    e.add_emblem_to_player(0, def, bundle().card(def.source_card_id).unwrap()).unwrap();
    summon(&mut e, 1, FILLER);
    e
}

fn summon(e: &mut Engine, owner: i64, cid: i64) -> i64 {
    let card = bundle().card(cid).unwrap();
    let id = e.summon_follower_to_board(owner, card, "effect_summon", CardOrigin::Deck).unwrap();
    e.resolve_event_queue().unwrap();
    id
}

fn play(e: &mut Engine, cid: i64, pp: i64, mode: &'static str) {
    let id = e.state.allocate_entity_id();
    let hand_index = e.p(0).hand.len() as i64;
    e.pm(0).mana = pp;
    e.pm(0).hand.push(Engine::make_hand_card(bundle().card(cid).unwrap(), id, CardOrigin::Deck, None, &[]));
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: mode.into() }).unwrap();
    if e.state.pending_choice().is_some() {
        let commands = e.legal_commands().unwrap();
        assert_eq!(commands.len(), 1);
        e.apply(&commands[0]).unwrap();
    }
}

#[test]
fn crystallize_only_last_words_do_not_make_the_follower_an_emblem_target() {
    for cid in [10661110, 10662110, 10663110, 10962120] {
        let mut e = game();
        let id = summon(&mut e, 0, cid);
        e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        assert_eq!(e.p(1).board.len(), 1, "{cid}");
        assert_eq!(e.p(0).board[0].entity_id(), id);
    }
}

#[test]
fn crystallized_amulets_are_targets_and_summon_their_followers() {
    for cid in [10661110, 10662110, 10663110, 10962120, COLONEL] {
        let mut e = game();
        let mode = bundle().modes_for(cid).iter().find(|m| m.is_crystallize()).unwrap();
        play(&mut e, cid, mode.cost, &mode.mode_id);
        assert!(e.p(0).board[0].as_amulet().is_some());
        e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        assert!(e.p(1).board.is_empty(), "{cid}");
        assert_eq!(e.p(0).board[0].as_unit().unwrap().definition.card_id, cid);
    }
}

#[test]
fn colonel_has_its_own_follower_last_words_too() {
    let mut e = game();
    e.pm(0).health = 10;
    summon(&mut e, 0, COLONEL);
    e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
    assert!(e.p(1).board.is_empty());
    assert!(e.p(0).board.is_empty());
    assert_eq!(e.p(0).health, 12);
}

#[test]
fn a_grant_after_loss_of_printed_last_words_is_an_emblem_target() {
    for silence in [false, true] {
        let mut e = game();
        let first = summon(&mut e, 0, LIEUTENANT);
        if silence {
            e.find_unit_mut(first).unwrap().remove_all_abilities();
        } else {
            assert!(e.attempt_effect_destroy_unit(first, 1, None, None).unwrap());
            e.stabilize().unwrap();
            assert!(e.p(0).board[0].as_unit().unwrap().last_words_removed);
        }
        let copy = e.p(0).board[0].entity_id();
        assert!(!entity_has_last_words(&e.p(0).board[0]));
        play(&mut e, REAPER, 2, "normal");
        assert_eq!(e.p(0).board[0].as_unit().unwrap().granted_last_words.len(), 1);
        e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        assert!(e.p(1).board.is_empty());
        assert_eq!(e.p(0).board.len(), 1);
        assert_ne!(e.p(0).board[0].entity_id(), copy);
        assert!(entity_has_last_words(&e.p(0).board[0]));
    }
}
