use std::error::Error;
use std::fmt;

/// Largest body width, height or step the profile accepts, in blocks.
const MAX_DIMENSION: f32 = 16.0;
/// Largest drop the profile accepts, in blocks.
const MAX_DROP: u32 = 256;
/// Longest profile id in bytes.
const MAX_ID_BYTES: usize = 64;
/// Most path-type maluses one profile (or one mob's override set) may hold.
pub const MAX_MALUSES: usize = 64;

/// Which movement evaluator a profile walks with.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EvaluatorKind {
    Ground,
    WallClimber,
    Water,
    Flying,
    Amphibious,
}

/// The actions a body may take, as a bitset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Abilities(u16);

impl Abilities {
    pub const NONE: Self = Self(0);
    pub const JUMP: Self = Self(1 << 0);
    pub const CLIMB: Self = Self(1 << 1);
    pub const SWIM: Self = Self(1 << 2);
    pub const OPEN_DOORS: Self = Self(1 << 3);
    pub const BREAK_DOORS: Self = Self(1 << 4);
    pub const DIG: Self = Self(1 << 5);
    pub const BRIDGE: Self = Self(1 << 6);
    pub const PILLAR: Self = Self(1 << 7);
    /// The abilities that change the world rather than only moving through it.
    pub const DESTRUCTIVE: Self =
        Self(Self::BREAK_DOORS.0 | Self::DIG.0 | Self::BRIDGE.0 | Self::PILLAR.0);

    /// True when every bit of `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Chainable form of `union`, for building a set in one expression.
    pub const fn with(self, other: Self) -> Self {
        self.union(other)
    }

    /// True when the set includes any ability that changes the world.
    pub const fn is_destructive(self) -> bool {
        self.0 & Self::DESTRUCTIVE.0 != 0
    }
}

/// Evaluator flags a profile sets, as a bitset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ProfileFlags(u16);

impl ProfileFlags {
    pub const NONE: Self = Self(0);
    pub const FENCE_WALKING: Self = Self(1 << 0);
    pub const STAND_ON_LAVA: Self = Self(1 << 1);
    pub const CAN_FLOAT: Self = Self(1 << 2);
    pub const AVOID_WATER: Self = Self(1 << 3);
    pub const AVOID_SUN: Self = Self(1 << 4);

    /// True when every bit of `other` is set in `self`.
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Chainable form of `union`, for building a set in one expression.
    pub const fn with(self, other: Self) -> Self {
        self.union(other)
    }
}

/// Maps a float to the bits used for comparison, so that `-0.0` and `0.0` are the same value.
fn normalize_bits(value: f32) -> u32 {
    if value == 0.0 {
        0.0f32.to_bits()
    } else {
        value.to_bits()
    }
}

/// Path-type maluses, kept sorted by path type name so that equality, hashing and iteration do not depend on
/// insertion order. Each malus is stored as normalized `f32` bits. `-1.0` is a normal value: vanilla's "blocked".
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PathMaluses {
    entries: Vec<(String, u32)>,
}

impl PathMaluses {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the malus for `path_type`, replacing an earlier value for the same type. Refuses an empty name, a
    /// non-finite malus, and a new type once the set already holds `MAX_MALUSES` entries.
    pub fn set(&mut self, path_type: &str, malus: f32) -> Result<(), ProfileError> {
        if path_type.is_empty() {
            return Err(ProfileError::BadPathType);
        }
        if !malus.is_finite() {
            return Err(ProfileError::BadMalus {
                path_type: path_type.to_owned(),
            });
        }
        let bits = normalize_bits(malus);
        match self
            .entries
            .binary_search_by(|(name, _)| name.as_str().cmp(path_type))
        {
            Ok(index) => self.entries[index].1 = bits,
            Err(index) => {
                if self.entries.len() >= MAX_MALUSES {
                    return Err(ProfileError::TooManyMaluses);
                }
                self.entries.insert(index, (path_type.to_owned(), bits));
            }
        }
        Ok(())
    }

