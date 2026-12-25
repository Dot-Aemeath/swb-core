//! Full and partial evaluation. Partial evaluation defers checks
//! that can only be decided after selecting a target.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Partial {
    True,
    False,
    DependsOnTarget,
}

fn target_dependent(t: ConditionType) -> bool {
    use ConditionType::*;
    matches!(
        t,
        TargetHasLastWords
            | TargetAttackAtMost
            | TargetAttackAtLeast
            | TargetHealthAtMost
            | TargetHealthAtLeast
            | TargetHasKeyword
            | TargetIsOwn
            | TargetCardTypeIs
    )
}

pub fn evaluate_conditions_without_target(conds: &[Condition], ctx: &EvalContext) -> Partial {
    let results: Vec<Partial> = conds.iter().map(|c| evaluate_without_target(c, ctx)).collect();
    if results.contains(&Partial::False) {
        return Partial::False;
    }
    if results.contains(&Partial::DependsOnTarget) {
        return Partial::DependsOnTarget;
    }
    Partial::True
}

fn evaluate_without_target(cond: &Condition, ctx: &EvalContext) -> Partial {
    if target_dependent(cond.ctype) {
        return Partial::DependsOnTarget;
    }
    match cond.ctype {
        ConditionType::All => {
            let r: Vec<Partial> = cond.conditions.iter().map(|c| evaluate_without_target(c, ctx)).collect();
            if r.contains(&Partial::False) {
                Partial::False
            } else if r.contains(&Partial::DependsOnTarget) {
                Partial::DependsOnTarget
            } else {
                Partial::True
            }
        }
        ConditionType::Any => {
            let r: Vec<Partial> = cond.conditions.iter().map(|c| evaluate_without_target(c, ctx)).collect();
            if r.contains(&Partial::True) {
                Partial::True
            } else if r.contains(&Partial::DependsOnTarget) {
                Partial::DependsOnTarget
            } else {
                Partial::False
            }
        }
        ConditionType::Not => match evaluate_without_target(&cond.conditions[0], ctx) {
            Partial::True => Partial::False,
            Partial::False => Partial::True,
            Partial::DependsOnTarget => Partial::DependsOnTarget,
        },
        _ => {
            if evaluate_condition(cond, Some(ctx)) {
                Partial::True
            } else {
                Partial::False
            }
        }
    }
}

fn matching_board_count(board: &[BoardCard], cond: &Condition) -> i64 {
    match &cond.board_filter {
        None => board.len() as i64,
        Some(f) => board.iter().filter(|e| board_filter_matches_entity(f, e)).count() as i64,
    }
}

pub fn evaluate_conditions(conds: &[Condition], ctx: &EvalContext) -> bool {
    conds.iter().all(|c| evaluate_condition(c, Some(ctx)))
}

