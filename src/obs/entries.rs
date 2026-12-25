//! Public entry totals used by the card pool, independent of the rolling
//! history window. Preserve identities as well as the number of names:
//! whether the next Artifact is new can decide a super-evolution attack.
use crate::state::GameState;

// One representative per distinct name, in fixed bit order. Extend
// explicitly when a new name or a reprint enters the card pool.
pub(crate) const ARTIFACTS: [i64; 11] =
    [90071130, 90071140, 90071150, 90071160, 90072110, 90072120, 90073110, 90073120, 90073130, 90074110, 90074150];

#[derive(Default)]
pub(crate) struct Entries {
    pub artifacts: u16,
    pub subjects: u8,
    pub drache: u8,
}

impl Entries {
    pub fn nibbles(&self) -> [u8; 6] {
        let a = self.artifacts;
        [(a & 15) as u8, ((a >> 4) & 15) as u8, (a >> 8) as u8, self.subjects, self.drache & 15, self.drache >> 4]
    }
}

#[inline]
pub(crate) fn both(st: &GameState, perspective: i64) -> [Entries; 2] {
    if st.entry_cached_len == st.follower_entries.len() {
        let me = usize::from(perspective != 0);
        let op = 1 - me;
        return [
            Entries { artifacts: st.entry_artifacts[me], subjects: st.entry_subjects[me], drache: st.entry_drache[me] },
            Entries { artifacts: st.entry_artifacts[op], subjects: st.entry_subjects[op], drache: st.entry_drache[op] },
        ];
    }
    let mut out = [Entries::default(), Entries::default()];
    for entry in st.follower_entries.iter() {
        let tag = entry.definition.flags.entry_tag;
        if tag == 0 {
            continue;
        }
        let side = &mut out[usize::from(entry.owner != perspective)];
        match tag {
            1..=11 if entry.definition.tribe_id == 14 => side.artifacts |= 1 << (tag - 1),
            12 => side.subjects = (side.subjects + 1).min(5),
            13 => side.drache = side.drache.saturating_add(1),
            _ => {}
        }
    }
    out
}
