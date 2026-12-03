//! The engine's own [`NavigationService`]: it serves a navigation intent with the mob's vanilla navigation.
//!
//! This is the parity default and the fallback every other planner falls back to. The intent's profile must be
//! registered, but a vanilla route is always shaped by the mob's own navigation kind and maluses, so the profile does
//! not change which path is found here. Planner policies that need an artifact the engine does not hold yet
//! (`SharedField`) are served by the vanilla planner and say so in the status. `Hierarchical` (and `Auto` for a far
//! goal) first plans a corridor over the loaded sections and heads for a waypoint along it, with the vanilla A* refining
//! the stretch; with no corridor it is the vanilla A* straight to the goal.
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

/// Beyond this many blocks `Auto` plans a corridor first; nearer goals are one ordinary A*.
const AUTO_HIERARCHICAL_BLOCKS: f64 = 64.0;
/// Sections down the corridor a hierarchical intent heads for before asking again.
const LOOKAHEAD_SECTIONS: usize = 2;
/// Abstract nodes one intent may expand.
const CORRIDOR_BUDGET: usize = 512;

impl VanillaNavigation<'_, '_> {
    /// The waypoint on a planned corridor to `goal`, when the policy asks for one (`Hierarchical`, or `Auto` for a far
    /// goal) and a corridor exists. `None` means "use the vanilla A* straight to the goal": no corridor is not an error,
    /// it is the parity default.
    fn corridor_waypoint(&self, intent: &NavigationIntent, goal: [f64; 3]) -> Option<[f64; 3]> {
        let profile = self.registry.by_handle(intent.profile)?;
        let pos = self.mob.position;
        let far = (goal[0] - pos.x).hypot(goal[2] - pos.z) > AUTO_HIERARCHICAL_BLOCKS;
        match intent.policy {
            PlannerPolicy::Hierarchical => {}
            PlannerPolicy::Auto if far => {}
            _ => return None,
        }
        let block = |p: [f64; 3]| {
            [
                p[0].floor() as i32,
                p[1].floor() as i32,
                p[2].floor() as i32,
            ]
        };
        let from = block([pos.x, pos.y, pos.z]);
        let to = block(goal);
        let wp = super::nav_section::next_waypoint(
            self.world,
            profile,
            from,
            to,
            LOOKAHEAD_SECTIONS,
            CORRIDOR_BUDGET,
        )
        .ok()?;
        // Already in the goal's own section: nothing to gain over the direct search.
        if wp[0] >> 4 == to[0] >> 4 && wp[2] >> 4 == to[2] >> 4 {
            return None;
        }
        Some([
            f64::from(wp[0]) + 0.5,
            f64::from(wp[1]),
            f64::from(wp[2]) + 0.5,
        ])
    }
}

impl NavigationService for VanillaNavigation<'_, '_> {
    fn navigate(&mut self, intent: &NavigationIntent) -> NavigationStatus {
        if intent.validate().is_err() || self.registry.by_handle(intent.profile).is_none() {
            return NavigationStatus::Rejected;
        }
        let started = match intent.target {
            NavigationTarget::Position(at) => {
                if let Some(waypoint) = self.corridor_waypoint(intent, at)
                    && self.mob.nav_move_to(self.world, waypoint, intent.speed)
                {
                    return NavigationStatus::Started {
                        planner: PlannerPolicy::Hierarchical,
                    };
                }
                self.mob.nav_move_to(self.world, at, intent.speed)
            }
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

    #[test]
    fn a_hierarchical_intent_heads_for_a_corridor_waypoint_and_falls_back_without_one() {
        use crate::mobs::nav_section::tests::wide_shelf as shelf;
        use crate::mobs::world::with_built_test_world;
        let (registry, profile) = registry();
        let mut kind = None;
        with_built_test_world(&[], shelf, |_, types| {
            kind = Some(Arc::new(types.types["minecraft:cow"].clone()));
        });
        let Some(kind) = kind else { return };
        with_built_test_world(&[], shelf, |w, _| {
            let mut mob = Mob::new(1, kind.clone(), Vec3::new(-13.5, 64.0, 8.5), 0.0);
            mob.on_ground = true;
            let mut far = NavigationIntent::to_position(profile, [90.5, 64.0, 8.5], 1.0);
            far.policy = PlannerPolicy::Hierarchical;
            let mut service = VanillaNavigation::new(&mut mob, w, &registry);
            assert_eq!(
                service.navigate(&far),
                NavigationStatus::Started {
                    planner: PlannerPolicy::Hierarchical
                }
            );
            let waypoint = mob.ai.nav.target_pos.expect("it set off");
            assert!(
                (16..32).contains(&waypoint[0]),
                "two sections of lookahead from section -1 is section 1, not the goal's section 5: {waypoint:?}"
            );

            // Vanilla policy, and a goal in the mob's own section, go straight to the goal.
            let mut mob = Mob::new(2, kind.clone(), Vec3::new(-13.5, 64.0, 8.5), 0.0);
            mob.on_ground = true;
            let mut service = VanillaNavigation::new(&mut mob, w, &registry);
            let mut direct = far;
            direct.policy = PlannerPolicy::Vanilla;
            assert_eq!(
                service.navigate(&direct),
                NavigationStatus::Started {
                    planner: PlannerPolicy::Vanilla
                }
            );
            assert_eq!(mob.ai.nav.target_pos, Some([90, 64, 8]));
        });
    }
}
