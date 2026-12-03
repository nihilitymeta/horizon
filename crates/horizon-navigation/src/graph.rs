//! The section portal graph: connected standable regions inside a section, and the portals where they meet a neighbour.
//!
//! [`SectionGraph::build`] reads one [`SectionArtifact`] and labels its standable cells with a component number, where two
//! cells are in one component when a body can walk from one to the other without leaving the section: neighbours on the
//! four horizontal sides whose floors differ by at most `max_step` blocks and that both have headroom. A section is a
//! storage unit, not one node: a cave, a bridge and a shaft in one section are several components, and one component may
//! reach the section's edge at many cells. [`link`] then joins the components of two neighbouring sections along their
//! shared face.
//!
//! The graph is a conservative skeleton. It never connects what the vanilla evaluator would refuse across a face, but it
//! may split what the evaluator would join (diagonals, jumps), and it treats a column whose clearance runs out at the
//! section's top as clear, because the section above has the last word. A planner searches components, then refines the
//! chosen corridor with the ordinary A*, so a missing edge costs a longer search, never a wrong path.
//!
//! Everything is built in coordinate order, so the same artifact always yields the same components, portals and edges.

use crate::artifact::{CELLS, EDGE, SectionArtifact, index};

/// Component number of a cell that is not standable.
pub const NONE: u16 = u16::MAX;

/// A side of a section a portal sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Face {
    West,
    East,
    North,
    South,
}

impl Face {
    /// The face of the neighbour that touches this one.
    pub const fn opposite(self) -> Self {
        match self {
            Self::West => Self::East,
            Self::East => Self::West,
            Self::North => Self::South,
            Self::South => Self::North,
        }
    }
}

/// A standable cell on a section's edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Portal {
    pub face: Face,
    /// Section-local cell.
    pub cell: [u8; 3],
    pub component: u16,
}

/// What counts as standing, and how tall and how step-capable the body is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Body<'a> {
    /// `standable[kind]` is true for a kind a body can stand in (for a ground walker, the evaluator's `Walkable`).
    pub standable: &'a [bool],
    /// Cells of headroom a standing body needs (its height rounded up).
    pub height: u8,
    /// Largest floor difference between two neighbouring cells a body can walk across, in blocks.
    pub max_step: u8,
}

/// The components and portals of one section.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionGraph {
    components: u16,
    of: Box<[u16; CELLS]>,
    portals: Vec<Portal>,
}

