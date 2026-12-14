use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Unit};

const PUPPET: i64 = 90071110; // 悬丝傀儡: opponent turn_ended -> destroy self
const ENHANCED_PUPPET: i64 = 90071120; // 改良型·悬丝傀儡: opponent turn_ended -> destroy self
const ANNE_SPIRIT: i64 = 90034130; // 安的巨大英灵: opponent turn_ended -> destroy self
const MAMMOTH: i64 = 10002120;

fn bundle_path() -> &'static str {
    concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")
}

fn setup_with_sevo_token(card_id: i64) -> (Engine, i64) {
    let b = load_bundle(bundle_path()).unwrap();
    let mammoth = b.card(MAMMOTH).unwrap();
    let token = b.card(card_id).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![mammoth; 40], vec![mammoth; 40], 7, 4, 41, cfg);
    e.reset(Some(41)).unwrap();
    let id = e.state.allocate_entity_id();
    let mut u = Unit::summon(token, id, CardOrigin::Token, None).with_oid(id as u64);
    u.evolved = true;
    u.super_evolved = true;
    u.super_evolved_turn = Some(e.turn());
    u.attack += 3;
    u.health += 3;
    u.max_health += 3;
    e.pm(0).board.push(BoardCard::Unit(u));
    (e, id)
}

#[test]
fn super_evolved_puppet_destroys_at_opponent_turn_end() {
    for cid in [PUPPET, ENHANCED_PUPPET, ANNE_SPIRIT] {
        let (mut e, _id) = setup_with_sevo_token(cid);
        assert_eq!(e.p(0).board.len(), 1, "card {cid} should start on board");
        // End player 0's own turn: opponent_event has NOT fired yet, so token survives.
        e.end_turn().unwrap();
        assert_eq!(e.state.active_player(), 1);
        assert_eq!(e.p(0).board.len(), 1, "card {cid} must survive owner's turn end");
        // End opponent's (player 1's) turn: TurnEnded(1) must stabilize while active_player == 1,
        // so player 0's super-evolution protection is NOT active and the token MUST self-destruct.
        e.end_turn().unwrap();
        assert_eq!(e.state.active_player(), 0);
        assert_eq!(e.p(0).board.len(), 0, "super-evolved card {cid} must be destroyed at opponent's turn end");
    }
}
