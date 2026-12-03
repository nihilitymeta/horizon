//! Alarm propagation for a group: a scare spreads from one member to its neighbours, fades, and settles.
//!
//! [`AlarmGroup`] holds the alarm state of one group. `raise` starts a new alarm generation at a source; each `step`
//! spreads it one hop. A member that has been alarmed passes the alarm on once per generation, to the members within
//! range that the caller's line-of-sight test lets it see; each of them collects a dose and becomes alarmed itself
//! when the dose reaches the threshold. Every alarmed member then fades by `decay` per step and settles when its
//! intensity falls under `settle_below` or its hop budget (`ttl`) runs out.
//!
//! Everything is bounded and deterministic: members are visited in entity-id order, an alarmed member spreads to a
//! neighbour at most once per generation, a step handles at most `max_edges` edges, and no RNG or clock is read.

use std::collections::{BTreeMap, BTreeSet};

/// Tunables of one group's alarms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlarmParams {
    /// A member passes the alarm to neighbours within this many blocks.
    pub radius: f64,
    /// The dose at which a neighbour becomes alarmed.
    pub threshold: f64,
    /// Dose a neighbour at distance zero collects from one alarmed member; it falls off linearly to the radius. The
    /// dose is evidence of a visible alarm, so it does not depend on how strong the alarm has become.
    pub transfer: f64,
    /// Share of its own intensity an alarmed member hands on to a neighbour it alarms.
    pub carry: f64,
    /// Intensity multiplier per step, below one.
    pub decay: f64,
    /// An alarmed member whose intensity falls under this settles.
    pub settle_below: f64,
    /// Hops an alarm may travel from its source.
    pub max_hops: u8,
    /// Edges one step may process; the rest wait for the next step.
    pub max_edges: usize,
}

impl AlarmParams {
    pub const HERD: Self = Self {
        radius: 12.0,
        threshold: 0.5,
        transfer: 1.0,
        carry: 0.9,
        decay: 0.85,
        settle_below: 0.1,
        max_hops: 6,
        max_edges: 64,
    };

    pub fn is_valid(&self) -> bool {
        self.radius.is_finite()
            && self.radius > 0.0
            && self.threshold.is_finite()
            && self.threshold > 0.0
            && self.transfer.is_finite()
            && self.transfer > 0.0
            && self.carry.is_finite()
            && (0.0..=1.0).contains(&self.carry)
            && self.decay.is_finite()
            && (0.0..1.0).contains(&self.decay)
            && self.settle_below.is_finite()
            && self.settle_below >= 0.0
    }
}

/// One alarmed member.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alarmed {
    pub intensity: f64,
    /// Hops left; zero means this member is alarmed but passes nothing on.
    pub hops_left: u8,
    /// Unit XZ escape heading, away from the source.
    pub heading: [f64; 2],
}

/// What one step did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StepReport {
    /// Members newly alarmed this step, in id order.
    pub newly_alarmed: Vec<u64>,
    /// Members that settled this step, in id order.
    pub settled: Vec<u64>,
    /// Edges processed this step.
    pub edges: usize,
    /// True when `max_edges` stopped the step; the remaining members spread on the next one.
    pub capped: bool,
}

/// The alarm state of one group.
#[derive(Clone, Debug, Default)]
pub struct AlarmGroup {
    generation: u32,
    source: [f64; 3],
    alarmed: BTreeMap<u64, Alarmed>,
    /// Members that already passed the alarm on in this generation.
    spread: BTreeSet<u64>,
    /// Doses collected this generation by members not yet alarmed.
    doses: BTreeMap<u64, f64>,
}

impl AlarmGroup {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current alarm generation; it grows with every `raise`.
    pub fn generation(&self) -> u32 {
        self.generation
    }

    pub fn alarmed(&self, entity: u64) -> Option<&Alarmed> {
        self.alarmed.get(&entity)
    }

    pub fn alarmed_count(&self) -> usize {
        self.alarmed.len()
    }

    /// True when no member is alarmed any more.
    pub fn is_calm(&self) -> bool {
        self.alarmed.is_empty()
    }

