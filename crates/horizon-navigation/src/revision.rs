//! Section revisions: the counters that say whether a cached navigation artifact still describes the world.
//!
//! A [`SectionRevisions`] tracks the loaded 16x16x16 sections of one logical level. Every loaded section carries a
//! revision drawn from one level-wide monotonic counter, so a section that is unloaded and loaded again never reuses
//! an old revision. A [`Stamp`] captures the level epoch, the path-rules generation and one section's revision; an
//! artifact built under a stamp is valid exactly while [`SectionRevisions::is_current`] says so.
//!
//! Block changes invalidate locally: the changed section and every loaded section within the body reach of the
//! change. The one exception is [`PathRulesMode::Conservative`], which a level uses while an unrestricted positional
//! path-type hook is active. That hook may read any block, so an unrelated write can change an answer anywhere; in
//! that mode every block write bumps the path-rules generation and every stamp goes stale. Resource reloads bump the
//! generation in both modes.

use std::collections::BTreeMap;

/// Blocks per section edge.
pub const SECTION_SIZE: i32 = 16;
/// Largest body reach a change invalidates, in blocks. A larger request is clamped, so one write touches at most the
/// 3x3x3 sections around it.
pub const MAX_REACH: u32 = SECTION_SIZE as u32;

/// A section coordinate (block coordinate shifted right by four).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SectionPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl SectionPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The section containing a block position. Negative coordinates floor, as in the world.
    pub const fn from_block(x: i32, y: i32, z: i32) -> Self {
        Self::new(x >> 4, y >> 4, z >> 4)
    }
}

/// How a level classifies path types, which decides how far a block write invalidates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PathRulesMode {
    /// Vanilla or static path types: a classification depends only on blocks near the position.
    #[default]
    Local,
    /// An unrestricted positional hook is active: any write may change any answer.
    Conservative,
}

/// The identity of a section's navigation data at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stamp {
    epoch: u64,
    generation: u64,
    revision: u64,
}

impl Stamp {
    pub const fn revision(&self) -> u64 {
        self.revision
    }
    pub const fn generation(&self) -> u64 {
        self.generation
    }
    pub const fn epoch(&self) -> u64 {
        self.epoch
    }
}

/// Revision bookkeeping for the loaded sections of one level.
#[derive(Clone, Debug)]
pub struct SectionRevisions {
    epoch: u64,
    generation: u64,
    mode: PathRulesMode,
    next_revision: u64,
    sections: BTreeMap<SectionPos, u64>,
}

