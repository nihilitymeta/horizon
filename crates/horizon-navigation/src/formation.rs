//! Formations: an anchor that owns the route and stable slots the other members keep to.
//!
//! A [`Formation`] hands out slot numbers to members and keeps them: a member keeps its slot until it leaves, a
//! newcomer takes the lowest free slot, so a formation does not reshuffle when someone joins or drops out.
//! [`slot_position`] turns a slot into a world point from the anchor's position, heading and velocity (aiming a
//! little ahead so followers do not lag a walking anchor). [`SlotFollow`] decides, from how far a member is from its
//! slot and whether it is getting closer, whether to hold, follow the slot with the normal navigation, or
//! recover on its own: a blocked member then asks for an ordinary individual path to its slot instead of pushing
//! against the obstacle, while the rest of the formation carries on.
//!
//! Slots are only targets: the pathfinder still decides what can be walked, so a slot inside a wall is reached as
//! near as the world allows.

use std::collections::{BTreeMap, BTreeSet};

/// Most members one formation holds.
pub const MAX_FORMATION_MEMBERS: usize = 64;

/// The layout of slots around the anchor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FormationShape {
    /// Single file behind the anchor.
    Column { spacing: f64 },
    /// Abreast of the anchor, alternating left and right.
    Line { spacing: f64 },
    /// A V behind the anchor, alternating sides, one row further back each pair.
    Wedge { spacing: f64 },
    /// Rings around the anchor, eight slots per ring, `radius` for the first and a further `radius` per ring.
    Ring { radius: f64 },
}

impl FormationShape {
    fn is_valid(&self) -> bool {
        let v = match *self {
            Self::Column { spacing } | Self::Line { spacing } | Self::Wedge { spacing } => spacing,
            Self::Ring { radius } => radius,
        };
        v.is_finite() && v > 0.0
    }

    /// A slot's offset in the anchor's frame: `[lateral (to the anchor's right), back (behind it)]`.
    pub fn offset(&self, slot: u16) -> [f64; 2] {
        let i = f64::from(slot);
        let side = if slot.is_multiple_of(2) { -1.0 } else { 1.0 };
        let pair = f64::from(slot / 2 + 1);
        match *self {
            Self::Column { spacing } => [0.0, (i + 1.0) * spacing],
            Self::Line { spacing } => [side * pair * spacing, 0.0],
            Self::Wedge { spacing } => [side * pair * spacing, pair * spacing],
            Self::Ring { radius } => {
                let ring = f64::from(slot / 8 + 1);
                let angle = f64::from(slot % 8) * std::f64::consts::TAU / 8.0;
                [angle.sin() * radius * ring, angle.cos() * radius * ring]
            }
        }
    }
}

/// Why a member could not join.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormationError {
    Full,
}

/// Slot assignments of one formation.
#[derive(Clone, Debug)]
pub struct Formation {
    shape: FormationShape,
    slots: BTreeMap<u64, u16>,
    free: BTreeSet<u16>,
    next: u16,
}

impl Formation {
    /// A formation of this shape, or `None` for a non-finite or non-positive spacing or radius.
    pub fn new(shape: FormationShape) -> Option<Self> {
        shape.is_valid().then(|| Self {
            shape,
            slots: BTreeMap::new(),
            free: BTreeSet::new(),
            next: 0,
        })
    }

