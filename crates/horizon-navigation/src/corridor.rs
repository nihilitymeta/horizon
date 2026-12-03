//! The long-range corridor planner (the abstract half of HPA*): A* over `(section, component)` nodes.
//!
//! [`plan_corridor`] searches the graph of standable components that [`SectionGraph`] describes, joining neighbouring
//! sections with [`link`]. The result is a corridor, the ordered sections and components a body would pass through, not a
//! path: the caller refines the next stretch of it with the ordinary block-level A*, so the abstract search only has to
//! be right about which sections are worth entering. Each hop costs the distance of a section (16, plus a little for a
//! change of layer), and the heuristic is 16 per section of horizontal distance, which never overestimates.
//!
//! Section graphs come from a [`SectionSource`], which lends only sections that are loaded: the planner never asks for
//! terrain to be loaded and never routes through what it cannot see. It is deterministic (ties break on the node order),
//! and bounded by `max_expansions`, so a request that cannot be served cheaply fails instead of stalling a tick.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::Arc;

use crate::graph::{Face, SectionGraph, link};
use crate::revision::SectionPos;

/// Cost of one hop to a horizontal neighbour section, in blocks.
pub const HOP_COST: f64 = 16.0;
/// Extra cost of a hop that also changes section layer.
pub const LAYER_COST: f64 = 2.0;

/// A node of the abstract graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Node {
    pub section: SectionPos,
    pub component: u16,
}

/// Lends the graph of a loaded section.
pub trait SectionSource {
    /// The section's graph, or `None` when it is not loaded (or not built).
    fn graph(&mut self, section: SectionPos) -> Option<Arc<SectionGraph>>;
}

/// A planned corridor.
#[derive(Clone, Debug, PartialEq)]
pub struct Corridor {
    /// From the start node to the goal node, inclusive.
    pub nodes: Vec<Node>,
    /// Cost in blocks, as the abstract graph counts it.
    pub cost: f64,
    /// Nodes expanded to find it.
    pub expansions: usize,
}

/// Why no corridor was returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorridorError {
    /// The start or goal section is not loaded.
    Unloaded,
    /// Every reachable node was expanded and the goal is not among them.
    NoRoute,
    /// `max_expansions` ran out first.
    OutOfBudget,
}

struct Open {
    f: f64,
    node: Node,
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is a max-heap: reverse so the lowest f pops first, the lowest node on a tie.
        other
            .f
            .total_cmp(&self.f)
            .then_with(|| other.node.cmp(&self.node))
    }
}

fn heuristic(from: SectionPos, to: SectionPos) -> f64 {
    HOP_COST * f64::from((from.x - to.x).abs().max((from.z - to.z).abs()))
}

const DIRECTIONS: [(Face, i32, i32); 4] = [
    (Face::West, -1, 0),
    (Face::East, 1, 0),
    (Face::North, 0, -1),
    (Face::South, 0, 1),
];

/// A corridor from `start` to `goal` through at most `max_expansions` expanded nodes. `max_step` is the body's step
/// height, as for [`SectionGraph::build`].
pub fn plan_corridor(
    source: &mut dyn SectionSource,
    start: Node,
    goal: Node,
    max_step: u8,
    max_expansions: usize,
) -> Result<Corridor, CorridorError> {
    if source.graph(start.section).is_none() || source.graph(goal.section).is_none() {
        return Err(CorridorError::Unloaded);
    }
    let mut open = BinaryHeap::new();
    let mut best: HashMap<Node, f64> = HashMap::new();
    let mut came_from: HashMap<Node, Node> = HashMap::new();
    best.insert(start, 0.0);
    open.push(Open {
        f: heuristic(start.section, goal.section),
        node: start,
    });
    let mut expansions = 0;
    while let Some(Open { node, .. }) = open.pop() {
        let g = best[&node];
        // A stale entry: a cheaper way here was found after this one was queued.
        if open_is_stale(&best, node, g) {
            continue;
        }
        if node == goal {
            let mut nodes = vec![node];
            let mut at = node;
            while let Some(&prev) = came_from.get(&at) {
                nodes.push(prev);
                at = prev;
            }
            nodes.reverse();
            return Ok(Corridor {
                nodes,
                cost: g,
                expansions,
            });
        }
        if expansions >= max_expansions {
            return Err(CorridorError::OutOfBudget);
        }
        expansions += 1;
        let Some(here) = source.graph(node.section) else {
            continue;
        };
        for (face, dx, dz) in DIRECTIONS {
            for dy in -1..=1 {
                let next = SectionPos::new(
                    node.section.x + dx,
                    node.section.y + dy,
                    node.section.z + dz,
                );
                let Some(there) = source.graph(next) else {
                    continue;
                };
                let cost = g + HOP_COST + if dy == 0 { 0.0 } else { LAYER_COST };
                for (from, to) in link(&here, face, &there, dy, max_step) {
                    if from != node.component {
                        continue;
                    }
                    let target = Node {
                        section: next,
                        component: to,
                    };
                    if best.get(&target).is_none_or(|&old| cost < old) {
                        best.insert(target, cost);
                        came_from.insert(target, node);
                        open.push(Open {
                            f: cost + heuristic(next, goal.section),
                            node: target,
                        });
                    }
                }
            }
        }
    }
    Err(CorridorError::NoRoute)
}

