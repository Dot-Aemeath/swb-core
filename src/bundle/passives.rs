//! Compile printed passives at bundle load. A card retains the same
//! definition across zones, while a transform replaces it atomically.
use super::*;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Passives {
    pub excluded: RtMask,
    excluded_abilities: u64,
    pub sb_reduction: i64,
    pub attacks_per_turn: i64,
    pub cannot_play: bool,
    pub cannot_attack: bool,
    pub ignores_ward: bool,
    pub forces_target: bool,
    pub banish_on_leave: bool,
    pub destroy_immune: bool,
    pub replacement: Option<(i64, i64)>,
}

impl Passives {
    pub(super) fn compile(id: i64, records: &[CardPassive]) -> Result<Self, String> {
        use PassiveKind::*;
        let mut value = Self { attacks_per_turn: 1, ..Default::default() };
        let mut seen = 0u32;
        const _: () = assert!(PassiveKind::ALL.len() <= u32::BITS as usize);
        for row in records {
            let bit = 1 << row.kind as u32;
            if id != row.card_id {
                return Err(format!("card {id}: {} belongs to {}", row.kind.as_str(), row.card_id));
            }
            if row.kind != NonIntrinsicKeyword && seen & bit != 0 {
                return Err(format!("card {id}: duplicate passive {}", row.kind.as_str()));
            }
            seen |= bit;
            match row.kind {
                NonIntrinsicKeyword => {
                    let name = row.keyword.as_deref().ok_or_else(|| format!("card {id}: missing passive keyword"))?;
                    let keyword =
                        Rt::from_str_opt(name).ok_or_else(|| format!("card {id}: invalid runtime keyword {name}"))?;
                    let ability =
                        AbilityKeyword::from_str_opt(name).ok_or_else(|| format!("card {id}: invalid ability {name}"))?;
                    value.excluded |= keyword.bit();
                    value.excluded_abilities |= ability.bit();
                }
                SpellboostCostReduction => value.sb_reduction = row.amount,
                AttacksPerTurn => value.attacks_per_turn = row.amount,
                CannotBePlayed => value.cannot_play = true,
                CannotAttack => value.cannot_attack = true,
                IgnoresWard => value.ignores_ward = true,
                ForcesEnemyAbilityTarget => value.forces_target = true,
                BanishOnLeave => value.banish_on_leave = true,
                CannotBeDestroyedByEffects => value.destroy_immune = true,
                IncomingDamageReplacement => {
                    let n = row.threshold.ok_or_else(|| format!("card {id}: missing damage replacement threshold"))?;
                    value.replacement = Some((n, row.amount));
                }
            }
        }
        Ok(value)
    }
}

impl CardDef {
    #[inline]
    pub fn intrinsic_rt(&self) -> RtMask {
        self.orig_rt & !self.passive.excluded
    }

    #[inline]
    pub fn has_intrinsic_ability(&self, k: AbilityKeyword) -> bool {
        self.abilities & !self.passive.excluded_abilities & k.bit() != 0
    }
}

impl Bundle {
    /// ID-based compatibility accessors for tools. Hot paths use the
    /// same values on the card definition without another ID lookup.
    fn printed(&self, id: i64) -> Option<&Passives> {
        self.card_index.get(&id).map(|&i| &self.cards[i as usize].passive)
    }
    pub fn spellboost_cost_reduction(&self, card_id: i64) -> i64 {
        self.printed(card_id).map_or(0, |p| p.sb_reduction)
    }
    pub fn attacks_per_turn(&self, card_id: i64) -> i64 {
        self.printed(card_id).map_or(1, |p| p.attacks_per_turn)
    }
    pub fn cannot_be_played(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.cannot_play)
    }
    pub fn cannot_attack(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.cannot_attack)
    }
    pub fn banish_on_leave(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.banish_on_leave)
    }
    pub fn cannot_be_destroyed_by_effects(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.destroy_immune)
    }
    pub fn incoming_damage_replacement(&self, card_id: i64) -> Option<(i64, i64)> {
        self.printed(card_id).and_then(|p| p.replacement)
    }
    pub fn forces_enemy_ability_target(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.forces_target)
    }
    pub fn ignores_ward(&self, card_id: i64) -> bool {
        self.printed(card_id).is_some_and(|p| p.ignores_ward)
    }
    pub fn non_intrinsic_keywords(&self, card_id: i64) -> Vec<Str> {
        let mut v: Vec<_> = self
            .passives_for(card_id)
            .iter()
            .filter(|row| row.kind == PassiveKind::NonIntrinsicKeyword)
            .filter_map(|row| row.keyword.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(kind: PassiveKind) -> CardPassive {
        CardPassive { card_id: 1, kind, amount: 1, threshold: None, keyword: None }
    }
    #[test]
    fn bad_passives_fail_before_any_match() {
        use PassiveKind::*;
        for row in [
            item(IncomingDamageReplacement),
            item(NonIntrinsicKeyword),
            CardPassive { keyword: Some("入场曲".into()), ..item(NonIntrinsicKeyword) },
            CardPassive { card_id: 2, ..item(IgnoresWard) },
        ] {
            assert!(Passives::compile(1, &[row]).unwrap_err().contains("card 1"));
        }
        assert!(Passives::compile(1, &[item(AttacksPerTurn), item(AttacksPerTurn)]).is_err());
        assert!(serde_json::from_str::<CardPassive>(r#"{"card_id":1,"kind":"typo","amount":0}"#).is_err());
    }
}
