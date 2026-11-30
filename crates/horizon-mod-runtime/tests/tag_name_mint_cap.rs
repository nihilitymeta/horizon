//! The load-time mint on the real process-wide tag table: names minted before a flood of junk
//! still resolve with their slots, a name first asked for past the cap is refused, and minting an
//! already-minted name again changes nothing. Its own binary: the table is process-wide.
use horizon_core::identifier::Identifier;
use horizon_mod_runtime::registry_keys::{tag_slot, with_tag_name};

/// The mint the game runs at load (`horizon-client`'s `mint_tag_names`): each identifier-shaped
/// name once through the table; returns how many resolved.
fn mint<'a>(names: impl IntoIterator<Item = &'a str>) -> usize {
    names
        .into_iter()
        .filter_map(|name| Identifier::parse(name).ok())
        .filter(|id| tag_slot(id).is_some())
        .count()
}

#[test]
fn names_minted_at_load_survive_a_flood_and_the_mint_is_idempotent() {
    let game = ["minecraft:logs", "minecraft:oak_planks", "minecraft:water"];
    assert_eq!(mint(game.iter().copied().chain(["Not An Id!"])), 3);
    let slots: Vec<u32> = game
        .iter()
        .map(|name| tag_slot(&Identifier::parse(name).unwrap()).unwrap())
        .collect();

    let mut refused = 0;
    for i in 0..70_000u32 {
        let id = Identifier::parse(&format!("flood:tag_{i}")).unwrap();
        if tag_slot(&id).is_none() {
            refused += 1;
        }
    }
    assert!(refused > 0, "the flood reached the cap");

    for (name, slot) in game.iter().zip(&slots) {
        let id = Identifier::parse(name).unwrap();
        assert_eq!(tag_slot(&id), Some(*slot), "{name} keeps its slot");
        assert!(with_tag_name(*slot, |spelled| spelled == Some(*name)));
    }
    assert_eq!(
        tag_slot(&Identifier::parse("minecraft:stone").unwrap()),
        None,
        "a name first asked for past the cap is refused"
    );
    assert_eq!(
        mint(game),
        3,
        "minting minted names again resolves them all"
    );
    for (name, slot) in game.iter().zip(&slots) {
        assert_eq!(tag_slot(&Identifier::parse(name).unwrap()), Some(*slot));
    }
}