pub fn evaluate_condition(cond: &Condition, ctx: Option<&EvalContext>) -> bool {
    use ConditionType as C;
    let t = cond.ctype;
    match t {
        C::Always => return true,
        C::All => return cond.conditions.iter().all(|c| evaluate_condition(c, ctx)),
        C::Any => return cond.conditions.iter().any(|c| evaluate_condition(c, ctx)),
        C::Not => {
            return if cond.conditions.is_empty() { true } else { !evaluate_condition(&cond.conditions[0], ctx) };
        }
        _ => {}
    }
    let ctx = match ctx {
        None => return false,
        Some(c) => c,
    };
    let player = ctx.player();
    let opponent = ctx.opponent();
    let target = ctx.target_entity();
    let source = ctx.source_entity();
    let target_unit = target.and_then(|t| t.as_unit());
    let source_unit = source.and_then(|s| s.as_unit());
    match t {
        C::TargetIsOwn => {
            if let Some(s) = ctx.target_snapshot {
                return s.controller == ctx.controller;
            }
            match target {
                None => false,
                Some(tg) => ctx.players[ctx.controller as usize].board.iter().any(|e| e.entity_id() == tg.entity_id()),
            }
        }
        C::TargetCardTypeIs => {
            if let Some(s) = ctx.target_snapshot {
                return Some(&s.card_type) == cond.card_type.as_ref();
            }
            match target {
                None => false,
                Some(tg) => cond.card_type.as_deref() == Some(tg.effective_card_type()),
            }
        }
        C::ControllerHealthAtMost => ctx.health_override.unwrap_or(player.health) <= cond.value,
        C::ControllerHealthAtLeast => ctx.health_override.unwrap_or(player.health) >= cond.value,
        C::ControllerHealthGreaterThanOpponent => ctx.health_override.unwrap_or(player.health) > opponent.health,
        C::ControllerLeaderDamagedThisTurn => player.leader_damaged_this_turn,
        C::OpponentHealthAtMost => opponent.health <= cond.value,
        C::OpponentHealthAtLeast => opponent.health >= cond.value,
        C::ControllerBoardCountAtLeast => player.board.len() as i64 >= cond.value,
        C::OpponentBoardCountAtLeast => opponent.board.len() as i64 >= cond.value,
        C::ControllerBoardHas => {
            let th = if cond.value > 0 { cond.value } else { 1 };
            matching_board_count(&player.board, cond) >= th
        }
        C::OpponentBoardHas => {
            let th = if cond.value > 0 { cond.value } else { 1 };
            matching_board_count(&opponent.board, cond) >= th
        }
        C::ControllerHandCountAtLeast => {
            player
                .hand
                .iter()
                .filter(|c| cond.card_filter.as_ref().is_none_or(|f| hand_filter_matches_card(f, c.definition)))
                .count() as i64
                >= cond.value
        }
        C::ControllerHandTopBaseCostSumGreaterThanOpponent => {
            let mut a: Vec<i64> = player.hand.iter().map(|c| c.definition.cost).collect();
            let mut b: Vec<i64> = opponent.hand.iter().map(|c| c.definition.cost).collect();
            a.sort_by(|x, y| y.cmp(x));
            b.sort_by(|x, y| y.cmp(x));
            let n = cond.value.max(0) as usize;
            let sa: i64 = a.iter().take(n).sum();
            let sb: i64 = b.iter().take(n).sum();
            sa > sb
        }
        C::ControllerHandSameCurrentCostCountAtLeast => {
            let mut counts: Vec<(i64, i64)> = vec![];
            for c in &player.hand {
                let cc = c.current_cost();
                if let Some(e) = counts.iter_mut().find(|(k, _)| *k == cc) {
                    e.1 += 1;
                } else {
                    counts.push((cc, 1));
                }
            }
            counts.iter().map(|(_, v)| *v).max().unwrap_or(0) >= cond.value
        }
        C::ControllerMaxManaAtLeast => player.max_mana >= cond.value,
        C::OpponentMaxManaAtLeast => opponent.max_mana >= cond.value,
        C::ControllerDeckHasNoDuplicates => {
            // Share the constructed-deck identity across reprints, while
            // keeping each physical card's art/pack ID in its zone.
            let mut names: Vec<_> = player.deck.iter().map(|d| d.card.name_index).collect();
            names.sort_unstable();
            !names.windows(2).any(|w| w[0] == w[1])
        }
        C::ControllerShadowsAtLeast => player.shadows >= cond.value,
        C::OpponentShadowsAtLeast => opponent.shadows >= cond.value,
        C::ControllerCooperationAtLeast => ctx.controller_cooperation() >= cond.value,
        C::OpponentCooperationAtLeast => opponent.cooperation >= cond.value,
        C::ControllerOverflow => player.max_mana >= OVERFLOW_MAX_MANA_THRESHOLD,
        C::OpponentOverflow => opponent.max_mana >= OVERFLOW_MAX_MANA_THRESHOLD,
        C::ControllerComboAtLeast => ctx.combo_override.unwrap_or(player.cards_played_this_turn) >= cond.value,
        C::OpponentComboAtLeast => opponent.cards_played_this_turn >= cond.value,
        C::ControllerFollowerAttacksThisTurnAtMost => player.follower_attacks_this_turn <= cond.value,
        C::ControllerEarthSigilsAtLeast => player.earth_sigils() >= cond.value,
        C::OpponentEarthSigilsAtLeast => opponent.earth_sigils() >= cond.value,
        C::ControllerEvolutionsThisMatchAtLeast => player.followers_evolved_this_match >= cond.value,
        C::OpponentEvolutionsThisMatchAtLeast => opponent.followers_evolved_this_match >= cond.value,
        C::ControllerSuperEvolutionUnlocked => ctx.controller_super_evolution_unlocked,
        C::OpponentSuperEvolutionUnlocked => ctx.opponent_super_evolution_unlocked,
        C::SourceFusionCountAtLeast => ctx.source_fusion_count >= cond.value,
        C::SourceSpellboostCountAtLeast => ctx.source_spellboost_count >= cond.value,
        C::SourceCostEquals => ctx.source_cost == cond.value,
        // This condition distinguishes an attack declared against a follower
        // from a leader attack. On-attack effects can remove the defender
        // before a later emblem checks the same declaration. Operations that
        // actually target the defender still check presence at execution.
        C::AttackTargetExists => ctx.attack_target_entity_id.is_some(),
        C::ControllerEnteredFollowerDistinctCountAtLeast => {
            distinct_entered_follower_count(ctx, cond.card_filter.as_ref()) >= cond.value
        }
        C::ControllerEnteredFollowerCountAtLeast => entered_follower_count(ctx, cond.card_filter.as_ref()) >= cond.value,
        C::BoardHasOtherCardWithEventSourceBaseCost => match ctx.event_source_base_cost {
            None => false,
            Some(c) => ctx.players.iter().any(|p| {
                p.board.iter().any(|e| Some(e.entity_id()) != ctx.event_source_entity_id && e.effective_base_cost() == c)
            }),
        },
        C::TargetHasLastWords => target.is_some_and(entity_has_last_words),
        C::Compare => {
            let left = evaluate_expression(cond.left.as_deref(), Some(ctx));
            let right = evaluate_expression(cond.right.as_deref(), Some(ctx));
            use CompareOperator::*;
            match cond.operator.unwrap_or(GreaterEqual) {
                Less => left < right,
                LessEqual => left <= right,
                Equal => left == right,
                NotEqual => left != right,
                GreaterEqual => left >= right,
                Greater => left > right,
            }
        }
        C::ListenerActivationCountEquals => ctx.listener_activation_count == cond.value,
        C::TargetAttackAtMost => target_unit.is_some_and(|u| u.attack <= cond.value),
        C::TargetAttackAtLeast => target_unit.is_some_and(|u| u.attack >= cond.value),
        C::TargetHealthAtMost => target_unit.is_some_and(|u| u.health <= cond.value),
        C::TargetHealthAtLeast => target_unit.is_some_and(|u| u.health >= cond.value),
        C::SourceEvolved => match source_unit {
            Some(u) => u.evolved,
            None => ctx.source_snapshot.is_some_and(|s| s.evolved),
        },
        C::SourceSuperEvolved => match source_unit {
            Some(u) => u.super_evolved,
            None => ctx.source_snapshot.is_some_and(|s| s.super_evolved),
        },
        C::SourceCardTypeIs => match source {
            Some(s) => cond.card_type.as_deref() == Some(s.effective_card_type()),
            None => ctx.source_snapshot.is_some_and(|s| Some(&s.card_type) == cond.card_type.as_ref()),
        },
        C::SourceHealthAtMost | C::SourceHealthAtLeast => {
            let h = match source_unit {
                Some(u) => Some(u.health),
                None => ctx.source_snapshot.and_then(|s| s.health),
            };
            match h {
                None => false,
                Some(h) => {
                    if t == C::SourceHealthAtMost {
                        h <= cond.value
                    } else {
                        h >= cond.value
                    }
                }
            }
        }
        C::SourceHasKeyword => {
            let k: &str = cond.keyword.as_deref().unwrap_or("");
            match source_unit {
                Some(u) => u.has_keyword(k),
                None => ctx.source_snapshot.is_some_and(|s| s.effective_keywords.iter().any(|kw| &**kw == k)),
            }
        }
        C::TargetHasKeyword => target_unit.is_some_and(|u| u.has_keyword(cond.keyword.as_deref().unwrap_or(""))),
        C::Always | C::All | C::Any | C::Not => unreachable!(),
    }
}
