//! Fixed navigation workloads over the vanilla A* in `path.rs`. Every workload
//! is deterministic (no RNG) and prints one `nav_fixture` line with the counters
//! of the search it measured. Wall-clock time covers only `Finder::find`.
//!
//! The "action space" workload is not here: no action-space evaluator exists yet.

use crate::chunk::Chunk;
use crate::mobs::MobWorld;
use crate::mobs::path::{
    Evaluator, Finder, FinderStats, PATH_TYPES, Path, PathMob, thread_buffers_heap_bytes,
};
use crate::mobs::world::with_built_test_world;
use horizon_core::geometry::Vec3;
use horizon_world::registry::{BlockRegistry, BlockStateId};
use std::sync::Arc;
use std::time::Instant;

const FLOOR_Y: i32 = 63;
const MAX_VISITED: i32 = 8192;
/// Vanilla A* needs about 16k expansions for the 40x20x40 swim volume (see the report line).
const SWIM_VISITED: i32 = 65536;

fn stone(registry: &BlockRegistry) -> BlockStateId {
    registry.default_state("minecraft:stone").unwrap()
}

fn water(registry: &BlockRegistry) -> BlockStateId {
    registry.default_state("minecraft:water").unwrap()
}

fn load_chunks(world: &mut crate::world::World, lo: i32, hi: i32) {
    for cx in lo..=hi {
        for cz in lo..=hi {
            world
                .chunks
                .insert((cx, cz), Arc::new(Chunk::empty(cx, cz)));
        }
    }
}

/// A flat 64x64 stone floor with its top at `FLOOR_Y`, x and z in 0..64.
fn build_floor(world: &mut crate::world::World, stone: BlockStateId) {
    load_chunks(world, -1, 4);
    for x in 0..64 {
        for z in 0..64 {
            world.set(x, FLOOR_Y, z, stone).unwrap();
        }
    }
}

fn mob_at(position: Vec3, width: f32, height: f32, in_water: bool) -> PathMob {
    PathMob {
        position,
        width,
        height,
        on_ground: true,
        in_water,
        max_up_step: 0.6,
        max_fall_distance: 3,
        malus: [None; PATH_TYPES],
        can_float: true,
        can_open_doors: false,
        can_pass_doors: true,
        can_walk_over_fences: false,
        stands_on_lava: false,
        home: None,
    }
}

fn ground_mob(x: f64, z: f64) -> PathMob {
    mob_at(Vec3::new(x, 64.0, z), 0.6, 1.8, false)
}

struct Search {
    path: Option<Path>,
    stats: FinderStats,
    micros: u128,
}

fn search(
    w: &MobWorld<'_>,
    mob: &PathMob,
    eval: Evaluator,
    goal: &[[i32; 3]],
    max_len: f32,
    max_visited: i32,
) -> Search {
    let mut finder = Finder::new(w, mob, eval);
    let started = Instant::now();
    let path = finder.find(goal, max_len, 0, max_visited);
    let micros = started.elapsed().as_micros();
    Search {
        path,
        stats: finder.stats(),
        micros,
    }
}

fn found(s: &Search) -> bool {
    s.path.as_ref().is_some_and(|p| p.reached)
}

fn len(s: &Search) -> usize {
    s.path.as_ref().map_or(0, |p| p.nodes.len())
}

fn check(name: &str, s: &Search, max_visited: i32) {
    assert!(found(s), "{name}: no path found where one exists");
    assert!(
        s.stats.expanded < max_visited as u32,
        "{name}: expansions {} reached the cap {max_visited}",
        s.stats.expanded
    );
}

fn report(name: &str, found: bool, len: usize, stats: FinderStats, micros: u128) {
    println!(
        "nav_fixture {name}: found={found} len={len} expanded={} pushed={} peak_open={} micros={micros}",
        stats.expanded, stats.pushed, stats.peak_open
    );
}

fn report_search(name: &str, s: &Search) {
    report(name, found(s), len(s), s.stats, s.micros);
}

/// (a) Straight run across the open floor, 48 blocks.
fn ground_open() -> bool {
    with_built_test_world(
        &[],
        |world, registry| build_floor(world, stone(registry)),
        |w, _| {
            let mob = ground_mob(0.5, 0.5);
            let s = search(w, &mob, Evaluator::Walk, &[[48, 64, 0]], 96.0, MAX_VISITED);
            report_search("ground_open", &s);
            check("ground_open", &s, MAX_VISITED);
        },
    )
}

/// (b) A stone wall at x=24 with one gap at z=40: the route must detour.
fn ground_wall() -> bool {
    with_built_test_world(
        &[],
        |world, registry| {
            let stone = stone(registry);
            build_floor(world, stone);
            for y in 64..=66 {
                for z in 0..64 {
                    if z != 40 {
                        world.set(24, y, z, stone).unwrap();
                    }
                }
            }
        },
        |w, _| {
            let mob = ground_mob(8.5, 4.5);
            let s = search(w, &mob, Evaluator::Walk, &[[40, 64, 4]], 256.0, MAX_VISITED);
            report_search("ground_wall", &s);
            check("ground_wall", &s, MAX_VISITED);
        },
    )
}