    pub fn get(&self, path_type: &str) -> Option<f32> {
        self.entries
            .binary_search_by(|(name, _)| name.as_str().cmp(path_type))
            .ok()
            .map(|index| f32::from_bits(self.entries[index].1))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Iterates over `(path type, malus)` in path-type name order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, f32)> + '_ {
        self.entries
            .iter()
            .map(|(name, bits)| (name.as_str(), f32::from_bits(*bits)))
    }

    /// This set with `overrides` laid over it: an override replaces the same path type, and other types are kept.
    /// The result is not capped at `MAX_MALUSES`, because it is only a key, never a stored profile.
    fn overlaid(&self, overrides: &PathMaluses) -> PathMaluses {
        let mut merged = self.clone();
        for (name, bits) in &overrides.entries {
            match merged
                .entries
                .binary_search_by(|(existing, _)| existing.cmp(name))
            {
                Ok(index) => merged.entries[index].1 = *bits,
                Err(index) => merged.entries.insert(index, (name.clone(), *bits)),
            }
        }
        merged
    }
}

/// Why a profile or one of its maluses was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileError {
    /// The id is not `namespace:path` with one colon, lowercase `[a-z0-9_./-]` on both sides, at most 64 bytes.
    BadId { id: String },
    /// A width, height, step or drop is out of range. `field` names it.
    BadDimension { field: &'static str },
    /// The set already holds `MAX_MALUSES` path types.
    TooManyMaluses,
    /// A malus was given for an empty path type name.
    BadPathType,
    /// A malus is NaN or infinite.
    BadMalus { path_type: String },
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadId { id } => write!(
                f,
                "navigation profile id {id:?} must be `namespace:path` with one colon, non-empty lowercase \
                 [a-z0-9_./-] parts, at most {MAX_ID_BYTES} bytes"
            ),
            Self::BadDimension { field } => write!(f, "navigation profile {field} is out of range"),
            Self::TooManyMaluses => write!(
                f,
                "a navigation profile holds at most {MAX_MALUSES} path-type maluses"
            ),
            Self::BadPathType => write!(f, "a path-type malus needs a non-empty path type name"),
            Self::BadMalus { path_type } => {
                write!(
                    f,
                    "malus for path type {path_type:?} must be finite (-1.0 marks it blocked)"
                )
            }
        }
    }
}

impl Error for ProfileError {}

fn valid_id(id: &str) -> bool {
    fn valid_part(part: &str) -> bool {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'/' | b'-'))
    }
    if id.len() > MAX_ID_BYTES {
        return false;
    }
    let mut parts = id.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(namespace), Some(path), None) => valid_part(namespace) && valid_part(path),
        _ => false,
    }
}

/// An immutable navigation profile. Build one with `NavigationProfile::builder`.
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationProfile {
    id: String,
    evaluator: EvaluatorKind,
    width: f32,
    height: f32,
    max_step: f32,
    max_drop: u32,
    flags: ProfileFlags,
    abilities: Abilities,
    maluses: PathMaluses,
}

