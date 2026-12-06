use super::super::EntityType;
use super::mod_entity_row;

#[test]
fn a_living_mod_types_row_is_its_templates_with_its_attributes() {
    let zombie = r#"{"width":0.6,"height":1.95,"eye_height":1.74,"category":"monster","fire_immune":false,"attributes":{"minecraft:max_health":20.0,"minecraft:movement_speed":0.23000000417232513,"minecraft:armor":2.0}}"#;
    let row = serde_json::value::RawValue::from_string(zombie.to_owned()).unwrap();
    let ghoul = |attributes: &[(&str, f64)], attachments: &[[f32; 3]]| EntityType {
        id: "ruby:ghoul".into(),
        template: "minecraft:zombie".into(),
        shadow_radius: Some(0.2),
        shadow_strength: Some(0.6),
        item: None,
        damage: 0.0,
        sounds: Default::default(),
        attributes: attributes.iter().map(|&(a, v)| (a.into(), v)).collect(),
        passenger_attachments: attachments.to_vec(),
        texture: None,
        fire_immune: None,
        part_scales: Default::default(),
        width: None,
        height: None,
        eye_height: None,
        body_rotation: None,
    };
    let modded = ghoul(&[("minecraft:max_health", 40.0)], &[[0.0, 0.7, -0.1]]);
    let written: serde_json::Value =
        serde_json::from_slice(&mod_entity_row(&row, &modded).unwrap()).unwrap();
    let mut expected: serde_json::Value = serde_json::from_str(zombie).unwrap();
    expected["attributes"]["minecraft:max_health"] = 40.0.into();
    expected["shadow_radius"] = serde_json::json!(0.2);
    expected["shadow_strength"] = serde_json::json!(0.6);
    expected["template"] = "minecraft:zombie".into();
    expected["passenger_attachments"] = serde_json::json!([[0.0, 0.7, -0.1]]);
    assert_eq!(written, expected);
    // the untouched speed keeps the template's text, not a reparsed float.
    let text = String::from_utf8(mod_entity_row(&row, &ghoul(&[], &[])).unwrap()).unwrap();
    assert!(text.contains("0.23000000417232513"), "{text}");
    assert!(!text.contains("passenger_attachments"), "{text}");
    let e = mod_entity_row(&row, &ghoul(&[("minecraft:flying_speed", 1.0)], &[])).unwrap_err();
    assert!(e.contains("not one of minecraft:zombie's"), "{e}");
}

#[test]
fn a_living_mod_types_row_carries_its_part_scales() {
    let zombie = r#"{"width":0.6,"height":1.95,"eye_height":1.74,"category":"monster","fire_immune":false,"attributes":{"minecraft:max_health":20.0}}"#;
    let row = serde_json::value::RawValue::from_string(zombie.to_owned()).unwrap();
    let mut ghoul = EntityType {
        id: "ruby:ghoul".into(),
        template: "minecraft:zombie".into(),
        shadow_radius: None,
        shadow_strength: None,
        item: None,
        damage: 0.0,
        sounds: Default::default(),
        attributes: Default::default(),
        passenger_attachments: Vec::new(),
        texture: None,
        fire_immune: None,
        part_scales: Default::default(),
        width: None,
        height: None,
        eye_height: None,
        body_rotation: None,
    };
    let plain: serde_json::Value =
        serde_json::from_slice(&mod_entity_row(&row, &ghoul).unwrap()).unwrap();
    assert!(plain.get("part_scales").is_none(), "{plain}");
    ghoul.part_scales.insert(
        "right_arm".into(),
        horizon_mod_package::content::PartScale {
            attachment: "ruby:seat".into(),
            field: "level".into(),
            base: 1.0,
            per_unit: 0.25,
            min: 0.5,
            max: 3.0,
        },
    );
    let written: serde_json::Value =
        serde_json::from_slice(&mod_entity_row(&row, &ghoul).unwrap()).unwrap();
    assert_eq!(
        written["part_scales"]["right_arm"],
        serde_json::json!({"attachment": "ruby:seat", "field": "level", "base": 1.0, "per_unit": 0.25, "min": 0.5, "max": 3.0})
    );
}

#[test]
fn a_living_mod_types_row_carries_its_box() {
    let zombie = r#"{"width":0.6,"height":1.95,"eye_height":1.74,"category":"monster"}"#;
    let row = serde_json::value::RawValue::from_string(zombie.to_owned()).unwrap();
    let leech = |width, height, eye_height| EntityType {
        id: "ruby:leech".into(),
        template: "minecraft:zombie".into(),
        shadow_radius: None,
        shadow_strength: None,
        item: None,
        damage: 0.0,
        sounds: Default::default(),
        attributes: Default::default(),
        passenger_attachments: Vec::new(),
        texture: None,
        fire_immune: None,
        part_scales: Default::default(),
        width,
        height,
        eye_height,
        body_rotation: None,
    };
    let size = |t: &EntityType| {
        let row: serde_json::Value =
            serde_json::from_slice(&mod_entity_row(&row, t).unwrap()).unwrap();
        [&row["width"], &row["height"], &row["eye_height"]].map(|v| v.as_f64().unwrap() as f32)
    };
    assert_eq!(
        size(&leech(Some(0.4), Some(0.3), Some(0.2))),
        [0.4, 0.3, 0.2]
    );
    // without keys, the template's box; a width alone keeps its height and eyes.
    assert_eq!(size(&leech(None, None, None)), [0.6, 1.95, 1.74]);
    assert_eq!(size(&leech(Some(1.5), None, None)), [1.5, 1.95, 1.74]);
    // a height alone puts the eyes at vanilla's 0.85 of it (`EntityDimensions.scalable`).
    assert_eq!(
        size(&leech(None, Some(0.3), None)),
        [0.6, 0.3, 0.3_f32 * 0.85_f32]
    );
    // eyes alone stay under the template's height.
    assert_eq!(size(&leech(None, None, Some(1.0))), [0.6, 1.95, 1.0]);
    let e = mod_entity_row(&row, &leech(None, None, Some(2.0))).unwrap_err();
    assert!(e.contains("above minecraft:zombie's height"), "{e}");
}

/// The row is what the server and every client build the type from: both read the same
/// `body_rotation` back.
#[test]
fn a_living_mod_types_row_carries_its_body_rotation() {
    use horizon_mod_package::content::BodyRotation;
    let zombie = r#"{"width":0.6,"height":1.95,"eye_height":1.74,"category":"monster","fire_immune":false,"attributes":{"minecraft:max_health":20.0}}"#;
    let row = serde_json::value::RawValue::from_string(zombie.to_owned()).unwrap();
    let mut ghoul: EntityType = serde_json::from_str(r#"{"template":"minecraft:zombie"}"#).unwrap();
    let plain: serde_json::Value =
        serde_json::from_slice(&mod_entity_row(&row, &ghoul).unwrap()).unwrap();
    assert!(plain.get("body_rotation").is_none(), "{plain}");
    for mode in [
        BodyRotation::Frozen,
        BodyRotation::Smooth {
            degrees_per_tick: 7.5,
        },
    ] {
        ghoul.body_rotation = Some(mode);
        let written: serde_json::Value =
            serde_json::from_slice(&mod_entity_row(&row, &ghoul).unwrap()).unwrap();
        let read: BodyRotation = serde_json::from_value(written["body_rotation"].clone()).unwrap();
        assert_eq!(read, mode);
    }
}
