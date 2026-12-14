use crate as swb_core;
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/support/turn_pause.rs"));

#[test]
fn diagnose_a_premature_handoff_at_each_ending_pause() {
    use crate::engine::BoundaryFault;
    for owner in [0, 1] {
        for stage in ["records", "last_words", "post_expiry"] {
            let mut e = paused(owner, stage, false);
            e.validate_boundary().unwrap();
            let mut broken = e.clone();
            broken.state.set_scenario_order(broken.state.first_player(), 1 - owner, broken.state.turn()).unwrap();
            let err = broken.validate_boundary().unwrap_err();
            assert_eq!(err.fault, BoundaryFault::TurnOwner);
            assert_eq!(err.next, Some(stage));
            assert_eq!(err.request.unwrap().0, owner);
            assert_eq!(err.action, Some("turn_end"));
            broken = e.clone();
            broken.state.effect_stack.last_mut().unwrap().next_index = -1;
            assert_eq!(broken.validate_boundary().unwrap_err().fault, BoundaryFault::EffectCursor);
            e.state.effect_stack.last_mut().unwrap().fid += 1;
            assert_eq!(e.validate_boundary().unwrap_err().fault, BoundaryFault::ChoiceSource);
        }
    }
}