impl NavigationProfile {
    /// Starts a profile. Width, height, step and drop default to a player-sized body (0.6 x 1.8, step 0.6, drop 3).
    pub fn builder(id: impl Into<String>, evaluator: EvaluatorKind) -> NavigationProfileBuilder {
        NavigationProfileBuilder {
            id: id.into(),
            evaluator,
            width: 0.6,
            height: 1.8,
            max_step: 0.6,
            max_drop: 3,
            flags: ProfileFlags::NONE,
            abilities: Abilities::NONE,
            maluses: PathMaluses::new(),
            error: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn evaluator(&self) -> EvaluatorKind {
        self.evaluator
    }

    pub fn width(&self) -> f32 {
        self.width
    }

    pub fn height(&self) -> f32 {
        self.height
    }

    pub fn max_step(&self) -> f32 {
        self.max_step
    }

    pub fn max_drop(&self) -> u32 {
        self.max_drop
    }

    pub fn flags(&self) -> ProfileFlags {
        self.flags
    }

    pub fn abilities(&self) -> Abilities {
        self.abilities
    }

    pub fn maluses(&self) -> &PathMaluses {
        &self.maluses
    }

    /// The comparable identity of this profile, with its own maluses.
    pub fn request_key(&self) -> RequestKey {
        self.key(self.maluses.clone())
    }

    /// The identity of this profile for one mob: the profile's maluses with `overrides` laid over them. Two mobs
    /// with different overrides never share a key.
    pub fn with_maluses(&self, overrides: &PathMaluses) -> RequestKey {
        self.key(self.maluses.overlaid(overrides))
    }

    fn key(&self, maluses: PathMaluses) -> RequestKey {
        RequestKey {
            id: self.id.clone(),
            evaluator: self.evaluator,
            width_bits: normalize_bits(self.width),
            height_bits: normalize_bits(self.height),
            max_step_bits: normalize_bits(self.max_step),
            max_drop: self.max_drop,
            flags: self.flags,
            abilities: self.abilities,
            maluses,
        }
    }
}

/// Collects a profile's fields. Setters cannot fail: the first malus refused is kept and reported by `build`.
#[derive(Clone, Debug)]
pub struct NavigationProfileBuilder {
    id: String,
    evaluator: EvaluatorKind,
    width: f32,
    height: f32,
    max_step: f32,
    max_drop: u32,
    flags: ProfileFlags,
    abilities: Abilities,
    maluses: PathMaluses,
    error: Option<ProfileError>,
}

impl NavigationProfileBuilder {
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn max_step(mut self, max_step: f32) -> Self {
        self.max_step = max_step;
        self
    }

    pub fn max_drop(mut self, max_drop: u32) -> Self {
        self.max_drop = max_drop;
        self
    }

    pub fn flags(mut self, flags: ProfileFlags) -> Self {
        self.flags = flags;
        self
    }

    pub fn abilities(mut self, abilities: Abilities) -> Self {
        self.abilities = abilities;
        self
    }

    /// Sets one path-type malus. A refused malus is reported by `build`.
    pub fn malus(mut self, path_type: &str, malus: f32) -> Self {
        if let Err(error) = self.maluses.set(path_type, malus) {
            self.error.get_or_insert(error);
        }
        self
    }

    pub fn build(self) -> Result<NavigationProfile, ProfileError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if !valid_id(&self.id) {
            return Err(ProfileError::BadId { id: self.id });
        }
        if !(self.width.is_finite() && self.width > 0.0 && self.width <= MAX_DIMENSION) {
            return Err(ProfileError::BadDimension { field: "width" });
        }
        if !(self.height.is_finite() && self.height > 0.0 && self.height <= MAX_DIMENSION) {
            return Err(ProfileError::BadDimension { field: "height" });
        }
        if !(self.max_step.is_finite() && self.max_step >= 0.0 && self.max_step <= MAX_DIMENSION) {
            return Err(ProfileError::BadDimension { field: "max_step" });
        }
        if self.max_drop > MAX_DROP {
            return Err(ProfileError::BadDimension { field: "max_drop" });
        }
        Ok(NavigationProfile {
            id: self.id,
            evaluator: self.evaluator,
            width: self.width,
            height: self.height,
            max_step: self.max_step,
            max_drop: self.max_drop,
            flags: self.flags,
            abilities: self.abilities,
            maluses: self.maluses,
        })
    }
}

/// The comparable identity of a navigation profile for one request. Floats are stored as normalized bits, and the
/// maluses are sorted, so two equal profiles built in different orders give equal keys.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct RequestKey {
    pub id: String,
    pub evaluator: EvaluatorKind,
    pub width_bits: u32,
    pub height_bits: u32,
    pub max_step_bits: u32,
    pub max_drop: u32,
    pub flags: ProfileFlags,
    pub abilities: Abilities,
    pub maluses: PathMaluses,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(id: &str) -> NavigationProfileBuilder {
        NavigationProfile::builder(id, EvaluatorKind::Ground)
    }

    fn overrides(entries: &[(&str, f32)]) -> PathMaluses {
        let mut maluses = PathMaluses::new();
        for (name, malus) in entries {
            maluses.set(name, *malus).unwrap();
        }
        maluses
    }

    #[test]
    fn key_ignores_malus_insertion_order_and_zero_sign() {
        let a = ground("ns:walker")
            .malus("fence", 1.0)
            .malus("door", -0.0)
            .build()
            .unwrap();
        let b = ground("ns:walker")
            .malus("door", 0.0)
            .malus("fence", 1.0)
            .build()
            .unwrap();
        assert_eq!(a.request_key(), b.request_key());
        assert_eq!(a, b);
    }

    #[test]
    fn setting_a_malus_twice_replaces_it() {
        let mut maluses = PathMaluses::new();
        maluses.set("fence", 2.0).unwrap();
        maluses.set("fence", 1.0).unwrap();
        assert_eq!(maluses.len(), 1);
        assert_eq!(maluses.get("fence"), Some(1.0));
    }

