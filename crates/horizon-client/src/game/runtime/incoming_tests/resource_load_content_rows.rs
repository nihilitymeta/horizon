//! A content mod's living entity type gets its template's attribute row with its own overrides.
use super::*;
use horizon_world::attributes::entity::Catalog;

#[test]
#[ignore = "daily"]
fn a_content_entity_type_takes_its_templates_row_with_its_overrides() {
    let root = std::path::PathBuf::from(
        std::env::var_os("HORIZON_TEST_RESOURCES").expect("prepared resources are required"),
    );
    let catalog =
        Catalog::from_json(&horizon_world::json_file::read(&root.join("attributes.json")).unwrap())
            .unwrap();
    let mut types: serde_json::Value =
        horizon_world::json_file::read(&root.join("entity-types.json")).unwrap();
    let mut row = types["minecraft:zombie"].clone();
    row["template"] = "minecraft:zombie".into();
    row["attributes"]["minecraft:scale"] = 2.0.into();
    types["ruby:big"] = row;
    let merged = std::sync::Arc::new(with_content_entity_rows(&catalog, &types).unwrap());
    let live = merged.create("ruby:big").unwrap();
    let base = |name: &str| live.base_value(merged.id(name).unwrap()).unwrap();
    assert_eq!(base("minecraft:scale"), 2.0);
    // Vanilla's zombie armor, unchanged by the override.
    assert_eq!(base("minecraft:armor"), 2.0);
}
