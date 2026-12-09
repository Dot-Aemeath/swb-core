//! Play/fanfare event ordering and deferred-event structural invariants.
//!
//! Evidence: official replays (artifacts/20261204-replay-oracle ranked-17feeb… step
//! 75/81/82/88/90, ranked-9adab… step 99/113, ranked-5e0e… step 109) show a played
//! card's whole fanfare / spell text resolving before "when a card is played"
//! listeners (列加尔's emblem, 大游戏世界, 琪可's emblem); 17 steps, no counterexample.
//! Tests 0a/0b lock that verified order. Items 1 and 4 below are inferred from it,
//! not captured: no replay has 巴哈姆特 banishing a play-listening emblem, nor an
//! ability gained during a fanfare meeting that card's own deferred event.
//!
//! 1. (inferred) Fanfare resolves before played-card / follower-summoned triggers:
//!    if the fanfare removes a listening emblem/source (e.g. Bahamut banishing
//!    emblems), that trigger does not fire.
//! 2. `prune_departed` traces `EffectFrame::deferred_events` so a played
//!    follower leaving the board during its own fanfare does not cause a
//!    `live_board(source).unwrap()` panic when deferred events resume.
//! 3. Multi-op amulet fanfare defers `CardPlayed`/`AmuletEntered` until the
//!    entire fanfare completes (e.g. `10663210 崇高的天书` destroying an
//!    existing board listener in op #1 after `select_targets` in op #0).
//! 4. (inferred) `faith_sources` snapshot prevents a faith ability granted during a
//!    fanfare from retroactively firing on that same played follower's
//!    deferred `FollowerSummoned` event.

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig, StartOpts};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, FaithGrantedAbility, GameEvent, Unit};
use swb_core::types::{Condition, EffectKind, EventType, FaithTrigger, Op, OpRef, Ops, TargetKind};
use swb_core::val::Val;

const GOLIATH: i64 = 10001130;
const BAHAMUT: i64 = 10804110; // 阿尔比昂巴哈姆特: mode banish_emblems
const GILDARIA_EMBLEM_SRC: i64 = 10724110; // 统音的安纳提玛·吉尔达利娅: follower_summoned -> damage_leader
const GREAT_GAME_WORLD: i64 = 10503210; // 大游戏世界: board listener on own card_played
const SUBLIME_TOME: i64 = 10663210; // 崇高的天书: ['select_targets', 'destroy', 'conditional']
const HEAVENSPEAR: i64 = 10614120; // 古旧天枪·萨莎妮德: fanfare grants faith ability

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn make_engine(seed: u64) -> Engine {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = card(GOLIATH);
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, seed, cfg);
    e.reset(Some(seed));
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    e
}

const PREDATION: i64 = 10052310; // 捕食灵魂: destroy an allied follower, then draw

fn emblem_card_played_ping(e: &mut Engine) {
    // Test emblem: on its owner's card_played, 1 damage to the enemy leader. Its
    // bundled source card is a test id outside the card list, so point it at a real one.
    let mut def = (*bundle().emblem_def("max_act_emblem").unwrap()).clone();
    def.source_card_id = GOLIATH;
    e.add_emblem_to_player(0, Box::leak(Box::new(def)), card(GOLIATH));
    e.resolve_event_queue();
}

fn emblem_card_played_draw(e: &mut Engine) {
    // Like `emblem_card_played_ping`, but drawing a card, which stays observable
    // after the game ends (leader damage is capped at 0 health).
    let mut def = (*bundle().emblem_def("max_act_emblem").unwrap()).clone();
    def.source_card_id = GOLIATH;
    let mut draw = Op::new(EffectKind::Draw, TargetKind::OwnLeader);
    draw.amount = 1;
    def.triggers[0].operations = Ops::from(vec![OpRef::new(draw)]);
    e.add_emblem_to_player(0, Box::leak(Box::new(def)), card(GOLIATH));
    e.resolve_event_queue();
}

fn push_card(e: &mut Engine, id: i64) -> i64 {
    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card(id), hid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(hid);
    (e.p(0).hand.len() - 1) as i64
}

