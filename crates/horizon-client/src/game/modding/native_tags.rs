//! One membership implementation for full-game and in-write tag services.
use horizon_items::items::Items;
use mod_api::{BlockKey, FluidKey, ItemKey, TagKey};

/// The registries whose tags the loot tables list (`LootTags::tag_names`).
const LOOT_TAG_REGISTRIES: [&str; 9] = [
    "item",
    "block",
    "fluid",
    "enchantment",
    "instrument",
    "entity_type",
    "damage_type",
    "worldgen/biome",
    "worldgen/structure",
];

/// Every tag name the game reads at load: the item, block and fluid tables, the loot tables'
/// tags (`loot`, None when no loot table set loads) and the mods' datapack tags. Names are
/// returned as read; [`mint_tag_names`] skips the ones that are not identifiers.
pub(crate) fn game_tag_names(
    items: &Items,
    loot: Option<&dyn horizon_world::loot::LootTags>,
    datapacks: Option<&mod_api::DatapackRegistrySet>,
) -> Vec<String> {
    let mut names: Vec<String> = items
        .block_tags
        .keys()
        .chain(items.item_tags.keys())
        .chain(items.fluid_tags.keys())
        .cloned()
        .collect();
    if let Some(loot) = loot {
        for registry in LOOT_TAG_REGISTRIES {
            names.extend(loot.tag_names(registry).unwrap_or_default());
        }
    }
    names.extend(
        datapacks
            .into_iter()
            .flat_map(|set| set.tag_names())
            .map(str::to_owned),
    );
    names
}

/// Mints each name once through the process's tag table (`tag_key`), at load and before any
/// script runs: the game's own names then hold their slots, so a script's flood of names past
/// [`horizon_mod_runtime::registry_keys::TAG_NAME_CAP`] can't refuse one of them. A name that is
/// not an identifier is skipped. Returns how many names resolved.
pub(crate) fn mint_tag_names<'a>(names: impl IntoIterator<Item = &'a str>) -> usize {
    mint_with(names, |id| mod_api::__private::tag_key(id).is_some())
}

/// The minting loop, with the table as `resolve`: each identifier-shaped name is offered once.
fn mint_with<'a>(
    names: impl IntoIterator<Item = &'a str>,
    mut resolve: impl FnMut(&mod_api::Identifier) -> bool,
) -> usize {
    names
        .into_iter()
        .filter_map(|name| mod_api::Identifier::parse(name).ok())
        .filter(|id| resolve(id))
        .count()
}

pub(super) fn is_in_tag(items: Option<&Items>, item: ItemKey, tag: TagKey) -> Option<bool> {
    let items = items?;
    let item = mod_api::__private::item_key_id(item)?;
    mod_api::__private::with_tag_name(tag, |name| {
        Some(
            items
                .item_tags
                .get(name?)
                .is_some_and(|members| members.contains(item)),
        )
    })
}
pub(super) fn items(items: Option<&Items>, tag: TagKey) -> Option<Vec<ItemKey>> {
    let items = items?;
    mod_api::__private::with_tag_name(tag, |name| {
        items.item_tag_order.get(name?).map_or_else(
            || Some(Vec::new()),
            |members| {
                members
                    .iter()
                    .map(|id| mod_api::__private::item_key(id))
                    .collect()
            },
        )
    })
}
pub(super) fn fluids(items: Option<&Items>, tag: TagKey) -> Option<Vec<FluidKey>> {
    let items = items?;
    mod_api::__private::with_tag_name(tag, |name| {
        items.fluid_tag_order.get(name?).map_or_else(
            || Some(Vec::new()),
            |members| {
                members
                    .iter()
                    .map(|id| mod_api::__private::fluid_key(id))
                    .collect()
            },
        )
    })
}

pub(super) fn blocks(items: Option<&Items>, tag: TagKey) -> Option<Vec<BlockKey>> {
    let items = items?;
    mod_api::__private::with_tag_name(tag, |name| {
        items.block_tag_order.get(name?).map_or_else(
            || Some(Vec::new()),
            |members| {
                members
                    .iter()
                    .map(|id| mod_api::__private::block_key(id))
                    .collect()
            },
        )
    })
}

