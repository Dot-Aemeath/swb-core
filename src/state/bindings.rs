//! A captured target has one owner, one operation and one snapshot.
//! IDs are derived from the ordered snapshots, so it is impossible to
//! reorder a target without also moving its captured state.
use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct TargetBinding {
    pub key: Str,
    pub operation: OpRef,
    pub snapshots: Vec<BoundTargetSnapshot>,
}

impl TargetBinding {
    pub fn ids(&self) -> impl ExactSizeIterator<Item = i64> + '_ {
        self.snapshots.iter().map(|s| s.entity_id)
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct TargetBindings(Vec<TargetBinding>);

impl TargetBindings {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TargetBinding> {
        self.0.iter()
    }

    pub fn get(&self, key: &str) -> Option<&TargetBinding> {
        self.0.iter().find(|b| b.key.as_str() == key)
    }

    /// Updating a binding preserves insertion order for the search key.
    pub fn bind(&mut self, key: Str, operation: OpRef, snapshots: Vec<BoundTargetSnapshot>) {
        let next = TargetBinding { key, operation, snapshots };
        if let Some(slot) = self.0.iter_mut().find(|b| b.key == next.key) {
            *slot = next;
        } else {
            self.0.push(next);
        }
    }

    /// An empty output binding is local to the operation that produced it.
    pub(crate) fn inherited(&self) -> Self {
        Self(self.0.iter().filter(|b| !b.snapshots.is_empty()).cloned().collect())
    }
}
