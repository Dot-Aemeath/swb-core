//! A follower transformed on the board is a different follower that has just
//! entered play: its attack count and summoning sickness reset, and only the
//! new form's Storm / Rush lets it attack this turn.
//! Client evidence: BTT_10531065-66 (增幅巫师 tutorial: 米蘭 attacks, 鴉良 evolves
//! and transforms it into Storm 壯麗大神隼, which "can attack again even though
//! the follower attacked before transforming") and BattlePuzzleHint_0138.

use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const MAMMOTH: i64 = 10002120; // 商队猛犸象 10/10 vanilla
const LOOTER: i64 = 10553110; // 致命掠夺者: fanfare transforms all other followers into 骸骨士兵
const SKELETON: i64 = 90051110; // 骸骨士兵 1/1 vanilla
const ARO: i64 = 10534120; // 明越花·阿罗: on evolve transforms another follower into 壮丽大神隼
const FALCON: i64 = 90061130; // 壮丽大神隼 4/4 Storm
const FLOWER: i64 = 10573310; // 诚心的尽小花: transform a board card into 伊鞠的小鬼
const IMP: i64 = 90074140; // 伊鞠的小鬼 3/3 Rush

fn engine(class_a: i64) -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(MAMMOTH).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], class_a, 0, 31, cfg);
    e.reset(Some(31)).unwrap();
    e.pm(0).max_mana = 10;
    e.pm(0).mana = 10;
    e
}

/// A follower that has been on the board since an earlier turn (state after `start_turn`).
fn push_veteran(e: &mut Engine, pi: i64, card_id: i64) -> i64 {
    let b = swb_core::bundle::bundle();
    let id = e.state.allocate_entity_id();
    let mut u = Unit::summon(b.card(card_id).unwrap(), id, CardOrigin::Deck, None).with_oid(id as u64);
    u.summoned_this_turn = false;
    u.can_attack = true;
    u.rush_only = false;
    e.pm(pi).board.push(BoardCard::Unit(u));
    id
}

fn push_hand(e: &mut Engine, card_id: i64) -> i64 {
    let b = swb_core::bundle::bundle();
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(b.card(card_id).unwrap(), id, CardOrigin::Deck, None, &[]));
    (e.p(0).hand.len() - 1) as i64
}

fn play(e: &mut Engine, hand_index: i64) {
    let cmd = Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() };
    assert!(e.legal_commands().unwrap().contains(&cmd), "card must be playable");
    e.apply(&cmd).unwrap();
}

/// Answer pending target choices with `target` (when the engine asks at all).
fn settle(e: &mut Engine, target: i64) {
    let mut n = 0;
    while let Some(req) = e.state.pending_choice() {
        assert!(n < 4, "choices failed to settle");
        let opt = req
            .options
            .iter()
            .find(|o| o.entity_id == Some(target))
            .unwrap_or_else(|| panic!("target {target} not offered"))
            .option_id
            .clone();
        let c = Command::Choose { player_index: req.player_index, option_id: opt };
        e.apply(&c).unwrap();
        n += 1;
    }
}

fn unit(e: &Engine, pi: i64, id: i64) -> &Unit {
    e.p(pi).board.iter().find_map(|x| x.as_unit().filter(|u| u.entity_id == id)).expect("unit on board")
}

fn face(id: i64) -> Command {
    Command::Attack { player_index: 0, attacker_id: id, target_id: None }
}

#[test]
fn transformed_veteran_into_vanilla_has_summoning_sickness() {
    let mut e = engine(5);
    let vet = push_veteran(&mut e, 0, MAMMOTH);
    assert!(e.legal_commands().unwrap().contains(&face(vet)));
    let hi = push_hand(&mut e, LOOTER);
    play(&mut e, hi);
    settle(&mut e, vet);
    let u = unit(&e, 0, vet);
    assert_eq!(u.definition.card_id, SKELETON);
    assert!(u.summoned_this_turn, "transform counts as a newly entered follower");
    assert!(!u.can_attack, "vanilla new form cannot attack this turn");
    assert!(!e
        .legal_commands()
        .unwrap()
        .iter()
        .any(|c| matches!(c, Command::Attack { attacker_id, .. } if *attacker_id == vet)));
}

#[test]
fn transformed_veteran_into_rush_cannot_attack_leader() {
    let mut e = engine(7);
    let vet = push_veteran(&mut e, 0, MAMMOTH);
    let enemy = push_veteran(&mut e, 1, MAMMOTH);
    let hi = push_hand(&mut e, FLOWER);
    play(&mut e, hi);
    settle(&mut e, vet);
    let u = unit(&e, 0, vet);
    assert_eq!(u.definition.card_id, IMP);
    assert!(u.can_attack_units() && !u.can_attack_leader(), "Rush form: followers only");
    let cmds = e.legal_commands().unwrap();
    assert!(!cmds.contains(&face(vet)));
    assert!(cmds.contains(&Command::Attack { player_index: 0, attacker_id: vet, target_id: Some(enemy) }));
}

