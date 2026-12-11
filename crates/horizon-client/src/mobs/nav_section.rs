//! Builds the dense per-section navigation artifact (`horizon_navigation::SectionArtifact`) from the loaded world.
//!
//! Every cell is classified by the vanilla `Finder` for a body built from the profile, so the artifact and the local
//! evaluator share one source of truth for what is a wall. Only a section whose chunk is loaded is built: nothing here
//! loads terrain. The passable table is the profile's own: a kind with a negative malus is a kind it cannot occupy.
use super::MobWorld;
use super::path::{Evaluator, Finder, PATH_TYPES, PathMob, PathType};
use horizon_core::geometry::Vec3;
use horizon_navigation::{
    Abilities, Body, CELLS, CorridorError, CorridorNode, EDGE, EvaluatorKind, NO_COMPONENT,
    NavigationProfile, ProfileFlags, SectionArtifact, SectionGraph, SectionPos, SectionSource,
    cell_index, plan_corridor,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The vanilla evaluator that serves a profile's kind.
fn evaluator(kind: EvaluatorKind) -> Evaluator {
    match kind {
        EvaluatorKind::Ground | EvaluatorKind::WallClimber => Evaluator::Walk,
        EvaluatorKind::Water => Evaluator::Swim { breach: false },
        EvaluatorKind::Flying => Evaluator::Fly,
        EvaluatorKind::Amphibious => Evaluator::Amphibious {
            prefers_shallow: false,
        },
        // `EvaluatorKind` is non-exhaustive: a kind added later is served by the ground evaluator until it has one.
        _ => Evaluator::Walk,
    }
}

/// A body for the profile, standing nowhere: classification depends on its flags and size, not its position.
fn body(profile: &NavigationProfile) -> PathMob {
    let flags = profile.flags();
    let mut malus = [None; PATH_TYPES];
    for (name, value) in profile.maluses().iter() {
        // The profile names kinds as vanilla does (`"WATER"`); a name `from_name` does not know is ignored.
        let kind = PathType::from_name(name);
        if kind != PathType::Blocked {
            malus[kind as usize] = Some(value);
        }
    }
    PathMob {
        position: Vec3::ZERO,
        width: profile.width(),
        height: profile.height(),
        on_ground: true,
        in_water: false,
        max_up_step: profile.max_step(),
        max_fall_distance: profile.max_drop() as i32,
        malus,
        can_float: flags.contains(ProfileFlags::CAN_FLOAT),
        can_open_doors: profile.abilities().contains(Abilities::OPEN_DOORS),
        can_pass_doors: true,
        can_walk_over_fences: flags.contains(ProfileFlags::FENCE_WALKING),
        stands_on_lava: flags.contains(ProfileFlags::STAND_ON_LAVA),
        // A profile's body belongs to no creaking heart (`Creaking.HomeNodeEvaluator`).
        home: None,
    }
}

/// True when a mod's positional path-type hook is active in this world. A hook may read any block, so an artifact
/// built under one is not safe to reuse after an unrelated block change: such a level must run in
/// `PathRulesMode::Conservative` (see `SectionRevisions`), and `build_section` refuses to build for it.
pub fn positional_hooks_active(w: &MobWorld) -> bool {
    w.mob_hooks.is_some()
}

/// The artifact of `section` for `profile`, or `None` when its chunk is not loaded or a positional path-type hook is
/// active (`positional_hooks_active`): only cache-safe classification becomes a reusable artifact.
pub fn build_section(
    w: &MobWorld,
    profile: &NavigationProfile,
    section: SectionPos,
) -> Option<SectionArtifact> {
    if positional_hooks_active(w) {
        return None;
    }
    w.world.chunks.get_chunk(section.x, section.z)?;
    let mob = body(profile);
    let finder = Finder::new(w, &mob, evaluator(profile.evaluator()));
    let mut types = Box::new([0u8; CELLS]);
    for y in 0..EDGE {
        for z in 0..EDGE {
            for x in 0..EDGE {
                let at = finder.path_type_at(
                    section.x * 16 + x as i32,
                    section.y * 16 + y as i32,
                    section.z * 16 + z as i32,
                );
                types[cell_index(x, y, z)] = at as u8;
            }
        }
    }
    let passable: Vec<bool> = PathType::ALL.iter().map(|t| mob.malus(*t) >= 0.0).collect();
    Some(SectionArtifact::build(types, &passable))
}

/// The kinds a ground body stands in: the evaluator's `Walkable`.
fn standable_table() -> Vec<bool> {
    let mut table = vec![false; PATH_TYPES];
    table[PathType::Walkable as usize] = true;
    table
}

/// Section graphs of the loaded world for one profile, built on first use and kept for the length of one plan.
pub struct WorldSections<'a, 'w> {
    w: &'a MobWorld<'w>,
    profile: &'a NavigationProfile,
    standable: Vec<bool>,
    graphs: HashMap<SectionPos, Option<Arc<SectionGraph>>>,
}

impl<'a, 'w> WorldSections<'a, 'w> {
    pub fn new(w: &'a MobWorld<'w>, profile: &'a NavigationProfile) -> Self {
        Self {
            w,
            profile,
            standable: standable_table(),
            graphs: HashMap::new(),
        }
    }

    fn body(&self) -> Body<'_> {
        Body {
            standable: &self.standable,
            height: (self.profile.height().ceil() as u8).max(1),
            max_step: self.profile.max_step().ceil() as u8,
        }
    }

    /// The corridor node of the standing cell at or just below/above `block`, if it is standable.
    pub fn node_at(&mut self, block: [i32; 3]) -> Option<CorridorNode> {
        for dy in [0, -1, 1] {
            let y = block[1] + dy;
            let section = SectionPos::from_block(block[0], y, block[2]);
            let graph = self.graph(section)?;
            let (x, ly, z) = (
                (block[0] & 15) as usize,
                (y & 15) as usize,
                (block[2] & 15) as usize,
            );
            let component = graph.component(x, ly, z);
            if component != NO_COMPONENT {
                return Some(CorridorNode { section, component });
            }
        }
        None
    }

    /// A block in `node`'s component nearest the section's centre: a place to head for that the evaluator can walk to.
    pub fn waypoint(&mut self, node: CorridorNode) -> Option<[i32; 3]> {
        let graph = self.graph(node.section)?;
        let mut best: Option<(i32, [usize; 3])> = None;
        for y in 0..EDGE {
            for z in 0..EDGE {
                for x in 0..EDGE {
                    if graph.component(x, y, z) != node.component {
                        continue;
                    }
                    let d = (x as i32 - 8).pow(2) + (z as i32 - 8).pow(2);
                    if best.is_none_or(|(b, _)| d < b) {
                        best = Some((d, [x, y, z]));
                    }
                }
            }
        }
        let (_, [x, y, z]) = best?;
        Some([
            node.section.x * 16 + x as i32,
            node.section.y * 16 + y as i32,
            node.section.z * 16 + z as i32,
        ])
    }
}