    /// Starts a new alarm at `source_entity`, standing at `at`, with `intensity` and an escape `heading` (XZ; it need
    /// not be normalized, and a zero or non-finite one means "run away from the source", which a source cannot, so
    /// the heading stays zero until a neighbour gets it). Returns false for a non-finite or non-positive intensity
    /// or invalid parameters. A second alarm in the same group starts a new generation: members already alarmed
    /// keep the stronger intensity and may spread again.
    pub fn raise(
        &mut self,
        source_entity: u64,
        at: [f64; 3],
        heading: [f64; 2],
        intensity: f64,
        params: &AlarmParams,
    ) -> bool {
        if !params.is_valid()
            || !intensity.is_finite()
            || intensity <= 0.0
            || at.iter().any(|v| !v.is_finite())
        {
            return false;
        }
        self.generation = self.generation.wrapping_add(1);
        self.source = at;
        self.spread.clear();
        self.doses.clear();
        let len = heading[0].hypot(heading[1]);
        let heading = if len.is_finite() && len > 1e-9 {
            [heading[0] / len, heading[1] / len]
        } else {
            [0.0, 0.0]
        };
        let entry = self.alarmed.entry(source_entity).or_insert(Alarmed {
            intensity: 0.0,
            hops_left: params.max_hops,
            heading,
        });
        entry.intensity = entry.intensity.max(intensity);
        entry.hops_left = params.max_hops;
        entry.heading = heading;
        true
    }

    /// Removes a member (it died or left the group).
    pub fn remove(&mut self, entity: u64) {
        self.alarmed.remove(&entity);
        self.spread.remove(&entity);
        self.doses.remove(&entity);
    }

    /// Spreads the alarm one hop and fades it. `members` must be in ascending entity-id order and carries each
    /// member's position; `sees(a, b)` says whether member `a` has line of sight to member `b`.
    pub fn step(
        &mut self,
        members: &[(u64, [f64; 3])],
        params: &AlarmParams,
        sees: &dyn Fn(u64, u64) -> bool,
    ) -> StepReport {
        let mut report = StepReport::default();
        if !params.is_valid() {
            return report;
        }
        let position = |id: u64| {
            members
                .binary_search_by_key(&id, |m| m.0)
                .ok()
                .map(|i| members[i].1)
        };
        // Members that spread now: alarmed, with hops left, not yet spread in this generation. Ascending id.
        let spreaders: Vec<(u64, Alarmed)> = self
            .alarmed
            .iter()
            .filter(|(id, a)| a.hops_left > 0 && !self.spread.contains(id))
            .map(|(id, a)| (*id, *a))
            .collect();
        'spread: for (from, a) in spreaders {
            let Some(from_pos) = position(from) else {
                continue;
            };
            for &(to, to_pos) in members {
                if to == from {
                    continue;
                }
                if report.edges >= params.max_edges {
                    report.capped = true;
                    break 'spread;
                }
                let d = (to_pos[0] - from_pos[0]).hypot(to_pos[2] - from_pos[2]);
                if d > params.radius || !sees(from, to) {
                    continue;
                }
                report.edges += 1;
                let dose = params.transfer * (1.0 - d / params.radius);
                let passed = a.intensity * params.carry;
                if let Some(existing) = self.alarmed.get_mut(&to) {
                    // Already alarmed: a stronger dose keeps it running, nothing else changes.
                    existing.intensity = existing.intensity.max(passed);
                    continue;
                }
                let total = self.doses.entry(to).or_insert(0.0);
                *total += dose;
                if *total >= params.threshold {
                    let away = [to_pos[0] - self.source[0], to_pos[2] - self.source[2]];
                    let len = away[0].hypot(away[1]);
                    let heading = if len > 1e-9 {
                        [away[0] / len, away[1] / len]
                    } else {
                        a.heading
                    };
                    self.alarmed.insert(
                        to,
                        Alarmed {
                            intensity: passed,
                            hops_left: a.hops_left - 1,
                            heading,
                        },
                    );
                    self.doses.remove(&to);
                    report.newly_alarmed.push(to);
                }
            }
            self.spread.insert(from);
        }
        report.newly_alarmed.sort_unstable();

        // Fade, and settle the ones that dropped under the floor. Members alarmed this step fade too, so a
        // stampede's intensity falls with every hop.
        let mut settled = Vec::new();
        for (id, a) in self.alarmed.iter_mut() {
            a.intensity *= params.decay;
            if a.intensity < params.settle_below {
                settled.push(*id);
            }
        }
        for id in &settled {
            self.alarmed.remove(id);
        }
        report.settled = settled;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: AlarmParams = AlarmParams::HERD;

    fn line(n: u64, gap: f64) -> Vec<(u64, [f64; 3])> {
        (0..n).map(|i| (i, [i as f64 * gap, 0.0, 0.0])).collect()
    }