impl SectionRevisions {
    /// A tracker for a level. `epoch` distinguishes this level instance from any earlier one that used the same
    /// caches (a world reopened, a dimension reloaded).
    pub fn new(epoch: u64) -> Self {
        Self {
            epoch,
            generation: 0,
            mode: PathRulesMode::Local,
            next_revision: 1,
            sections: BTreeMap::new(),
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn mode(&self) -> PathRulesMode {
        self.mode
    }

    pub fn loaded(&self) -> usize {
        self.sections.len()
    }

    fn fresh(&mut self) -> u64 {
        let revision = self.next_revision;
        self.next_revision += 1;
        revision
    }

    /// Switches the path-rules mode. Any change of mode bumps the generation, because artifacts built under the
    /// other mode assumed a different dependency footprint.
    pub fn set_mode(&mut self, mode: PathRulesMode) {
        if self.mode != mode {
            self.mode = mode;
            self.generation += 1;
        }
    }

    /// Records a section becoming resident. A section already loaded keeps its revision.
    pub fn load(&mut self, section: SectionPos) {
        if !self.sections.contains_key(&section) {
            let revision = self.fresh();
            self.sections.insert(section, revision);
        }
    }

    /// Records a section being unloaded. Its artifacts are stale from now on, and a later load gets a new revision.
    pub fn unload(&mut self, section: SectionPos) -> bool {
        self.sections.remove(&section).is_some()
    }

    /// A real block-state change at a block position that can alter passability within `reach` blocks of it (the
    /// larger of a profile's body height and width, clamped to `MAX_REACH`). Bumps every loaded section whose box
    /// lies within that reach of the block, in coordinate order, and returns how many it bumped. In
    /// `Conservative` mode it also bumps the generation, which invalidates every stamp.
    pub fn block_changed(&mut self, x: i32, y: i32, z: i32, reach: u32) -> usize {
        if self.mode == PathRulesMode::Conservative {
            self.generation += 1;
        }
        let reach = reach.min(MAX_REACH) as i32;
        let lo = SectionPos::from_block(x - reach, y - reach, z - reach);
        let hi = SectionPos::from_block(x + reach, y + reach, z + reach);
        let mut touched = Vec::new();
        for (&pos, _) in self
            .sections
            .range(SectionPos::new(lo.x, i32::MIN, i32::MIN)..)
        {
            if pos.x > hi.x {
                break;
            }
            if (lo.y..=hi.y).contains(&pos.y) && (lo.z..=hi.z).contains(&pos.z) {
                touched.push(pos);
            }
        }
        for pos in &touched {
            let revision = self.fresh();
            self.sections.insert(*pos, revision);
        }
        touched.len()
    }

    /// A resource reload: every artifact built before it is stale, loaded or not.
    pub fn resources_reloaded(&mut self) {
        self.generation += 1;
    }

    /// The stamp of a loaded section, or `None` for one that is not resident.
    pub fn stamp(&self, section: SectionPos) -> Option<Stamp> {
        self.sections.get(&section).map(|&revision| Stamp {
            epoch: self.epoch,
            generation: self.generation,
            revision,
        })
    }

    /// Whether an artifact built under `stamp` still describes this section.
    pub fn is_current(&self, section: SectionPos, stamp: Stamp) -> bool {
        self.stamp(section) == Some(stamp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: i32, y: i32, z: i32) -> SectionPos {
        SectionPos::new(x, y, z)
    }

    fn level(range: i32) -> SectionRevisions {
        let mut level = SectionRevisions::new(1);
        for x in -range..=range {
            for y in -range..=range {
                for z in -range..=range {
                    level.load(s(x, y, z));
                }
            }
        }
        level
    }

    #[test]
    fn from_block_floors_negative_coordinates() {
        assert_eq!(SectionPos::from_block(0, 15, 16), s(0, 0, 1));
        assert_eq!(SectionPos::from_block(-1, -16, -17), s(-1, -1, -2));
    }

    #[test]
    fn a_change_in_the_middle_of_a_section_bumps_only_that_section() {
        let mut level = level(2);
        let before = level.stamp(s(0, 0, 0)).unwrap();
        let far = level.stamp(s(1, 0, 0)).unwrap();
        assert_eq!(level.block_changed(8, 8, 8, 2), 1);
        assert!(!level.is_current(s(0, 0, 0), before));
        assert!(level.is_current(s(1, 0, 0), far));
    }

    #[test]
    fn a_change_at_an_edge_bumps_the_neighbour_within_reach() {
        let mut level = level(2);
        let neighbour = level.stamp(s(1, 0, 0)).unwrap();
        let other = level.stamp(s(-1, 0, 0)).unwrap();
        // Block x = 15 is the last column of section 0; a 2-block reach crosses into section 1 only.
        assert_eq!(level.block_changed(15, 8, 8, 2), 2);
        assert!(!level.is_current(s(1, 0, 0), neighbour));
        assert!(level.is_current(s(-1, 0, 0), other));
    }

    #[test]
    fn a_corner_change_bumps_eight_sections_and_reach_is_clamped() {
        let mut level = level(2);
        assert_eq!(level.block_changed(15, 15, 15, 1), 8);
        assert_eq!(level.block_changed(8, 8, 8, 1000), 27);
    }

    #[test]
    fn unloaded_sections_are_not_touched_or_counted() {
        let mut level = SectionRevisions::new(1);
        level.load(s(0, 0, 0));
        assert_eq!(level.block_changed(15, 8, 8, 2), 1);
        assert!(level.stamp(s(1, 0, 0)).is_none());
    }

    #[test]
    fn a_reloaded_section_never_reuses_a_revision() {
        let mut level = SectionRevisions::new(1);
        level.load(s(0, 0, 0));
        let old = level.stamp(s(0, 0, 0)).unwrap();
        assert!(level.unload(s(0, 0, 0)));
        assert!(!level.is_current(s(0, 0, 0), old));
        level.load(s(0, 0, 0));
        assert!(!level.is_current(s(0, 0, 0), old));
        assert_ne!(level.stamp(s(0, 0, 0)).unwrap().revision(), old.revision());
    }

    #[test]
    fn loading_an_already_loaded_section_keeps_its_stamp() {
        let mut level = SectionRevisions::new(1);
        level.load(s(0, 0, 0));
        let stamp = level.stamp(s(0, 0, 0)).unwrap();
        level.load(s(0, 0, 0));
        assert!(level.is_current(s(0, 0, 0), stamp));
    }

    #[test]
    fn local_mode_leaves_distant_sections_valid() {
        let mut level = level(3);
        let far = level.stamp(s(3, 3, 3)).unwrap();
        level.block_changed(0, 0, 0, 2);
        assert!(level.is_current(s(3, 3, 3), far));
    }

    #[test]
    fn conservative_mode_invalidates_every_stamp_on_any_write() {
        let mut level = level(3);
        level.set_mode(PathRulesMode::Conservative);
        let far = level.stamp(s(3, 3, 3)).unwrap();
        level.block_changed(0, 0, 0, 2);
        assert!(!level.is_current(s(3, 3, 3), far));
    }

    #[test]
    fn switching_mode_and_resource_reload_invalidate_everything() {
        let mut level = level(1);
        let stamp = level.stamp(s(0, 0, 0)).unwrap();
        level.set_mode(PathRulesMode::Local);
        assert!(level.is_current(s(0, 0, 0), stamp), "no change of mode");
        level.set_mode(PathRulesMode::Conservative);
        assert!(!level.is_current(s(0, 0, 0), stamp));
        let stamp = level.stamp(s(0, 0, 0)).unwrap();
        level.resources_reloaded();
        assert!(!level.is_current(s(0, 0, 0), stamp));
    }

    #[test]
    fn a_stamp_from_another_epoch_is_never_current() {
        let mut a = SectionRevisions::new(1);
        let mut b = SectionRevisions::new(2);
        a.load(s(0, 0, 0));
        b.load(s(0, 0, 0));
        let stamp = a.stamp(s(0, 0, 0)).unwrap();
        assert!(!b.is_current(s(0, 0, 0), stamp));
    }
}
