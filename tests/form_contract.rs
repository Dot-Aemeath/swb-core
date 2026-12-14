#![cfg(feature = "search")]

//! Independent totals and example payments for the compiled rules.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::env::Env;
use swb_core::forms::{PlayedAs, PlayedForm};
use swb_core::search::live::{build, LiveSide, LiveSpec};
use swb_core::state::{Command, CostModifier};
use swb_core::types::{PlayModeKind, Trigger};

fn rules() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

fn setup(id: i64, pp: i64, discount: i64) -> Env {
    rules();
    let me = LiveSide {
        class_id: 6,
        hp: 20,
        pp,
        max_pp: 10,
        turns_started: 10,
        hand: vec![id],
        deck: vec![10001110, 10001110, 10001110],
        ..Default::default()
    };
    let opp = LiveSide { class_id: 4, hp: 20, turns_started: 9, deck_count: 10, ..Default::default() };
    let mut e = build(&LiveSpec { me, opp, seed: 324, ..Default::default() }).unwrap();
    if discount > 0 {
        e.core.pm(0).hand[0].cost_modifiers.push(CostModifier {
            modifier_id: 42,
            mode: swb_core::types::CostChangeMode::Subtract,
            amount: discount,
            lifetime: swb_core::state::ModifierLifetime::PERMANENT,
        });
    }
    e
}

#[test]
fn printed_passives_follow_the_definition_in_all_zones() {
    use swb_core::engine::Engine;
    use swb_core::kw::{AbilityKeyword, Rt};
    use swb_core::state::{CardOrigin, HandCard, Unit};
    use swb_core::types::PassiveKind;
    let b = rules();
    let mut rows_seen = 0;
    for c in &b.cards {
        let rows = b.passives.get(&c.card_id).map_or(&[][..], Vec::as_slice);
        rows_seen += rows.len();
        let excluded =
            |k: &str| rows.iter().any(|p| p.kind == PassiveKind::NonIntrinsicKeyword && p.keyword.as_deref() == Some(k));
        let mask = Rt::ALL.iter().filter(|rt| !excluded(rt.as_str())).fold(0, |m, rt| m | rt.bit());
        let expected = c.orig_rt & mask;
        assert_eq!(c.intrinsic_rt(), expected, "{}", c.card_id);
        for &k in AbilityKeyword::ALL {
            assert_eq!(c.has_intrinsic_ability(k), c.has_ability(k) && !excluded(k.as_str()), "{} {k:?}", c.card_id);
        }
        let mut h = HandCard::new(&b.cards[0], 1);
        h.definition = c;
        assert_eq!(h.effective_rt(), expected, "hand {}", c.card_id);
        if c.is_follower {
            let mut u = Unit::summon(c, 1, CardOrigin::Deck, None);
            Engine::apply_initial_keyword_overrides(&mut u);
            Engine::apply_initial_passives(&mut u);
            assert_eq!(u.effective_rt(), expected, "unit {}", c.card_id);
            let attacks =
                rows.iter().filter(|r| r.kind == PassiveKind::AttacksPerTurn).map(|r| r.amount).max().unwrap_or(1);
            assert_eq!(u.attacks_per_turn(), attacks);
        }
    }
    assert_eq!(rows_seen, b.passives.values().map(Vec::len).sum::<usize>());
}

#[test]
fn compiled_indexes_match_all_source_tables() {
    let b = rules();
    for c in &b.cards {
        let id = c.card_id;
        for &trigger in Trigger::ALL {
            assert_eq!(c.has_rule(trigger), b.has_rule(id, trigger), "{id} {trigger:?}");
            assert_eq!(c.operations(trigger), b.operations_for(id, trigger), "{id} {trigger:?}");
        }
        let modes = b.modes_for(id);
        assert_eq!(modes.len(), c.modes().len());
        assert!(PlayedForm::resolve(c, "invalid_mode").is_none());
        let normal = PlayedForm::resolve(c, "normal").unwrap();
        assert_eq!(normal.base_cost(), c.cost);
        assert_eq!(normal.payment(1), 1);
        for m in modes {
            let f = PlayedForm::resolve(c, &m.mode_id).unwrap();
            assert!(std::ptr::eq(f.mode().unwrap(), m));
            assert_eq!(f.payment(0), m.cost);
            assert_eq!(f.payment(c.cost + 7), m.cost);
            match m.mode_type {
                PlayModeKind::Enhance => {
                    assert_eq!(f.played_as(), normal.played_as());
                    assert_eq!(f.base_cost(), c.cost);
                }
                PlayModeKind::Crystallize => {
                    assert_eq!(f.played_as(), PlayedAs::Amulet);
                    assert_eq!(f.base_cost(), m.cost);
                }
                PlayModeKind::Accelerate => {
                    assert_eq!(f.played_as(), PlayedAs::Spell);
                    assert_eq!(f.base_cost(), m.cost);
                }
            }
        }
    }
}

