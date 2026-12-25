//! Follower statistics, keywords, attack permissions and expiry.
use super::*;

pub const TIMING_OWNER: u8 = 1;
pub const TIMING_OPPONENT: u8 = 2;
pub fn timing_bit(t: TurnEndDestroyTiming) -> u8 {
    match t {
        TurnEndDestroyTiming::OwnerTurn => TIMING_OWNER,
        TurnEndDestroyTiming::OpponentTurn => TIMING_OPPONENT,
        TurnEndDestroyTiming::AnyTurn => TIMING_OWNER | TIMING_OPPONENT,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// Python object identity (not part of the fingerprint).
    pub oid: u64,
    pub definition: Card,
    pub entity_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub attack: i64,
    pub health: i64,
    pub max_health: i64,
    pub base_attack: i64,
    pub base_health: i64,
    pub can_attack: bool,
    pub attacks_remaining: i64,
    pub evolved: bool,
    pub super_evolved: bool,
    pub super_evolved_turn: Option<i64>,
    pub rush_only: bool,
    pub barrier_charges: i64,
    pub ambush_active: bool,
    pub summoned_this_turn: bool,
    pub permanent_keywords: RtMask,
    pub temporary_keywords: Vec<KeywordModifier>,
    pub removed_keywords: RtMask,
    pub restore_removed_keywords: RtMask,
    pub temporary_keyword_removals: Vec<KeywordRemovalModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub attack_capacity_modifiers: Vec<AttackCapacityModifier>,
    pub attack_restrictions: Vec<AttackRestrictionModifier>,
    pub targeting_restrictions: Vec<TargetingRestrictionModifier>,
    pub printed_abilities_removed: bool,
    pub last_words_removed: bool,
    pub turn_end_destroy_timings: u8,
    pub turn_end_banish_timings: u8,
    pub granted_turn_end_abilities: Vec<GrantedTurnEndAbility>,
    pub granted_attack_abilities: Vec<Ops>,
    pub granted_last_words: Vec<Ops>,
    pub random_choice_history: Vec<(Str, Vec<i64>)>,
    pub effect_destroy_immunity: bool,
    pub ignores_ward: bool,
    pub extra_tribes: u32,
    /// Entered play through Reanimate. Unlike the origin, which follows a
    /// returned card, this belongs to the object on the board.
    pub reanimated: bool,
}

impl Unit {
    pub fn with_oid(mut self, oid: u64) -> Self {
        self.oid = oid;
        self
    }
    pub fn summon(card: Card, entity_id: i64, origin: CardOrigin, source_origin: Option<CardOrigin>) -> Unit {
        // Compatibility for the infallible engine path with a validated follower.
        Self::try_summon(card, entity_id, origin, source_origin).expect("validated follower")
    }

    pub fn try_summon(
        card: Card,
        entity_id: i64,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) -> Result<Unit, String> {
        let (a, l) = match (card.attack, card.life) {
            (Some(a), Some(l)) if card.is_follower => (a, l),
            _ => return Err(format!("card {} is not a playable follower", card.card_id)),
        };
        let kw = card.orig_rt;
        let has = |r: Rt| kw & r.bit() != 0;
        Ok(Unit {
            oid: 0,
            definition: card,
            entity_id,
            origin,
            source_origin,
            fused_material_ids: vec![],
            attack: a,
            health: l,
            max_health: l,
            base_attack: a,
            base_health: l,
            can_attack: has(Rt::Storm) || has(Rt::Rush),
            attacks_remaining: 1,
            evolved: false,
            super_evolved: false,
            super_evolved_turn: None,
            rush_only: has(Rt::Rush) && !has(Rt::Storm),
            barrier_charges: if has(Rt::Barrier) { 1 } else { 0 },
            ambush_active: has(Rt::Ambush),
            summoned_this_turn: true,
            permanent_keywords: 0,
            temporary_keywords: vec![],
            removed_keywords: 0,
            restore_removed_keywords: 0,
            temporary_keyword_removals: vec![],
            stat_modifiers: vec![],
            attack_capacity_modifiers: vec![],
            attack_restrictions: vec![],
            targeting_restrictions: vec![],
            printed_abilities_removed: false,
            last_words_removed: false,
            turn_end_destroy_timings: 0,
            turn_end_banish_timings: 0,
            granted_turn_end_abilities: vec![],
            granted_attack_abilities: vec![],
            granted_last_words: vec![],
            random_choice_history: vec![],
            effect_destroy_immunity: false,
            ignores_ward: false,
            extra_tribes: 0,
            reanimated: false,
        })
    }

    fn temp_mask(&self) -> RtMask {
        self.temporary_keywords.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    fn temp_removed_mask(&self) -> RtMask {
        self.temporary_keyword_removals.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    pub fn effective_rt(&self) -> RtMask {
        let orig = if self.printed_abilities_removed { 0 } else { self.definition.orig_rt };
        (orig | self.permanent_keywords | self.temp_mask()) & !self.removed_keywords & !self.temp_removed_mask()
    }
    #[inline]
    pub fn has_rt(&self, k: Rt) -> bool {
        self.effective_rt() & k.bit() != 0
    }
    pub fn has_keyword(&self, keyword: &str) -> bool {
        let n = normalize_name(keyword);
        match Rt::from_str_opt(n) {
            Some(rt) => self.has_rt(rt),
            None => !self.printed_abilities_removed && self.definition.orig_kw.binary_search(&n).is_ok(),
        }
    }
    pub fn effective_keywords(&self) -> Vec<&'static str> {
        let rt = self.effective_rt();
        let mut v: Vec<&'static str> = if self.printed_abilities_removed {
            vec![]
        } else {
            self.definition.orig_kw.iter().copied().filter(|k| Rt::from_str_opt(k).is_none()).collect()
        };
        for k in Rt::ALL {
            if rt & k.bit() != 0 {
                v.push(k.as_str());
            }
        }
        v.sort();
        v
    }

    pub fn attacks_per_turn(&self) -> i64 {
        self.attack_capacity_modifiers.iter().map(|m| m.attacks_per_turn).max().unwrap_or(1)
    }

    pub fn remove_all_abilities(&mut self) {
        let old = self.attacks_per_turn();
        self.printed_abilities_removed = true;
        self.permanent_keywords = 0;
        self.temporary_keywords.clear();
        self.removed_keywords = 0;
        self.temporary_keyword_removals.clear();
        self.attack_restrictions.clear();
        self.targeting_restrictions.clear();
        self.attack_capacity_modifiers.clear();
        self.turn_end_destroy_timings = 0;
        self.turn_end_banish_timings = 0;
        self.granted_turn_end_abilities.clear();
        self.granted_attack_abilities.clear();
        self.granted_last_words.clear();
        self.random_choice_history.clear();
        self.effect_destroy_immunity = false;
        self.ignores_ward = false;
        self.adjust_attack_capacity(old);
        self.synchronize_keyword_state();
    }

    pub fn grant_attacks_per_turn(&mut self, attacks_per_turn: i64, lifetime: ModifierLifetime) {
        assert!(attacks_per_turn >= 1, "attacks_per_turn must be positive");
        let old = self.attacks_per_turn();
        if !self.attack_capacity_modifiers.iter().any(|m| m.attacks_per_turn >= attacks_per_turn && m.lifetime == lifetime)
        {
            self.attack_capacity_modifiers.push(AttackCapacityModifier { attacks_per_turn, lifetime });
        }
        self.adjust_attack_capacity(old);
    }

    pub fn expire_attack_capacity(&mut self, duration: ModifierDuration, player_index: i64) {
        self.expire_attack_capacity_in(&[duration], player_index);
    }

    pub(crate) fn expire_attack_capacity_in(&mut self, durs: &[ModifierDuration], player_index: i64) {
        if self.attack_capacity_modifiers.is_empty() {
            return;
        }
        let old = self.attacks_per_turn();
        let before = self.attack_capacity_modifiers.len();
        self.attack_capacity_modifiers.retain(|m| !m.lifetime.expires_in(durs, player_index));
        if self.attack_capacity_modifiers.len() != before {
            self.adjust_attack_capacity(old);
        }
    }

    pub fn consume_attack(&mut self) {
        assert!(self.attacks_remaining > 0, "cannot consume attack with no attacks remaining");
        self.attacks_remaining -= 1;
        self.can_attack = self.attacks_remaining > 0;
    }

    pub fn adjust_attack_capacity(&mut self, old_capacity: i64) {
        let used = (old_capacity - self.attacks_remaining).max(0);
        let was_exhausted = self.attacks_remaining == 0;
        self.attacks_remaining = (self.attacks_per_turn() - used).max(0);
        if self.attacks_remaining == 0 {
            self.can_attack = false;
        } else if was_exhausted
            && (!self.summoned_this_turn || self.evolved || self.has_rt(Rt::Storm) || self.has_rt(Rt::Rush))
        {
            self.can_attack = true;
            if self.summoned_this_turn {
                self.rush_only = !self.has_rt(Rt::Storm);
            }
        }
    }

    pub fn add_keyword(&mut self, canonical: Rt, lifetime: ModifierLifetime) {
        if lifetime == ModifierLifetime::PERMANENT {
            self.restore_removed_keywords &= !canonical.bit();
        } else if self.removed_keywords & canonical.bit() != 0 {
            self.restore_removed_keywords |= canonical.bit();
        }
        self.removed_keywords &= !canonical.bit();
        self.temporary_keyword_removals.retain(|m| m.keyword != canonical);
        if lifetime == ModifierLifetime::PERMANENT {
            self.permanent_keywords |= canonical.bit();
        } else {
            self.temporary_keywords.push(KeywordModifier { keyword: canonical, lifetime });
        }
        match canonical {
            Rt::Barrier => self.barrier_charges += 1,
            Rt::Ambush => self.ambush_active = true,
            Rt::Storm => {
                // Attack permission and the number of attacks left are
                // independent, including a grant after the last attack.
                self.can_attack = self.attacks_remaining > 0;
                self.rush_only = false;
            }
            Rt::Rush if self.attacks_remaining == 0 => {
                self.rush_only = self.summoned_this_turn && !self.has_rt(Rt::Storm);
            }
            Rt::Rush if self.attacks_remaining > 0 => {
                // Rush only lifts summoning sickness for follower attacks; a unit that could
                // already attack the leader (e.g. on board since an earlier turn) keeps it.
                let could_attack_leader = self.can_attack && !self.rush_only;
                self.can_attack = true;
                self.rush_only = !could_attack_leader && !self.has_rt(Rt::Storm);
            }
            _ => {}
        }
    }

    pub fn remove_keyword(&mut self, canonical: Rt, lifetime: ModifierLifetime) {
        if lifetime == ModifierLifetime::PERMANENT {
            self.permanent_keywords &= !canonical.bit();
            self.temporary_keywords.retain(|m| m.keyword != canonical);
            self.removed_keywords |= canonical.bit();
        } else {
            let rb = canonical == Rt::Barrier && self.barrier_charges > 0;
            let ra = canonical == Rt::Ambush && self.ambush_active;
            self.temporary_keyword_removals.push(KeywordRemovalModifier {
                keyword: canonical,
                lifetime,
                restore_barrier_charge: rb,
                restore_ambush: ra,
            });
        }
        self.synchronize_keyword_state();
    }

    pub fn expire_keywords(&mut self, duration: ModifierDuration, player_index: i64) {
        self.expire_keywords_in(&[duration], player_index);
    }

    pub(crate) fn expire_keywords_in(&mut self, durs: &[ModifierDuration], player_index: i64) {
        let mut expired_barriers = 0;
        let mut changed = false;
        if !self.temporary_keywords.is_empty() {
            let before = self.temporary_keywords.len();
            self.temporary_keywords.retain(|m| {
                let due = m.lifetime.expires_in(durs, player_index);
                expired_barriers += i64::from(due && m.keyword == Rt::Barrier);
                !due
            });
            changed |= self.temporary_keywords.len() != before;
        }
        if expired_barriers > 0 {
            self.barrier_charges = (self.barrier_charges - expired_barriers).max(0);
        }
        let (mut restore_barrier, mut restore_ambush) = (false, false);
        if !self.temporary_keyword_removals.is_empty() {
            let before = self.temporary_keyword_removals.len();
            self.temporary_keyword_removals.retain(|m| {
                if !m.lifetime.expires_in(durs, player_index) {
                    return true;
                }
                restore_barrier |= m.restore_barrier_charge;
                restore_ambush |= m.restore_ambush;
                false
            });
            changed |= self.temporary_keyword_removals.len() != before;
        }
        if self.restore_removed_keywords != 0 {
            let lapsed = self.restore_removed_keywords & !self.permanent_keywords & !self.temp_mask();
            if lapsed != 0 {
                self.removed_keywords |= lapsed;
                self.restore_removed_keywords &= !lapsed;
                changed = true;
            }
        }
        self.synchronize_keyword_state();
        if changed {
            if self.has_rt(Rt::Barrier) && restore_barrier {
                self.barrier_charges += 1;
            }
            if self.has_rt(Rt::Ambush) && restore_ambush {
                self.ambush_active = true;
            }
        }
    }

    pub fn synchronize_keyword_state(&mut self) {
        if !self.has_rt(Rt::Barrier) {
            self.barrier_charges = 0;
        }
        if !self.has_rt(Rt::Ambush) {
            self.ambush_active = false;
        }
        if self.summoned_this_turn {
            if self.has_rt(Rt::Storm) {
                self.can_attack = self.attacks_remaining > 0;
                self.rush_only = false;
            } else if self.has_rt(Rt::Rush) || self.evolved || self.super_evolved {
                self.can_attack = self.attacks_remaining > 0;
                self.rush_only = true;
            } else {
                self.can_attack = false;
                self.rush_only = false;
            }
        }
    }

    /// A permanent grant of the same keyword makes its timed grant redundant
    /// in the board view. Search must use the same normalization as live export.
    pub fn visible_temporary_keywords(&self) -> impl Iterator<Item = &KeywordModifier> + Clone {
        self.temporary_keywords.iter().filter(|m| self.permanent_keywords & m.keyword.bit() == 0)
    }

    pub fn recompute_max(&mut self) {
        self.max_health = self.base_health + self.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>();
        if self.max_health < 1 {
            self.max_health = 1;
        }
    }
    fn modified_attack(&self) -> i64 {
        self.base_attack + self.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>()
    }
    pub fn recompute_attack(&mut self) {
        self.attack = self.modified_attack().max(0);
    }
    /// Visible reductions that a subsequent buff must overcome before
    /// dealing damage. The displayed attack itself is always nonnegative.
    pub fn attack_deficit(&self) -> i64 {
        if self.attack > 0 || self.stat_modifiers.is_empty() {
            return 0;
        }
        self.modified_attack().min(0).saturating_neg()
    }

    pub fn set_stats(&mut self, attack: Option<i64>, health: Option<i64>) {
        if attack.is_none() && health.is_none() {
            return;
        }
        let mut remaining = Vec::with_capacity(self.stat_modifiers.len());
        for m in &self.stat_modifiers {
            let mut adj = m.clone();
            if attack.is_some() {
                adj.attack_delta = 0;
            }
            if health.is_some() {
                adj.health_delta = 0;
            }
            if adj.attack_delta != 0 || adj.health_delta != 0 {
                remaining.push(adj);
            }
        }
        self.stat_modifiers = remaining;
        if let Some(a) = attack {
            self.base_attack = a.max(0);
        }
        if let Some(h) = health {
            self.base_health = h.max(1);
        }
        self.recompute_attack();
        self.recompute_max();
        if health.is_some() {
            self.health = self.max_health;
        }
    }

    pub fn add_stat_modifier(&mut self, m: StatModifier) {
        self.health += m.health_delta;
        self.stat_modifiers.push(m);
        self.recompute_attack();
        self.recompute_max();
    }

    pub fn expire_stat_modifiers(&mut self, duration: ModifierDuration, player_index: i64) {
        self.expire_stat_modifiers_in(&[duration], player_index);
    }

    pub(crate) fn expire_stat_modifiers_in(&mut self, durs: &[ModifierDuration], player_index: i64) {
        if self.stat_modifiers.is_empty() {
            return;
        }
        let mut removed = false;
        let mut health_delta_removed = 0i64;
        self.stat_modifiers.retain(|m| {
            if m.lifetime.expires_in(durs, player_index) {
                health_delta_removed += m.health_delta;
                removed = true;
                false
            } else {
                true
            }
        });
        if removed {
            self.health -= health_delta_removed;
            self.recompute_attack();
            self.recompute_max();
            if self.health > self.max_health {
                self.health = self.max_health;
            }
        }
    }

    pub fn has_guard(&self) -> bool {
        self.has_rt(Rt::Ward)
    }
    pub fn has_intimidate(&self) -> bool {
        self.has_rt(Rt::Intimidate)
    }
    pub fn has_aura(&self) -> bool {
        self.has_rt(Rt::Aura)
    }
    /// Undead tribe (亡者, tribe_id = 6) granted by Reanimate in addition to printed tribe,
    /// plus any extra tribes granted at runtime (e.g. Snowman / 雪人 = 22).
    #[inline]
    pub fn has_tribe_id(&self, tribe_id: i64) -> bool {
        self.definition.tribe_id == tribe_id
            || (self.reanimated && self.origin == CardOrigin::Reanimated && tribe_id == 6)
            || ((1..32).contains(&tribe_id) && (self.extra_tribes & (1u32 << tribe_id)) != 0)
    }
    #[inline]
    pub fn has_tribe_name(&self, tribe_name: &str) -> bool {
        if &*self.definition.tribe_name == tribe_name
            || (self.reanimated && self.origin == CardOrigin::Reanimated && tribe_name == "亡者")
        {
            return true;
        }
        if self.extra_tribes == 0 {
            return false;
        }
        let id = match tribe_name {
            "雷维翁" => 4,
            "妖精" => 5,
            "亡者" => 6,
            "土之印" => 8,
            "创造物" => 14,
            "人偶" => 15,
            "海洋" => 17,
            "财宝" => 18,
            "雪人" => 22,
            _ => return false,
        };
        (self.extra_tribes & (1u32 << id)) != 0
    }
    #[inline]
    pub fn blocked_by_overflow(&self, owner_max_mana: i64) -> bool {
        owner_max_mana < 7
            && self.attack_restrictions.iter().any(|r| r.restriction == AttackRestriction::CannotAttackUnlessOverflow)
    }
    pub fn can_attack_leader(&self) -> bool {
        if self
            .attack_restrictions
            .iter()
            .any(|r| matches!(r.restriction, AttackRestriction::CannotAttack | AttackRestriction::CannotAttackLeader))
        {
            return false;
        }
        self.can_attack && !self.rush_only
    }
    #[inline]
    pub fn can_attack_leader_with_mana(&self, owner_max_mana: i64) -> bool {
        !self.blocked_by_overflow(owner_max_mana) && self.can_attack_leader()
    }
    pub fn can_attack_units(&self) -> bool {
        if !self.can_attack {
            return false;
        }
        !self
            .attack_restrictions
            .iter()
            .any(|r| matches!(r.restriction, AttackRestriction::CannotAttack | AttackRestriction::CannotAttackUnits))
    }
    #[inline]
    pub fn can_attack_units_with_mana(&self, owner_max_mana: i64) -> bool {
        !self.blocked_by_overflow(owner_max_mana) && self.can_attack_units()
    }
    pub fn cannot_be_enemy_targeted(&self) -> bool {
        self.has_aura()
            || self
                .targeting_restrictions
                .iter()
                .any(|r| r.restriction == TargetingRestriction::CannotBeTargetedByEnemyEffects)
    }
    pub fn forces_enemy_ability_target(&self) -> bool {
        self.targeting_restrictions.iter().any(|r| r.restriction == TargetingRestriction::ForcesEnemyAbilityTarget)
    }
    pub fn add_attack_restriction(&mut self, r: AttackRestriction, lifetime: ModifierLifetime) {
        self.attack_restrictions.push(AttackRestrictionModifier { restriction: r, lifetime });
    }
    pub fn remove_attack_restriction(&mut self, r: AttackRestriction) {
        self.attack_restrictions.retain(|x| x.restriction != r);
    }
    pub fn expire_attack_restrictions(&mut self, duration: ModifierDuration, player_index: i64) {
        self.attack_restrictions.retain(|r| !(r.lifetime.expires_at(duration, player_index)));
    }
    pub fn add_targeting_restriction(&mut self, r: TargetingRestriction, lifetime: ModifierLifetime) {
        self.targeting_restrictions.push(TargetingRestrictionModifier { restriction: r, lifetime });
    }
    pub fn remove_targeting_restriction(&mut self, r: TargetingRestriction) {
        self.targeting_restrictions.retain(|x| x.restriction != r);
    }
    pub fn expire_targeting_restrictions(&mut self, duration: ModifierDuration, player_index: i64) {
        self.targeting_restrictions.retain(|r| !(r.lifetime.expires_at(duration, player_index)));
    }
}