#[test]
fn spell_play_listener_waits_for_whole_spell_text() {
    // 0a (replay-verified): a card_played listener answers a spell after its text.
    let mut e = make_engine(65);
    emblem_card_played_ping(&mut e);
    e.summon_follower_to_board(0, card(GOLIATH), "effect_summon", None, CardOrigin::Token, None, &[]).unwrap();
    let hp = e.p(1).health;
    let hand_index = push_card(&mut e, PREDATION);
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    let req = e.state.pending_choice.clone().expect("捕食灵魂 asks for its target");
    assert_eq!(e.p(1).health, hp, "listener must wait while the spell's first op is choosing");
    e.apply(&Command::Choose { player_index: 0, option_id: req.options[0].option_id.clone() });
    assert!(e.state.pending_choice.is_none());
    assert_eq!(e.p(1).health, hp - 1, "listener fires once, after the spell");
}

const CHAOS_LEGION: i64 = 10473310; // 混沌军势: 3 to all enemy followers, then 3 to the enemy leader

#[test]
fn lethal_spell_ends_game_before_play_listener() {
    // (user-confirmed, no replay capture) A spell whose text is lethal ends the
    // game; deferred card_played listeners do not run.
    let mut e = make_engine(67);
    emblem_card_played_draw(&mut e);
    e.pm(1).health = 3;
    let hand_index = push_card(&mut e, CHAOS_LEGION);
    let hand = e.p(0).hand.len();
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    assert!(e.terminated());
    assert_eq!(e.state.winner, Some(0));
    assert_eq!(e.p(0).hand.len(), hand - 1, "the draw listener must not run after lethal");
}

#[test]
fn lethal_then_skipped_ops_ends_game_before_play_listener() {
    // Same rule when the lethal op is followed by ops whose conditions fail: no death check runs between them and the frame pop. No bundled card
    // has this shape, so the spell frame is built directly.
    let mut e = make_engine(68);
    emblem_card_played_draw(&mut e);
    e.pm(1).health = 3;
    let hand = e.p(0).hand.len();
    let mut lethal = Op::new(EffectKind::DamageLeader, TargetKind::EnemyLeader);
    lethal.amount = 3;
    let mut skipped = Op::new(EffectKind::DamageLeader, TargetKind::EnemyLeader);
    skipped.amount = 1;
    skipped.conditions = vec![serde_json::from_value::<Condition>(serde_json::json!({"type": "controller_combo_at_least", "value": 99})).unwrap()];
    let spell = card(CHAOS_LEGION);
    let mut ev = GameEvent::new(EventType::CardPlayed, 0);
    ev.metadata = swb_core::dict! {"card_id" => spell.card_id, "card" => Val::Card(spell), "base_cost" => spell.cost, "source_cost" => spell.cost, "cost_changed" => false};
    let fi = e.queue_effects(spell, None, Ops::from(vec![OpRef::new(lethal), OpRef::new(skipped)]), 0, "法术", StartOpts::default());
    e.state.effect_stack[fi].deferred_events = vec![ev];
    e.continue_effects();
    assert!(e.terminated());
    assert_eq!(e.state.winner, Some(0));
    assert_eq!(e.p(0).hand.len(), hand, "the draw listener must not run after lethal");
}

#[test]
fn follower_play_listener_fires_after_fanfare() {
    // 0b (replay-verified, ranked-9adab… step 99): 巴哈姆特 choosing to banish
    // followers; the card_played emblem answers after the fanfare.
    let mut e = make_engine(66);
    emblem_card_played_ping(&mut e);
    let enemy = e.state.allocate_entity_id();
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(card(GOLIATH), enemy, CardOrigin::Deck, None).with_oid(enemy as u64)));
    let hp = e.p(1).health;
    let hand_index = push_card(&mut e, BAHAMUT);
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    let req = e.state.pending_choice.clone().expect("Bahamut mode choice pending");
    assert_eq!(e.p(1).health, hp, "listener must wait for the fanfare");
    let opt = req.options.iter().find(|o| &*o.option_id != "choose_one:banish_emblems").unwrap().option_id.clone();
    e.apply(&Command::Choose { player_index: 0, option_id: opt });
    while let Some(r) = e.state.pending_choice.clone() {
        e.apply(&Command::Choose { player_index: 0, option_id: r.options[0].option_id.clone() });
    }
    assert_eq!(e.p(1).health, hp - 1, "listener fires once, after the fanfare");
}

