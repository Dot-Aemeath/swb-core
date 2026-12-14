//! Exercise the turn scheduler independently of which printed cards
//! happen to offer an interactive trigger. 999956 is the existing
//! synthetic draw-or-heal ability, not a collectible card.
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{CardOrigin, Command, GrantedTurnEndAbility, StatModifier};
use swb_core::types::{Trigger, TurnEndDestroyTiming};

#[path = "support/turn_pause.rs"]
mod turn_pause;
use turn_pause::paused;

#[test]
fn reset_drops_all_suspended_work_without_changing_a_fork() {
    use swb_core::fingerprint::Fp;
    for owner in [0, 1] {
        for stage in ["records", "last_words", "post_expiry"] {
            let mut e = paused(owner, stage, false);
            e.spellboost_hand(owner, 2).unwrap();
            assert_eq!(e.resolution().pending_boost(), Some(2));
            let mut fork = e.clone();
            let original = Fp { e: &fork }.fingerprint();
            assert!(e.pending_work().is_some());
            let mut fresh = Engine::new(e.deck_lists[0].to_vec(), e.deck_lists[1].to_vec(), 2, 2, 41, e.cfg.clone());
            fresh.record_events = true;
            fresh.reset(Some(41)).unwrap();
            e.reset(Some(41)).unwrap();
            e.validate_boundary().unwrap();
            assert_eq!(e.pending_work(), None);
            assert_eq!(e.resolution().pending_boost(), None);
            assert_eq!(Fp { e: &fresh }.fingerprint(), Fp { e: &e }.fingerprint());
            assert_eq!(Fp { e: &fork }.fingerprint(), original);
            fork.apply(&Command::Choose { player_index: owner, option_id: "choose_one:heal".into() }).unwrap();
            fork.validate_boundary().unwrap();
            assert_eq!(fork.current_player(), 1 - owner);
            assert_eq!(fork.pending_work(), None);
            assert_eq!(e.current_player(), owner);
        }
    }
}

fn exercise(stage: &str, owner: i64, option: &str, empty: bool) {
    let root = paused(owner, stage, empty);
    let mut e = root.clone();
    let other = 1 - owner;
    let before = (e.turn(), e.p(other).turns_started, e.p(other).deck.len());
    let my_hand = e.p(owner).hand.len();
    let count = |e: &Engine| e.recorded_events.iter().filter(|ev| ev.kind == "turn_started").count();
    let starts = count(&e);
    let lethal = option == "draw" && empty;
    e.apply(&Command::Choose { player_index: owner, option_id: format!("choose_one:{option}").into() }).unwrap();
    let after = (e.turn(), e.p(other).turns_started, e.p(other).deck.len());
    let tag = format!("{stage} owner={owner} choice={option} empty={empty}");
    assert_eq!(e.terminated(), lethal, "{tag}");
    if lethal {
        assert_eq!(e.state.winner(), Some(other), "{tag}");
        assert_eq!(after, before, "{tag}: began the next turn after losing");
        assert_eq!(e.current_player(), owner, "{tag}");
        assert!(e.legal_commands().unwrap().is_empty());
    } else {
        assert_eq!(e.current_player(), other, "{tag}");
        assert_eq!(after, (before.0 + 1, before.1 + 1, before.2 - 1), "{tag}");
        assert_eq!(e.p(owner).hand.len(), my_hand + usize::from(option == "draw"), "{tag}");
        assert_eq!(e.p(owner).health, 12 + i64::from(option == "heal"), "{tag}");
    }
    assert_eq!(count(&e) - starts, usize::from(!lethal), "{tag}");
    assert!(e.state.pending_choice().is_none() && e.suspended_action().is_none() && e.suspended_phase().is_none(), "{tag}");
    assert!(!e.resolution().defer_last_words && e.resolution().deferred_death_batches.is_empty(), "{tag}");
    assert!(root.state.pending_choice().is_some() && root.current_player() == owner);
}

#[test]
fn resume_hands_over_once_after_a_nonlethal_choice() {
    for stage in ["records", "last_words", "post_expiry"] {
        for owner in [0, 1] {
            for (option, empty) in [("heal", true), ("heal", false), ("draw", false)] {
                exercise(stage, owner, option, empty);
            }
        }
    }
}