    fn see_all(_: u64, _: u64) -> bool {
        true
    }

    #[test]
    fn an_alarm_spreads_one_hop_per_step_and_fades_to_calm() {
        let members = line(6, 5.0);
        let mut g = AlarmGroup::new();
        assert!(g.raise(0, [0.0; 3], [-1.0, 0.0], 1.0, &P));
        let mut order = Vec::new();
        for _ in 0..40 {
            let r = g.step(&members, &P, &see_all);
            order.extend(r.newly_alarmed);
            if g.is_calm() {
                break;
            }
        }
        assert_eq!(
            order,
            [1, 2, 3, 4, 5],
            "one hop at a time, outwards from the source"
        );
        assert!(g.is_calm(), "the alarm settles");
    }

    #[test]
    fn a_neighbour_out_of_range_or_out_of_sight_is_not_alarmed() {
        let members = vec![
            (0, [0.0; 3]),
            (1, [5.0, 0.0, 0.0]),
            (2, [3.0, 0.0, 0.0]),
            (3, [40.0, 0.0, 0.0]),
        ];
        let mut g = AlarmGroup::new();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &P);
        let r = g.step(&members, &P, &|_, to| to != 2);
        assert_eq!(r.newly_alarmed, [1], "2 is hidden, 3 is beyond 12 blocks");
    }

    #[test]
    fn the_escape_heading_points_away_from_the_source() {
        let members = line(3, 5.0);
        let mut g = AlarmGroup::new();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &P);
        g.step(&members, &P, &see_all);
        let h = g.alarmed(1).expect("alarmed").heading;
        assert!((h[0] - 1.0).abs() < 1e-9 && h[1].abs() < 1e-9, "{h:?}");
    }

    #[test]
    fn an_alarm_stops_at_its_hop_budget() {
        let members = line(10, 5.0);
        let mut p = P;
        p.max_hops = 2;
        p.decay = 0.99;
        let mut g = AlarmGroup::new();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &p);
        let mut reached = Vec::new();
        for _ in 0..10 {
            reached.extend(g.step(&members, &p, &see_all).newly_alarmed);
        }
        assert_eq!(reached, [1, 2], "two hops from the source and no further");
    }

    #[test]
    fn a_step_handles_at_most_max_edges_and_the_rest_wait() {
        let members: Vec<(u64, [f64; 3])> =
            (0..30).map(|i| (i, [i as f64 * 0.1, 0.0, 0.0])).collect();
        let mut p = P;
        p.max_edges = 10;
        let mut g = AlarmGroup::new();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &p);
        let r = g.step(&members, &p, &see_all);
        assert_eq!(r.edges, 10);
        assert!(r.capped);
    }

    #[test]
    fn the_same_inputs_give_the_same_stampede() {
        let run = || {
            let members = line(8, 4.0);
            let mut g = AlarmGroup::new();
            g.raise(3, [12.0, 0.0, 0.0], [1.0, 0.0], 1.0, &P);
            let mut log = Vec::new();
            for _ in 0..30 {
                let r = g.step(&members, &P, &see_all);
                log.push((r.newly_alarmed, r.settled, r.edges));
            }
            log
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn bad_input_is_refused() {
        let mut g = AlarmGroup::new();
        assert!(!g.raise(0, [0.0; 3], [0.0; 2], f64::NAN, &P));
        assert!(!g.raise(0, [0.0; 3], [0.0; 2], 0.0, &P));
        assert!(!g.raise(0, [f64::NAN, 0.0, 0.0], [0.0; 2], 1.0, &P));
        let mut bad = P;
        bad.decay = 1.0;
        assert!(!g.raise(0, [0.0; 3], [0.0; 2], 1.0, &bad));
        assert_eq!(g.generation(), 0);
        assert!(
            g.step(&line(3, 1.0), &bad, &see_all)
                .newly_alarmed
                .is_empty()
        );
    }

    #[test]
    fn a_second_alarm_starts_a_new_generation_and_may_spread_again() {
        let members = line(3, 5.0);
        let mut g = AlarmGroup::new();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &P);
        g.step(&members, &P, &see_all);
        let first = g.generation();
        g.raise(0, [0.0; 3], [0.0; 2], 1.0, &P);
        assert_eq!(g.generation(), first + 1);
        let r = g.step(&members, &P, &see_all);
        assert!(
            r.edges > 0,
            "the source spreads again in the new generation"
        );
    }
}
