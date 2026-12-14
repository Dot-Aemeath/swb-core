//! Player-facing action descriptions for a given decision.
use super::*;
/// Human/UI-readable description of `action` in `env` (viewer = acting player).
pub fn describe(env: &mut Env, action: usize) -> serde_json::Value {
    use crate::env::*;
    use serde_json::json;
    let cp = env.core.current_player();
    let slot_card = |env: &Env, pi: i64, i: usize| env.core.p(pi).board.get(i).map(|b| b.definition().card_id);
    if let Some(req) = env.core.state.pending_choice().cloned() {
        let pick = |oi: usize| {
            let Some(o) = req.options.get(oi) else { return (json!(null), false) };
            let mut target = json!(null);
            if let Some(eid) = o.entity_id {
                for pi in 0..2i64 {
                    let p = env.core.p(pi);
                    if let Some(i) = p.board.iter().position(|b| b.entity_id() == eid) {
                        target = json!({"zone": "board", "owner": if pi == req.player_index { "self" } else { "opponent" }, "slot": i, "card": p.board[i].definition().card_id});
                    } else if let Some(i) = p.hand.iter().position(|h| h.entity_id == eid) {
                        if pi != req.player_index {
                            return (json!({"target":{"zone":"hand","owner":"opponent","slot":i}}), true);
                        }
                        target = json!({"zone": "hand", "owner": "self", "slot": i, "card": p.hand[i].definition.card_id});
                    } else if let Some(i) = p.graveyard.iter().position(|g| g.entity_id == eid) {
                        if pi != req.player_index {
                            return (json!({"target":{"zone":"graveyard","owner":"opponent","slot":i}}), true);
                        }
                        target = json!({"zone": "graveyard", "owner": "self", "slot": i, "card": p.graveyard[i].definition.card_id});
                    }
                }
            } else if let Some(l) = o.leader_player_index {
                target = json!({"zone": "leader", "owner": if l == req.player_index { "self" } else { "opponent" }});
            }
            (json!({"option_id": &*o.option_id, "label": &*o.label, "target": target}), false)
        };
        if action == GRAVEYARD_PREV_PAGE || action == GRAVEYARD_NEXT_PAGE {
            return json!({"type": "graveyard_page", "next": action == GRAVEYARD_NEXT_PAGE});
        }
        let oi = if (GRAVEYARD_SLOT_OFFSET..MODE_PLAY_OFFSET).contains(&action) {
            env.graveyard_page * GRAVEYARD_PAGE_SIZE + action - GRAVEYARD_SLOT_OFFSET
        } else {
            action.wrapping_sub(CHOICE_OFFSET)
        };
        let (option, position_only) = pick(oi);
        return json!({
            "type": "choose",
            "choice_kind": req.choice_kind.as_str(),
            "prompt": if position_only { "" } else { &*req.prompt },
            "option_index": oi,
            "option": option,
            "option_count": req.options.len(),
        });
    }
    let p = env.core.p(cp);
    match action {
        END_TURN => json!({"type": "end_turn"}),
        USE_EXTRA_PP => json!({"type": "use_extra_pp"}),
        a if (PLAY_OFFSET..ATTACK_OFFSET).contains(&a) => {
            let hi = a - PLAY_OFFSET;
            json!({"type": "play", "hand_slot": hi, "card": p.hand.get(hi).map(|h| h.definition.card_id), "mode": "normal"})
        }
        a if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&a) => {
            let rel = a - ATTACK_OFFSET;
            let (ai, ts) = (rel / TARGETS_PER_ATTACKER, rel % TARGETS_PER_ATTACKER);
            let target = if ts == 0 {
                json!({"zone": "leader", "owner": "opponent"})
            } else {
                json!({"zone": "board", "owner": "opponent", "slot": ts - 1, "card": slot_card(env, 1 - cp, ts - 1)})
            };
            json!({"type": "attack", "attacker_slot": ai, "attacker": slot_card(env, cp, ai), "target": target})
        }
        a if (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a) => {
            let bi = a - EVOLVE_OFFSET;
            let kind = match p.board.get(bi) {
                Some(BoardCard::Amulet(_)) => "activate",
                _ => "evolve",
            };
            json!({"type": kind, "board_slot": bi, "card": slot_card(env, cp, bi)})
        }
        a if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) => {
            let bi = a - SUPER_EVOLVE_OFFSET;
            json!({"type": "super_evolve", "board_slot": bi, "card": slot_card(env, cp, bi)})
        }
        a if (MODE_PLAY_OFFSET..SUPER_EVOLVE_OFFSET).contains(&a) => {
            let rel = a - MODE_PLAY_OFFSET;
            let (hi, k) = (rel / MAX_SPECIAL_MODES, rel % MAX_SPECIAL_MODES);
            let card_id = p.hand.get(hi).map(|h| h.definition.card_id);
            match env.special_command_at(hi, k) {
                Some(Command::BeginFusion { .. }) => json!({
                    "type": "begin_fusion",
                    "hand_slot": hi,
                    "card": card_id,
                    "special_index": k,
                    "mode": "fusion",
                    "mode_type": "fusion",
                }),
                Some(Command::PlayCard { mode_id, .. }) => {
                    let mode_def =
                        card_id.and_then(|cid| crate::engine::rb().modes_for(cid).iter().find(|m| m.mode_id == mode_id));
                    let mut obj = json!({
                        "type": "play_special",
                        "hand_slot": hi,
                        "card": card_id,
                        "special_index": k,
                        "mode": &*mode_id,
                    });
                    if let Some(md) = mode_def {
                        obj["mode_type"] = json!(md.mode_type);
                        obj["mode_cost"] = json!(md.cost);
                    }
                    obj
                }
                _ => json!({"type": "play_special", "hand_slot": hi, "card": card_id, "special_index": k}),
            }
        }
        a => json!({"type": "unknown", "action": a}),
    }
}