#[test]
fn a_terminal_choice_ends_the_turn_without_a_handoff() {
    for stage in ["records", "last_words", "post_expiry"] {
        for owner in [0, 1] {
            exercise(stage, owner, "draw", true);
        }
    }
}

/// The expiration happens under the new turn number, but a choice from
/// that expiration must settle before refresh, countdowns, and draw.
#[test]
fn incoming_expiry_can_pause_before_the_new_players_first_refresh() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(10002120).unwrap();
    for ending in [0, 1] {
        let who = 1 - ending;
        let cfg = GameConfig { starting_player: Some(ending), enable_mulligan: false, ..GameConfig::official() };
        let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
        e.reset(Some(41)).unwrap();
        let id = e.summon_follower_to_board(who, filler, "effect_summon", CardOrigin::Token).unwrap();
        let modifier_id = e.allocate_modifier_id();
        let u = e.find_unit_mut(id).unwrap();
        u.add_stat_modifier(StatModifier {
            modifier_id,
            attack_delta: 0,
            health_delta: 1,
            lifetime: swb_core::state::ModifierLifetime::new(
                swb_core::types::ModifierDuration::UntilStartOfNextTurn,
                Some(who),
            )
            .unwrap(),
        });
        u.health = 1;
        u.granted_last_words.push(b.operations_for(999956, Trigger::LastWords).clone());
        e.pm(who).health = 12;
        let old_turn = e.turn();
        let turns = e.p(who).turns_started;
        let cards = e.p(who).deck.len();
        e.apply(&Command::EndTurn { player_index: ending }).unwrap();
        assert_eq!(e.turn(), old_turn + 1);
        assert_eq!(e.suspended_phase(), Some("refresh"));
        assert_eq!(e.p(who).turns_started, turns);
        assert_eq!(e.p(who).deck.len(), cards);
        assert_eq!(e.state.pending_choice().unwrap().player_index, who);
        for (option, delta, draws) in [("heal", 1, 1), ("draw", 0, 2)] {
            let mut branch = e.clone();
            branch.apply(&Command::Choose { player_index: who, option_id: format!("choose_one:{option}").into() }).unwrap();
            let p = branch.p(who);
            assert_eq!(p.turns_started, turns + 1);
            assert_eq!(p.deck.len(), cards - draws);
            assert_eq!(p.health, 12 + delta);
            assert_eq!(p.followers_destroyed_this_turn, 1);
            assert!(branch.suspended_action().is_none() && branch.state.pending_choice().is_none());
        }
    }
}

#[test]
fn two_ending_choices_can_change_chooser_without_changing_the_active_player() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(10002120).unwrap();
    for owner in [0, 1] {
        let cfg = GameConfig { starting_player: Some(owner), enable_mulligan: false, ..GameConfig::official() };
        let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
        e.reset(Some(41)).unwrap();
        for seat in [owner, 1 - owner] {
            e.pm(seat).health = 12;
            let id = e.summon_follower_to_board(seat, filler, "effect_summon", CardOrigin::Token).unwrap();
            e.find_unit_mut(id).unwrap().granted_turn_end_abilities.push(GrantedTurnEndAbility {
                timing: if seat == owner { TurnEndDestroyTiming::OwnerTurn } else { TurnEndDestroyTiming::OpponentTurn },
                operations: b.operations_for(999956, Trigger::LastWords).clone(),
            });
        }
        let old = e.turn();
        e.apply(&Command::EndTurn { player_index: owner }).unwrap();
        for seat in [owner, 1 - owner] {
            assert_eq!(e.current_player(), owner);
            assert_eq!(e.turn(), old);
            assert_eq!(e.state.pending_choice().unwrap().player_index, seat);
            e.validate_boundary().unwrap();
            assert_eq!(e.suspended_phase(), Some("records"));
            e.apply(&Command::Choose { player_index: seat, option_id: "choose_one:heal".into() }).unwrap();
            assert_eq!(e.p(seat).health, 13);
        }
        assert_eq!(e.turn(), old + 1);
        assert_eq!(e.current_player(), 1 - owner);
        assert!(e.suspended_action().is_none());
    }
}