impl SectionSource for WorldSections<'_, '_> {
    fn graph(&mut self, section: SectionPos) -> Option<Arc<SectionGraph>> {
        if let Some(known) = self.graphs.get(&section) {
            return known.clone();
        }
        let built = build_section(self.w, self.profile, section)
            .map(|a| Arc::new(SectionGraph::build(&a, self.body())));
        self.graphs.insert(section, built.clone());
        built
    }
}

/// The block to head for next on a long route from `from` to `to`: the waypoint `lookahead` sections down the planned
/// corridor (or the goal's own section when that is nearer). The caller walks there with the ordinary navigation,
/// which refines the route at block level, and asks again on arrival. `Err` says why no corridor exists, so the caller can
/// fall back to vanilla's single A*.
pub fn next_waypoint(
    w: &MobWorld,
    profile: &NavigationProfile,
    from: [i32; 3],
    to: [i32; 3],
    lookahead: usize,
    max_expansions: usize,
) -> Result<[i32; 3], CorridorError> {
    let mut sections = WorldSections::new(w, profile);
    let (Some(start), Some(goal)) = (sections.node_at(from), sections.node_at(to)) else {
        return Err(CorridorError::Unloaded);
    };
    let step = profile.max_step().ceil() as u8;
    let corridor = plan_corridor(&mut sections, start, goal, step, max_expansions)?;
    let index = lookahead.clamp(1, corridor.nodes.len().saturating_sub(1).max(1));
    let node = corridor.nodes[index.min(corridor.nodes.len() - 1)];
    sections.waypoint(node).ok_or(CorridorError::Unloaded)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::mobs::world::with_built_test_world;
    use horizon_navigation::NavigationProfile;
    use std::sync::Arc;

    pub(in crate::mobs) fn shelf(
        world: &mut crate::world::World,
        registry: &horizon_world::registry::BlockRegistry,
    ) {
        let grass = registry.default_state("minecraft:grass_block").unwrap();
        let stone = registry.default_state("minecraft:stone").unwrap();
        for cx in -1..2 {
            for cz in -1..2 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(crate::chunk::Chunk::empty(cx, cz)));
            }
        }
        for x in -16..32 {
            for z in -16..32 {
                world.set(x, 63, z, grass).unwrap();
            }
        }
        // A two-block pillar, so the section holds a wall as well as a floor.
        for y in 64..66 {
            world.set(5, y, 5, stone).unwrap();
        }
    }

    /// A floor 112 blocks long (sections -1 to 5) and one section wide, for routes that need several hops.
    pub(in crate::mobs) fn wide_shelf(
        world: &mut crate::world::World,
        registry: &horizon_world::registry::BlockRegistry,
    ) {
        let grass = registry.default_state("minecraft:grass_block").unwrap();
        for cx in -1..6 {
            for cz in -1..2 {
                world
                    .chunks
                    .insert((cx, cz), Arc::new(crate::chunk::Chunk::empty(cx, cz)));
            }
        }
        for x in -16..96 {
            for z in -16..32 {
                world.set(x, 63, z, grass).unwrap();
            }
        }
    }

    #[test]
    fn the_artifact_agrees_with_the_evaluator_cell_by_cell() {
        let ground = NavigationProfile::builder("ns:g", EvaluatorKind::Ground)
            .build()
            .unwrap();
        let mut checked = false;
        with_built_test_world(&[], shelf, |w, _| {
            let section = SectionPos::new(0, 3, 0); // y 48..63: stone-free floor level at local y 15
            let upper = SectionPos::new(0, 4, 0); // y 64..79: the pillar and the air above the floor
            let (a, b) = (
                build_section(w, &ground, section).expect("loaded"),
                build_section(w, &ground, upper).expect("loaded"),
            );
            let mob = body(&ground);
            let finder = Finder::new(w, &mob, Evaluator::Walk);
            for (artifact, sy) in [(&a, 3), (&b, 4)] {
                for y in 0..16usize {
                    for z in 0..16usize {
                        for x in 0..16usize {
                            let kind = finder.path_type_at(x as i32, sy * 16 + y as i32, z as i32);
                            assert_eq!(
                                artifact.kind(x, y, z),
                                kind as u8,
                                "cell {x},{y},{z} of section y {sy}"
                            );
                        }
                    }
                }
            }
            // Spot checks that are independent of the evaluator: the pillar is a wall, the floor above grass walks.
            assert!(
                b.is_blocked(5, 0, 5) && b.is_blocked(5, 1, 5),
                "pillar cells"
            );
            assert_eq!(b.kind(8, 0, 8), PathType::Walkable as u8, "air over grass");
            assert!(!b.is_blocked(8, 0, 8));
            assert_eq!(b.clearance(8, 0, 8), 16);
            assert!(b.clearance_is_open_topped(8, 0, 8));
            assert_eq!(b.clearance(5, 2, 5), 14, "above the pillar");
            checked = true;
        });
        let _ = checked;
    }

    #[test]
    fn the_portal_graph_of_a_real_section_walks_around_a_pillar_and_links_to_its_neighbour() {
        use horizon_navigation::{Body, Face, NO_COMPONENT, SectionGraph, link_sections};
        let ground = NavigationProfile::builder("ns:g", EvaluatorKind::Ground)
            .build()
            .unwrap();
        with_built_test_world(&[], shelf, |w, _| {
            let mut standable = vec![false; PATH_TYPES];
            standable[PathType::Walkable as usize] = true;
            let body = Body {
                standable: &standable,
                height: 2,
                max_step: 1,
            };
            let graph = |x: i32| {
                let a = build_section(w, &ground, SectionPos::new(x, 4, 0)).expect("loaded");
                SectionGraph::build(&a, body)
            };
            let (g0, g1) = (graph(0), graph(1));
            // The floor around the pillar is one region. The pillar's own cells are walls, and its top, two blocks
            // above the floor and out of a one-block step, is an island of its own.
            assert_eq!(g0.component_count(), 2);
            assert_eq!(g0.component(5, 0, 5), NO_COMPONENT);
            assert_eq!(g0.component(5, 1, 5), NO_COMPONENT);
            assert_eq!(g0.component(8, 0, 8), 0);
            assert_ne!(g0.component(5, 2, 5), NO_COMPONENT);
            assert_ne!(g0.component(5, 2, 5), g0.component(8, 0, 8));
            assert_eq!(link_sections(&g0, Face::East, &g1, 0, 1), [(0, 0)]);
        });
    }

    #[test]
    fn an_unloaded_section_builds_nothing() {
        let ground = NavigationProfile::builder("ns:g", EvaluatorKind::Ground)
            .build()
            .unwrap();
        with_built_test_world(&[], shelf, |w, _| {
            assert!(build_section(w, &ground, SectionPos::new(40, 4, 40)).is_none());
        });
    }

    #[test]
    fn a_long_route_heads_for_a_waypoint_a_section_down_the_corridor() {
        let ground = NavigationProfile::builder("ns:g", EvaluatorKind::Ground)
            .build()
            .unwrap();
        with_built_test_world(&[], shelf, |w, _| {
            // From the west edge of the loaded shelf to its east edge: sections x -1, 0, 1 on the standing layer.
            let from = [-14, 64, 8];
            let to = [28, 64, 8];
            let one = next_waypoint(w, &ground, from, to, 1, 200).expect("a corridor");
            assert!(
                (0..16).contains(&one[0]),
                "one section on is section 0: {one:?}"
            );
            assert_eq!(one[1], 64, "at standing height");
            let far = next_waypoint(w, &ground, from, to, 9, 200).expect("a corridor");
            assert!(
                (16..32).contains(&far[0]),
                "a long lookahead stops at the goal's section: {far:?}"
            );
            // An unloaded goal, and a search with no budget, are refused with their own reasons.
            assert_eq!(
                next_waypoint(w, &ground, from, [900, 64, 8], 1, 200),
                Err(CorridorError::Unloaded)
            );
            assert_eq!(
                next_waypoint(w, &ground, from, to, 1, 0),
                Err(CorridorError::OutOfBudget)
            );
        });
    }
}
