//! Group membership and bounded neighbour discovery for herd, school and pack movement.
//!
//! [`GroupMembers`] says which entities belong to which [`GroupKey`]: an entity is in at most one group and a group
//! holds at most [`MAX_GROUP_MEMBERS`]. [`NeighborGrid`] is a per-tick spatial bucket of entity positions. Both are
//! deterministic: no hash order, clock or RNG reaches a result, so the same inputs give the same neighbours in the same
//! order on every run. A neighbour query is capped twice: at most [`MAX_NEIGHBORS`] results (nearest first, ties by
//! entity id) and at most [`MAX_CANDIDATES`] entities examined, so its cost does not grow with a crowd.
//!
//! The grid is rebuilt by its owner each tick from a stable entity snapshot; it holds plain numbers, never a mob.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::intent::GroupKey;

/// Most members one group holds.
pub const MAX_GROUP_MEMBERS: usize = 256;
/// Most neighbours one query returns.
pub const MAX_NEIGHBORS: usize = 12;
/// Most entities one query examines before it stops.
pub const MAX_CANDIDATES: usize = 32;
/// Largest query radius, in blocks; a larger one is clamped.
pub const MAX_NEIGHBOR_RADIUS: f64 = 24.0;
/// Edge of a grid cell, in blocks.
pub const CELL_SIZE: f64 = 16.0;

/// Why an entity could not join a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JoinError {
    /// The group already holds `MAX_GROUP_MEMBERS`.
    GroupFull,
}

/// Which entities belong to which group.
#[derive(Clone, Debug, Default)]
pub struct GroupMembers {
    groups: BTreeMap<GroupKey, BTreeSet<u64>>,
    of: BTreeMap<u64, GroupKey>,
}

impl GroupMembers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts `entity` in `group`, leaving any group it was in. Joining the group it is already in changes nothing.
    /// A full group refuses a newcomer and leaves the entity where it was.
    pub fn join(&mut self, entity: u64, group: GroupKey) -> Result<(), JoinError> {
        if self.of.get(&entity) == Some(&group) {
            return Ok(());
        }
        if self
            .groups
            .get(&group)
            .is_some_and(|m| m.len() >= MAX_GROUP_MEMBERS)
        {
            return Err(JoinError::GroupFull);
        }
        self.leave(entity);
        self.groups.entry(group).or_default().insert(entity);
        self.of.insert(entity, group);
        Ok(())
    }

    /// Removes `entity` from its group. An emptied group disappears.
    pub fn leave(&mut self, entity: u64) -> Option<GroupKey> {
        let group = self.of.remove(&entity)?;
        if let Some(members) = self.groups.get_mut(&group) {
            members.remove(&entity);
            if members.is_empty() {
                self.groups.remove(&group);
            }
        }
        Some(group)
    }

    pub fn group_of(&self, entity: u64) -> Option<GroupKey> {
        self.of.get(&entity).copied()
    }

    /// The members of a group in entity-id order.
    pub fn members(&self, group: GroupKey) -> impl Iterator<Item = u64> + '_ {
        self.groups.get(&group).into_iter().flatten().copied()
    }

    pub fn group_len(&self, group: GroupKey) -> usize {
        self.groups.get(&group).map_or(0, BTreeSet::len)
    }

    pub fn group_count(&self) -> usize {
        self.groups.len()
    }
}

/// One neighbour found by a query.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Neighbor {
    pub entity: u64,
    pub distance_sq: f64,
}

/// What a query found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NeighborResult {
    /// Nearest first, ties by entity id; at most `MAX_NEIGHBORS`.
    pub neighbors: Vec<Neighbor>,
    /// True when the candidate cap stopped the search, so a nearer neighbour may have gone unexamined.
    pub truncated: bool,
}

#[derive(Clone, Copy)]
struct Entry {
    entity: u64,
    pos: [f64; 3],
    group: GroupKey,
}

type Cell = (i32, i32, i32);

fn cell_of(v: f64) -> i32 {
    (v / CELL_SIZE).floor() as i32
}

