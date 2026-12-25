//! Route each typed operation to its owner. The exhaustive match is the
//! registry. Add behavior in the domain module, never in this match.
use super::*;
use crate::dict;
use crate::eval::*;
use crate::kw::{AbilityKeyword, Rt};
use crate::val::{ObjRef, Val};

mod clues;
mod copy;
mod cost;
mod creation;
mod deck;
mod destruction;
mod draw;
mod earth;
mod emblems;
mod faith;
mod flow;
mod grants;
mod graveyard;
mod health;
mod history;
mod keywords;
mod movement;
mod protection;
mod random;
mod resources;
mod stats;
mod summon;
mod transform;

impl Engine {
    fn op_with(effect: &OpRef, f: impl FnOnce(&mut Op)) -> OpRef {
        let mut o: Op = (**effect).clone();
        f(&mut o);
        OpRef::new(o)
    }

    pub fn execute_effect(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        use EffectKind as K;
        if target_id.is_some_and(|id| id < -2) {
            return Err(EngineError::invariant("invalid leader target"));
        }
        match effect.kind {
            K::SelectTargets => {}
            K::Draw => self.execute_draw(effect, fid)?,
            K::DrawFiltered => self.execute_draw_filtered(effect, fid)?,
            K::HealLeader => self.execute_heal_leader(effect, fid, target_id)?,
            K::HealUnit | K::HealUnitAndLeader => self.execute_heal_unit(effect, fid, target_id)?,
            K::DamageLeader => self.execute_damage_leader(effect, fid, target_id)?,
            K::DamageUnit => self.execute_damage_unit(effect, fid, target_id)?,
            K::DistributeDamage => self.execute_distribute_damage(effect, fid)?,
            K::RestoreMana => self.execute_restore_mana(effect, fid)?,
            K::RestoreEvolutionPoints | K::RestoreSuperEvolutionPoints => {
                self.execute_restore_evolution_points(effect, fid)?
            }
            K::ChangeMaxMana => self.execute_change_max_mana(effect, fid)?,
            K::SetLeaderMaxHealth | K::ChangeLeaderMaxHealth => self.execute_set_leader_max_health(effect, fid)?,
            K::BuffUnit => self.execute_buff_unit(effect, fid, target_id)?,
            K::BuffHandCard => self.execute_buff_hand_card(effect, fid, target_id)?,
            K::AddUnionBurstGauge => self.execute_add_union_burst_gauge(effect, fid, target_id)?,
            K::Destroy => self.execute_destroy(effect, fid, target_id)?,
            K::Summon => self.execute_summon(effect, fid)?,
            K::SummonCopy => self.execute_summon_copy(effect, fid, target_id)?,
            K::SummonExactCopy => self.execute_summon_exact_copy(effect, fid, target_id)?,
            K::SummonHandCopy => self.execute_summon_hand_copy(effect, fid, target_id)?,
            K::SummonFromHand => self.execute_summon_from_hand(effect, fid, target_id)?,
            K::SummonFromDeck => self.execute_summon_from_deck(effect, fid)?,
            K::SummonDestroyedAmulets => self.execute_summon_destroyed_amulets(effect, fid)?,
            K::Banish => self.execute_banish(target_id, fid)?,
            K::BanishSameName => self.execute_banish_same_name(effect, fid, target_id)?,
            K::DestroySameName => self.execute_destroy_same_name(effect, fid, target_id)?,
            K::BanishHand => self.execute_banish_hand(fid, target_id)?,
            K::SwapStats => self.execute_swap_stats(fid, target_id)?,
            K::SummonEventSourceCopy => self.execute_summon_exact_copy(effect, fid, None)?,
            K::SummonDestroyedFollowers => self.execute_summon_destroyed_followers(effect, fid)?,
            K::CopyDestroyedFollowersToDeck => self.execute_copy_destroyed_followers_to_deck(effect, fid)?,
            K::SummonSourceCard => self.execute_summon_source_card(effect, fid)?,
            K::SpendMana => self.execute_spend_mana(effect, fid)?,
            K::ConsumeClues => self.execute_consume_clues(effect, fid)?,
            K::AddCard => self.execute_add_card(effect, fid)?,
            K::AddCardToDeck => self.execute_add_card_to_deck(effect, fid)?,
            K::CopyToHand => self.execute_copy_to_hand(effect, fid, target_id)?,
            K::CopyLeftmostHandToHand => self.execute_copy_leftmost_hand_to_hand(effect, fid)?,
            K::CopyRandomEnemyDeckToHand => self.execute_copy_random_enemy_deck_to_hand(effect, fid)?,
            K::CopyDestroyedFollowersToHand => self.execute_copy_destroyed_followers_to_hand(effect, fid)?,
            K::RedrawHand => self.execute_redraw_hand(fid)?,
            K::ReturnToHand => self.execute_return_to_hand(target_id, fid)?,
            K::ReturnToDeck => self.return_to_deck(target_id, fid, effect.target == TargetKind::AllOwnHand)?,
            K::ReduceCountdown => self.execute_countdown_change(effect, fid, target_id, -1)?,
            K::IncreaseCountdown => self.execute_countdown_change(effect, fid, target_id, 1)?,
            K::Discard => self.execute_discard(target_id, fid)?,
            K::AddKeyword => self.execute_keyword_change(effect, fid, target_id, true)?,
            K::AddRandomKeywords => self.execute_add_random_keywords(effect, fid, target_id)?,
            K::GrantLastWords => self.execute_grant_last_words(effect, fid, target_id)?,
            K::GrantEffectDestroyImmunity => self.execute_grant_effect_destroy_immunity(fid, target_id)?,
            K::RemoveKeyword => self.execute_keyword_change(effect, fid, target_id, false)?,
            K::RemoveAllAbilities => self.execute_remove_all_abilities(fid, target_id)?,
            K::RemoveLastWords => self.execute_remove_last_words(fid, target_id)?,
            K::GrantAttacksPerTurn => self.execute_grant_attacks_per_turn(effect, fid, target_id)?,
            K::GrantTurnEndDestroy => self.execute_grant_turn_end_destroy(effect, fid, target_id, false)?,
            K::GrantTurnEndBanish => self.execute_grant_turn_end_destroy(effect, fid, target_id, true)?,
            K::GrantTurnEndAbility => self.execute_grant_turn_end_ability(effect, fid, target_id)?,
            K::GrantAttackAbility => self.execute_grant_attack_ability(effect, fid, target_id)?,
            K::GrantIgnoresWard => self.execute_grant_ignores_ward(fid, target_id)?,
            K::AddTribe => self.execute_add_tribe(effect, fid, target_id)?,
            K::AddLeaderBarrier => self.execute_add_leader_barrier(effect, fid)?,
            K::AddLeaderDamageModifier => self.execute_add_leader_damage_modifier(effect, fid)?,
            K::ChangeCost => self.execute_change_cost(effect, fid, target_id)?,
            K::ChangeDeckCost => self.execute_change_deck_cost(effect, fid)?,
            K::BuffDeckCards => self.execute_buff_deck_cards(effect, fid)?,
            K::ReplaceDeck => self.execute_replace_deck(effect, fid)?,
            K::BanishDeckDuplicates => self.execute_banish_deck_duplicates(fid)?,
            K::BanishDeckFiltered => self.execute_banish_deck_filtered(effect, fid)?,
            K::SetEmptyDeckOutcome => self.execute_set_empty_deck_outcome(effect, fid)?,
            K::Transform => self.execute_transform(effect, fid, target_id)?,
            K::TransformBoardFromRandomOwnDeck => {
                self.execute_transform_board_from_random_own_deck(effect, fid, target_id)?
            }
            K::TransformDeckCards => self.execute_transform_deck_cards(effect, fid)?,
            K::TransformHandFromRandomEnemyDeck => {
                self.execute_transform_hand_from_random_enemy_deck(effect, fid, target_id)?
            }
            K::SetStats => self.execute_set_stats(effect, fid, target_id)?,
            K::EvolveUnit => self.execute_evolve_unit_op(fid, target_id, false)?,
            K::SuperEvolveUnit => self.execute_evolve_unit_op(fid, target_id, true)?,
            K::AddAttackRestriction => self.execute_attack_restriction(effect, fid, target_id, true)?,
            K::RemoveAttackRestriction => self.execute_attack_restriction(effect, fid, target_id, false)?,
            K::AddTargetingRestriction => self.execute_targeting_restriction(effect, fid, target_id, true)?,
            K::RemoveTargetingRestriction => self.execute_targeting_restriction(effect, fid, target_id, false)?,
            K::SpellboostHand => self.execute_spellboost_hand(effect, fid, target_id)?,
            K::AddCombo => self.execute_add_combo(effect, fid)?,
            K::AddShadows => self.execute_add_shadows(effect, fid)?,
            K::AddEarthSigils => self.execute_add_earth_sigils(effect, fid)?,
            K::EarthRite => self.execute_earth_rite(effect, fid)?,
            K::ConsumeFaith => self.execute_consume_faith(effect, fid)?,
            K::GrantFaithAbility => self.execute_grant_faith_ability(effect, fid)?,
            K::GrantFaithModeSelectionBonus => self.execute_grant_faith_mode_selection_bonus(effect, fid)?,
            K::RandomChoice => self.execute_random_choice(effect, fid)?,
            K::RandomDistribute => self.execute_random_distribute(effect, fid)?,
            K::Necromancy => self.execute_necromancy(effect, fid, target_id)?,
            K::Reanimate => self.execute_reanimate(effect, fid, target_id)?,
            K::SummonFromGraveyard => self.execute_summon_from_graveyard(effect, fid, target_id)?,
            K::ReturnFromGraveyardToHand => self.execute_return_from_graveyard_to_hand(effect, fid, target_id)?,
            K::BanishFromGraveyard => self.execute_banish_from_graveyard(effect, fid, target_id)?,
            K::GainEmblem | K::AddEmblem => self.execute_gain_emblem(effect, fid)?,
            K::RemoveEmblem => self.execute_remove_emblem(effect, fid)?,
            K::RemoveAllEmblems => self.execute_remove_all_emblems(fid, target_id)?,
            K::Conditional => self.execute_conditional(effect, fid)?,
            K::ChooseOne => self.execute_choose_one(effect, fid)?,
            K::Optional => self.execute_optional(effect, fid)?,
            K::TargetExists => self.execute_target_exists(effect, fid)?,
            K::Repeat => self.execute_repeat(effect, fid)?,
            K::ReplaySourceFanfare => self.execute_replay_source_fanfare(fid, target_id)?,
        }
        Ok(())
    }
}
