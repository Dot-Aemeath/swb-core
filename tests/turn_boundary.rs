#![cfg(feature = "search")]

//! Cross-card checks at the boundary between the ending and incoming turns.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, DeckEntry};
use swb_core::types::{EffectKind, EventScope, EventType, TargetKind};

const MAMMOTH: i64 = 10002120;
const ZELLEL: i64 = 10904110;
const MOONRING: i64 = 90064210;

fn bundle() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

fn game(owner: i64) -> Engine {
    let filler = bundle().card(MAMMOTH).unwrap();
    let cfg = GameConfig { starting_player: Some(owner), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
    e.reset(Some(41)).unwrap();
    e.pm(owner).turns_started = 8;
    e.record_events = true;
    e
}

fn unit(e: &mut Engine, owner: i64, cid: i64) -> i64 {
    let card = bundle().card(cid).unwrap();
    e.summon_follower_to_board(owner, card, "effect_summon", CardOrigin::Token).unwrap()
}

fn amulet(e: &mut Engine, owner: i64, cid: i64) {
    let id = e.state.allocate_entity_id();
    let mut a = Amulet::new(bundle().card(cid).unwrap(), id, CardOrigin::Deck).with_oid(e.new_oid());
    a.countdown = bundle().countdown_for(cid);
    a.entered_turn = e.turn();
    e.pm(owner).board.push(BoardCard::Amulet(a));
}

fn end(e: &mut Engine) {
    e.apply(&Command::EndTurn { player_index: e.current_player() }).unwrap();
    assert!(e.state.pending_choice().is_none());
}

fn hand(e: &mut Engine, owner: i64, cid: i64) -> usize {
    let id = e.state.allocate_entity_id();
    let card = bundle().card(cid).unwrap();
    e.pm(owner).hand.push(Engine::make_hand_card(card, id, CardOrigin::Deck, None, &[]));
    e.p(owner).hand.len() - 1
}

fn moonring(e: &mut Engine, owner: i64) {
    for cid in [MOONRING, 10062210, 10062210] {
        amulet(e, owner, cid);
    }
}

#[test]
fn charon_reanimates_once_per_owner_turn_including_emblem_expiry() {
    for owner in [0, 1] {
        let mut e = game(owner);
        let target = unit(&mut e, owner, 10001110);
        e.attempt_effect_destroy_unit(target, owner, None, None).unwrap();
        e.stabilize().unwrap();
        let emblem = bundle().emblem_def("charon_stygian_oarswoman").unwrap();
        e.add_emblem_to_player(owner, emblem, bundle().card(emblem.source_card_id).unwrap()).unwrap();
        e.stabilize().unwrap();
        for count in [0, 1, 1, 2, 2, 2] {
            end(&mut e);
            let p = e.p(owner);
            assert_eq!(p.board.len(), count, "owner {owner} at turn {}", e.turn());
            assert!(p.board.iter().all(|b| b.definition().card_id == 10001110 && b.origin() == CardOrigin::Reanimated));
            assert_eq!(p.emblems.is_empty(), count == 2);
        }
    }
}

#[test]
fn follower_deaths_match_the_current_half_turn_for_both_players() {
    for first in [0, 1] {
        let mut e = game(first);
        for pi in [first, 1 - first] {
            let eid = unit(&mut e, pi, MAMMOTH);
            e.attempt_effect_destroy_unit(eid, first, None, None).unwrap();
            e.stabilize().unwrap();
            assert_eq!(e.p(pi).followers_destroyed_this_turn, 1);
        }
        end(&mut e);
        for pi in [first, 1 - first] {
            assert_eq!(e.p(pi).followers_destroyed_this_turn, 0, "first {first}, seat {pi}");
        }
        let eid = unit(&mut e, first, MAMMOTH);
        e.attempt_effect_destroy_unit(eid, 1 - first, None, None).unwrap();
        e.stabilize().unwrap();
        assert_eq!(e.p(first).followers_destroyed_this_turn, 1);
        assert_eq!(e.p(1 - first).followers_destroyed_this_turn, 0);
        assert_eq!(e.state.destroyed_followers.len(), 3);
    }
}

#[test]
fn death_on_expiry_at_the_start_of_a_turn_counts_for_the_new_turn() {
    use swb_core::state::StatModifier;
    let mut e = game(0);
    let eid = unit(&mut e, 1, MAMMOTH);
    let modifier_id = e.allocate_modifier_id();
    let u = e.find_unit_mut(eid).unwrap();
    u.add_stat_modifier(StatModifier {
        modifier_id,
        attack_delta: 0,
        health_delta: 1,
        lifetime: swb_core::state::ModifierLifetime::new(swb_core::types::ModifierDuration::UntilStartOfNextTurn, Some(1))
            .unwrap(),
    });
    u.health = 1;
    end(&mut e);
    assert!(e.p(1).board.is_empty());
    assert_eq!(e.state.destroyed_followers.last().unwrap().destroyed_turn, e.turn());
    assert_eq!(e.p(1).followers_destroyed_this_turn, 1);
}

#[test]
fn puppet_probe_separates_permission_to_hit_face_from_survival() {
    use swb_core::search::scenario;
    bundle();
    for can_attack in [false, true] {
        let spec = serde_json::from_value(serde_json::json!({
            "seed": 7, "turn": 13,
            "me": {"class_id": 7, "hp": 18, "max_pp": 7, "evo": 1, "super_evo": 2,
                   "board": [{"card": 90071110, "atk": 1, "hp": 1, "kw": ["突进"], "can_attack": can_attack}]},
            "opp": {"class_id": 4, "pp": 7}
        }))
        .unwrap();
        let base = scenario::build(&spec).unwrap();
        for damage in [1, 3, 4] {
            let mut e = base.core.clone();
            let unit_id = e.p(0).board[0].entity_id();
            match damage {
                3 => e.apply(&Command::Evolve { player_index: 0, unit_id }).unwrap(),
                4 => e.apply(&Command::SuperEvolve { player_index: 0, unit_id }).unwrap(),
                _ => {}
            }
            let face = Command::Attack { player_index: 0, attacker_id: unit_id, target_id: None };
            assert_eq!(e.legal_commands().unwrap().contains(&face), can_attack);
            if can_attack {
                e.apply(&face).unwrap();
                assert_eq!(e.p(1).health, 20 - damage);
            }
            end(&mut e);
            end(&mut e);
            assert!(e.p(0).board.is_empty());
        }
    }
}

#[test]
fn granted_destruction_applies_to_each_hand_copy_including_super_evolved() {
    let mut e = game(0);
    e.pm(0).mana = 5;
    e.pm(0).max_mana = 5;
    hand(&mut e, 0, 90071130);
    hand(&mut e, 0, 90071140);
    let slot = hand(&mut e, 0, 10172320);
    let play = Command::PlayCard { player_index: 0, hand_index: slot as i64, mode_id: "normal".into() };
    settle(&mut e, play, 0, "10172320");
    assert_eq!(e.p(0).board.len(), 2);
    let unit_id = e.p(0).board[0].entity_id();
    e.apply(&Command::SuperEvolve { player_index: 0, unit_id }).unwrap();
    end(&mut e);
    assert_eq!(e.p(0).board.len(), 2);
    end(&mut e);
    assert!(e.p(0).board.is_empty());
    assert_eq!(e.state.destroyed_followers.len(), 2);
}

#[test]
fn opponent_end_self_destruction_keeps_the_ending_turn_and_respects_silence() {
    let b = bundle();
    let tokens: Vec<_> = b
        .cards
        .iter()
        .filter(|c| {
            b.listeners_for(c.card_id).iter().any(|l| {
                l.event == EventType::TurnEnded
                    && l.event_scope == EventScope::OpponentEvent
                    && l.conditions.is_empty()
                    && l.operations.iter().any(|o| {
                        o.kind == EffectKind::Destroy && o.target == TargetKind::SelfTarget && o.conditions.is_empty()
                    })
            })
        })
        .map(|c| c.card_id)
        .collect();
    for cid in [90071110, 90071120, 90034130] {
        assert!(tokens.contains(&cid));
    }
    for cid in tokens {
        for player_index in [0, 1] {
            for evolution in 0..=2 {
                let mut e = game(player_index);
                let unit_id = unit(&mut e, player_index, cid);
                let silenced = unit(&mut e, player_index, cid);
                e.find_unit_mut(silenced).unwrap().remove_all_abilities();
                match evolution {
                    1 => e.apply(&Command::Evolve { player_index, unit_id }).unwrap(),
                    2 => e.apply(&Command::SuperEvolve { player_index, unit_id }).unwrap(),
                    _ => {}
                }
                assert!(!e.legal_commands().unwrap().iter().any(|c| matches!(c, Command::Attack {
                    attacker_id, target_id: None, .. } if *attacker_id == unit_id)));
                end(&mut e);
                assert_eq!(e.p(player_index).board.len(), 2);
                let ending = e.turn();
                end(&mut e);
                assert_eq!(e.p(player_index).board.len(), 1, "{cid}, seat {player_index}, evolution {evolution}");
                assert_eq!(e.p(player_index).board[0].entity_id(), silenced);
                let deaths = &e.state.destroyed_followers;
                assert_eq!(deaths.len(), 1);
                assert_eq!((deaths[0].owner, deaths[0].destroyed_turn), (player_index, ending));
            }
        }
    }
}

#[test]
fn moonring_hits_super_evolved_enemies_before_their_turn() {
    for player_index in [0, 1] {
        let mut e = game(player_index);
        let unit_id = unit(&mut e, player_index, MAMMOTH);
        e.apply(&Command::SuperEvolve { player_index, unit_id }).unwrap();
        let hp = e.find_unit(unit_id).unwrap().health;
        end(&mut e);
        moonring(&mut e, 1 - player_index);
        end(&mut e);
        assert_eq!(e.find_unit(unit_id).unwrap().health, hp - 3);
        assert_eq!(e.p(player_index).health, 17);
    }
}

#[test]
fn lethal_moonring_does_not_pass_the_turn_or_draw() {
    let mut e = game(0);
    moonring(&mut e, 0);
    e.pm(1).health = 3;
    let before = (e.turn(), e.p(1).deck.len());
    end(&mut e);
    assert_eq!(e.state.winner(), Some(0));
    assert_eq!((e.turn(), e.p(1).deck.len()), before);
}

#[test]
fn zooey_protects_through_opponent_end_damage_then_expires() {
    let mut e = game(0);
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    let index = hand(&mut e, 0, 10444120);
    e.apply(&Command::PlayCard { player_index: 0, hand_index: index as i64, mode_id: "enhance_10".into() }).unwrap();
    end(&mut e);
    assert_eq!(e.p(0).health, 1);
    assert_eq!(e.p(0).leader_damage_modifiers.len(), 1);
    moonring(&mut e, 1);
    end(&mut e);
    assert_eq!(e.state.winner(), None);
    assert_eq!(e.p(0).health, 1);
    assert!(e.p(0).leader_damage_modifiers.is_empty());
}

#[test]
fn hand_discounts_use_only_the_owners_ending_turn() {
    for (cid, combo, hp, discount) in
        [(90014320, 0, 20, 1), (10913310, 2, 20, 0), (10913310, 3, 20, 1), (10954120, 0, 13, 0), (10954120, 0, 12, 1)]
    {
        let mut e = game(0);
        let index = hand(&mut e, 0, cid);
        let cost = e.p(0).hand[index].cost();
        e.pm(0).cards_played_this_turn = combo;
        e.pm(0).health = hp;
        end(&mut e);
        assert_eq!(e.p(0).hand[index].cost(), cost - discount, "{cid}");
        end(&mut e);
        assert_eq!(e.p(0).hand[index].cost(), cost - discount, "{cid}");
    }
}

#[test]
fn own_turn_healing_and_card_generation_fire_once_per_round() {
    for (cid, heal) in [(10153110, 2), (10402110, 1)] {
        let mut e = game(0);
        unit(&mut e, 0, cid);
        unit(&mut e, 0, 10842110);
        e.pm(0).health = 10;
        for _ in 0..2 {
            end(&mut e);
            assert_eq!(e.p(0).health, 10 + heal);
            assert_eq!(e.p(0).hand.iter().filter(|h| h.card_id() == 90041130).count(), 1);
        }
    }
}

#[test]
fn babel_counts_only_its_owners_turn_ends() {
    let mut e = game(0);
    amulet(&mut e, 0, 10703210);
    e.pm(0).board[0].as_amulet_mut().unwrap().countdown = Some(3);
    let target = unit(&mut e, 1, MAMMOTH);
    let hp = e.find_unit(target).unwrap().health;
    e.pm(0).health = 15;
    end(&mut e);
    assert_eq!(e.find_unit(target).unwrap().health, hp - 2);
    end(&mut e);
    assert_eq!(e.p(0).health, 15);
    end(&mut e);
    assert_eq!(e.p(0).health, 17);
    end(&mut e);
    assert_eq!(e.p(1).health, 20);
    end(&mut e);
    assert_eq!(e.p(1).health, 18);
    assert!(e.p(0).board.is_empty());
}

#[test]
fn soldier_summoned_at_turn_end_does_not_leave_temporary_attack() {
    // 不动如山的将校 summons an Iron Knight, triggering 统率的鲁米那斯骑士.
    for owner in [0, 1] {
        let mut e = game(owner);
        let knight = unit(&mut e, owner, 10122110);
        unit(&mut e, owner, 10523110);
        let atk = e.find_unit(knight).unwrap().attack;
        end(&mut e);
        assert_eq!(e.p(owner).board.last().unwrap().definition().card_id, 90021120);
        assert_eq!(e.find_unit(knight).unwrap().attack, atk);
    }
}

fn with_invocation(owner: i64) -> Engine {
    let mut e = game(owner);
    let b = bundle();
    let ids = [10201110, 10001110, 10002110, 10001130, 10101310, 10404110, 10002120, 10504110];
    e.pm(owner).plays = ids.into_iter().map(|cid| b.card(cid).unwrap()).zip(1..=8).collect();
    e.pm(owner).deck.extend(vec![DeckEntry::plain(b.card(ZELLEL).unwrap()); 2]);
    e
}

#[test]
fn invocation_preserves_deck_buffs_applied_on_a_previous_turn() {
    for owner in [0, 1] {
        let mut e = with_invocation(owner);
        let history = std::mem::take(&mut e.pm(owner).plays);
        let emblem = bundle().emblem_def("thestae_anathema_of_distortion").unwrap();
        e.add_emblem_to_player(owner, emblem, bundle().card(emblem.source_card_id).unwrap()).unwrap();
        e.pm(owner).cards_played_this_turn = 3;
        end(&mut e);
        assert!(e.p(owner).board.is_empty());
        end(&mut e);
        let drawn = e.p(owner).hand.last().unwrap();
        assert_eq!(drawn.card_id(), ZELLEL);
        assert_eq!((drawn.attack(), drawn.life()), (Some(10), Some(10)));
        let next = e.p(owner).deck.last().unwrap();
        assert_eq!(next.card.card_id, ZELLEL);
        assert_eq!((next.attack(), next.life()), (Some(10), Some(10)));
        e.pm(owner).plays = history;
        end(&mut e);
        let invoked = e.p(owner).board[0].as_unit().unwrap();
        assert_eq!(invoked.definition.card_id, ZELLEL);
        assert_eq!((invoked.attack, invoked.health), (10, 10));
    }
}

#[test]
fn end_invocation_triggers_crown_once_and_skips_fanfare() {
    for owner in [0, 1] {
        let mut e = with_invocation(owner);
        amulet(&mut e, owner, 10022210);
        let target = unit(&mut e, 1 - owner, MAMMOTH);
        let before = e.find_unit(target).unwrap().health;
        let turn = e.turn();
        end(&mut e);
        assert_eq!(e.find_unit(target).unwrap().health, before);
        assert_eq!(e.p(owner).board.len(), 2);
        let u = e.p(owner).board[1].as_unit().unwrap();
        assert_eq!(u.definition.card_id, ZELLEL);
        assert_eq!((u.attack, u.health), (10, 10));
        assert_eq!(
            e.recorded_events
                .iter()
                .filter(|r| r.kind == "follower_summoned"
                    && r.cause.as_deref() == Some("invocation")
                    && r.seat == owner
                    && r.card_id == Some(ZELLEL)
                    && r.turn == turn)
                .count(),
            1
        );
    }
}

#[test]
fn forest_trap_can_destroy_end_invocation() {
    let mut e = with_invocation(0);
    amulet(&mut e, 1, 10911210);
    let turn = e.turn();
    end(&mut e);
    assert!(e.p(0).board.is_empty() && e.p(1).board.is_empty());
    assert_eq!(e.state.destroyed_followers[0].destroyed_turn, turn);
}

#[test]
fn lethal_summon_listener_stops_before_the_next_player_draws() {
    let mut e = with_invocation(0);
    unit(&mut e, 1, 10224120); // 雷维翁超越者·尤里乌斯
    e.pm(0).health = 1;
    let before = (e.turn(), e.p(1).deck.len());
    end(&mut e);
    assert_eq!(e.state.winner(), Some(1));
    assert_eq!((e.turn(), e.p(1).deck.len()), before);
}

// Entry history is written when the board changes. The event log is written
// independently, when the engine tells other cards about the summon.
fn check_settlement(e: &Engine, initial_entries: usize, ended: Option<i64>, case: &str) {
    let entries: Vec<_> = e.state.follower_entries[initial_entries..]
        .iter()
        .map(|r| (r.entered_turn, r.owner, Some(r.definition.card_id)))
        .collect();
    let events: Vec<_> =
        e.recorded_events.iter().filter(|r| r.kind == "follower_summoned").map(|r| (r.turn, r.seat, r.card_id)).collect();
    assert_eq!(entries, events, "{case}");
    if e.terminated() {
        return;
    }
    assert!(e.state.event_queue().is_empty() && e.state.effect_stack().is_empty(), "{case}");
    assert!(e.suspended_action().is_none() && e.suspended_event_count() == 0, "{case}");
    assert!(
        !e.resolution().defer_last_words
            && e.resolution().deferred_death_batches.is_empty()
            && e.resolution().suspended_batch.is_none(),
        "{case}"
    );
    let expired = |duration: &str, owner| {
        ended.is_some()
            && owner == ended
            && matches!(duration, "until_end_of_turn" | "until_end_of_controller_turn" | "until_end_of_opponent_turn")
    };
    for p in &e.state.players {
        assert!(p.board.len() <= e.cfg.max_board && p.hand.len() <= e.cfg.max_hand, "{case}");
        assert!(
            !p.leader_damage_modifiers.iter().any(|m| expired(m.lifetime.duration().as_str(), m.lifetime.player())),
            "{case}"
        );
        for h in &p.hand {
            assert!(
                !h.cost_modifiers.iter().any(|m| expired(m.lifetime.duration().as_str(), m.lifetime.player())),
                "{case}"
            );
        }
        for card in &p.board {
            if let Some(u) = card.as_unit() {
                assert!(u.health > 0 && u.health <= u.max_health, "{case}");
                assert!(
                    !u.stat_modifiers.iter().any(|m| expired(m.lifetime.duration().as_str(), m.lifetime.player())),
                    "{case}"
                );
                assert!(
                    !u.temporary_keywords.iter().any(|m| expired(m.lifetime.duration().as_str(), m.lifetime.player())),
                    "{case}"
                );
                assert!(
                    !u.attack_restrictions.iter().any(|m| expired(m.lifetime.duration().as_str(), m.lifetime.player())),
                    "{case}"
                );
            } else {
                assert!(!card.as_amulet().unwrap().pending_destroy, "{case}");
            }
        }
    }
}

fn settle(e: &mut Engine, cmd: Command, initial_entries: usize, case: &str) {
    let ended = matches!(cmd, Command::EndTurn { .. }).then_some(e.current_player());
    e.apply(&cmd).unwrap();
    let mut decisions = 0;
    while !e.terminated() && e.state.pending_choice().is_some() {
        decisions += 1;
        assert!(decisions <= 64, "choice loop: {case}");
        let choices = e.legal_commands().unwrap();
        assert!(!choices.is_empty(), "{case}");
        e.apply(&choices[0]).unwrap();
    }
    if let Some(pi) = ended {
        if !e.terminated() {
            assert_eq!(e.current_player(), 1 - pi, "{case}");
        }
    }
    check_settlement(e, initial_entries, ended, case);
}

fn prepare_play(e: &mut Engine, owner: i64, cid: i64) -> usize {
    unit(e, owner, if cid == 10262310 { 10001130 } else { MAMMOTH }); // 神圣守护 requires Ward.
    unit(e, 1 - owner, if cid == 10862310 { 90021120 } else { MAMMOTH }); // 威胁的残渣 requires 3 HP or less.
    match cid {
        10131310 => {
            hand(e, owner, 10134310);
        }
        10172320 | 10272310 => {
            hand(e, owner, 90071130);
            hand(e, owner, 90071140);
        }
        10521310 => {
            hand(e, owner, 10021310); // 丽金花的挥霍 requires another spell to discard.
        }
        10632310 => {
            unit(e, owner, 10631110);
        }
        10751310 => {
            unit(e, owner, MAMMOTH);
        }
        90054320 => {
            unit(e, owner, 10354120);
        }
        _ => {}
    }
    let slot = hand(e, owner, cid);
    if matches!(cid, 10134310 | 11134120) {
        e.pm(owner).hand[slot].apply_spellboost(8);
    }
    slot
}

#[test]
fn bundle_plays_and_turn_transitions_settle() {
    let b = bundle();
    let mut tested = 0;
    let mut branches = 0;
    let mut attacks = 0;
    for card in &b.cards {
        let cid = card.card_id;
        let modes = std::iter::once(("normal", card.cost)).chain(b.modes_for(cid).iter().map(|m| (&*m.mode_id, m.cost)));
        for (mode, cost) in modes {
            for owner in [0, 1] {
                let case = format!("card {cid}, {mode}, seat {owner}");
                let mut e = with_invocation(owner);
                let slot = prepare_play(&mut e, owner, cid);
                let initial_entries = e.state.follower_entries.len();
                e.pm(owner).max_mana = 10;
                e.pm(owner).mana = cost.min(10);
                let cmd = Command::PlayCard { player_index: owner, hand_index: slot as i64, mode_id: mode.into() };
                let legal = e.legal_commands().unwrap().contains(&cmd);
                if matches!(cid, 90071210 | 90071220) {
                    assert!(!legal, "{case}");
                    continue;
                }
                assert!(legal, "missing play fixture: {case}");
                tested += 1;
                settle(&mut e, cmd, initial_entries, &case);
                let actions = e.legal_commands().unwrap().into_iter().filter(|cmd| match cmd {
                    Command::Evolve { unit_id, .. } | Command::SuperEvolve { unit_id, .. } => {
                        e.find_unit(*unit_id).unwrap().definition.card_id == cid
                    }
                    Command::ActivateAmulet { .. } => true,
                    _ => false,
                });
                for action in std::iter::once(None).chain(actions.map(Some)) {
                    let mut branch = e.clone();
                    branches += 1;
                    let case = format!("{case}, {action:?}");
                    if let Some(cmd) = action {
                        settle(&mut branch, cmd, initial_entries, &case);
                    }
                    for attack in
                        branch.legal_commands().unwrap().into_iter().filter(|a| matches!(a, Command::Attack { .. }))
                    {
                        let mut combat = branch.clone();
                        let label = format!("{case}, {attack:?}");
                        settle(&mut combat, attack, initial_entries, &label);
                        if !combat.terminated() {
                            settle(&mut combat, Command::EndTurn { player_index: owner }, initial_entries, &label);
                        }
                        attacks += 1;
                    }
                    for _ in 0..2 {
                        if branch.terminated() {
                            break;
                        }
                        let player_index = branch.current_player();
                        let turn = branch.turn();
                        settle(&mut branch, Command::EndTurn { player_index }, initial_entries, &case);
                        if !branch.terminated() {
                            assert_eq!(branch.turn(), turn + 1, "{case}");
                        }
                    }
                }
            }
        }
    }
    eprintln!("{tested} plays, {branches} branches, {attacks} attacks");
}
