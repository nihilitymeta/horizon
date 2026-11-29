use super::*;

/// The most stacks one mod answer on a roll may add to the game's own drops.
pub const LOOT_DROP_STACKS: usize = 64;
/// The most items one mod answer on a roll may add in all.
pub const LOOT_DROP_ITEMS: u64 = 4096;

/// Why the stacks a mod's answer left (`after`) go past the caps over the game's own (`before`):
/// the stacks and the items it added, net, past [`LOOT_DROP_STACKS`] or [`LOOT_DROP_ITEMS`].
fn over_cap(before: &[ItemStack], after: &[ItemStack]) -> Option<String> {
    let stacks = after.len().saturating_sub(before.len());
    if stacks > LOOT_DROP_STACKS {
        return Some(format!(
            "it adds {stacks} stacks, the most is {LOOT_DROP_STACKS}"
        ));
    }
    let items = |list: &[ItemStack]| list.iter().map(|s| u64::from(s.count)).sum::<u64>();
    let added = items(after).saturating_sub(items(before));
    (added > LOOT_DROP_ITEMS)
        .then(|| format!("it adds {added} items, the most is {LOOT_DROP_ITEMS}"))
}

impl Game<'_> {
    /// Runs the mods' loot_drops over `drops`. Their answer is kept only within the caps; past
    /// them the whole answer is refused, `drops` goes back to the game's own, and a warning is logged.
    pub(in crate::game) fn native_mod_loot(
        &mut self,
        context: &LootDrops<'_>,
        drops: &mut Vec<ItemStack>,
    ) {
        let before = drops.clone();
        self.native_loot_drops(context, drops);
        if let Some(reason) = over_cap(&before, drops) {
            log::warn!("Horizon: a loot_drops answer is refused, {reason}");
            *drops = before;
        }
    }

    /// The mods' say on a broken block's drops (`native_loot_drops`).
    pub(in crate::game) fn native_block_loot(
        &mut self,
        pos: [i32; 3],
        state: BlockStateId,
        player: Option<u128>,
        tool: Option<&ItemStack>,
        explosion: Option<f32>,
        drops: &mut Vec<ItemStack>,
    ) {
        if !mod_api::__private::listened(mod_api::HookId::LootDrops) {
            return;
        }
        let Ok(snapshot) = tool.try_into_api() else {
            return;
        };
        let items = match &self.world_tables {
            Some(tables) => &tables.items,
            None => self.res.items(),
        };
        let table = items.block_loot_table(self.pack.assets.registry, state);
        let Ok(state) = state.try_into_api() else {
            return;
        };
        let context = LootDrops::from(mod_api::__private::built::LootDrops {
            weapon: None,
            damage_source: None,
            table: table.as_deref().unwrap_or_default(),
            dimension: self.dim.id(),
            origin: pos.map(|c| f64::from(c) + 0.5),
            block: Some((pos, state)),
            entity: None,
            player,
            tool: snapshot.as_ref(),
            explosion,
            used: false,
        });
        self.native_mod_loot(&context, drops);
        drops.retain(|stack| stack.count > 0 && &*stack.item != "minecraft:air");
    }
    /// The mods' say on what a use drops (`LootDrops::used`): `table`
    /// is the loot table rolled, if any, and `player` the user, none for a
    /// dispenser.
    pub(in crate::game) fn native_use_drops(
        &mut self,
        table: &str,
        origin: [f64; 3],
        block: Option<([i32; 3], BlockStateId)>,
        entity: Option<(u32, &str)>,
        player: Option<u128>,
        tool: Option<&ItemStack>,
        drops: &mut Vec<ItemStack>,
    ) {
        if !mod_api::__private::listened(mod_api::HookId::LootDrops) {
            return;
        }
        let Ok(snapshot) = tool.try_into_api() else {
            return;
        };
        let Ok(block) = block
            .map(|(pos, state)| state.try_into_api().map(|state| (pos, state)))
            .transpose()
        else {
            return;
        };
        let context = LootDrops::from(mod_api::__private::built::LootDrops {
            weapon: None,
            damage_source: None,
            table,
            dimension: self.dim.id(),
            origin,
            block,
            entity,
            player,
            tool: snapshot.as_ref(),
            explosion: None,
            used: true,
        });
        self.native_mod_loot(&context, drops);
        drops.retain(|stack| stack.count > 0 && &*stack.item != "minecraft:air");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::native_entity_refs::tests::with_game;

    /// A mod whose `loot_drops` answer adds `stacks` stacks of `count` diamonds to the roll.
    struct Adds {
        stacks: usize,
        count: u32,
    }

    #[mod_api::__subscriptions]
    impl mod_api::Hooks for Adds {
        fn loot_drops(
            &self,
            _: &mut dyn mod_api::ServerHost,
            event: &mut mod_api::LootDropsEvent<'_>,
        ) {
            for _ in 0..self.stacks {
                event.drops.push(
                    mod_api::ItemStack::new(
                        mod_api::__private::item_key("minecraft:diamond").unwrap(),
                        self.count,
                    )
                    .unwrap(),
                );
            }
        }
    }

    /// Rolls a stone's drops with one game stone in them and a mod's answer; returns what dropped.
    fn roll_with(stacks: usize, count: u32) -> Vec<ItemStack> {
        let mut dropped = Vec::new();
        with_game(|game| {
            game.build_registries();
            let stone = game
                .pack
                .assets
                .registry
                .default_state("minecraft:stone")
                .unwrap();
            let mods = vec![mod_api::ModEntry::new(
                "adds",
                Box::new(Adds { stacks, count }),
            )]
            .into();
            let mut drops = vec![ItemStack::new("minecraft:stone", 1)];
            mod_platform::testing::with_mods(mods, || {
                game.native_block_loot([0, 64, 0], stone, None, None, None, &mut drops);
            });
            dropped = drops;
        });
        dropped
    }

    #[test]
    #[ignore = "daily"]
    fn a_loot_answer_of_65_stacks_adds_nothing() {
        let dropped = roll_with(65, 1);
        assert_eq!(dropped.len(), 1, "only the game's own stone drops");
        assert_eq!(&*dropped[0].item, "minecraft:stone");
    }

    #[test]
    #[ignore = "daily"]
    fn a_loot_answer_of_64_stacks_is_added() {
        assert_eq!(roll_with(64, 1).len(), 65);
    }

    /// The item cap by its comparison, on stacks built directly: a mod stack past a stack size
    /// of 64 is refused by the host's conversion (diamonds stack to 64), so the item total is
    /// checked here, on the list the answer leaves.
    #[test]
    fn a_loot_answer_past_4096_items_is_over_the_cap() {
        let before = vec![ItemStack::new("minecraft:stone", 1)];
        let mut after = before.clone();
        after.push(ItemStack::new("minecraft:diamond", 2049));
        after.push(ItemStack::new("minecraft:diamond", 2048));
        assert!(over_cap(&before, &after).is_some(), "4097 items in all");
        let mut fits = before.clone();
        fits.push(ItemStack::new("minecraft:diamond", 2048));
        fits.push(ItemStack::new("minecraft:diamond", 2048));
        assert!(over_cap(&before, &fits).is_none(), "4096 items in all");
    }
}