/// The tags of `tags` whose members hold `member`, sorted by tag name: `Holder.tags()` over
/// the merged sets the membership reads use. None, never a partial list, when a tag name can't
/// get a key.
fn tags_holding(
    tags: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    member: &str,
) -> Option<Vec<TagKey>> {
    let mut names: Vec<&str> = tags
        .iter()
        .filter(|(_, members)| members.contains(member))
        .map(|(name, _)| name.as_str())
        .collect();
    names.sort_unstable();
    names
        .into_iter()
        .map(|name| mod_api::__private::tag_key(&mod_api::Identifier::parse(name).ok()?))
        .collect()
}
pub(crate) fn name(tag: TagKey) -> Option<mod_api::Identifier> {
    mod_api::__private::with_tag_name(tag, |name| mod_api::Identifier::parse(name?).ok())
}
pub(super) fn item_tags(items: Option<&Items>, item: ItemKey) -> Option<Vec<TagKey>> {
    let items = items?;
    tags_holding(&items.item_tags, mod_api::__private::item_key_id(item)?)
}
pub(super) fn block_tags(items: Option<&Items>, block: BlockKey) -> Option<Vec<TagKey>> {
    let items = items?;
    tags_holding(&items.block_tags, mod_api::__private::block_key_id(block)?)
}
pub(super) fn fluid_tags(items: Option<&Items>, fluid: FluidKey) -> Option<Vec<TagKey>> {
    let items = items?;
    tags_holding(&items.fluid_tags, mod_api::__private::fluid_id(fluid)?)
}

