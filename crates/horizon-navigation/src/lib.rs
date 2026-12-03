//! Navigation profiles: the immutable data that says how a kind of body moves through the world. A profile names its
//! evaluator, its body size and step/drop limits, what it may do (`Abilities`), its evaluator flags (`ProfileFlags`)
//! and the per-path-type maluses that price walking. `RequestKey` is the comparable identity of a profile, optionally
//! overlaid with one mob's own maluses, and `ProfileRegistry` holds a fixed set of profiles with stable handles.
//!
//! This crate holds data only. It has no game state and no dependencies beyond the standard library.

mod profile;
mod registry;

pub use profile::{
    Abilities, EvaluatorKind, MAX_MALUSES, NavigationProfile, NavigationProfileBuilder,
    PathMaluses, ProfileError, ProfileFlags, RequestKey,
};
pub use registry::{
    MAX_PROFILES, NavigationProfileId, ProfileRegistry, ProfileRegistryBuilder, RegistryError,
};
