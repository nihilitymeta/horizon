//! Client crack state belongs to one level and expires independently of new updates.
use super::Game;

impl Game<'_> {
    pub(super) fn expire_client_cracks(&mut self) {
        let now = self.world.game_time;
        self.destroying
            .retain(|_, crack| now.saturating_sub(crack.2) <= 400);
    }

    pub(super) fn reset_client_world(&mut self, seed: i64) {
        self.destroying.clear();
        self.world = Game::world_for_mods(self.res.facts().air, seed);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "daily"]
    fn client_cracks_clear_expire_and_do_not_cross_worlds() {
        super::super::native_entity_refs::tests::with_client_game(|game| {
            game.destroy_block_progress(-10, [1, 64, 1], 4);
            game.destroy_block_progress(-11, [2, 64, 1], 9);
            assert_eq!(game.destroying.len(), 2);
            game.destroy_block_progress(-10, [1, 64, 1], -1);
            assert!(!game.destroying.contains_key(&-10));
            assert!(game.destroying.contains_key(&-11));
            game.world.game_time += 401;
            game.tick().unwrap();
            assert!(game.destroying.is_empty());
            game.destroy_block_progress(-11, [2, 64, 1], 3);
            game.reset_client_world(0);
            assert!(game.destroying.is_empty());
        });
    }

    #[test]
    #[ignore = "daily"]
    fn client_cracks_are_capped_and_expire_once_per_tick() {
        super::super::native_entity_refs::tests::with_client_game(|game| {
            for id in 1..=1024 {
                game.destroy_block_progress(id, [id, 64, 1], 4);
            }
            assert_eq!(game.destroying.len(), 1024);
            game.destroy_block_progress(5000, [0, 64, 0], 4);
            assert!(
                !game.destroying.contains_key(&5000),
                "a new breaker past 1024 is refused"
            );
            assert_eq!(game.destroying.len(), 1024);
            game.destroy_block_progress(1, [9, 64, 9], 6);
            assert_eq!(
                game.destroying[&1].0,
                [9, 64, 9],
                "an existing breaker still updates"
            );
            assert_eq!(game.destroying.len(), 1024);

            // Expiry runs once a tick, not on every call.
            game.world.game_time += 401;
            game.destroying.retain(|id, _| *id == 1);
            game.destroy_block_progress(2, [3, 64, 3], 2);
            assert!(game.destroying.contains_key(&1));
            assert!(game.destroying.contains_key(&2));
            game.tick().unwrap();
            assert!(
                !game.destroying.contains_key(&1),
                "the tick expires the old crack"
            );
        });
    }
}
