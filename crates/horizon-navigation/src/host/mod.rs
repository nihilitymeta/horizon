//! The platform's integration with the engine's mob goals.
//!
//! The engine owns the goal trait and the registration seam; this module registers the opt-in herd behaviours
//! without the engine naming them. The planners and profiles themselves stay in the parent crate.

pub mod herd;
pub mod nav_intent;
pub mod nav_section;

pub use herd::{HerdAlarm, HerdMovement};
pub use nav_intent::VanillaNavigation;

use horizon_client_lib::mobs::Species;
use horizon_client_lib::mobs::goals::Goal;
use horizon_client_lib::mobs::platform_goals::{GoalSet, Provider};
use std::sync::Once;

static REGISTER: Once = Once::new();
static HERD_GOALS: HerdGoals = HerdGoals;

/// Registers the platform's extra goals with the engine. Call before worlds start; later calls do nothing.
pub fn register() {
    REGISTER.call_once(|| {
        horizon_client_lib::mobs::platform_goals::register(&HERD_GOALS);
    });
}

struct HerdGoals;

impl Provider for HerdGoals {
    fn goals(&self, set: GoalSet, _species: Species, mob_id: u32) -> Vec<Box<dyn Goal>> {
        match set {
            GoalSet::FarmAlarm => vec![Box::new(HerdAlarm::new(mob_id))],
            GoalSet::FarmMovement | GoalSet::EquineMovement => {
                vec![Box::new(HerdMovement::new(mob_id))]
            }
            _ => Vec::new(),
        }
    }
}
