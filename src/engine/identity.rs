//! Check entity uniqueness and keep derived identity views coherent.
use super::*;

/// Sparse fixture IDs should never size an allocation. Normal matches
/// fit in four words. Higher IDs cost space only when actually present.
#[derive(Default)]
struct SeenSet {
    bits: [u64; 4],
    overflow: std::collections::HashSet<i64>,
}

impl SeenSet {
    fn contains(&self, id: &i64) -> bool {
        if (0..256).contains(id) {
            self.bits[*id as usize / 64] & (1 << (*id % 64)) != 0
        } else {
            self.overflow.contains(id)
        }
    }
    fn push(&mut self, id: i64) {
        if (0..256).contains(&id) {
            self.bits[id as usize / 64] |= 1 << (id % 64);
        } else {
            self.overflow.insert(id);
        }
    }
}

impl Engine {
    /// Cards own their IDs. Validate all zones in debug builds. Imported
    /// positions and scenarios can explicitly request the full validation.
    #[inline]
    pub fn ensure_entity_ids(&mut self) -> RuleResult {
        if self.entity_check_version == self.state_version {
            return Ok(());
        }
        self.ensure_entity_ids_slow()
    }

    #[cold]
    #[inline(never)]
    fn ensure_entity_ids_slow(&mut self) -> RuleResult {
        if cfg!(debug_assertions)
            || self
                .state
                .players
                .iter()
                .any(|p| p.hand.iter().any(|h| h.entity_id <= 0) || p.board.iter().any(|e| e.entity_id() <= 0))
        {
            self.ensure_entity_ids_full()?;
        }
        self.entity_check_version = self.state_version;
        Ok(())
    }

    pub(in crate::engine) fn ensure_entity_ids_full(&mut self) -> RuleResult {
        let mut seen = SeenSet::default();
        let mut fixes = false;
        for pi in 0..self.state.players.len() {
            for m in self.state.players[pi].fusion_materials.iter() {
                if m.entity_id <= 0 {
                    return Err(EngineError::invariant("Fusion material entity_id must be positive"));
                }
                if seen.contains(&m.entity_id) {
                    return Err(EngineError::invariant(format!(
                        "Fusion material {} exists in multiple zones",
                        m.entity_id
                    )));
                }
                seen.push(m.entity_id);
            }
            let n = self.state.players[pi].hand.len();
            for i in 0..n {
                let c = &self.state.players[pi].hand[i];
                if c.entity_id <= 0 || seen.contains(&c.entity_id) {
                    fixes = true;
                    let nid = self.state.allocate_entity_id();
                    self.state.players[pi].hand[i].entity_id = nid;
                }
                seen.push(self.state.players[pi].hand[i].entity_id);
            }
            let nb = self.state.players[pi].board.len();
            for i in 0..nb {
                let id = self.state.players[pi].board[i].entity_id();
                if id <= 0 || seen.contains(&id) {
                    fixes = true;
                    let nid = self.state.allocate_entity_id();
                    match &mut self.state.players[pi].board[i] {
                        BoardCard::Unit(u) => u.entity_id = nid,
                        BoardCard::Amulet(a) => a.entity_id = nid,
                    }
                }
                seen.push(self.state.players[pi].board[i].entity_id());
            }
            let ne = self.state.players[pi].emblems.len();
            for i in 0..ne {
                let id = self.state.players[pi].emblems[i].entity_id;
                if id <= 0 || seen.contains(&id) {
                    fixes = true;
                    let nid = self.state.allocate_entity_id();
                    self.state.players[pi].emblems[i].entity_id = nid;
                }
                seen.push(self.state.players[pi].emblems[i].entity_id);
            }
            let nf = self.state.players[pi].faiths.len();
            for i in 0..nf {
                let id = self.state.players[pi].faiths[i].entity_id;
                if id <= 0 || seen.contains(&id) {
                    fixes = true;
                    let nid = self.state.allocate_entity_id();
                    self.state.players[pi].faiths[i].entity_id = nid;
                }
                seen.push(self.state.players[pi].faiths[i].entity_id);
            }
            for g in self.state.players[pi].graveyard.iter() {
                if g.entity_id <= 0 {
                    return Err(EngineError::invariant("Graveyard entity_id must be positive"));
                }
                if seen.contains(&g.entity_id) {
                    return Err(EngineError::invariant(format!("Entity {} exists in multiple zones", g.entity_id)));
                }
                seen.push(g.entity_id);
            }
        }
        if fixes {
            self.ensure_fixes += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::SeenSet;

    #[test]
    fn sparse_imported_ids_do_not_size_the_bitset() {
        let mut seen = SeenSet::default();
        for id in [1, 63, 64, 255, 256, i64::MAX] {
            assert!(!seen.contains(&id));
            seen.push(id);
            assert!(seen.contains(&id));
        }
        assert_eq!(seen.overflow.len(), 2);
    }
}
