//! `targeting.py`.

use crate::eval::{board_filter_matches_entity, hand_filter_matches_hand};
use crate::kw::AbilityKeyword;
use crate::state::*;
use crate::types::*;

pub fn is_manual_target(k: TargetKind) -> bool {
    use TargetKind::*;
    matches!(
        k,
        OwnUnit
            | EnemyUnit
            | AnyUnit
            | OwnUnitOrLeader
            | EnemyUnitOrLeader
            | AnyUnitOrLeader
            | OwnAmulet
            | EnemyAmulet
            | AnyAmulet
            | OwnBoard
            | EnemyBoard
            | AnyBoard
            | OwnHand
            | OwnGraveyardCard
    )
}

fn can_select_enemy_followers(k: TargetKind) -> bool {
    use TargetKind::*;
    matches!(k, EnemyUnit | AnyUnit | EnemyUnitOrLeader | AnyUnitOrLeader | EnemyBoard | AnyBoard)
}

pub fn is_random_target(k: TargetKind) -> bool {
    use TargetKind::*;
    matches!(
        k,
        RandomOwnUnit
            | RandomEnemyUnit
            | RandomAnyUnit
            | RandomEnemyUnitOrLeader
            | RandomAnyUnitOrLeader
            | RandomOwnBoard
            | RandomEnemyBoard
            | RandomOwnHand
            | RandomEnemyHand
            | RandomOwnGraveyardCard
    )
}

pub fn is_all_target(k: TargetKind) -> bool {
    use TargetKind::*;
    matches!(
        k,
        AllOwnUnits
            | AllEnemyUnits
            | AllEnemyUnitsAndLeader
            | AllUnits
            | AllOwnBoard
            | AllEnemyBoard
            | AllBoard
            | AllOwnAmulets
            | AllEnemyAmulets
            | AllOwnEmblems
            | AllOwnHand
            | AllEnemyHand
            | AllOwnGraveyardCards
            | AllLeaders
    )
}

pub fn is_choice_target(k: TargetKind) -> bool {
    is_manual_target(k)
}

pub fn is_graveyard_target(k: TargetKind) -> bool {
    use TargetKind::*;
    matches!(k, OwnGraveyardCard | RandomOwnGraveyardCard | AllOwnGraveyardCards)
}

fn effect_unit_only(kind: EffectKind) -> bool {
    use EffectKind::*;
    matches!(
        kind,
        DamageUnit
            | SummonCopy
            | SummonFromHand
            | GrantTurnEndDestroy
            | BuffUnit
            | AddKeyword
            | AddRandomKeywords
            | GrantLastWords
            | GrantEffectDestroyImmunity
            | RemoveKeyword
            | SetStats
            | TransformBoardFromRandomOwnDeck
            | EvolveUnit
            | SuperEvolveUnit
            | AddAttackRestriction
            | RemoveAttackRestriction
            | AddTargetingRestriction
            | RemoveTargetingRestriction
    )
}

pub fn effect_compatible(e: &BoardCard, kind: EffectKind) -> bool {
    if effect_unit_only(kind) {
        let u = match e.as_unit() {
            None => return false,
            Some(u) => u,
        };
        if matches!(kind, EffectKind::EvolveUnit | EffectKind::SuperEvolveUnit) {
            return !u.evolved;
        }
        return true;
    }
    true
}

pub fn filter_graveyard_candidates<'a>(mut c: Vec<&'a GraveyardCard>, op: &Op) -> Vec<&'a GraveyardCard> {
    if op.kind == EffectKind::SummonFromGraveyard {
        c.retain(|g| g.definition.is_follower);
    }
    // RETURN_FROM_GRAVEYARD_TO_HAND: is_graveyard_return_eligible is always True.
    if let Some(t) = &op.graveyard_card_type {
        c.retain(|g| *g.definition.card_type == **t);
    }
    if op.graveyard_follower_only {
        c.retain(|g| g.definition.is_follower);
    }
    if let Some(m) = op.graveyard_cost_max {
        c.retain(|g| g.definition.cost <= m);
    }
    if let Some(m) = op.graveyard_cost_min {
        c.retain(|g| g.definition.cost >= m);
    }
    if let Some(id) = op.card_id {
        c.retain(|g| g.definition.card_id == id);
    }
    c
}

pub fn graveyard_candidates<'a>(op: &Op, controller: i64, players: &'a [PlayerState]) -> Vec<&'a GraveyardCard> {
    filter_graveyard_candidates(players[controller as usize].graveyard.iter().collect(), op)
}