    pub fn shape(&self) -> FormationShape {
        self.shape
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub fn slot_of(&self, member: u64) -> Option<u16> {
        self.slots.get(&member).copied()
    }

    /// Gives `member` a slot (its own if it already has one): the lowest free number.
    pub fn join(&mut self, member: u64) -> Result<u16, FormationError> {
        if let Some(slot) = self.slots.get(&member) {
            return Ok(*slot);
        }
        if self.slots.len() >= MAX_FORMATION_MEMBERS {
            return Err(FormationError::Full);
        }
        let slot = match self.free.pop_first() {
            Some(slot) => slot,
            None => {
                let slot = self.next;
                self.next += 1;
                slot
            }
        };
        self.slots.insert(member, slot);
        Ok(slot)
    }

    /// Frees a member's slot for the next newcomer.
    pub fn leave(&mut self, member: u64) -> Option<u16> {
        let slot = self.slots.remove(&member)?;
        self.free.insert(slot);
        Some(slot)
    }
}

/// The world point of a slot. `heading` is the anchor's facing in XZ (any length; a zero or non-finite one means the
/// anchor has no facing, and the formation keeps its last frame: pass the previous heading). `velocity` is the anchor's
/// motion per tick and `lookahead` how many ticks ahead to aim. Returns the anchor's own position for bad input.
pub fn slot_position(
    shape: FormationShape,
    slot: u16,
    anchor: [f64; 3],
    heading: [f64; 2],
    velocity: [f64; 3],
    lookahead: f64,
) -> [f64; 3] {
    let len = heading[0].hypot(heading[1]);
    let finite =
        anchor.iter().chain(velocity.iter()).all(|v| v.is_finite()) && lookahead.is_finite();
    if !finite || !len.is_finite() || len < 1e-9 {
        return anchor;
    }
    let fwd = [heading[0] / len, heading[1] / len];
    let right = [-fwd[1], fwd[0]];
    let [lateral, back] = shape.offset(slot);
    [
        anchor[0] + velocity[0] * lookahead + right[0] * lateral - fwd[0] * back,
        anchor[1] + velocity[1] * lookahead,
        anchor[2] + velocity[2] * lookahead + right[1] * lateral - fwd[1] * back,
    ]
}

/// What a member should do about its slot this look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotCommand {
    /// Close enough: stand.
    Hold,
    /// Walk to the slot with the normal navigation.
    Follow,
    /// Blocked for too long: ask for an individual path to the slot instead of pushing on.
    Recover,
}

/// Per-member tracking of progress towards a slot.
#[derive(Clone, Copy, Debug)]
pub struct SlotFollow {
    previous: Option<f64>,
    stuck: u8,
}

impl Default for SlotFollow {
    fn default() -> Self {
        Self::new()
    }
}

impl SlotFollow {
    /// Looks without progress before a member recovers on its own.
    pub const STUCK_LIMIT: u8 = 4;
    /// A member that gained less than this many blocks since the last look made no progress.
    pub const MIN_PROGRESS: f64 = 0.25;

    pub const fn new() -> Self {
        Self {
            previous: None,
            stuck: 0,
        }
    }

