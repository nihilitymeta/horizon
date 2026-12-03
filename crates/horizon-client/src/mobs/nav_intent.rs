//! The engine's own [`NavigationService`]: it serves a navigation intent with the mob's vanilla navigation.
//!
//! This is the parity default and the fallback every other planner falls back to. The intent's profile must be
//! registered, but a vanilla route is always shaped by the mob's own navigation kind and maluses, so the profile does
//! not change which path is found here. Planner policies that need an artifact the engine does not hold yet
//! (`Hierarchical`, `SharedField`) are served by the vanilla planner and say so in the status.
use super::{Mob, MobWorld};
use horizon_navigation::{
    NavigationIntent, NavigationService, NavigationStatus, NavigationTarget, PlannerPolicy,
    ProfileRegistry,
};

/// Serves intents for one mob, in one tick, with vanilla navigation.
pub struct VanillaNavigation<'a, 'w> {
    mob: &'a mut Mob,
    world: &'a MobWorld<'w>,
    registry: &'a ProfileRegistry,
}

impl<'a, 'w> VanillaNavigation<'a, 'w> {
    pub fn new(mob: &'a mut Mob, world: &'a MobWorld<'w>, registry: &'a ProfileRegistry) -> Self {
        Self {
            mob,
            world,
            registry,
        }
    }
}

impl NavigationService for VanillaNavigation<'_, '_> {
    fn navigate(&mut self, intent: &NavigationIntent) -> NavigationStatus {
        if intent.validate().is_err() || self.registry.by_handle(intent.profile).is_none() {
            return NavigationStatus::Rejected;
        }
        let started = match intent.target {
            NavigationTarget::Position(at) => self.mob.nav_move_to(self.world, at, intent.speed),
            NavigationTarget::Entity { at, reach } => {
                // `reach` is capped at `MAX_ENTITY_REACH` by `validate`, so it fits in `i32`.
                self.mob
                    .nav_move_to_entity(self.world, at, reach as i32, intent.speed)
            }
        };
        if started {
            NavigationStatus::Started {
                planner: PlannerPolicy::Vanilla,
            }
        } else {
            NavigationStatus::NoRoute
        }
    }

    fn stop(&mut self) {
        self.mob.nav_stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::EntityRandom;
    use crate::mobs::allay::register;
    use crate::mobs::world::with_test_world;
    use horizon_core::geometry::Vec3;
    use horizon_core::random::LegacyRandom;
    use horizon_navigation::{
        EvaluatorKind, NavigationProfile, NavigationProfileId, NavigationTarget,
    };
    use std::sync::Arc;

    fn registry() -> (ProfileRegistry, NavigationProfileId) {
        let mut builder = ProfileRegistry::builder();
        builder
            .register(
                NavigationProfile::builder("ns:fly", EvaluatorKind::Ground)
                    .build()
                    .unwrap(),
            )
            .unwrap();
        let registry = builder.build();
        let id = registry.handle("ns:fly").unwrap();
        (registry, id)
    }

    #[test]
    fn an_intent_starts_stops_and_is_refused_like_the_vanilla_calls() {
        let (registry, profile) = registry();
        with_test_world(&[], |w, types| {
            let kind = Arc::new(types.types["minecraft:allay"].clone());
            let mut mob = Mob::with_random(
                1,
                kind,
                Vec3::new(0.5, 64.0, 0.5),
                0.0,
                EntityRandom::own(LegacyRandom::new(1)),
            );
            register(&mut mob);
            let mut service = VanillaNavigation::new(&mut mob, w, &registry);

            let intent = NavigationIntent::to_position(profile, [5.5, 64.0, 0.5], 1.0);
            assert_eq!(
                service.navigate(&intent),
                NavigationStatus::Started {
                    planner: PlannerPolicy::Vanilla
                }
            );
            service.stop();

            let mut bad = intent;
            bad.speed = f64::NAN;
            assert_eq!(service.navigate(&bad), NavigationStatus::Rejected);
            let mut bad = intent;
            bad.target = NavigationTarget::Position([f64::INFINITY, 0.0, 0.0]);
            assert_eq!(service.navigate(&bad), NavigationStatus::Rejected);

            assert!(mob.ai.nav.is_done(), "stop cleared the route");
        });
    }

    #[test]
    fn an_unregistered_profile_is_rejected() {
        let (registry, _) = registry();
        let id = {
            let mut b = ProfileRegistry::builder();
            for n in ["ns:a", "ns:b"] {
                b.register(
                    NavigationProfile::builder(n, EvaluatorKind::Ground)
                        .build()
                        .unwrap(),
                )
                .unwrap();
            }
            let r = b.build();
            r.handle("ns:b").unwrap()
        };
        with_test_world(&[], |w, types| {
            let kind = Arc::new(types.types["minecraft:allay"].clone());
            let mut mob = Mob::with_random(
                1,
                kind,
                Vec3::new(0.5, 64.0, 0.5),
                0.0,
                EntityRandom::own(LegacyRandom::new(1)),
            );
            register(&mut mob);
            let mut service = VanillaNavigation::new(&mut mob, w, &registry);
            // Handle 1 exists only in the two-profile registry, not in this one-profile registry.
            let intent = NavigationIntent::to_position(id, [5.5, 64.0, 0.5], 1.0);
            assert_eq!(service.navigate(&intent), NavigationStatus::Rejected);
        });
    }
}
