//! A linked summon and terminal random allocation (Crystal Depths).
//! Random buckets are rolled before the summon. The binding exists when the
//! buckets execute. Entry listeners wake only after the frame completes.
use super::*;

impl Engine {
    pub(in crate::engine) fn execute_summon(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let Some(dist) = self.linked_distribution(effect, fid)? else {
            self.summon_and_bind(effect, fid)?;
            return Ok(());
        };
        let counts = self.roll_distribution(&dist, fid)?;
        let at = self.state.event_queue.len();
        self.summon_and_bind(effect, fid)?;
        let entry = self.state.event_queue.split_off(at);
        let frame = self.frm(fid)?;
        frame.deferred_events.extend(entry);
        // Consume the summon here. The scheduler consumes the allocation.
        Self::advance_operation(frame)?;
        self.queue_distribution(&dist, fid, &counts)?;
        Ok(())
    }

    fn linked_distribution(&self, effect: &Op, fid: u64) -> RuleResult<Option<OpRef>> {
        let Some(key) = effect.target_key.as_ref() else { return Ok(None) };
        let f = self.fr(fid)?;
        let next = f.next_index as usize + 1;
        let Some([dist]) = f.operations.get(next..) else { return Ok(None) };
        Ok((dist.kind == EffectKind::RandomDistribute
            && dist.conditions.is_empty()
            && dist
                .random_distribution_operations
                .iter()
                .flat_map(|ops| ops.iter())
                .any(|op| op.target == TargetKind::PreviousTarget && op.target_key.as_ref() == Some(key)))
        .then(|| dist.clone()))
    }
}