// A restricted host supplies the same authoritative item tables but cannot borrow Game.
// Only that choice differs; key resolution, ordered reads and membership stay above.
macro_rules! impl_tags {
    ($ty:ty, $this:ident, $items:expr) => {
        impl mod_api::Tags for $ty {
            fn key(&self, id: &mod_api::Identifier) -> Option<mod_api::TagKey> {
                mod_api::__private::tag_key(id)
            }
            fn name(&self, tag: mod_api::TagKey) -> Option<mod_api::Identifier> {
                $crate::game::native_tags::name(tag)
            }
            fn is_in_tag(&self, item: mod_api::ItemKey, tag: mod_api::TagKey) -> Option<bool> {
                let $this = self;
                $crate::game::native_tags::is_in_tag($items, item, tag)
            }
            fn items(&self, tag: mod_api::TagKey) -> Option<Vec<mod_api::ItemKey>> {
                let $this = self;
                $crate::game::native_tags::items($items, tag)
            }
            fn fluids(&self, tag: mod_api::TagKey) -> Option<Vec<mod_api::FluidKey>> {
                let $this = self;
                $crate::game::native_tags::fluids($items, tag)
            }
            fn blocks(&self, tag: mod_api::TagKey) -> Option<Vec<mod_api::BlockKey>> {
                let $this = self;
                $crate::game::native_tags::blocks($items, tag)
            }
            fn item_tags(&self, item: mod_api::ItemKey) -> Option<Vec<mod_api::TagKey>> {
                let $this = self;
                $crate::game::native_tags::item_tags($items, item)
            }
            fn block_tags(&self, block: mod_api::BlockKey) -> Option<Vec<mod_api::TagKey>> {
                let $this = self;
                $crate::game::native_tags::block_tags($items, block)
            }
            fn fluid_tags(&self, fluid: mod_api::FluidKey) -> Option<Vec<mod_api::TagKey>> {
                let $this = self;
                $crate::game::native_tags::fluid_tags($items, fluid)
            }
        }
    };
}
pub(super) use impl_tags;
impl_tags!(super::Game<'_>, game, game.native_tag_items());

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_members_preserve_authoritative_order_reload_and_atomic_refusal() {
        crate::game::api_values::install_parts(&[]).unwrap();
        mod_api::__private::resolve_block_keys(
            ["minecraft:air", "minecraft:stone", "minecraft:birch_log"],
            |_| {
                let properties = std::collections::BTreeMap::new();
                horizon_mod_runtime::block_definitions::BlockDefinition::new(&[&properties], 0)
                    .map_err(|error| format!("{error:?}"))
            },
        )
        .unwrap();
        let stone = mod_api::__private::block_key("minecraft:stone").unwrap();
        let birch = mod_api::__private::block_key("minecraft:birch_log").unwrap();
        let tag = mod_api::__private::tag_key(&mod_api::Identifier::parse("test:blocks").unwrap())
            .unwrap();
        let missing =
            mod_api::__private::tag_key(&mod_api::Identifier::parse("test:empty").unwrap())
                .unwrap();
        let mut table = Items::for_tests(Default::default());
        table.block_tag_order.insert(
            "test:blocks".into(),
            vec!["minecraft:stone".into(), "minecraft:birch_log".into()],
        );
        struct TagView<'a>(Option<&'a Items>);
        impl_tags!(TagView<'_>, view, view.0);
        assert_eq!(
            mod_api::Tags::blocks(&TagView(Some(&table)), tag),
            Some(vec![stone, birch])
        );
        assert_eq!(
            mod_api::Tags::blocks(&TagView(Some(&table)), missing),
            Some(vec![])
        );
        assert_eq!(mod_api::Tags::blocks(&TagView(None), tag), None);
        table
            .block_tag_order
            .insert("test:blocks".into(), vec!["minecraft:birch_log".into()]);
        assert_eq!(blocks(Some(&table), tag), Some(vec![birch]));
        table.block_tag_order.insert(
            "test:blocks".into(),
            vec!["minecraft:stone".into(), "test:unloaded".into()],
        );
        assert_eq!(
            blocks(Some(&table), tag),
            None,
            "no partial member list on unresolved block mapping"
        );
    }

    /// The tags an item or block is in are the tags whose members hold it, sorted by the names
    /// `name` gives back, so `is_in_tag` is true for exactly those; a member of none gets an
    /// empty list, and no tables give None.
    #[test]
    fn a_members_tags_are_the_tags_holding_it_by_name() {
        crate::game::api_values::install_parts(&[]).unwrap();
        mod_api::__private::resolve_items(["minecraft:iron_ingot", "minecraft:stick"]).unwrap();
        mod_api::__private::resolve_block_keys(["minecraft:air", "minecraft:iron_block"], |_| {
            let properties = std::collections::BTreeMap::new();
            horizon_mod_runtime::block_definitions::BlockDefinition::new(&[&properties], 0)
                .map_err(|error| format!("{error:?}"))
        })
        .unwrap();
        let iron = mod_api::__private::item_key("minecraft:iron_ingot").unwrap();
        let stick = mod_api::__private::item_key("minecraft:stick").unwrap();
        let block = mod_api::__private::block_key("minecraft:iron_block").unwrap();
        let key = |name: &str| {
            mod_api::__private::tag_key(&mod_api::Identifier::parse(name).unwrap()).unwrap()
        };
        let mut table = Items::for_tests(
            [
                ("c:ingots/iron", &["minecraft:iron_ingot"][..]),
                ("c:ingots", &["minecraft:iron_ingot"][..]),
                (
                    "minecraft:beacon_payment_items",
                    &["minecraft:iron_ingot"][..],
                ),
                ("c:rods/wooden", &["minecraft:oak_planks"][..]),
            ]
            .into_iter()
            .map(|(tag, members)| {
                (
                    tag.to_owned(),
                    members.iter().map(|m| (*m).to_owned()).collect(),
                )
            })
            .collect(),
        );
        table.block_tags.insert(
            "minecraft:beacon_base_blocks".into(),
            ["minecraft:iron_block".into()].into(),
        );
        let listed = item_tags(Some(&table), iron).unwrap();
        let names: Vec<String> = listed
            .iter()
            .map(|tag| name(*tag).unwrap().to_string())
            .collect();
        assert_eq!(
            names,
            [
                "c:ingots",
                "c:ingots/iron",
                "minecraft:beacon_payment_items"
            ]
        );
        assert_eq!(
            listed,
            [
                key("c:ingots"),
                key("c:ingots/iron"),
                key("minecraft:beacon_payment_items")
            ]
        );
        for tag in &listed {
            assert_eq!(is_in_tag(Some(&table), iron, *tag), Some(true));
        }
        assert_eq!(
            is_in_tag(Some(&table), iron, key("c:rods/wooden")),
            Some(false)
        );
        assert_eq!(item_tags(Some(&table), stick), Some(vec![]));
        assert_eq!(
            block_tags(Some(&table), block),
            Some(vec![key("minecraft:beacon_base_blocks")])
        );
        assert_eq!(item_tags(None, iron), None);
        assert_eq!(block_tags(None, block), None);
    }

    #[test]
    fn empty_stacks_refuse_before_membership_and_air_is_an_explicit_key() {
        use crate::game::api_values::{StackReadError, TryIntoApi};
        crate::game::api_values::install_parts(&[]).unwrap();
        mod_api::__private::resolve_items(["minecraft:air", "minecraft:stone"]).unwrap();
        let air = mod_api::__private::item_key("minecraft:air").unwrap();
        let stone = mod_api::__private::item_key("minecraft:stone").unwrap();
        let tag = mod_api::__private::tag_key(&mod_api::Identifier::parse("x").unwrap()).unwrap();
        let missing =
            mod_api::__private::tag_key(&mod_api::Identifier::parse("minecraft:y").unwrap())
                .unwrap();
        let mut table = Items::for_tests(
            [(
                "minecraft:x".to_owned(),
                ["minecraft:air".to_owned()].into(),
            )]
            .into(),
        );
        let empty = horizon_client::items::ItemStack::new("minecraft:stone", 0);
        assert_eq!(empty.try_into_api(), Err(StackReadError::Empty));
        assert_eq!(is_in_tag(Some(&table), air, tag), Some(true));
        assert_eq!(is_in_tag(Some(&table), stone, tag), Some(false));
        assert_eq!(is_in_tag(Some(&table), air, missing), Some(false));
        table.item_tag_order.insert(
            "minecraft:x".into(),
            vec!["minecraft:air".into(), "missing:unloaded".into()],
        );
        assert_eq!(
            items(Some(&table), tag),
            None,
            "unresolved members must not produce a partial list"
        );
    }
    #[test]
    fn keys_survive_membership_reload_and_reads_distinguish_unavailable_from_unknown() {
        crate::game::api_values::install_parts(&[]).unwrap();
        mod_api::__private::resolve_items(["minecraft:stick", "minecraft:stone"]).unwrap();
        let stick = mod_api::__private::item_key("minecraft:stick").unwrap();
        let stone = mod_api::__private::item_key("minecraft:stone").unwrap();
        let tag = mod_api::__private::tag_key(&mod_api::Identifier::parse("test:reload").unwrap())
            .unwrap();
        let missing =
            mod_api::__private::tag_key(&mod_api::Identifier::parse("test:missing").unwrap())
                .unwrap();
        let mut table = Items::for_tests(Default::default());
        table
            .item_tags
            .insert("test:reload".into(), ["minecraft:stick".into()].into());
        table
            .item_tag_order
            .insert("test:reload".into(), vec!["minecraft:stick".into()]);
        assert_eq!(is_in_tag(Some(&table), stick, tag), Some(true));
        assert_eq!(items(Some(&table), tag), Some(vec![stick]));
        table
            .item_tags
            .insert("test:reload".into(), ["minecraft:stone".into()].into());
        table
            .item_tag_order
            .insert("test:reload".into(), vec!["minecraft:stone".into()]);
        assert_eq!(is_in_tag(Some(&table), stick, tag), Some(false));
        assert_eq!(items(Some(&table), tag), Some(vec![stone]));
        assert_eq!(is_in_tag(Some(&table), stone, missing), Some(false));
        assert_eq!(items(Some(&table), missing), Some(vec![]));
        assert_eq!(is_in_tag(None, stone, tag), None);
        assert_eq!(items(None, tag), None);
    }
}