    #[test]
    fn different_mob_maluses_give_different_keys() {
        let profile = ground("ns:walker").malus("fence", 1.0).build().unwrap();
        let plain = profile.with_maluses(&PathMaluses::new());
        assert_eq!(plain, profile.request_key());

        let fearful = profile.with_maluses(&overrides(&[("fence", 8.0)]));
        let other = profile.with_maluses(&overrides(&[("fence", 4.0)]));
        assert_ne!(fearful, plain);
        assert_ne!(fearful, other);
        assert_eq!(fearful, profile.with_maluses(&overrides(&[("fence", 8.0)])));
    }

    #[test]
    fn overrides_keep_the_profiles_other_maluses() {
        let profile = ground("ns:walker")
            .malus("fence", 1.0)
            .malus("door", 2.0)
            .build()
            .unwrap();
        let key = profile.with_maluses(&overrides(&[("fence", 5.0)]));
        assert_eq!(key.maluses.get("fence"), Some(5.0));
        assert_eq!(key.maluses.get("door"), Some(2.0));
    }

    #[test]
    fn refuses_nan_and_infinite_maluses() {
        assert!(matches!(
            ground("ns:a").malus("x", f32::NAN).build(),
            Err(ProfileError::BadMalus { .. })
        ));
        assert!(matches!(
            ground("ns:a").malus("x", f32::INFINITY).build(),
            Err(ProfileError::BadMalus { .. })
        ));
        assert!(matches!(
            ground("ns:a").malus("x", f32::NEG_INFINITY).build(),
            Err(ProfileError::BadMalus { .. })
        ));
    }

    #[test]
    fn blocked_malus_is_a_normal_value() {
        let profile = ground("ns:a").malus("x", -1.0).build().unwrap();
        assert_eq!(profile.maluses().get("x"), Some(-1.0));
    }

    #[test]
    fn refuses_sixty_five_maluses() {
        let mut builder = ground("ns:a");
        for i in 0..MAX_MALUSES {
            builder = builder.malus(&format!("t{i:02}"), 1.0);
        }
        assert!(builder.clone().build().is_ok());
        assert_eq!(
            builder.malus("overflow", 1.0).build(),
            Err(ProfileError::TooManyMaluses)
        );
    }

    #[test]
    fn refuses_bad_ids() {
        for id in ["nocolon", "a:b:c", "A:b", ":x", "x:", "x:b c", "ns:\u{e9}"] {
            assert!(
                matches!(ground(id).build(), Err(ProfileError::BadId { .. })),
                "{id}"
            );
        }
        let long = format!("ns:{}", "a".repeat(62));
        assert!(matches!(
            ground(&long).build(),
            Err(ProfileError::BadId { .. })
        ));
        assert!(ground("ns:path/sub-1.x_y").build().is_ok());
    }

    #[test]
    fn refuses_bad_dimensions() {
        assert_eq!(
            ground("ns:a").height(0.0).build(),
            Err(ProfileError::BadDimension { field: "height" })
        );
        assert_eq!(
            ground("ns:a").width(f32::NAN).build(),
            Err(ProfileError::BadDimension { field: "width" })
        );
        assert_eq!(
            ground("ns:a").width(16.5).build(),
            Err(ProfileError::BadDimension { field: "width" })
        );
        assert_eq!(
            ground("ns:a").max_step(-0.1).build(),
            Err(ProfileError::BadDimension { field: "max_step" })
        );
        assert_eq!(
            ground("ns:a").max_drop(257).build(),
            Err(ProfileError::BadDimension { field: "max_drop" })
        );
        assert!(ground("ns:a").max_drop(256).build().is_ok());
    }

    #[test]
    fn destructive_abilities_are_detected() {
        let walk = Abilities::JUMP.with(Abilities::CLIMB).with(Abilities::SWIM);
        assert!(!walk.is_destructive());
        assert!(walk.contains(Abilities::CLIMB));
        assert!(!walk.contains(Abilities::DIG));
        assert!(!Abilities::NONE.is_destructive());
        for ability in [
            Abilities::BREAK_DOORS,
            Abilities::DIG,
            Abilities::BRIDGE,
            Abilities::PILLAR,
        ] {
            assert!(ability.is_destructive());
            assert!(Abilities::DESTRUCTIVE.contains(ability));
        }
        assert!(!Abilities::OPEN_DOORS.is_destructive());
        assert!(walk.union(Abilities::PILLAR).is_destructive());
    }
}