/// (c) Thirty-two ground mobs from different starts to one goal, in turn.
fn ground_crowd() -> bool {
    with_built_test_world(
        &[],
        |world, registry| build_floor(world, stone(registry)),
        |w, _| {
            let (mut len_sum, mut stats, mut micros) = (0, FinderStats::default(), 0);
            let mut all_found = true;
            for i in 0..32 {
                let x = 2 + (i % 8) * 6;
                let z = 2 + (i / 8) * 6;
                let mob = ground_mob(f64::from(x) + 0.5, f64::from(z) + 0.5);
                let s = search(
                    w,
                    &mob,
                    Evaluator::Walk,
                    &[[60, 64, 60]],
                    128.0,
                    MAX_VISITED,
                );
                check("ground_crowd", &s, MAX_VISITED);
                all_found &= found(&s);
                len_sum += len(&s);
                stats.expanded += s.stats.expanded;
                stats.pushed += s.stats.pushed;
                stats.peak_open = stats.peak_open.max(s.stats.peak_open);
                micros += s.micros;
            }
            report("ground_crowd", all_found, len_sum, stats, micros);
        },
    )
}

/// (d) Find a path, make one block on it solid, then find again on the edited world.
fn ground_churn() -> bool {
    let mut blocked: Option<[i32; 3]> = None;
    let before = with_built_test_world(
        &[],
        |world, registry| build_floor(world, stone(registry)),
        |w, _| {
            let mob = ground_mob(0.5, 0.5);
            let s = search(w, &mob, Evaluator::Walk, &[[48, 64, 0]], 96.0, MAX_VISITED);
            check("ground_churn (before edit)", &s, MAX_VISITED);
            let path = s.path.as_ref().expect("path before the edit");
            let mid = &path.nodes[path.nodes.len() / 2];
            blocked = Some([mid.x, mid.y, mid.z]);
        },
    );
    let Some(edit) = blocked.filter(|_| before) else {
        return false;
    };
    with_built_test_world(
        &[],
        |world, registry| {
            build_floor(world, stone(registry));
            world
                .set(edit[0], edit[1], edit[2], stone(registry))
                .unwrap();
        },
        |w, _| {
            let mob = ground_mob(0.5, 0.5);
            let s = search(w, &mob, Evaluator::Walk, &[[48, 64, 0]], 96.0, MAX_VISITED);
            check("ground_churn", &s, MAX_VISITED);
            let detours = s
                .path
                .as_ref()
                .is_some_and(|p| p.nodes.iter().all(|n| [n.x, n.y, n.z] != edit));
            assert!(
                detours,
                "churn: the re-found path still uses the edited block"
            );
            report_search("ground_churn", &s);
        },
    )
}

/// (e) Flying through open air, 48 blocks on each axis (diagonal).
fn air_fly() -> bool {
    with_built_test_world(
        &[],
        |world, _| load_chunks(world, -1, 4),
        |w, _| {
            let mob = mob_at(Vec3::new(0.5, 70.0, 0.5), 0.6, 0.6, false);
            let s = search(w, &mob, Evaluator::Fly, &[[48, 70, 48]], 128.0, MAX_VISITED);
            report_search("air_fly", &s);
            check("air_fly", &s, MAX_VISITED);
        },
    )
}

/// (f) Swimming through a 40x20x40 water volume standing on stone.
fn water_swim() -> bool {
    with_built_test_world(
        &[],
        |world, registry| {
            let (stone, water) = (stone(registry), water(registry));
            load_chunks(world, -1, 3);
            for x in 0..40 {
                for z in 0..40 {
                    world.set(x, 49, z, stone).unwrap();
                    for y in 50..70 {
                        world.set(x, y, z, water).unwrap();
                    }
                }
            }
        },
        |w, _| {
            let mob = mob_at(Vec3::new(2.5, 60.0, 2.5), 0.6, 0.6, true);
            let eval = Evaluator::Swim { breach: false };
            let s = search(w, &mob, eval, &[[36, 60, 36]], 96.0, SWIM_VISITED);
            report_search("water_swim", &s);
            check("water_swim", &s, SWIM_VISITED);
        },
    )
}

#[test]
fn nav_fixtures_report_counters_and_timing() {
    let ran = [
        ground_open(),
        ground_wall(),
        ground_crowd(),
        ground_churn(),
        air_fly(),
        water_swim(),
    ];
    if ran.iter().all(|&r| r) {
        println!("buffers_bytes={}", thread_buffers_heap_bytes());
    } else {
        eprintln!("nav fixtures skipped: vanilla test resources are not available");
    }
}
