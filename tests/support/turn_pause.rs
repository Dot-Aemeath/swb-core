use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{timing_bit, CardOrigin, Command, GrantedTurnEndAbility, StatModifier};
use swb_core::types::{Trigger, TurnEndDestroyTiming};

pub fn paused(owner: i64, stage: &str, empty: bool) -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(10002120).unwrap();
    let cfg = GameConfig { starting_player: Some(owner), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 41, cfg);
    e.reset(Some(41)).unwrap();
    e.pm(owner).health = 12;
    let id = e.summon_follower_to_board(owner, filler, "effect_summon", CardOrigin::Token).unwrap();
    let choice = b.operations_for(999956, Trigger::LastWords).clone();
    let modifier_id = e.allocate_modifier_id();
    let source = e.find_unit_mut(id).unwrap();
    let timing = TurnEndDestroyTiming::OwnerTurn;
    match stage {
        "records" => source.granted_turn_end_abilities.push(GrantedTurnEndAbility { timing, operations: choice }),
        "last_words" => {
            source.turn_end_destroy_timings |= timing_bit(timing);
            source.granted_last_words.push(choice);
        }
        "post_expiry" => {
            source.add_stat_modifier(StatModifier {
                modifier_id,
                attack_delta: 0,
                health_delta: 1,
                lifetime: swb_core::state::ModifierLifetime::new(
                    swb_core::types::ModifierDuration::UntilEndOfTurn,
                    Some(owner),
                )
                .unwrap(),
            });
            source.health = 1;
            source.granted_last_words.push(choice);
        }
        _ => unreachable!(),
    }
    if empty {
        e.pm(owner).deck.clear();
    }
    e.record_events = true;
    e.apply(&Command::EndTurn { player_index: owner }).unwrap();
    assert_eq!(e.state.pending_choice().expect(stage).player_index, owner);
    assert_eq!(e.current_player(), owner);
    assert_eq!(e.suspended_action(), Some("turn_end"));
    assert_eq!(e.suspended_phase(), Some(stage));
    e
}