#[test]
fn follower_that_attacked_can_attack_again_after_transform_into_storm() {
    // BTT_10531062-67: attack with 米蘭 first, then 鴉良 evolves and transforms it.
    let mut e = engine(3);
    let vet = push_veteran(&mut e, 0, MAMMOTH);
    let hp = e.p(1).health;
    e.apply(&face(vet)).unwrap();
    assert_eq!(e.p(1).health, hp - 10);
    assert_eq!(unit(&e, 0, vet).attacks_remaining, 0);
    let b = swb_core::bundle::bundle();
    let aro = e.state.allocate_entity_id();
    e.pm(0)
        .board
        .push(BoardCard::Unit(Unit::summon(b.card(ARO).unwrap(), aro, CardOrigin::Deck, None).with_oid(aro as u64)));
    e.pm(0).turns_started = 10;
    e.pm(0).evolution_points = 2;
    e.pm(0).evolved_this_turn = false;
    let evolve = Command::Evolve { player_index: 0, unit_id: aro };
    assert!(e.legal_commands().unwrap().contains(&evolve));
    e.apply(&evolve).unwrap();
    settle(&mut e, vet);
    let u = unit(&e, 0, vet);
    assert_eq!(u.definition.card_id, FALCON);
    assert_eq!(u.attacks_remaining, 1, "attack count resets on transform");
    assert!(u.can_attack_leader(), "Storm new form attacks the leader immediately");
    assert!(e.legal_commands().unwrap().contains(&face(vet)));
    e.apply(&face(vet)).unwrap();
    assert_eq!(e.p(1).health, hp - 14);
}

fn transform_from_deck(e: &mut Engine, replacement: i64) {
    let card = swb_core::bundle::bundle().card(replacement).unwrap();
    e.pm(0).deck = (0..5).map(|_| swb_core::state::DeckEntry::plain(card)).collect();
    let hi = push_hand(e, 10533310);
    play(e, hi);
}

#[test]
fn transformed_followers_cannot_bypass_printed_attack_prohibitions() {
    let mut violations = vec![];
    for id in [10464110, 10523110, 11064120] {
        let mut e = engine(3);
        let vet = push_veteran(&mut e, 0, MAMMOTH);
        push_veteran(&mut e, 1, MAMMOTH);
        transform_from_deck(&mut e, id);
        assert_eq!(unit(&e, 0, vet).definition.card_id, id);
        e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
        e.apply(&Command::EndTurn { player_index: 1 }).unwrap();
        if e.legal_commands()
            .unwrap()
            .iter()
            .any(|c| matches!(c, Command::Attack { attacker_id, .. } if *attacker_id == vet))
        {
            violations.push(id);
        }
        e.find_unit_mut(vet).unwrap().remove_all_abilities();
        assert!(e.legal_commands().unwrap().contains(&face(vet)));
    }
    assert!(violations.is_empty(), "cannot attack units or leaders: {violations:?}");
}

#[test]
fn transformed_units_leave_lymagas_turn_end_ability_behind() {
    let mut e = engine(1);
    let lymaga = push_veteran(&mut e, 0, 10214120);
    let a = push_veteran(&mut e, 1, MAMMOTH);
    let b = push_veteran(&mut e, 1, MAMMOTH);
    e.pm(0).turns_started = 8;
    e.pm(0).super_evolution_points = 1;
    let evo = Command::SuperEvolve { player_index: 0, unit_id: lymaga };
    assert!(e.legal_commands().unwrap().contains(&evo));
    e.apply(&evo).unwrap();
    for target in [a, b] {
        if let Some(req) = e.state.pending_choice() {
            let option_id = req.options.iter().find(|o| o.entity_id == Some(target)).unwrap().option_id.clone();
            e.apply(&Command::Choose { player_index: 0, option_id }).unwrap();
        }
    }
    assert!(e.state.pending_choice().is_none());
    for target in [a, b] {
        assert_eq!(unit(&e, 1, target).granted_turn_end_abilities.len(), 1);
    }
    let hi = push_hand(&mut e, FLOWER);
    play(&mut e, hi);
    settle(&mut e, a);
    assert_eq!(unit(&e, 1, a).definition.card_id, IMP);
    e.apply(&Command::EndTurn { player_index: 0 }).unwrap();
    assert_eq!(e.p(1).health, 19);
    assert_eq!((unit(&e, 1, a).health, unit(&e, 1, b).health), (3, 8));
    e.apply(&Command::EndTurn { player_index: 1 }).unwrap();
    assert_eq!(e.p(1).health, 18);
    assert_eq!((unit(&e, 1, a).health, unit(&e, 1, b).health), (3, 6));
}

#[test]
fn same_name_transform_enters_with_an_unused_spell_listener() {
    for used in [true, false] {
        let mut e = engine(2);
        let id = push_veteran(&mut e, 0, 11021120);
        if used {
            let hi = push_hand(&mut e, 10031310);
            play(&mut e, hi);
        }
        let hp = if used { 18 } else { 20 };
        assert_eq!(e.p(1).health, hp);
        transform_from_deck(&mut e, 11021120);
        assert_eq!(e.p(1).health, hp, "the new listener was absent when the spell was played");
        assert_eq!(unit(&e, 0, id).origin, CardOrigin::Transformed);
        let hi = push_hand(&mut e, 10031310);
        play(&mut e, hi);
        assert_eq!(e.p(1).health, hp - 2);
    }
}
