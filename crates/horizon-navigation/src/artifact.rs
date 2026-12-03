//! The dense per-section artifact: one path-type byte per cell, a clearance byte per cell, and a one-bit occupancy plane.
//!
//! A 16x16x16 section has 4,096 cells. Types cost 4 KiB, clearance 4 KiB and the occupancy plane 512 bytes, with
//! lookups and updates that cost the same wherever a cell is. The engine builds one for a profile from the same
//! classification the vanilla evaluator uses, so a planner reading the artifact and the local evaluator cannot disagree
//! about a wall. This module is plain data: it knows nothing of blocks, only of kind numbers and which of them a body
//! may occupy.

/// Cells in one section.
pub const CELLS: usize = 4096;
/// Blocks per section edge.
pub const EDGE: usize = 16;

/// Index of the cell at section-local `x`, `y`, `z` (each 0..16): `y` major, then `z`, then `x`.
pub const fn index(x: usize, y: usize, z: usize) -> usize {
    (y << 8) | (z << 4) | x
}

/// The data of one section for one profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionArtifact {
    types: Box<[u8; CELLS]>,
    clearance: Box<[u8; CELLS]>,
    /// Bit `i` set: a body cannot occupy cell `i` (its kind is not passable).
    blocked: Box<[u64; CELLS / 64]>,
}

impl SectionArtifact {
    /// Builds an artifact from one kind byte per cell (see [`index`]) and the table of kinds a body may occupy:
    /// `passable[kind]` is true for a passable kind, and a kind past the table's end is blocked.
    ///
    /// The clearance of a cell is the number of consecutive passable cells from it upwards inside this section, 0 for
    /// a blocked cell. A column that is passable to the section's top reports a clearance that stops at the edge:
    /// `clearance_is_open_topped` says so, and a body taller than the value then has to ask the section above.
    pub fn build(types: Box<[u8; CELLS]>, passable: &[bool]) -> Self {
        let ok = |kind: u8| passable.get(usize::from(kind)).copied().unwrap_or(false);
        let mut clearance = Box::new([0u8; CELLS]);
        let mut blocked = Box::new([0u64; CELLS / 64]);
        for z in 0..EDGE {
            for x in 0..EDGE {
                let mut run = 0u8;
                for y in (0..EDGE).rev() {
                    let i = index(x, y, z);
                    if ok(types[i]) {
                        run += 1;
                    } else {
                        run = 0;
                        blocked[i / 64] |= 1 << (i % 64);
                    }
                    clearance[i] = run;
                }
            }
        }
        Self {
            types,
            clearance,
            blocked,
        }
    }

    /// The kind byte of a cell. Panics when a coordinate is 16 or more.
    pub fn kind(&self, x: usize, y: usize, z: usize) -> u8 {
        self.types[checked(x, y, z)]
    }

    /// Consecutive passable cells from this one upwards, to the section's top.
    pub fn clearance(&self, x: usize, y: usize, z: usize) -> u8 {
        self.clearance[checked(x, y, z)]
    }

    /// True when a body cannot occupy the cell.
    pub fn is_blocked(&self, x: usize, y: usize, z: usize) -> bool {
        let i = checked(x, y, z);
        self.blocked[i / 64] >> (i % 64) & 1 == 1
    }

    /// True when the cell's clearance reaches the section's top, so it may be higher than reported.
    pub fn clearance_is_open_topped(&self, x: usize, y: usize, z: usize) -> bool {
        usize::from(self.clearance(x, y, z)) == EDGE - y
    }

    /// Cells a body cannot occupy.
    pub fn blocked_count(&self) -> u32 {
        self.blocked.iter().map(|w| w.count_ones()).sum()
    }

    /// Heap bytes this artifact holds, for the cache's byte budget.
    pub const fn bytes() -> usize {
        CELLS + CELLS + CELLS / 8
    }
}

fn checked(x: usize, y: usize, z: usize) -> usize {
    assert!(
        x < EDGE && y < EDGE && z < EDGE,
        "section cell out of range"
    );
    index(x, y, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: u8 = 0;
    const WALL: u8 = 1;
    const TABLE: [bool; 2] = [true, false];

    fn cells(f: impl Fn(usize, usize, usize) -> u8) -> Box<[u8; CELLS]> {
        let mut t = Box::new([0u8; CELLS]);
        for y in 0..EDGE {
            for z in 0..EDGE {
                for x in 0..EDGE {
                    t[index(x, y, z)] = f(x, y, z);
                }
            }
        }
        t
    }

    #[test]
    fn clearance_counts_open_cells_up_to_the_next_block() {
        // A ceiling at y = 5 over (3, 3).
        let a = SectionArtifact::build(
            cells(|x, y, z| if (x, y, z) == (3, 5, 3) { WALL } else { OPEN }),
            &TABLE,
        );
        assert_eq!(a.clearance(3, 4, 3), 1);
        assert_eq!(a.clearance(3, 0, 3), 5);
        assert_eq!(a.clearance(3, 5, 3), 0, "a blocked cell has none");
        assert_eq!(a.clearance(3, 6, 3), 10);
        assert!(a.is_blocked(3, 5, 3) && !a.is_blocked(3, 4, 3));
        assert_eq!(a.blocked_count(), 1);
    }

    #[test]
    fn an_open_column_reports_its_open_top() {
        let a = SectionArtifact::build(cells(|_, _, _| OPEN), &TABLE);
        assert_eq!(a.clearance(0, 0, 0), 16);
        assert!(a.clearance_is_open_topped(0, 0, 0));
        assert!(a.clearance_is_open_topped(7, 15, 7));
        let b = SectionArtifact::build(
            cells(|x, y, z| if (x, y, z) == (1, 9, 1) { WALL } else { OPEN }),
            &TABLE,
        );
        assert!(
            !b.clearance_is_open_topped(1, 0, 1),
            "a ceiling inside the section closes it"
        );
        assert!(b.clearance_is_open_topped(1, 10, 1));
    }

    #[test]
    fn an_unknown_kind_is_blocked_and_the_kinds_are_kept() {
        let a = SectionArtifact::build(cells(|x, _, _| if x == 2 { 200 } else { OPEN }), &TABLE);
        assert!(a.is_blocked(2, 4, 4));
        assert_eq!(a.kind(2, 4, 4), 200);
        assert_eq!(a.kind(3, 4, 4), OPEN);
    }

    #[test]
    #[should_panic(expected = "out of range")]
    fn a_cell_outside_the_section_panics() {
        let a = SectionArtifact::build(cells(|_, _, _| OPEN), &TABLE);
        let _ = a.kind(16, 0, 0);
    }

    #[test]
    fn the_byte_budget_matches_the_documented_layout() {
        assert_eq!(SectionArtifact::bytes(), 4096 + 4096 + 512);
    }
}