impl SectionGraph {
    pub fn build(artifact: &SectionArtifact, body: Body<'_>) -> Self {
        let standable = |x: usize, y: usize, z: usize| -> bool {
            let kind = artifact.kind(x, y, z);
            body.standable
                .get(usize::from(kind))
                .copied()
                .unwrap_or(false)
                && !artifact.is_blocked(x, y, z)
                && (artifact.clearance(x, y, z) >= body.height
                    || artifact.clearance_is_open_topped(x, y, z))
        };
        let mut of = Box::new([NONE; CELLS]);
        let mut components = 0u16;
        let mut stack: Vec<[usize; 3]> = Vec::new();
        for y in 0..EDGE {
            for z in 0..EDGE {
                for x in 0..EDGE {
                    if of[index(x, y, z)] != NONE || !standable(x, y, z) {
                        continue;
                    }
                    let id = components;
                    components += 1;
                    of[index(x, y, z)] = id;
                    stack.push([x, y, z]);
                    while let Some([cx, cy, cz]) = stack.pop() {
                        for (dx, dz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                            let (nx, nz) = (cx as i32 + dx, cz as i32 + dz);
                            if !(0..EDGE as i32).contains(&nx) || !(0..EDGE as i32).contains(&nz) {
                                continue;
                            }
                            let low = cy.saturating_sub(usize::from(body.max_step));
                            let high = (cy + usize::from(body.max_step)).min(EDGE - 1);
                            for ny in low..=high {
                                let (nx, nz) = (nx as usize, nz as usize);
                                if of[index(nx, ny, nz)] == NONE && standable(nx, ny, nz) {
                                    of[index(nx, ny, nz)] = id;
                                    stack.push([nx, ny, nz]);
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut portals = Vec::new();
        for y in 0..EDGE {
            for k in 0..EDGE {
                for (face, x, z) in [
                    (Face::West, 0, k),
                    (Face::East, EDGE - 1, k),
                    (Face::North, k, 0),
                    (Face::South, k, EDGE - 1),
                ] {
                    let component = of[index(x, y, z)];
                    if component != NONE {
                        portals.push(Portal {
                            face,
                            cell: [x as u8, y as u8, z as u8],
                            component,
                        });
                    }
                }
            }
        }
        Self {
            components,
            of,
            portals,
        }
    }

    pub fn component_count(&self) -> u16 {
        self.components
    }

    /// The component of a cell, or [`NONE`] when it is not standable.
    pub fn component(&self, x: usize, y: usize, z: usize) -> u16 {
        self.of[index(x, y, z)]
    }

    /// Every portal, ordered by height, then position along the edge, then face.
    pub fn portals(&self) -> &[Portal] {
        &self.portals
    }
}

/// The component pairs of two neighbouring sections that a body can walk between across `face` of `a` (which
/// touches `face.opposite()` of `b`). `dy` is how many sections `b` lies above `a` (-1, 0 or 1; anything else gives no
/// edges). Cells match when they are level along the edge and their absolute heights differ by at most `max_step`.
/// The result is sorted and has no duplicates.
pub fn link(
    a: &SectionGraph,
    face: Face,
    b: &SectionGraph,
    dy: i32,
    max_step: u8,
) -> Vec<(u16, u16)> {
    if !(-1..=1).contains(&dy) {
        return Vec::new();
    }
    let mut edges = Vec::new();
    for p in a.portals.iter().filter(|p| p.face == face) {
        let (x, y, z) = (
            usize::from(p.cell[0]),
            i32::from(p.cell[1]),
            usize::from(p.cell[2]),
        );
        let (nx, nz) = match face {
            Face::West => (EDGE - 1, z),
            Face::East => (0, z),
            Face::North => (x, EDGE - 1),
            Face::South => (x, 0),
        };
        // Absolute height difference of `max_step` or less: in `b`'s own coordinates that is a window around y - 16 dy.
        let centre = y - 16 * dy;
        for ny in (centre - i32::from(max_step))..=(centre + i32::from(max_step)) {
            if !(0..EDGE as i32).contains(&ny) {
                continue;
            }
            let other = b.of[index(nx, ny as usize, nz)];
            if other != NONE {
                edges.push((p.component, other));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    const AIR: u8 = 0;
    const FLOOR: u8 = 1;
    const WALL: u8 = 2;
    // kinds: 0 air (passable, not standable), 1 standable floor-air, 2 wall.
    const PASSABLE: [bool; 3] = [true, true, false];
    const STAND: [bool; 3] = [false, true, false];

    fn body(height: u8, max_step: u8) -> Body<'static> {
        Body {
            standable: &STAND,
            height,
            max_step,
        }
    }

    /// A section where `floor(x, z)` is the height of the standing level (or `None` for a hole/wall column); the cell
    /// at that height is `FLOOR` kind, everything above it is air, everything below is wall.
    fn world(floor: impl Fn(usize, usize) -> Option<usize>) -> SectionArtifact {
        let mut types = Box::new([AIR; CELLS]);
        for z in 0..EDGE {
            for x in 0..EDGE {
                match floor(x, z) {
                    Some(h) => {
                        for y in 0..h {
                            types[index(x, y, z)] = WALL;
                        }
                        types[index(x, h, z)] = FLOOR;
                    }
                    None => {
                        for y in 0..EDGE {
                            types[index(x, y, z)] = WALL;
                        }
                    }
                }
            }
        }
        SectionArtifact::build(types, &PASSABLE)
    }

    #[test]
    fn a_flat_floor_is_one_component_with_a_portal_per_edge_cell() {
        let g = SectionGraph::build(&world(|_, _| Some(4)), body(2, 1));
        assert_eq!(g.component_count(), 1);
        assert_eq!(g.component(0, 4, 0), 0);
        assert_eq!(
            g.component(0, 5, 0),
            NONE,
            "air above the floor is not standable"
        );
        assert_eq!(
            g.portals().len(),
            4 * 16,
            "sixteen cells on each of four faces"
        );
    }

    #[test]
    fn a_wall_splits_a_section_and_a_step_joins_only_within_max_step() {
        let wall = |x: usize, _z: usize| if x == 8 { None } else { Some(4) };
        let split = SectionGraph::build(&world(wall), body(2, 1));
        assert_eq!(split.component_count(), 2);
        assert_ne!(split.component(2, 4, 2), split.component(12, 4, 2));

        let step = |x: usize, _| Some(if x < 8 { 4 } else { 5 });
        assert_eq!(
            SectionGraph::build(&world(step), body(2, 1)).component_count(),
            1,
            "a one-block step walks"
        );
        let cliff = |x: usize, _| Some(if x < 8 { 4 } else { 6 });
        assert_eq!(
            SectionGraph::build(&world(cliff), body(2, 1)).component_count(),
            2,
            "two blocks do not"
        );
        assert_eq!(
            SectionGraph::build(&world(cliff), body(2, 2)).component_count(),
            1,
            "unless the body steps two"
        );
    }

    #[test]
    fn headroom_matters_and_an_open_top_counts_as_clear() {
        // A slab ceiling at y = 6 over a floor at y = 4: clearance from y = 4 is 2.
        let mut types = Box::new([AIR; CELLS]);
        for z in 0..EDGE {
            for x in 0..EDGE {
                for y in 0..4 {
                    types[index(x, y, z)] = WALL;
                }
                types[index(x, 4, z)] = FLOOR;
                types[index(x, 6, z)] = WALL;
            }
        }
        let low = SectionArtifact::build(types, &PASSABLE);
        assert_eq!(SectionGraph::build(&low, body(2, 1)).component_count(), 1);
        assert_eq!(
            SectionGraph::build(&low, body(3, 1)).component_count(),
            0,
            "a three-high body does not fit"
        );
        // A floor at the top of the section has nothing above it inside the section, and counts as clear.
        let top = SectionGraph::build(&world(|_, _| Some(15)), body(2, 1));
        assert_eq!(top.component_count(), 1);
    }

    #[test]
    fn components_and_portals_are_the_same_every_time() {
        let a = world(|x, z| {
            if (x + z) % 5 == 0 {
                None
            } else {
                Some(4 + (x / 6))
            }
        });
        assert_eq!(
            SectionGraph::build(&a, body(2, 1)),
            SectionGraph::build(&a, body(2, 1))
        );
    }

    #[test]
    fn neighbouring_sections_link_along_their_shared_face() {
        let flat = SectionGraph::build(&world(|_, _| Some(4)), body(2, 1));
        assert_eq!(link(&flat, Face::East, &flat, 0, 1), [(0, 0)]);
        // The neighbour has a wall across its west edge: nothing to link.
        let walled = SectionGraph::build(
            &world(|x, _| if x == 0 { None } else { Some(4) }),
            body(2, 1),
        );
        assert!(link(&flat, Face::East, &walled, 0, 1).is_empty());
        // The neighbour's floor is two blocks higher: out of step.
        let high = SectionGraph::build(&world(|_, _| Some(6)), body(2, 1));
        assert!(link(&flat, Face::East, &high, 0, 1).is_empty());
        assert_eq!(link(&flat, Face::East, &high, 0, 2), [(0, 0)]);
    }

    #[test]
    fn a_stair_across_a_vertical_section_boundary_links() {
        // `a`'s floor is at its top level (15), `b` lies one section up with its floor at level 0: one block higher.
        let a = SectionGraph::build(&world(|_, _| Some(15)), body(2, 1));
        let b = SectionGraph::build(&world(|_, _| Some(0)), body(2, 1));
        assert_eq!(link(&a, Face::North, &b, 1, 1), [(0, 0)]);
        assert!(
            link(&a, Face::North, &b, 2, 1).is_empty(),
            "only adjacent section layers"
        );
        assert_eq!(Face::North.opposite(), Face::South);
    }
}