#[test]
fn bahamut_banishing_play_and_summon_emblems_prevents_their_triggers() {
    let mut e = make_engine(61);
    let b = bundle();
    // Attach an own emblem that damages enemy leader on follower_summoned and one that draws on follower_summoned.
    e.add_emblem_to_player(0, b.emblem_def("gildaria_anathema_attunement").unwrap(), card(GILDARIA_EMBLEM_SRC));
    e.add_emblem_to_player(0, b.emblem_def("once_per_turn_emblem").unwrap(), card(GOLIATH));
    e.resolve_event_queue();

    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card(BAHAMUT), hid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(hid);
    let hand_index = (e.p(0).hand.len() - 1) as i64;
    let hand_before_play = e.p(0).hand.len();
    let enemy_hp_before = e.p(1).health;

    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_some(), "Bahamut mode choice pending");
    // Before choice finishes, emblems must NOT have fired yet.
    assert_eq!(e.p(1).health, enemy_hp_before);
    assert_eq!(e.p(0).hand.len(), hand_before_play - 1);

    e.apply(&Command::Choose { player_index: 0, option_id: "choose_one:banish_emblems".into() });
    assert!(e.state.pending_choice.is_none());
    assert!(e.p(0).emblems.is_empty(), "emblems banished by Bahamut fanfare");
    assert_eq!(e.p(1).health, enemy_hp_before, "banished follower_summoned emblem must not deal damage");
    assert_eq!(e.p(0).hand.len(), hand_before_play - 1, "banished follower_summoned emblem must not draw");
}

#[test]
fn prune_departed_keeps_deferred_event_board_ref_alive() {
    let mut e = make_engine(62);
    let b = bundle();
    // Keep a real listening emblem with event_filter so deferred CardPlayed/FollowerSummoned inspects `source` via `live_board`.
    e.add_emblem_to_player(0, b.emblem_def("gildaria_anathema_attunement").unwrap(), card(GILDARIA_EMBLEM_SRC));
    e.resolve_event_queue();

    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card(BAHAMUT), hid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(hid);
    let hand_index = (e.p(0).hand.len() - 1) as i64;

    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_some());
    assert!(!e.state.effect_stack[0].deferred_events.is_empty());

    // Simulate the played follower leaving the board mid-fanfare, then run GC (`prune_departed`).
    let idx = e.p(0).board.iter().position(|x| x.definition().card_id == BAHAMUT).unwrap();
    e.remove_board_at(0, idx);
    e.prune_departed();

    // Resolving the choice must resume deferred_events without panicking on `live_board(source).unwrap()`.
    let opt = e
        .state
        .pending_choice
        .as_ref()
        .unwrap()
        .options
        .iter()
        .find(|o| &*o.option_id != "choose_one:banish_emblems")
        .unwrap()
        .option_id
        .clone();
    e.apply(&Command::Choose { player_index: 0, option_id: opt });
    assert!(e.state.pending_choice.is_none());
    assert!(e.state.event_queue.is_empty());
}

#[test]
fn multi_op_amulet_defers_play_events_across_all_fanfare_ops() {
    let mut e = make_engine(63);
    // Put 大游戏世界 (board listener on own card_played) on p0's board.
    let gw_id = e.state.allocate_entity_id();
    let gw = Amulet::new(card(GREAT_GAME_WORLD), gw_id, CardOrigin::Deck).with_oid(gw_id as u64);
    e.pm(0).board.push(BoardCard::Amulet(gw));

    // Also put an enemy follower so 崇高的天书 can target (or target own board if legal).
    let enemy_id = e.state.allocate_entity_id();
    e.pm(1)
        .board
        .push(BoardCard::Unit(Unit::summon(card(GOLIATH), enemy_id, CardOrigin::Deck, None).with_oid(enemy_id as u64)));

    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card(SUBLIME_TOME), hid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(hid);
    let hand_index = (e.p(0).hand.len() - 1) as i64;

    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    // 崇高的天书 pauses at op #0 (select_targets) with deferred CardPlayed & AmuletEntered held on the frame.
    assert!(e.state.pending_choice.is_some());
    assert_eq!(e.state.effect_stack[0].deferred_events.len(), 2);
    // Finish choice cleanly.
    let opt = e.state.pending_choice.as_ref().unwrap().options[0].option_id.clone();
    e.apply(&Command::Choose { player_index: 0, option_id: opt });
    assert!(e.state.pending_choice.is_none());
    assert!(e.state.event_queue.is_empty());
}