/// Returns (hand_owner, indices into that hand).
pub fn hand_candidates(
    op: &Op,
    controller: i64,
    players: &[PlayerState],
    source_entity_id: Option<i64>,
) -> (i64, Vec<usize>) {
    let owner = if matches!(op.target, TargetKind::RandomEnemyHand | TargetKind::AllEnemyHand) {
        1 - controller
    } else {
        controller
    };
    let hand = &players[owner as usize].hand;
    let unit_only = matches!(
        op.kind,
        EffectKind::AddKeyword
            | EffectKind::GrantLastWords
            | EffectKind::GrantEffectDestroyImmunity
            | EffectKind::SummonFromHand
    );
    let mut idx: Vec<usize> = hand
        .iter()
        .enumerate()
        .filter(|(_, c)| source_entity_id != Some(c.entity_id))
        .filter(|(_, c)| op.hand_filter.as_ref().is_none_or(|f| hand_filter_matches_hand(f, c)))
        .filter(|(_, c)| !unit_only || c.definition.is_follower)
        .map(|(i, _)| i)
        .collect();
    if op.candidate_extreme == Some(CandidateExtreme::LowestCost) && !idx.is_empty() {
        let lowest = idx.iter().map(|&i| hand[i].cost()).min().unwrap();
        idx.retain(|&i| hand[i].cost() == lowest);
    }
    (owner, idx)
}

fn is_unselectable_by_enemy_effects(e: &BoardCard, controller: i64, players: &[PlayerState]) -> bool {
    let protected = match e {
        BoardCard::Unit(u) => u.ambush_active || u.cannot_be_enemy_targeted(),
        // A Crystallize mode has its own text. The follower's Aura
        // (Worshipful Crusader) is not a keyword of that amulet.
        BoardCard::Amulet(a) => {
            a.definition.is_amulet
                && (a.definition.has_ability(AbilityKeyword::EarthSigil)
                    || a.definition.has_ability(AbilityKeyword::Clue)
                    || a.definition.has_ability(AbilityKeyword::Aura))
        }
    };
    if !protected {
        return false;
    }
    for (idx, p) in players.iter().enumerate() {
        if p.board.iter().any(|x| x.entity_id() == e.entity_id()) {
            return idx as i64 != controller;
        }
    }
    false
}

pub fn enemy_has_forced_ability_target(controller: i64, players: &[PlayerState]) -> bool {
    players[(1 - controller) as usize].board.iter().any(|e| e.as_unit().is_some_and(|u| u.forces_enemy_ability_target()))
}

/// `target_candidates`: returns entity ids in candidate order.
fn units(b: &[BoardCard]) -> Vec<&BoardCard> {
    b.iter().filter(|e| e.is_unit()).collect()
}
fn amulets(b: &[BoardCard]) -> Vec<&BoardCard> {
    b.iter().filter(|e| !e.is_unit()).collect()
}
fn all(b: &[BoardCard]) -> Vec<&BoardCard> {
    b.iter().collect()
}
fn cat<'a>(mut a: Vec<&'a BoardCard>, b: Vec<&'a BoardCard>) -> Vec<&'a BoardCard> {
    a.extend(b);
    a
}

pub fn target_candidates(op: &Op, controller: i64, players: &[PlayerState], source_entity_id: Option<i64>) -> Vec<i64> {
    use TargetKind::*;
    let own = &players[controller as usize].board;
    let enemy = &players[(1 - controller) as usize].board;
    let mut cands: Vec<&BoardCard> = match op.target {
        OwnUnit | OwnUnitOrLeader | RandomOwnUnit | AllOwnUnits => units(own),
        EnemyUnit
        | EnemyUnitOrLeader
        | RandomEnemyUnit
        | RandomEnemyUnitOrLeader
        | AllEnemyUnits
        | AllEnemyUnitsAndLeader => units(enemy),
        AnyUnit | AnyUnitOrLeader | RandomAnyUnit | RandomAnyUnitOrLeader | AllUnits => cat(units(own), units(enemy)),
        OwnAmulet | AllOwnAmulets => amulets(own),
        EnemyAmulet | AllEnemyAmulets => amulets(enemy),
        AnyAmulet => cat(amulets(own), amulets(enemy)),
        OwnBoard | RandomOwnBoard | AllOwnBoard => all(own),
        EnemyBoard | RandomEnemyBoard | AllEnemyBoard => all(enemy),
        AnyBoard | AllBoard => cat(all(own), all(enemy)),
        _ => return vec![],
    };
    cands.retain(|e| effect_compatible(e, op.kind));
    if let Some(f) = &op.board_filter {
        cands.retain(|e| board_filter_matches_entity(f, e));
    }
    if op.exclude_source {
        if let Some(s) = source_entity_id {
            cands.retain(|e| e.entity_id() != s);
        }
    }
    if is_manual_target(op.target) {
        cands.retain(|e| !is_unselectable_by_enemy_effects(e, controller, players));
        if can_select_enemy_followers(op.target) && enemy_has_forced_ability_target(controller, players) {
            cands = enemy
                .iter()
                .filter(|e| {
                    e.as_unit().is_some_and(|u| u.forces_enemy_ability_target())
                        && effect_compatible(e, op.kind)
                        && op.board_filter.as_ref().is_none_or(|f| board_filter_matches_entity(f, e))
                        && (!op.exclude_source || source_entity_id.is_none_or(|s| e.entity_id() != s))
                        && !is_unselectable_by_enemy_effects(e, controller, players)
                })
                .collect();
        }
    }
    let cands = apply_candidate_extreme(cands, op.candidate_extreme, op.target_count);
    cands.iter().map(|e| e.entity_id()).collect()
}

