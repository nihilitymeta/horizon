//! `LevelRef::entities_in` in a mob's goal or behavior turn (#111). The mob
//! tick holds the level's mobs out of the game, so the game's own walk would
//! miss every one of them: the view answers its own level's mobs from the
//! tick's snapshot, near the box only (the pass's grid), and the game adds
//! the entities it still holds, as outside a pass.
use super::GoalCx;
use horizon_core::geometry::Aabb;
use mod_api::{EntityRef, LevelRef, WorldEpoch};

impl GoalCx<'_, '_> {
    /// `LevelRef::entities_in`: the mobs the tick holds whose boxes meet the
    /// query, in their list order, then what the game's walk finds (its other
    /// lists, the dragon, players). Another level, a stale handle or a bound
    /// that is not finite answer as the game answers them.
    pub(super) fn r_level_entities_in(
        &self,
        level: LevelRef,
        min: [f64; 3],
        max: [f64; 3],
    ) -> Option<Vec<EntityRef>> {
        let Some(host) = self.w.goal_host else {
            return mod_api::__private::backend_read(self.host, |backend| {
                backend.level_entities_in(level, min, max)
            })
            .flatten();
        };
        host.level_entities_in_lent(level, min, max, &mut |bounds, out| {
            self.lent_entities_in(bounds, level.epoch(), out)
        })
    }

    /// The tick's mobs whose boxes meet `bounds` and that are not removed, in
    /// snapshot order (the list's): the grid's candidates where the tick keeps
    /// one, else every row. The ticking mob's box is the one it has now, and a
    /// live view's mob answers for its row.
    fn lent_entities_in(&self, bounds: Aabb, epoch: WorldEpoch, out: &mut Vec<EntityRef>) {
        let others = self.w.others;
        let own = match self.w.others_index {
            Some(index) => index.get(&self.m.id).copied(),
            None => others
                .iter()
                .position(|s| s.id == self.m.id)
                .map(|slot| slot as u32),
        };
        let mut slots = Vec::new();
        if !self
            .w
            .others_grid
            .is_some_and(|grid| grid.candidates(bounds, &mut slots))
        {
            slots.clear();
            slots.extend(0..others.len() as u32);
        }
        match own {
            // Its box may have moved since the grid filed it.
            Some(own) => {
                if let Err(at) = slots.binary_search(&own) {
                    slots.insert(at, own);
                }
            }
            None => {
                if !self.m.removed && self.m.id != 0 && bounds.intersects(self.m.bounds()) {
                    out.push(EntityRef::new(epoch, self.m.id));
                }
            }
        }
        for slot in slots {
            let Some(seen) = others.get(slot as usize) else {
                continue;
            };
            let (at, removed) = if seen.id == self.m.id {
                (self.m.bounds(), self.m.removed)
            } else if let Some(mob) = self.w.live_mobs.and_then(|live| live.find(seen.id)) {
                (mob.bounds(), mob.removed)
            } else {
                (seen.bounds, seen.removed)
            };
            // The join flush assigns zero ids later; a handle could alias another entity.
            if seen.id != 0 && !removed && bounds.intersects(at) {
                out.push(EntityRef::new(epoch, seen.id));
            }
        }
    }
}