#[cfg(test)]
mod mint_tests {
    use super::{game_tag_names, mint_with};
    use horizon_items::items::Items;
    use horizon_world::loot::LootTags;
    use mod_api::Identifier;
    use std::collections::{HashMap, HashSet};

    /// A loot source that lists one entity_type tag and a malformed name.
    struct Loot;
    impl LootTags for Loot {
        fn members(&self, _registry: &str, _tag: &str) -> Vec<String> {
            Vec::new()
        }
        fn tag_names(&self, registry: &str) -> Option<Vec<String>> {
            (registry == "entity_type")
                .then(|| vec!["minecraft:raiders".to_owned(), "Not An Id!".to_owned()])
        }
    }

    /// The loot tags of every registry the loot reads are minted with the item tags: the
    /// entity_type one a block/item/fluid table does not hold, the malformed one skipped.
    #[test]
    fn the_loot_tag_names_are_minted_at_load_too() {
        let items = Items::for_tests(HashMap::from([(
            "minecraft:logs".to_owned(),
            HashSet::new(),
        )]));
        let names = game_tag_names(&items, Some(&Loot), None);
        let mut table = capped_table(10);
        let minted = mint_with(names.iter().map(String::as_str), &mut table);
        assert_eq!(
            minted, 2,
            "minecraft:logs and minecraft:raiders; the malformed one is skipped"
        );
        assert!(table(&Identifier::parse("minecraft:raiders").unwrap()));
    }

