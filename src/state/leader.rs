//! Objects in the leader area and their granted abilities.
use super::*;

#[derive(Clone, Debug)]
pub struct EmblemInstance {
    pub emblem_id: Str,
    pub definition: &'static EmblemDefinition,
    pub entity_id: i64,
    pub controller: i64,
    pub created_sequence: i64,
    pub countdown: Option<i64>,
    pub countdown_before: Option<i64>,
    /// dict[int, int] in insertion order.
    pub activation_counts: Vec<(i64, i64)>,
    pub random_choice_history: Vec<(Str, Vec<i64>)>,
    pub once_per_turn_used: Vec<i64>,
}

impl EmblemInstance {
    pub fn is_permanent(&self) -> bool {
        self.countdown.is_none() && self.definition.countdown.is_none()
    }
    pub fn source_card_id(&self) -> i64 {
        self.definition.source_card_id
    }
    /// `activation_counts.get(trigger_index, 0)`.
    pub fn activation_count(&self, trigger_index: usize) -> i64 {
        self.activation_counts.iter().find(|(k, _)| *k == trigger_index as i64).map_or(0, |(_, v)| *v)
    }
    pub fn can_activate(&self, trigger_index: usize) -> bool {
        let tr = &self.definition.triggers[trigger_index];
        if tr.once_per_turn && self.once_per_turn_used.contains(&(trigger_index as i64)) {
            return false;
        }
        if let Some(maxa) = tr.max_activations {
            let cur = self.activation_counts.iter().find(|(k, _)| *k == trigger_index as i64).map_or(0, |(_, v)| *v);
            if cur >= maxa {
                return false;
            }
        }
        true
    }
    pub fn record_activation(&mut self, trigger_index: usize) {
        let ti = trigger_index as i64;
        if let Some(e) = self.activation_counts.iter_mut().find(|(k, _)| *k == ti) {
            e.1 += 1;
        } else {
            self.activation_counts.push((ti, 1));
        }
        if self.definition.triggers[trigger_index].once_per_turn && !self.once_per_turn_used.contains(&ti) {
            self.once_per_turn_used.push(ti);
        }
    }
    pub fn undo_activation(&mut self, trigger_index: usize) {
        let ti = trigger_index as i64;
        if let Some(pos) = self.activation_counts.iter().position(|(k, _)| *k == ti) {
            if self.activation_counts[pos].1 > 1 {
                self.activation_counts[pos].1 -= 1;
            } else {
                self.activation_counts.remove(pos);
            }
        }
        if self.definition.triggers[trigger_index].once_per_turn {
            self.once_per_turn_used.retain(|&x| x != ti);
        }
    }
    pub fn reset_turn_limits(&mut self) {
        self.once_per_turn_used.clear();
    }
}

#[derive(Clone, Debug)]
pub struct FaithGrantedAbility {
    pub ability_id: Str,
    pub trigger: FaithTrigger,
    pub operations: Ops,
    pub granted_sequence: i64,
}

#[derive(Clone, Debug)]
pub struct FaithInstance {
    pub definition: &'static FaithDefinition,
    pub entity_id: i64,
    pub controller: i64,
    pub created_sequence: i64,
    pub value: i64,
    pub granted_abilities: Vec<FaithGrantedAbility>,
    pub next_granted_ability_sequence: i64,
    pub mode_selection_bonus: i64,
}

impl FaithInstance {
    pub fn faith_id(&self) -> &Str {
        &self.definition.faith_id
    }
    pub fn source_card_id(&self) -> i64 {
        self.definition.source_card_id
    }
}