    /// One look: `distance` from the member to its slot now, `tolerance` how close counts as there. After a
    /// `Recover` the count restarts, so a member that is still blocked asks again after another run of looks.
    pub fn look(&mut self, distance: f64, tolerance: f64) -> SlotCommand {
        if !distance.is_finite() || !tolerance.is_finite() || distance <= tolerance {
            self.previous = None;
            self.stuck = 0;
            return SlotCommand::Hold;
        }
        let progressed = self
            .previous
            .is_none_or(|prev| prev - distance >= Self::MIN_PROGRESS);
        self.previous = Some(distance);
        if progressed {
            self.stuck = 0;
            return SlotCommand::Follow;
        }
        self.stuck += 1;
        if self.stuck >= Self::STUCK_LIMIT {
            self.stuck = 0;
            self.previous = None;
            SlotCommand::Recover
        } else {
            SlotCommand::Follow
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
    }

    #[test]
    fn slots_are_stable_and_the_lowest_free_one_is_reused() {
        let mut f = Formation::new(FormationShape::Column { spacing: 2.0 }).unwrap();
        assert_eq!(f.join(10), Ok(0));
        assert_eq!(f.join(11), Ok(1));
        assert_eq!(f.join(12), Ok(2));
        assert_eq!(f.join(11), Ok(1), "joining twice keeps the slot");
        assert_eq!(f.leave(11), Some(1));
        assert_eq!(f.slot_of(12), Some(2), "nobody else moves");
        assert_eq!(f.join(99), Ok(1), "the newcomer takes the hole");
        assert_eq!(f.leave(5), None);
    }

    #[test]
    fn a_full_formation_refuses_and_bad_shapes_are_refused() {
        let mut f = Formation::new(FormationShape::Ring { radius: 3.0 }).unwrap();
        for id in 0..MAX_FORMATION_MEMBERS as u64 {
            f.join(id).unwrap();
        }
        assert_eq!(f.join(1000), Err(FormationError::Full));
        assert!(Formation::new(FormationShape::Line { spacing: 0.0 }).is_none());
        assert!(Formation::new(FormationShape::Wedge { spacing: f64::NAN }).is_none());
    }

    #[test]
    fn column_slots_trail_directly_behind_a_north_facing_anchor() {
        // Heading -z (north in Minecraft): behind is +z.
        let p = |slot| {
            slot_position(
                FormationShape::Column { spacing: 2.0 },
                slot,
                [10.0, 64.0, 10.0],
                [0.0, -1.0],
                [0.0; 3],
                0.0,
            )
        };
        assert!(near(p(0), [10.0, 64.0, 12.0]));
        assert!(near(p(2), [10.0, 64.0, 16.0]));
    }

    #[test]
    fn a_wedge_alternates_sides_and_trails_back() {
        // Facing +x: right-hand side is +z.
        let p = |slot| {
            slot_position(
                FormationShape::Wedge { spacing: 2.0 },
                slot,
                [0.0, 64.0, 0.0],
                [1.0, 0.0],
                [0.0; 3],
                0.0,
            )
        };
        let (left, right) = (p(0), p(1));
        assert!(near(left, [-2.0, 64.0, -2.0]), "{left:?}");
        assert!(near(right, [-2.0, 64.0, 2.0]), "{right:?}");
        assert!(near(p(2), [-4.0, 64.0, -4.0]));
    }

    #[test]
    fn a_line_stands_abreast_and_a_ring_surrounds_the_anchor() {
        let line = slot_position(
            FormationShape::Line { spacing: 3.0 },
            1,
            [0.0; 3],
            [0.0, 1.0],
            [0.0; 3],
            0.0,
        );
        assert!(near(line, [-3.0, 0.0, 0.0]) || near(line, [3.0, 0.0, 0.0]));
        assert_eq!(line[2], 0.0, "abreast: no distance behind");
        for slot in 0..8u16 {
            let r = slot_position(
                FormationShape::Ring { radius: 4.0 },
                slot,
                [0.0; 3],
                [1.0, 0.0],
                [0.0; 3],
                0.0,
            );
            assert!((r[0].hypot(r[2]) - 4.0).abs() < 1e-9);
        }
    }

    #[test]
    fn the_slot_leads_a_moving_anchor_and_bad_input_returns_the_anchor() {
        let shape = FormationShape::Column { spacing: 2.0 };
        let moving = slot_position(shape, 0, [0.0; 3], [1.0, 0.0], [0.2, 0.0, 0.0], 10.0);
        assert!(near(moving, [0.0, 0.0, 0.0]), "2 ahead, 2 back: {moving:?}");
        let anchor = [1.0, 2.0, 3.0];
        assert_eq!(
            slot_position(shape, 0, anchor, [0.0, 0.0], [0.0; 3], 0.0),
            anchor
        );
        assert_eq!(
            slot_position(shape, 0, anchor, [f64::NAN, 1.0], [0.0; 3], 0.0),
            anchor
        );
    }

    #[test]
    fn a_member_that_gets_closer_follows_and_one_that_arrives_holds() {
        let mut s = SlotFollow::new();
        assert_eq!(s.look(10.0, 1.0), SlotCommand::Follow);
        assert_eq!(s.look(8.0, 1.0), SlotCommand::Follow);
        assert_eq!(s.look(0.5, 1.0), SlotCommand::Hold);
    }

    #[test]
    fn a_blocked_member_recovers_after_a_run_of_looks_then_tries_again() {
        let mut s = SlotFollow::new();
        assert_eq!(s.look(6.0, 1.0), SlotCommand::Follow);
        // No progress: three more follows, the fourth stuck look recovers.
        let mut commands = Vec::new();
        for _ in 0..SlotFollow::STUCK_LIMIT {
            commands.push(s.look(6.0, 1.0));
        }
        assert_eq!(
            commands,
            [
                SlotCommand::Follow,
                SlotCommand::Follow,
                SlotCommand::Follow,
                SlotCommand::Recover
            ]
        );
        // After the recovery the count restarts: still blocked, so it asks again after another run.
        let again: Vec<_> = (0..=SlotFollow::STUCK_LIMIT)
            .map(|_| s.look(6.0, 1.0))
            .collect();
        assert_eq!(again.last(), Some(&SlotCommand::Recover));
    }
}
