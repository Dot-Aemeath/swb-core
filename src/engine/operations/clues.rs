//! Clue stack lifecycle and consumption.
use super::*;

impl Engine {
    pub(super) fn is_clue_amulet(e: &BoardCard) -> bool {
        matches!(e, BoardCard::Amulet(a) if a.definition.has_ability(crate::kw::AbilityKeyword::Clue))
    }

    fn clue_amulet_ids(&self, pi: i64) -> Vec<i64> {
        self.p(pi).board.iter().filter(|e| Self::is_clue_amulet(e)).map(|e| e.entity_id()).collect()
    }

    /// `_initialize_clue`: unified entry point delegating to `initialize_earth_sigil`
    /// so direct callers respect deferred frame-boundary merging consistently.
    pub fn initialize_clue(&mut self, eid: i64, pi: i64) -> RuleResult {
        self.initialize_earth_sigil(eid, pi)?;
        Ok(())
    }

    /// Idempotently banish every other allied Clue amulet on `pi`'s board and add
    /// their clue counts onto `eid` (which already holds its initial clue count).
    pub fn merge_clue(&mut self, eid: i64, pi: i64) -> RuleResult {
        if self.board_index(pi, eid).is_none() {
            return Ok(());
        }
        if !matches!(self.try_find_board_entity(eid), Some(e) if Self::is_clue_amulet(e)) {
            return Ok(());
        }
        let existing: Vec<i64> = self.clue_amulet_ids(pi).into_iter().filter(|&x| x != eid).collect();
        if existing.is_empty() {
            return Ok(());
        }
        let mut before = 0;
        for &id in &existing {
            before += self.find_board_entity(Some(id))?.as_amulet().map_or(0, |a| a.clue_count);
        }
        self.find_amulet_mut(eid)?.clue_count += before;
        for x in existing {
            if self.try_find_board_entity(x).is_some() {
                if let Some(a) = self.find_board_entity_mut(x)?.as_amulet_mut() {
                    a.clue_count = 0;
                }
            }
            self.banish_board_entity_with_cause(x, pi, None, Some("clue_merge"))?;
        }
        Ok(())
    }

    pub(super) fn execute_consume_clues(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let f = self.fr(fid)?.clone();
        let cid = match self.clue_amulet_ids(f.controller).first() {
            None => return Ok(()),
            Some(&c) => c,
        };
        let a = self.find_amulet_mut(cid)?;
        if a.clue_count < effect.amount {
            return Ok(());
        }
        a.clue_count -= effect.amount;
        if a.clue_count == 0 {
            a.pending_destroy = true;
        }
        if !effect.earth_rite_operations.is_empty() {
            self.queue_effects_from_frame(&f, effect.earth_rite_operations.clone(), "证据", None)?;
        }
        Ok(())
    }
}
