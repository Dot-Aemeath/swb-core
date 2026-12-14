//! Reject ambiguous lookups before collecting rows into maps.
//! Rule and mode tables can include standalone scenario definitions.
use super::*;
use std::collections::HashSet;
use std::fmt::Debug;
use std::hash::Hash;

fn unique<K: Hash + Eq + Debug>(table: &str, keys: impl Iterator<Item = K>) -> Result<(), String> {
    let mut seen = HashSet::with_capacity(keys.size_hint().0);
    for key in keys {
        if seen.contains(&key) {
            return Err(format!("{table}: duplicate key {key:?}"));
        }
        seen.insert(key);
    }
    Ok(())
}

fn owner<K: Eq + Debug + ?Sized>(table: &str, index: &K, declared: &K) -> Result<(), String> {
    if index != declared {
        return Err(format!("{table}: index {index:?} points to a record owned by {declared:?}"));
    }
    Ok(())
}

impl RawBundle {
    pub(super) fn validate_keys(&self) -> Result<(), String> {
        if self.cards.len() > u16::MAX as usize + 1 - PUBLIC_CARD_OFFSET as usize {
            return Err("too many cards for public history tokens".into());
        }
        unique("cards", self.cards.iter().map(|c| c.card_id))?;
        for card in &self.cards {
            if card.card_type.as_str() == "随从" && (card.attack.is_none() || card.life.is_none()) {
                return Err(format!("cards: follower {} requires attack and life", card.card_id));
            }
        }
        unique("rules", self.rules.iter().map(|r| (r.card_id, r.trigger)))?;
        unique("countdowns", self.countdowns.iter().map(|x| x.0))?;
        unique("passives", self.passives.iter().map(|x| x.0))?;
        unique("play_modes", self.play_modes.iter().map(|x| x.0))?;
        unique("emblem_defs", self.emblem_defs.iter().map(|x| &x.0))?;
        unique("fusion_defs", self.fusion_defs.iter().map(|x| x.0))?;
        unique("invocation_defs", self.invocation_defs.iter().map(|x| x.0))?;
        unique("activation_defs", self.activation_defs.iter().map(|x| x.0))?;
        unique("faith_defs", self.faith_defs.iter().map(|x| x.0))?;
        unique("union_burst_defs", self.union_burst_defs.iter().map(|x| x.0))?;
        unique("listener_defs", self.listener_defs.iter().map(|x| x.0))?;
        unique("intrinsic_keyword_defs", self.intrinsic_keyword_defs.iter().map(|x| x.0))?;
        for (id, emblem) in &self.emblem_defs {
            owner("emblem_defs", id.as_str(), emblem.emblem_id.as_str())?;
        }
        for (id, fusion) in &self.fusion_defs {
            owner("fusion_defs", id, &fusion.card_id)?;
        }
        for (id, invocation) in &self.invocation_defs {
            owner("invocation_defs", id, &invocation.card_id)?;
        }
        for (id, activation) in &self.activation_defs {
            owner("activation_defs", id, &activation.card_id)?;
        }
        for (id, faith) in &self.faith_defs {
            owner("faith_defs", id, &faith.source_card_id)?;
        }
        for (id, rows) in &self.union_burst_defs {
            for row in rows {
                owner("union_burst_defs", id, &row.card_id)?;
            }
        }
        for (id, rows) in &self.listener_defs {
            for row in rows {
                owner("listener_defs", id, &row.card_id)?;
            }
        }
        Ok(())
    }
}

/// Fail at bundle load rather than letting action generation and execution
/// silently interpret the same mode declaration differently. Some bundles
/// include mode fixtures without a corresponding playable card.
pub(super) fn validate_modes(id: i64, printed: Option<&str>, modes: &[PlayModeDefinition]) -> Result<(), String> {
    for (i, m) in modes.iter().enumerate() {
        let name = m.mode_id.as_str();
        if matches!(name, "" | "normal") || modes[..i].iter().any(|other| other.mode_id == m.mode_id) {
            return Err(format!("card {id} has an ambiguous mode id {name:?}"));
        }
        if m.cost < 0 {
            return Err(format!("card {id}, mode {name} has negative cost"));
        }
        let expected = match m.mode_type {
            PlayModeKind::Accelerate => Some("法术"),
            PlayModeKind::Crystallize => Some("护符"),
            PlayModeKind::Enhance => printed,
        };
        if let (Some(expected), Some(actual)) = (expected, m.resulting_card_type.as_deref()) {
            if !actual.is_empty() && actual != expected {
                return Err(format!("card {id}, mode {name} has resulting type {actual}, expected {expected}"));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn printed_followers_must_have_both_stats_before_installation() {
        let text = include_str!("../../data/bundle.json");
        let mut raw: RawBundle = serde_json::from_str(text).unwrap();
        let slot = raw.cards.iter().position(|c| c.card_type.as_str() == "随从").unwrap();
        let id = raw.cards[slot].card_id;
        for (atk, hp) in [(None, Some(1)), (Some(1), None), (None, None)] {
            raw.cards[slot].attack = atk;
            raw.cards[slot].life = hp;
            let err = raw.validate_keys().unwrap_err();
            assert!(err.contains(&id.to_string()) && err.contains("attack and life"));
        }
        raw.cards[slot].attack = Some(0);
        raw.cards[slot].life = Some(1);
        raw.validate_keys().unwrap();
    }

    #[test]
    fn duplicate_rows_cannot_silently_replace_rules() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
        let mut raw: RawBundle = serde_json::from_str(&text).unwrap();
        raw.validate_keys().unwrap();
        raw.activation_defs[0].1.card_id += 1;
        assert!(raw.validate_keys().unwrap_err().contains("activation_defs"));
        raw.activation_defs[0].1.card_id -= 1;
        let row = &raw.rules[0];
        raw.rules.push(RawRule { card_id: row.card_id, trigger: row.trigger, operations: empty_ops() });
        assert!(raw.validate_keys().unwrap_err().contains("rules: duplicate"));
        raw.cards[1].card_id = raw.cards[0].card_id;
        assert!(raw.validate_keys().unwrap_err().contains("cards: duplicate"));
    }
}