fn open_is_stale(best: &HashMap<Node, f64>, node: Node, g: f64) -> bool {
    best.get(&node).is_some_and(|&b| b < g)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact::{CELLS, EDGE, SectionArtifact, index};
    use crate::graph::Body;

    const PASSABLE: [bool; 3] = [true, true, false];
    const STAND: [bool; 3] = [false, true, false];

    fn graph(walled: bool) -> Arc<SectionGraph> {
        let mut types = Box::new([0u8; CELLS]);
        for z in 0..EDGE {
            for x in 0..EDGE {
                if walled {
                    for y in 0..EDGE {
                        types[index(x, y, z)] = 2;
                    }
                } else {
                    for y in 0..4 {
                        types[index(x, y, z)] = 2;
                    }
                    types[index(x, 4, z)] = 1;
                }
            }
        }
        let a = SectionArtifact::build(types, &PASSABLE);
        Arc::new(SectionGraph::build(
            &a,
            Body {
                standable: &STAND,
                height: 2,
                max_step: 1,
            },
        ))
    }

    /// A flat world on layer 0 over `x in 0..w`, `z in 0..d`, with `walls` solid sections.
    struct Flat {
        w: i32,
        d: i32,
        walls: Vec<(i32, i32)>,
        asked: usize,
    }
    impl SectionSource for Flat {
        fn graph(&mut self, s: SectionPos) -> Option<Arc<SectionGraph>> {
            self.asked += 1;
            if s.y != 0 || !(0..self.w).contains(&s.x) || !(0..self.d).contains(&s.z) {
                return None;
            }
            Some(graph(self.walls.contains(&(s.x, s.z))))
        }
    }

    fn node(x: i32, z: i32) -> Node {
        Node {
            section: SectionPos::new(x, 0, z),
            component: 0,
        }
    }

    #[test]
    fn a_straight_corridor_crosses_the_sections_in_order() {
        let mut world = Flat {
            w: 6,
            d: 1,
            walls: vec![],
            asked: 0,
        };
        let c = plan_corridor(&mut world, node(0, 0), node(5, 0), 1, 100).unwrap();
        let xs: Vec<i32> = c.nodes.iter().map(|n| n.section.x).collect();
        assert_eq!(xs, [0, 1, 2, 3, 4, 5]);
        assert_eq!(c.cost, 5.0 * HOP_COST);
    }

    #[test]
    fn a_walled_section_is_walked_around() {
        let mut world = Flat {
            w: 5,
            d: 3,
            walls: vec![(2, 1)],
            asked: 0,
        };
        let c = plan_corridor(&mut world, node(0, 1), node(4, 1), 1, 200).unwrap();
        assert!(
            c.nodes.iter().all(|n| (n.section.x, n.section.z) != (2, 1)),
            "never enters the wall"
        );
        assert_eq!(
            c.cost,
            6.0 * HOP_COST,
            "two extra hops to go round: {:?}",
            c.nodes
        );
    }

    #[test]
    fn unreachable_unloaded_and_out_of_budget_are_told_apart() {
        // A wall column across the whole width.
        let mut shut = Flat {
            w: 5,
            d: 2,
            walls: vec![(2, 0), (2, 1)],
            asked: 0,
        };
        assert_eq!(
            plan_corridor(&mut shut, node(0, 0), node(4, 0), 1, 500),
            Err(CorridorError::NoRoute)
        );
        let mut small = Flat {
            w: 3,
            d: 1,
            walls: vec![],
            asked: 0,
        };
        assert_eq!(
            plan_corridor(&mut small, node(0, 0), node(9, 0), 1, 500),
            Err(CorridorError::Unloaded)
        );
        let mut long = Flat {
            w: 20,
            d: 1,
            walls: vec![],
            asked: 0,
        };
        assert_eq!(
            plan_corridor(&mut long, node(0, 0), node(19, 0), 1, 5),
            Err(CorridorError::OutOfBudget)
        );
    }

    #[test]
    fn the_same_request_gives_the_same_corridor_and_a_trivial_one_costs_nothing() {
        let run = || {
            let mut w = Flat {
                w: 6,
                d: 4,
                walls: vec![(2, 1), (3, 2)],
                asked: 0,
            };
            plan_corridor(&mut w, node(0, 0), node(5, 3), 1, 500).unwrap()
        };
        assert_eq!(run(), run());
        let mut w = Flat {
            w: 2,
            d: 1,
            walls: vec![],
            asked: 0,
        };
        let c = plan_corridor(&mut w, node(1, 0), node(1, 0), 1, 10).unwrap();
        assert_eq!((c.nodes.len(), c.cost, c.expansions), (1, 0.0, 0));
    }

    #[test]
    fn a_long_straight_corridor_expands_about_one_node_per_section() {
        let mut w = Flat {
            w: 40,
            d: 9,
            walls: vec![],
            asked: 0,
        };
        let c = plan_corridor(&mut w, node(0, 4), node(39, 4), 1, 10_000).unwrap();
        // The heuristic is exact on open ground, so the search does not fan out over the 9-wide world.
        assert!(
            c.expansions <= 60,
            "expanded {} nodes for 39 hops",
            c.expansions
        );
    }
}