#[test]
fn hand_price_payment_and_history_follow_the_chosen_form() {
    for (id, mode, pp, hand, paid, base) in [
        (10001110, "normal", 3, 1, 1, 2),
        (10001110, "enhance_4", 5, 1, 4, 2),
        (10661110, "crystallize_2", 3, 4, 2, 2),
        (10671110, "accelerate_2", 4, 5, 2, 2),
    ] {
        let mut e = setup(id, pp, 1);
        assert_eq!(e.core.p(0).hand[0].current_cost(), hand);
        let cmd = Command::PlayCard { player_index: 0, hand_index: 0, mode_id: mode.into() };
        assert!(e.core.legal_commands().unwrap().contains(&cmd));
        e.core.apply(&cmd).unwrap();
        assert_eq!(e.core.p(0).mana, pp - paid, "{id}");
        assert_eq!(e.core.p(0).plays.base_costs().next_back(), Some(base));
        if id == 10661110 {
            let a = e.core.pm(0).board[0].as_amulet_mut().unwrap();
            assert_eq!(a.effective_base_cost(), base);
            a.pending_destroy = true;
            e.core.stabilize().unwrap();
            let rec = e.core.state.destroyed_amulets.last().unwrap();
            assert_eq!(rec.effective_cost(), base);
            assert_eq!(rec.play_mode_id.as_deref(), Some(mode));
        }
    }
}

#[test]
fn raw_observations_describe_special_prices_and_unknowns_in_both_views() {
    use swb_core::env::MODE_PLAY_OFFSET;
    use swb_core::obs_v4::*;
    for (id, pp, cost, flag) in
        [(10001110, 5, 4, ACT_FLAG_ENHANCE), (10661110, 3, 2, ACT_FLAG_CRYSTALLIZE), (10671110, 4, 2, ACT_FLAG_ACCELERATE)]
    {
        let mut env = setup(id, pp, 0);
        let mut unknown = ObsV4Unknown::default();
        let i = V4_ACTIONS_OFF + 2 * MODE_PLAY_OFFSET;
        assert!(env.action_mask().unwrap()[MODE_PLAY_OFFSET]);
        for viewer in [0, 1] {
            for flags in [0, UNK_ACTION_COST | UNK_ACTION_UNVERIFIED] {
                unknown.action_unknown[MODE_PLAY_OFFSET] = flags;
                let (mut cached, mut raw) = ([0; OBS_V4_SIZE], [0; OBS_V4_SIZE]);
                encode_v4_with_unknown(&mut env, viewer, &unknown, &mut cached).unwrap();
                encode_v4_from_engine(&env.core, viewer, 0, &unknown, &mut raw).unwrap();
                assert_eq!(cached, raw);
                let expected = if viewer == 0 { [cost, flag] } else { [0; 2] };
                let overlay =
                    if flags == 0 { expected } else { [255, expected[1] | ACT_FLAG_COST_UNKNOWN | ACT_FLAG_UNVERIFIED] };
                assert_eq!(&raw[i..i + 2], &overlay, "{id} seat {viewer}");
            }
        }
    }
}

#[test]
fn discounted_normal_price_blocks_alternate_forms_at_equality() {
    for (id, pp) in [(10661110, 4), (10671110, 5)] {
        let e = setup(id, pp, 1);
        let m = &rules().modes_for(id)[0];
        assert!(e.core.is_card_playable(0, 0));
        assert!(!e.core.is_mode_playable(0, 0, Some(m)));
        let other = setup(id, pp - 1, 1);
        assert!(!other.core.is_card_playable(0, 0));
        assert!(other.core.is_mode_playable(0, 0, Some(m)));
    }
}

#[test]
fn highest_affordable_enhance_is_mandatory_and_foreign_modes_are_rejected() {
    for (pp, expected) in [(6, "normal"), (7, "enhance_7"), (8, "enhance_8"), (10, "enhance_8")] {
        let mut e = setup(10624110, pp, 0);
        let modes: Vec<_> = e
            .core
            .legal_commands()
            .unwrap()
            .into_iter()
            .filter_map(|cmd| match cmd {
                Command::PlayCard { mode_id, .. } => Some(mode_id),
                _ => None,
            })
            .collect();
        assert_eq!(modes.len(), 1);
        assert_eq!(modes[0].as_str(), expected);
    }
    let e = setup(10661110, 2, 0);
    let foreign = &rules().modes_for(10671110)[0];
    assert!(!e.core.is_mode_playable(0, 0, Some(foreign)));
}