/// Keep every candidate tied at the requested extreme; `leftmost` keeps the
/// first `count` candidates in board order.
pub fn apply_candidate_extreme(c: Vec<&BoardCard>, extreme: Option<CandidateExtreme>, count: i64) -> Vec<&BoardCard> {
    let ex = match extreme {
        None => return c,
        Some(e) => e,
    };
    if c.is_empty() {
        return c;
    }
    if ex == CandidateExtreme::Leftmost {
        return c.into_iter().take(count.max(1) as usize).collect();
    }
    let attack = matches!(ex, CandidateExtreme::HighestAttack | CandidateExtreme::LowestAttack);
    let val = |e: &BoardCard| -> Option<i64> { e.as_unit().map(|u| if attack { u.attack } else { u.health }) };
    let comparable: Vec<i64> = c.iter().filter_map(|e| val(e)).collect();
    if comparable.is_empty() {
        return vec![];
    }
    let highest = matches!(ex, CandidateExtreme::HighestAttack | CandidateExtreme::HighestHealth);
    let sel = if highest { *comparable.iter().max().unwrap() } else { *comparable.iter().min().unwrap() };
    c.into_iter().filter(|e| val(e) == Some(sel)).collect()
}

pub fn leader_target_ids(op: &Op, players: &[PlayerState]) -> Vec<i64> {
    if op.target != TargetKind::AllLeaders {
        return vec![];
    }
    let mut idx = vec![0i64, 1];
    if let Some(ex) = op.candidate_extreme {
        let h: Vec<i64> = idx.iter().map(|&i| players[i as usize].health).collect();
        let sel = if ex == CandidateExtreme::HighestHealth { *h.iter().max().unwrap() } else { *h.iter().min().unwrap() };
        idx.retain(|&i| players[i as usize].health == sel);
    }
    idx.iter().map(|&i| -1 - i).collect()
}

pub fn build_choice_options(players: &[PlayerState], ids: &[i64]) -> Vec<ChoiceOption> {
    ids.iter()
        .map(|&id| {
            let def = players.iter().flat_map(|p| p.board.iter()).find(|e| e.entity_id() == id).unwrap().definition();
            ChoiceOption {
                option_id: format!("entity:{id}").into(),
                label: def.name.clone(),
                entity_id: Some(id),
                leader_player_index: None,
            }
        })
        .collect()
}

pub fn leader_choice_options(target: TargetKind, controller: i64, players: Option<&[PlayerState]>) -> Vec<ChoiceOption> {
    use TargetKind::*;
    let mut idx: Vec<i64> = match target {
        OwnUnitOrLeader => vec![controller],
        EnemyUnitOrLeader => vec![1 - controller],
        AnyUnitOrLeader => vec![controller, 1 - controller],
        _ => vec![],
    };
    if let Some(p) = players {
        if matches!(target, EnemyUnitOrLeader | AnyUnitOrLeader) && enemy_has_forced_ability_target(controller, p) {
            idx.clear();
        }
    }
    idx.iter()
        .map(|&pi| ChoiceOption {
            option_id: format!("leader:{pi}").into(),
            label: (if pi == controller { "己方主战者" } else { "对方主战者" }).into(),
            entity_id: None,
            leader_player_index: Some(pi),
        })
        .collect()
}

pub fn has_leader_choice(t: TargetKind) -> bool {
    matches!(t, TargetKind::OwnUnitOrLeader | TargetKind::EnemyUnitOrLeader | TargetKind::AnyUnitOrLeader)
}

pub fn build_graveyard_choice_options(c: &[&GraveyardCard]) -> Vec<ChoiceOption> {
    c.iter()
        .map(|g| ChoiceOption {
            option_id: format!("entity:{}", g.entity_id).into(),
            label: g.definition.name.clone(),
            entity_id: Some(g.entity_id),
            leader_player_index: None,
        })
        .collect()
}

pub fn hand_choice_options(cards: &[&HandCard]) -> Vec<ChoiceOption> {
    cards
        .iter()
        .map(|c| ChoiceOption {
            option_id: format!("hand:{}", c.entity_id).into(),
            label: c.definition.name.clone(),
            entity_id: Some(c.entity_id),
            leader_player_index: None,
        })
        .collect()
}
