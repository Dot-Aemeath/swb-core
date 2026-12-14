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

pub(crate) fn both(st: &GameState, perspective: i64) -> [Entries; 2] {
    let mut out = [Entries::default(), Entries::default()];
    for entry in st.follower_entries.iter() {
        let side = &mut out[usize::from(entry.owner != perspective)];
        match entry.definition.card_id {
            // Five *previous* Test Subjects suffice to buff every later one.
            10931110 => side.subjects = (side.subjects + 1).min(5),
            10844110 => side.drache = side.drache.saturating_add(1),
            id if entry.definition.tribe_id == 14 => {
                if let Some(bit) = ARTIFACTS.iter().position(|&c| c == id) {
                    side.artifacts |= 1 << bit;
                }
            }
            _ => {}
        }
    }
    out
}