    /// A name table of at most `cap` names, as the process's tag table is capped.
    fn capped_table(cap: usize) -> impl FnMut(&Identifier) -> bool {
        let mut names = HashSet::new();
        move |id| {
            if names.contains(&id.to_string()) {
                return true;
            }
            if names.len() >= cap {
                return false;
            }
            names.insert(id.to_string())
        }
    }

    /// Names minted at load keep resolving after a flood fills the table; a name first asked for
    /// after the flood is refused. A mint that never runs leaves `minecraft:logs` unminted.
    #[test]
    fn game_names_minted_at_load_survive_a_flood() {
        let cap = 4;
        let logs = Identifier::parse("minecraft:logs").unwrap();
        let mut table = capped_table(cap);
        let minted = mint_with(
            ["minecraft:logs", "Not An Id!", "minecraft:oak_planks"],
            &mut table,
        );
        assert_eq!(
            minted, 2,
            "the two identifiers resolve, the malformed one is skipped"
        );
        for i in 0..cap {
            let junk = Identifier::parse(&format!("junk:n{i}")).unwrap();
            let _ = table(&junk);
        }
        assert!(table(&logs), "a name minted at load still resolves");
        let late = Identifier::parse("minecraft:stone").unwrap();
        assert!(
            !table(&late),
            "a name first asked for after the flood is refused"
        );
    }

    /// The real mint on the process's table: the names resolve, minting them again is
    /// idempotent, a flood fills the table, and the minted names still resolve with their
    /// keys while a new name past the cap is refused. Own process: the table is process-wide.
    #[test]
    #[ignore = "daily"]
    fn the_load_time_mint_on_the_real_table_survives_a_flood() {
        crate::game::in_own_process(
            "game::native_tags::mint_tests::the_load_time_mint_on_the_real_table_survives_a_flood",
            the_load_time_mint_on_the_real_table_survives_a_flood_in_own_process,
        );
    }

    fn the_load_time_mint_on_the_real_table_survives_a_flood_in_own_process() {
        use super::mint_tag_names;
        let names = ["minecraft:logs", "minecraft:oak_planks"];
        assert_eq!(mint_tag_names(names), 2);
        assert_eq!(mint_tag_names(names), 2, "minting again is idempotent");
        let keys: Vec<_> = names
            .iter()
            .map(|name| mod_api::__private::tag_key(&Identifier::parse(name).unwrap()).unwrap())
            .collect();
        for i in 0..70_000u32 {
            let id = Identifier::parse(&format!("flood:tag_{i}")).unwrap();
            let _ = mod_api::__private::tag_key(&id);
        }
        assert!(
            mod_api::__private::tag_key(&Identifier::parse("minecraft:stone").unwrap()).is_none()
        );
        for (name, key) in names.iter().zip(&keys) {
            assert!(mod_api::__private::with_tag_name(*key, |spelled| spelled == Some(*name)));
        }
        assert_eq!(mint_tag_names(names), 2);
    }
}
