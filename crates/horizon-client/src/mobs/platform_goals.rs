//! Engine-owned extension point for platform-provided mob goals.
//!
//! The engine builds every mob's vanilla goals and asks the registered platform providers for extra ones at
//! the points where those goals belong. The platform registers before worlds start; the engine never names a
//! platform crate or type. With no provider, registration adds nothing and vanilla behaviour is unchanged.

use super::Species;
use super::goals::{Goal, GoalSelector};
use std::sync::RwLock;

/// A slot in a species' goal list where the platform may add behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GoalSet {
    /// Farm-animal alarm, before the breed goal at the same priority.
    FarmAlarm,
    /// Farm-animal herd movement, before the stroll goal at the same priority.
    FarmMovement,
    /// Horse-family herd movement, before the stroll goal at the same priority.
    EquineMovement,
}

impl GoalSet {
    /// The vanilla goal priority this slot shares.
    pub const fn priority(self) -> i32 {
        match self {
            Self::FarmAlarm => 2,
            Self::FarmMovement => 5,
            Self::EquineMovement => 6,
        }
    }
}

/// A platform's extra goals for one slot. Implementations return an empty vector for slots they do not use.
pub trait Provider: Send + Sync {
    fn goals(&self, set: GoalSet, species: Species, mob_id: u32) -> Vec<Box<dyn Goal>>;
}

static PROVIDERS: RwLock<Vec<&'static dyn Provider>> = RwLock::new(Vec::new());

/// Registers a provider before worlds start. Registering the same provider twice is a no-op.
pub fn register(provider: &'static dyn Provider) {
    let mut providers = PROVIDERS.write().unwrap_or_else(|e| e.into_inner());
    if !providers
        .iter()
        .any(|existing| std::ptr::eq(*existing, provider))
    {
        providers.push(provider);
    }
}

/// Adds every provider's goals for `set` at its slot in `goals`.
pub(crate) fn add_to(goals: &mut GoalSelector, set: GoalSet, species: Species, mob_id: u32) {
    let extra: Vec<Box<dyn Goal>> = {
        let providers = PROVIDERS.read().unwrap_or_else(|e| e.into_inner());
        providers
            .iter()
            .flat_map(|provider| provider.goals(set, species, mob_id))
            .collect()
    };
    for goal in extra {
        goals.add_boxed(set.priority(), goal);
    }
}
