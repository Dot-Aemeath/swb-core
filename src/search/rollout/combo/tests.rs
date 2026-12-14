use super::*;
use crate::env::{ACTION_SIZE, PLAY_OFFSET};
use crate::search::{live::build, plan::legal};
use serde_json::json;

const FAIRY: i64 = 90011110;
const KUKICHIYO: i64 = 10914110;
const CHOICE: i64 = 90014310;
const PLAY: u16 = PLAY_OFFSET as u16;

fn position(hand: &[i64], pp: i64, combo: i64) -> Env {
    crate::bundle::load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    build(
        &serde_json::from_value(json!({
            "turn":15,"first":0,
            "me":{"class_id":1,"hp":19,"pp":pp,"max_pp":8,"turns_started":8,"cards_played_this_turn":combo,
                "deck":[10001110,10002120],"hand":hand},
            "opp":{"class_id":2,"hp":20,"turns_started":7,"deck_count":10,
                   "board":[{"kind":"unit","card":10001130,"atk":4,"hp":4},
                            {"kind":"unit","card":10001110,"atk":2,"hp":2}]}
        }))
        .unwrap(),
    )
    .unwrap()
}

fn proposals(root: &mut Env, preferred: u16) -> Vec<CandSpec> {
    let acts = legal(root);
    let mut logits = [0.; ACTION_SIZE];
    logits[preferred as usize] = 20.;
    let prior = masked_log_softmax(&logits, &acts);
    propose(root, &acts, &prior).unwrap()
}

#[test]
fn two_identical_fillers_move_the_goal_twice_and_preserve_the_first_prior() {
    for slot in 0..=2 {
        let mut hand = vec![FAIRY; 2];
        hand.insert(slot, KUKICHIYO);
        let mut root = position(&hand, 5, 0);
        let before = crate::search::hash::state_key(&root);
        let goal = PLAY + slot as u16;
        let direct = sequencing::branch(&mut root, goal).unwrap();
        assert!(!direct.core.p(1).board.is_empty());
        let lines = proposals(&mut root, goal);
        assert_eq!(lines.len(), 1);
        let plan = &lines[0];
        assert_eq!(plan.slots, Slots::AtRoot);
        assert_eq!(plan.prefix.len(), 3);
        assert_eq!(plan.prefix.last(), Some(&goal));
        assert_ne!(plan.prefix[0], plan.prefix[1]);
        assert_eq!(plan.prefix[0], plan.root_action);
        assert!(plan.log_pi < -19. && plan.priority > -0.1);
        let (child, complete) = sequencing::replay(&mut root, &plan.prefix, plan.slots).unwrap();
        assert!(complete);
        assert_eq!(child.core.p(0).cards_played_this_turn, 3);
        assert_eq!(child.core.p(0).mana, 0);
        assert_eq!(child.core.p(0).board.len(), 3);
        assert_eq!(child.core.p(0).board[2].definition().card_id, KUKICHIYO);
        assert!(child.core.p(1).board.is_empty());
        assert_eq!(crate::search::hash::state_key(&root), before);
    }
}

#[test]
fn no_proposal_if_already_active_too_expensive_or_blocked_by_a_choice() {
    let mut enough = position(&[FAIRY, KUKICHIYO], 4, 1);
    let proposal = proposals(&mut enough, PLAY + 1);
    assert_eq!(proposal.len(), 1);
    assert_eq!(proposal[0].prefix, [PLAY, PLAY + 1]);
    for mut e in [
        position(&[FAIRY, KUKICHIYO], 4, 2),
        position(&[FAIRY, KUKICHIYO], 4, 0),
        position(&[FAIRY, KUKICHIYO], 3, 1),
        position(&[FAIRY, FAIRY, KUKICHIYO], 4, 0),
        position(&[FAIRY, FAIRY, 10512110], 8, 0),
    ] {
        assert!(proposals(&mut e, PLAY + 1).is_empty());
    }
    let mut prompt = position(&[CHOICE, KUKICHIYO], 4, 1);
    assert!(sequencing::branch(&mut prompt, PLAY).unwrap().core.state.pending_choice().is_some());
    assert!(proposals(&mut prompt, PLAY + 1).is_empty());
}

#[test]
fn delayed_grants_cannot_create_immediate_combo_candidates() {
    let inner = json!({"kind":"draw","amount":1,"target":"own_leader",
        "conditions":[{"type":"controller_combo_at_least","value":3}]});
    let delayed: Ops = serde_json::from_value(json!([{
        "kind":"conditional","target":"own_leader","granted_operations":[inner]}]))
    .unwrap();
    assert_eq!(threshold(&delayed), 0);
    let now: Ops = serde_json::from_value(json!([{
        "kind":"conditional","target":"own_leader","then_operations":[inner]}]))
    .unwrap();
    assert_eq!(threshold(&now), 3);
}
