//! Compute effect quantities from a single immutable context.
use super::*;

pub fn evaluate_expression(expr: Option<&ValueExpression>, ctx: Option<&EvalContext>) -> i64 {
    use ExprType as E;
    let expr = match expr {
        None => return 0,
        Some(e) => e,
    };
    let t = expr.etype;
    match t {
        E::Constant => return expr.value,
        E::Add => return expr.values.iter().map(|v| evaluate_expression(Some(v), ctx)).sum(),
        E::Subtract => {
            let vals: Vec<i64> = expr.values.iter().map(|v| evaluate_expression(Some(v), ctx)).collect();
            if vals.is_empty() {
                return 0;
            }
            let mut r = vals[0];
            for v in &vals[1..] {
                r -= v;
            }
            return r.max(0);
        }
        E::Negate => return -evaluate_expression(expr.values.first(), ctx),
        E::Multiply => {
            let mut r = 1i64;
            for v in &expr.values {
                r *= evaluate_expression(Some(v), ctx);
            }
            return r;
        }
        E::Min => return expr.values.iter().map(|v| evaluate_expression(Some(v), ctx)).min().unwrap_or(0),
        E::Max => return expr.values.iter().map(|v| evaluate_expression(Some(v), ctx)).max().unwrap_or(0),
        _ => {}
    }
    let ctx = match ctx {
        Some(c) => c,
        None => {
            // Every remaining branch yields 0 without a context.
            return 0;
        }
    };
    let player = ctx.player();
    let opponent = ctx.opponent();
    let target = ctx.target_entity().and_then(|e| e.as_unit());
    let source = ctx.source_entity().and_then(|e| e.as_unit());
    let bf = |e: &BoardCard| expr.board_filter.as_ref().is_none_or(|f| board_filter_matches_entity(f, e));
    match t {
        E::ControllerBoardCount => player.board.iter().filter(|e| bf(e)).count() as i64,
        E::OpponentBoardCount => opponent.board.iter().filter(|e| bf(e)).count() as i64,
        E::ControllerHandCount => player
            .hand
            .iter()
            .filter(|c| expr.card_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, c.definition)))
            .count() as i64,
        E::ControllerDeckCount => player
            .deck
            .iter()
            .filter(|d| expr.card_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, d.card)))
            .count() as i64,
        E::ControllerHealth => ctx.health_override.unwrap_or(player.health),
        E::OpponentHealth => opponent.health,
        E::SourceEmblemCountdown => ctx.source_emblem_countdown,
        E::ControllerEmblemCount => player.emblems.len() as i64,
        E::SourceFusionDistinctNameCount => ctx.source_fusion_distinct_name_count,
        E::SourceSpellboostCount => ctx.source_spellboost_count,
        E::SourceCost => ctx.source_cost,
        E::BoundCardCost => {
            let s = ctx.bound(&expr.binding_key);
            if s.len() == 1 {
                s[0].cost
            } else {
                0
            }
        }
        E::BoundCardAttack => {
            let s = ctx.bound(&expr.binding_key);
            if s.len() == 1 {
                s[0].attack.unwrap_or(0)
            } else {
                0
            }
        }
        E::BoundTargetHealth => {
            let s = ctx.bound(&expr.binding_key);
            if s.len() != 1 {
                return 0;
            }
            ctx.find_board_entity(Some(s[0].entity_id)).and_then(|e| e.as_unit()).map_or(0, |u| u.health)
        }
        E::BoundTargetCount => ctx.bound(&expr.binding_key).len() as i64,
        E::SourceAttack => match source {
            Some(u) => u.attack,
            None => ctx.source_snapshot.and_then(|s| s.attack).unwrap_or(0),
        },
        E::SourceHealth => match source {
            Some(u) => u.health,
            None => ctx.source_snapshot.and_then(|s| s.health).unwrap_or(0),
        },
        E::SourceMissingHealth => source.map_or(0, |u| (u.max_health - u.health).max(0)),
        E::TargetAttack => target.map_or(0, |u| u.attack),
        E::TargetHealth => target.map_or(0, |u| u.health),
        E::ControllerShadows => player.shadows,
        E::OpponentShadows => opponent.shadows,
        E::ControllerCooperation => ctx.controller_cooperation(),
        E::OpponentCooperation => opponent.cooperation,
        E::ControllerOverflow => (player.max_mana >= OVERFLOW_MAX_MANA_THRESHOLD) as i64,
        E::OpponentOverflow => (opponent.max_mana >= OVERFLOW_MAX_MANA_THRESHOLD) as i64,
        E::ControllerCombo => player.cards_played_this_turn,
        E::OpponentCombo => opponent.cards_played_this_turn,
        E::ControllerEarthSigils => player.earth_sigils(),
        E::ControllerClues => player.clues(),
        E::OpponentClues => opponent.clues(),
        E::ControllerPlayedDistinctBaseCostCount => {
            let mut costs: Vec<i64> = player
                .plays
                .iter()
                .filter(|play| {
                    expr.card_filter.as_ref().is_none_or(|f| hand_filter_matches_def(f, play.definition, play.base_cost))
                })
                .map(|play| play.base_cost)
                .collect();
            costs.sort_unstable();
            costs.dedup();
            costs.len() as i64
        }
        E::ControllerFollowerLeaderAttacksLastTurn => player.follower_leader_attacks_last_turn,
        E::OpponentLeaderMissingHealth => (opponent.max_health - opponent.health).max(0),
        E::ControllerAmuletsActivatedThisTurn => player
            .amulets_activated_this_turn
            .iter()
            .filter(|d| expr.card_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, d)))
            .count() as i64,
        E::OpponentEarthSigils => opponent.earth_sigils(),
        E::ControllerDestroyedFollowerBaseAttackSumThisTurn | E::ControllerDestroyedFollowerBaseHealthSumThisTurn => {
            let recs = ctx.destroyed_followers.iter().filter(|r| {
                r.owner == ctx.controller
                    && r.destroyed_turn == ctx.turn
                    && expr.card_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, r.definition))
            });
            if t == E::ControllerDestroyedFollowerBaseAttackSumThisTurn {
                recs.map(|r| r.definition.attack.unwrap_or(0)).sum()
            } else {
                recs.map(|r| r.definition.life.unwrap_or(0)).sum()
            }
        }
        E::ControllerEnteredFollowerDistinctCount => distinct_entered_follower_count(ctx, expr.card_filter.as_ref()),
        E::ControllerEnteredFollowerCount => entered_follower_count(ctx, expr.card_filter.as_ref()),
        E::DistributedValue => ctx.distributed_value,
        _ => unreachable!(),
    }
}