/// A spatial bucket of entity positions, rebuilt each tick.
#[derive(Clone, Debug, Default)]
pub struct NeighborGrid {
    cells: HashMap<Cell, Vec<Entry>>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Entry({})", self.entity)
    }
}

impl NeighborGrid {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.cells.clear();
    }

    /// Adds an entity. A non-finite position is ignored. Entities may be inserted in any order.
    pub fn insert(&mut self, entity: u64, pos: [f64; 3], group: GroupKey) {
        if pos.iter().any(|v| !v.is_finite()) {
            return;
        }
        let cell = (cell_of(pos[0]), cell_of(pos[1]), cell_of(pos[2]));
        let entries = self.cells.entry(cell).or_default();
        let entry = Entry { entity, pos, group };
        // Keep each cell in entity-id order so insertion order never shows.
        let at = entries.partition_point(|e| e.entity < entity);
        entries.insert(at, entry);
    }

    pub fn len(&self) -> usize {
        self.cells.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The nearest members of `group` within `radius` of `origin`, excluding `exclude` (the asking entity).
    ///
    /// Cells are visited nearest first (then by coordinate) and entities within a cell by id; the search stops after
    /// `MAX_CANDIDATES` entities of any group were examined.
    pub fn nearest(
        &self,
        origin: [f64; 3],
        radius: f64,
        group: GroupKey,
        exclude: Option<u64>,
    ) -> NeighborResult {
        if origin.iter().any(|v| !v.is_finite()) || !radius.is_finite() || radius <= 0.0 {
            return NeighborResult::default();
        }
        let radius = radius.min(MAX_NEIGHBOR_RADIUS);
        let r_sq = radius * radius;
        let lo = [
            cell_of(origin[0] - radius),
            cell_of(origin[1] - radius),
            cell_of(origin[2] - radius),
        ];
        let hi = [
            cell_of(origin[0] + radius),
            cell_of(origin[1] + radius),
            cell_of(origin[2] + radius),
        ];

        let mut cells: Vec<(f64, Cell)> = Vec::new();
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    if !self.cells.contains_key(&(x, y, z)) {
                        continue;
                    }
                    let gap = |c: i32, o: f64| {
                        let min = f64::from(c) * CELL_SIZE;
                        let max = min + CELL_SIZE;
                        if o < min {
                            min - o
                        } else if o > max {
                            o - max
                        } else {
                            0.0
                        }
                    };
                    let d = gap(x, origin[0]).powi(2)
                        + gap(y, origin[1]).powi(2)
                        + gap(z, origin[2]).powi(2);
                    cells.push((d, (x, y, z)));
                }
            }
        }
        cells.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

        let mut found: Vec<Neighbor> = Vec::new();
        let mut examined = 0usize;
        let mut truncated = false;
        'cells: for (_, cell) in cells {
            for e in &self.cells[&cell] {
                if examined == MAX_CANDIDATES {
                    truncated = true;
                    break 'cells;
                }
                examined += 1;
                if e.group != group || Some(e.entity) == exclude {
                    continue;
                }
                let d: f64 = (0..3).map(|i| (e.pos[i] - origin[i]).powi(2)).sum();
                if d <= r_sq {
                    found.push(Neighbor {
                        entity: e.entity,
                        distance_sq: d,
                    });
                }
            }
        }
        found.sort_by(|a, b| {
            a.distance_sq
                .total_cmp(&b.distance_sq)
                .then(a.entity.cmp(&b.entity))
        });
        found.truncate(MAX_NEIGHBORS);
        NeighborResult {
            neighbors: found,
            truncated,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: GroupKey = GroupKey(1);
    const H: GroupKey = GroupKey(2);

    #[test]
    fn joining_moves_an_entity_and_empty_groups_vanish() {
        let mut m = GroupMembers::new();
        m.join(5, G).unwrap();
        m.join(3, G).unwrap();
        assert_eq!(m.members(G).collect::<Vec<_>>(), [3, 5]);
        m.join(5, H).unwrap();
        assert_eq!(m.group_of(5), Some(H));
        assert_eq!(m.group_len(G), 1);
        assert_eq!(m.leave(3), Some(G));
        assert_eq!(m.group_count(), 1);
        assert_eq!(m.leave(3), None);
    }

    #[test]
    fn a_full_group_refuses_and_the_entity_stays_put() {
        let mut m = GroupMembers::new();
        for id in 0..MAX_GROUP_MEMBERS as u64 {
            m.join(id, G).unwrap();
        }
        m.join(999, H).unwrap();
        assert_eq!(m.join(999, G), Err(JoinError::GroupFull));
        assert_eq!(m.group_of(999), Some(H));
        // Rejoining its own group is fine even when full.
        assert_eq!(m.join(0, G), Ok(()));
    }

    #[test]
    fn nearest_is_ordered_by_distance_then_id_and_filters_group_and_radius() {
        let mut g = NeighborGrid::new();
        g.insert(10, [3.0, 0.0, 0.0], G);
        g.insert(2, [3.0, 0.0, 0.0], G); // same distance as 10: lower id first
        g.insert(7, [1.0, 0.0, 0.0], G);
        g.insert(8, [2.0, 0.0, 0.0], H); // other group
        g.insert(9, [30.0, 0.0, 0.0], G); // beyond radius
        g.insert(1, [0.0, 0.0, 0.0], G); // the asker
        let r = g.nearest([0.0; 3], 10.0, G, Some(1));
        let ids: Vec<u64> = r.neighbors.iter().map(|n| n.entity).collect();
        assert_eq!(ids, [7, 2, 10]);
        assert_eq!(r.neighbors[0].distance_sq, 1.0);
        assert!(!r.truncated);
    }

    #[test]
    fn insertion_order_does_not_change_the_answer() {
        let pts: Vec<(u64, [f64; 3])> = (0..20)
            .map(|i| (i, [f64::from(i as u32) * 0.7 - 5.0, 0.0, 1.0]))
            .collect();
        let build = |order: &[usize]| {
            let mut g = NeighborGrid::new();
            for &i in order {
                g.insert(pts[i].0, pts[i].1, G);
            }
            g.nearest([0.0; 3], 24.0, G, None)
        };
        let fwd: Vec<usize> = (0..20).collect();
        let rev: Vec<usize> = (0..20).rev().collect();
        assert_eq!(build(&fwd), build(&rev));
    }

    #[test]
    fn a_crowd_is_capped_at_twelve_neighbours_and_thirty_two_candidates() {
        let mut g = NeighborGrid::new();
        for i in 0..100u64 {
            g.insert(i, [(i % 10) as f64 * 0.5, 0.0, (i / 10) as f64 * 0.5], G);
        }
        let r = g.nearest([2.0, 0.0, 2.0], 24.0, G, None);
        assert_eq!(r.neighbors.len(), MAX_NEIGHBORS);
        assert!(
            r.truncated,
            "100 entities in one cell exceed the candidate cap"
        );
    }

    #[test]
    fn finds_neighbours_across_cell_borders_and_negative_coordinates() {
        let mut g = NeighborGrid::new();
        g.insert(1, [-0.5, 0.0, 0.0], G);
        g.insert(2, [0.5, 0.0, 0.0], G);
        let r = g.nearest([0.0; 3], 2.0, G, None);
        assert_eq!(r.neighbors.len(), 2);
    }

    #[test]
    fn bad_input_gives_an_empty_answer() {
        let mut g = NeighborGrid::new();
        g.insert(1, [f64::NAN, 0.0, 0.0], G);
        assert!(g.is_empty());
        g.insert(2, [0.0; 3], G);
        assert!(
            g.nearest([f64::NAN, 0.0, 0.0], 5.0, G, None)
                .neighbors
                .is_empty()
        );
        assert!(g.nearest([0.0; 3], -1.0, G, None).neighbors.is_empty());
        assert!(g.nearest([0.0; 3], f64::NAN, G, None).neighbors.is_empty());
    }
}
