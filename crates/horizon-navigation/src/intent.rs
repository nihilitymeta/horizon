//! Navigation intents: what a first-party goal or behavior asks of the navigation service.
//!
//! An intent names a target, a registered profile, a planner policy and a speed; it never carries a path, a graph or
//! a planner handle. Every field is bounded and `validate` refuses what is not, so a service can trust an intent it
//! accepted. A [`NavigationService`] answers with a compact [`NavigationStatus`].
//!
//! This is an internal seam. It does not commit the public mod API, which will expose the shapes that prove out here.

use std::error::Error;
use std::fmt;

use crate::registry::NavigationProfileId;

/// Largest `speed` an intent may ask for, in the mob's own speed-modifier units.
pub const MAX_INTENT_SPEED: f64 = 16.0;
/// Largest accepted `reach` of an entity target, in blocks.
pub const MAX_ENTITY_REACH: u32 = 64;
/// Largest accepted coordinate magnitude of a position target.
pub const MAX_COORD: f64 = 3.0e7;

/// Which planner may serve an intent. `Auto` lets the service choose deterministically; the others pin it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PlannerPolicy {
    #[default]
    Auto,
    /// The vanilla local A*, the parity default.
    Vanilla,
    Hierarchical,
    SharedField,
}

/// A group a mob moves with. Opaque: its meaning belongs to the group layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupKey(pub u32);

/// Where the mob should go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavigationTarget {
    /// A point in the world.
    Position([f64; 3]),
    /// An entity at its current position; `reach` is how close counts as arrived.
    Entity { at: [f64; 3], reach: u32 },
}

/// One request to navigate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavigationIntent {
    pub target: NavigationTarget,
    pub profile: NavigationProfileId,
    pub policy: PlannerPolicy,
    pub group: Option<GroupKey>,
    pub speed: f64,
}

/// Why an intent is malformed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntentError {
    NotFinite(&'static str),
    OutOfRange(&'static str),
}

impl fmt::Display for IntentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFinite(what) => write!(f, "navigation intent {what} is not finite"),
            Self::OutOfRange(what) => write!(f, "navigation intent {what} is out of range"),
        }
    }
}

impl Error for IntentError {}

fn check_point(at: &[f64; 3]) -> Result<(), IntentError> {
    if at.iter().any(|v| !v.is_finite()) {
        return Err(IntentError::NotFinite("target"));
    }
    if at.iter().any(|v| v.abs() > MAX_COORD) {
        return Err(IntentError::OutOfRange("target"));
    }
    Ok(())
}

impl NavigationIntent {
    /// A position intent with the `Auto` policy and no group.
    pub fn to_position(profile: NavigationProfileId, at: [f64; 3], speed: f64) -> Self {
        Self {
            target: NavigationTarget::Position(at),
            profile,
            policy: PlannerPolicy::Auto,
            group: None,
            speed,
        }
    }

    pub fn validate(&self) -> Result<(), IntentError> {
        match &self.target {
            NavigationTarget::Position(at) => check_point(at)?,
            NavigationTarget::Entity { at, reach } => {
                check_point(at)?;
                if *reach > MAX_ENTITY_REACH {
                    return Err(IntentError::OutOfRange("reach"));
                }
            }
        }
        if !self.speed.is_finite() {
            return Err(IntentError::NotFinite("speed"));
        }
        if !(0.0..=MAX_INTENT_SPEED).contains(&self.speed) {
            return Err(IntentError::OutOfRange("speed"));
        }
        Ok(())
    }
}

/// The compact answer to an intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationStatus {
    /// A route started. `planner` is the planner that serves it.
    Started { planner: PlannerPolicy },
    /// The intent was well formed but no route could start (no path, or the target is unloaded).
    NoRoute,
    /// The intent was malformed or named an unknown profile.
    Rejected,
}

impl NavigationStatus {
    pub fn started(&self) -> bool {
        matches!(self, Self::Started { .. })
    }
}

/// Serves intents. The engine owns one implementation per mob world; first-party consumers submit through this trait
/// and never see planner objects.
pub trait NavigationService {
    /// Submits an intent for the mob the service is bound to. A malformed intent is `Rejected`, never a panic.
    fn navigate(&mut self, intent: &NavigationIntent) -> NavigationStatus;
    /// Stops the mob's current route, if any.
    fn stop(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{EvaluatorKind, NavigationProfile};
    use crate::registry::ProfileRegistry;

    fn profile_id() -> NavigationProfileId {
        let mut b = ProfileRegistry::builder();
        b.register(
            NavigationProfile::builder("ns:a", EvaluatorKind::Ground)
                .build()
                .unwrap(),
        )
        .unwrap();
        b.build().handle("ns:a").unwrap()
    }

    #[test]
    fn a_plain_position_intent_is_valid() {
        let i = NavigationIntent::to_position(profile_id(), [1.0, 64.0, -3.5], 1.0);
        assert_eq!(i.validate(), Ok(()));
        assert_eq!(i.policy, PlannerPolicy::Auto);
        assert_eq!(i.group, None);
    }

    #[test]
    fn non_finite_and_out_of_range_numbers_are_refused() {
        let p = profile_id();
        let bad = |at: [f64; 3], speed: f64| NavigationIntent::to_position(p, at, speed).validate();
        assert_eq!(
            bad([f64::NAN, 0.0, 0.0], 1.0),
            Err(IntentError::NotFinite("target"))
        );
        assert_eq!(
            bad([0.0, f64::INFINITY, 0.0], 1.0),
            Err(IntentError::NotFinite("target"))
        );
        assert_eq!(
            bad([4.0e7, 0.0, 0.0], 1.0),
            Err(IntentError::OutOfRange("target"))
        );
        assert_eq!(
            bad([0.0; 3], f64::NAN),
            Err(IntentError::NotFinite("speed"))
        );
        assert_eq!(bad([0.0; 3], -1.0), Err(IntentError::OutOfRange("speed")));
        assert_eq!(bad([0.0; 3], 17.0), Err(IntentError::OutOfRange("speed")));
    }

    #[test]
    fn entity_reach_is_capped() {
        let mut i = NavigationIntent::to_position(profile_id(), [0.0; 3], 1.0);
        i.target = NavigationTarget::Entity {
            at: [0.0; 3],
            reach: MAX_ENTITY_REACH,
        };
        assert_eq!(i.validate(), Ok(()));
        i.target = NavigationTarget::Entity {
            at: [0.0; 3],
            reach: MAX_ENTITY_REACH + 1,
        };
        assert_eq!(i.validate(), Err(IntentError::OutOfRange("reach")));
    }

    #[test]
    fn status_reports_started() {
        assert!(
            NavigationStatus::Started {
                planner: PlannerPolicy::Vanilla
            }
            .started()
        );
        assert!(!NavigationStatus::NoRoute.started());
        assert!(!NavigationStatus::Rejected.started());
    }
}