#[test]
fn faith_ability_granted_during_fanfare_does_not_retroactively_fire_on_played_follower() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let source = card(HEAVENSPEAR);
    let filler = card(GOLIATH);
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![source; 40], vec![filler; 40], 2, 2, 64, cfg);
    e.reset(Some(64));
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    assert!(!e.p(0).faiths.is_empty());

    // Emit a FollowerSummoned event BEFORE granting a new FollowerSummoned faith ability,
    // simulating a deferred event snapshotted before fanfare ran.
    let uid = e.summon_follower_to_board(0, filler, "play", None, CardOrigin::Deck, None, &[]).unwrap();
    let mut ev = swb_core::state::GameEvent::new(swb_core::types::EventType::FollowerSummoned, 0);
    ev.source_id = Some(uid);
    e.emit(ev);
    let deferred_ev = e.state.event_queue.pop_back().unwrap();

    // Now grant a FollowerSummoned faith ability that deals 5 damage to enemy leader (simulating fanfare grant).
    let mut dmg = Op::new(EffectKind::DamageLeader, TargetKind::EnemyLeader);
    dmg.amount = 5;
    let next_seq = e.p(0).faiths[0].next_granted_ability_sequence;
    e.pm(0).faiths[0].next_granted_ability_sequence += 1;
    e.pm(0).faiths[0].granted_abilities.push(FaithGrantedAbility {
        ability_id: "test_retro_guard".into(),
        trigger: FaithTrigger::FollowerSummoned,
        operations: Ops::from(vec![OpRef::new(dmg)]),
        granted_sequence: next_seq,
    });

    // Resolving the deferred event must NOT trigger the newly granted faith ability!
    let hp_before = e.p(1).health;
    e.state.event_queue.push_back(deferred_ev);
    e.resolve_event_queue();
    assert_eq!(e.p(1).health, hp_before, "newly granted faith ability must not fire retroactively");

    // A subsequent fresh FollowerSummoned event MUST trigger the newly granted faith ability!
    let uid2 = e.summon_follower_to_board(0, filler, "effect_summon", None, CardOrigin::Token, None, &[]).unwrap();
    let mut ev2 = swb_core::state::GameEvent::new(swb_core::types::EventType::FollowerSummoned, 0);
    ev2.source_id = Some(uid2);
    e.emit(ev2);
    e.resolve_event_queue();
    assert_eq!(e.p(1).health, hp_before - 5, "subsequent summon must trigger the granted faith ability");
}

#[test]
fn second_nacreheim_clue_amulet_runs_banished_trigger_and_does_not_strand_effect_stack() {
    // 11003210 理想国·涅格尔赫亚: Clue amulet with no Play ops and Trigger::Banished = heal 2.
    // Playing a second copy immediately banishes the first via initialize_clue, pushing a
    // "消失时" frame onto effect_stack. play_amulet must advance effect_stack even when
    // the played amulet has no Play ops; otherwise the stranded frame defers all subsequent
    // Last Words and triggers `internal!("last-words deferral is already active")` at turn end.
    const NACREHEIM: i64 = 11003210;
    let mut e = make_engine(68);
    e.pm(0).health = 15;
    let h1 = push_card(&mut e, NACREHEIM);
    e.apply(&Command::PlayCard { player_index: 0, hand_index: h1, mode_id: "normal".into() });
    assert_eq!(e.p(0).health, 15);
    assert!(e.state.effect_stack.is_empty());

    let h2 = push_card(&mut e, NACREHEIM);
    e.apply(&Command::PlayCard { player_index: 0, hand_index: h2, mode_id: "normal".into() });
    assert_eq!(e.p(0).health, 17, "banished 11003210 must immediately heal leader by 2");
    assert_eq!(e.p(0).board.len(), 1, "old clue amulet must have left play");
    assert_eq!(e.p(0).board[0].as_amulet().unwrap().clue_count, 2, "surviving clue amulet must absorb clues to 2");
    assert!(e.p(0).banished.iter().any(|c| c.card_id == NACREHEIM), "old clue amulet must be recorded as banished");
    assert!(e.state.effect_stack.is_empty(), "effect_stack must not retain stranded 消失时 frame");
    assert!(e.deferred_death_batches.is_empty());

    // Subsequent follower death + EndTurn must not trip "last-words deferral is already active".
    let u0 = e.summon_follower_to_board(0, card(GOLIATH), "effect_summon", None, CardOrigin::Token, None, &[]).unwrap();
    let u1 = e.summon_follower_to_board(1, card(GOLIATH), "effect_summon", None, CardOrigin::Token, None, &[]).unwrap();
    e.find_unit_mut(u0).health = 0;
    e.find_unit_mut(u1).health = 0;
    e.stabilize();
    assert!(e.deferred_death_batches.is_empty());
    e.apply(&Command::EndTurn { player_index: 0 });
    assert_eq!(e.state.active_player, 1);
}
