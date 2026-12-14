//! Navigation profiles: the immutable data that says how a kind of body moves through the world. A profile names its
//! evaluator, its body size and step/drop limits, what it may do (`Abilities`), its evaluator flags (`ProfileFlags`)
//! and the per-path-type maluses that price walking. `RequestKey` is the comparable identity of a profile, optionally
//! overlaid with one mob's own maluses, and `ProfileRegistry` holds a fixed set of profiles with stable handles.
//!
//! `SectionRevisions` and `ProfileCache` say when a per-section artifact built for a profile is still valid: a block
//! change bumps the sections within body reach, and a level with an unrestricted path-type hook falls back to bumping
//! one level-wide generation on every write.
//!
//! The crate is platform-layer: it supplies the planners and the opt-in herd behaviour, and registers its goals
//! through the engine's goal-provider seam. The engine never depends on it.

mod alarm;
mod artifact;
mod avoidance;
mod cache;
mod corridor;
mod formation;
mod graph;
mod group;
pub mod host;
mod intent;
mod profile;
mod registry;
mod revision;
mod steering;

pub use alarm::{AlarmGroup, AlarmParams, Alarmed, StepReport};
pub use artifact::{CELLS, EDGE, SectionArtifact, index as cell_index};
pub use avoidance::{Agent, AvoidParams, avoid, reactive_push};
pub use cache::ProfileCache;
pub use corridor::{
    Corridor, CorridorError, HOP_COST, LAYER_COST, Node as CorridorNode, SectionSource,
    plan_corridor,
};
pub use formation::{
    Formation, FormationError, FormationShape, MAX_FORMATION_MEMBERS, SlotCommand, SlotFollow,
    slot_position,
};
pub use graph::{Body, Face, NONE as NO_COMPONENT, Portal, SectionGraph, link as link_sections};
pub use group::{
    CELL_SIZE, GroupMembers, JoinError, MAX_CANDIDATES, MAX_GROUP_MEMBERS, MAX_NEIGHBOR_RADIUS,
    MAX_NEIGHBORS, Neighbor, NeighborGrid, NeighborResult,
};
pub use host::register;
pub use intent::{
    GroupKey, IntentError, MAX_COORD, MAX_ENTITY_REACH, MAX_INTENT_SPEED, NavigationIntent,
    NavigationService, NavigationStatus, NavigationTarget, PlannerPolicy,
};
pub use profile::{
    Abilities, EvaluatorKind, MAX_MALUSES, NavigationProfile, NavigationProfileBuilder,
    PathMaluses, ProfileError, ProfileFlags, RequestKey,
};
pub use registry::{
    MAX_PROFILES, NavigationProfileId, ProfileRegistry, ProfileRegistryBuilder, RegistryError,
};
pub use revision::{MAX_REACH, PathRulesMode, SECTION_SIZE, SectionPos, SectionRevisions, Stamp};
pub use steering::{LeaderState, NeighborState, Steering, SteeringParams, drift_target, steer};
