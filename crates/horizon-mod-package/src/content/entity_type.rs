use super::LIVING_TEMPLATES;
use super::entity_sounds::EntitySounds;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// an entity type the mod adds: a copy of a vanilla template's. A thrown one
/// is thrown from `item` and drawn as it; a living one is its template's mob
/// with other `attributes`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntityType {
    /// `<mod id>:<path>`.
    #[serde(skip)]
    pub id: String,
    /// one of [`super::ENTITY_TEMPLATES`].
    pub template: String,
    /// Renderer shadow overrides; omitted values inherit the template.
    #[serde(default, deserialize_with = "deserialize_shadow")]
    pub shadow_radius: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_shadow")]
    pub shadow_strength: Option<f32>,
    /// a thrown type's: one of the mod's own items, which throws it. A
    /// living type has none.
    #[serde(default)]
    pub item: Option<String>,
    /// a thrown type's: what a hit deals to an entity, as `thrown` damage.
    #[serde(default)]
    pub damage: f32,
    /// a living type's default attribute values that differ from its
    /// template's, by attribute id (`minecraft:max_health`): the template's
    /// own attributes only, checked against its row in `entity-types.json`
    /// when the content root builds.
    #[serde(default)]
    pub attributes: BTreeMap<String, f64>,
    /// passenger attachment points (`passenger_attachments`).
    #[serde(default, deserialize_with = "deserialize_passenger_attachments")]
    pub passenger_attachments: Vec<[f32; 3]>,
    /// Omitted slots inherit the template selection.
    #[serde(default)]
    pub sounds: EntitySounds,
    /// a living type's texture, `<namespace>:<path>` (path under `textures/`, no
    /// `.png`), in a namespace the mod owns; omitted, the mob keeps its template's.
    #[serde(default)]
    pub texture: Option<String>,
    /// a living type that never burns, e.g. does not take sunburn or fire damage; omitted, the template's.
    #[serde(default)]
    pub fire_immune: Option<bool>,
    /// a living type's model parts scaled by an attachment's field, by part name: the part is
    /// scaled by `clamp(base + per_unit * attachment[field], min, max)`; omitted, none are scaled.
    #[serde(default)]
    pub part_scales: BTreeMap<String, PartScale>,
    /// a living type's box width in blocks ([`SIZE_BOUNDS`]); omitted, the template's.
    #[serde(default)]
    pub width: Option<f32>,
    /// a living type's box height in blocks ([`SIZE_BOUNDS`]); omitted, the template's.
    #[serde(default)]
    pub height: Option<f32>,
    /// a living type's eye height in blocks, from 0 to its height; omitted, the template's, or
    /// with `height` set, vanilla's default for a sized type (`EntityDimensions.scalable`):
    /// 0.85 of the height.
    #[serde(default)]
    pub eye_height: Option<f32>,
    /// a living type's torso following its head while it stands still; omitted, vanilla's.
    #[serde(default, deserialize_with = "deserialize_body_rotation")]
    pub body_rotation: Option<BodyRotation>,
}

/// How a living type's torso follows its head while the mob stands still
/// (`body_rotation`). Every mode turns a moving mob's body to its heading.
/// Vanilla does not sync body yaw, so the server and every client run the
/// type's mode from this same value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum BodyRotation {
    /// `BodyRotationControl`: after a 10 tick pause the torso catches up with
    /// the head over 10 ticks.
    #[default]
    Vanilla,
    /// The head stays within `getMaxHeadYRot` of the torso, and the torso
    /// turns toward the head at most `degrees_per_tick` a tick.
    Smooth { degrees_per_tick: f32 },
    /// The head stays within `getMaxHeadYRot` of the torso; the torso does
    /// not turn.
    Frozen,
}

impl BodyRotation {
    /// `"smooth"` without a rate.
    pub const SMOOTH_DEGREES_PER_TICK: f32 = 5.0;
    /// The accepted `degrees_per_tick`.
    pub const DEGREES_PER_TICK: std::ops::RangeInclusive<f64> = 0.1..=90.0;
}

/// `"vanilla"`, `"smooth"`, `"frozen"`, or `{ "mode": ..., "degrees_per_tick": N }`
/// (smooth only, N from 0.1 to 90).
fn deserialize_body_rotation<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<BodyRotation>, D::Error> {
    use serde::de::Error;
    use serde_json::Value;
    let named = |mode: &str| match mode {
        "vanilla" => Ok(BodyRotation::Vanilla),
        "smooth" => Ok(BodyRotation::Smooth {
            degrees_per_tick: BodyRotation::SMOOTH_DEGREES_PER_TICK,
        }),
        "frozen" => Ok(BodyRotation::Frozen),
        _ => Err(D::Error::custom(format!(
            "body_rotation mode {mode:?} is \"vanilla\", \"smooth\" or \"frozen\""
        ))),
    };
    match Value::deserialize(d)? {
        Value::String(mode) => named(&mode).map(Some),
        Value::Object(fields) => {
            if let Some(key) = fields
                .keys()
                .find(|k| *k != "mode" && *k != "degrees_per_tick")
            {
                return Err(D::Error::custom(format!(
                    "body_rotation has no key {key:?} (it takes mode and degrees_per_tick)"
                )));
            }
            let Some(mode) = fields.get("mode").and_then(Value::as_str) else {
                return Err(D::Error::custom(
                    "body_rotation's object names its mode: {\"mode\": \"smooth\", ...}",
                ));
            };
            let mode = named(mode)?;
            let Some(rate) = fields.get("degrees_per_tick") else {
                return Ok(Some(mode));
            };
            if !matches!(mode, BodyRotation::Smooth { .. }) {
                return Err(D::Error::custom(
                    "body_rotation: only the smooth mode takes degrees_per_tick",
                ));
            }
            match rate.as_f64() {
                Some(rate) if BodyRotation::DEGREES_PER_TICK.contains(&rate) => {
                    Ok(Some(BodyRotation::Smooth {
                        degrees_per_tick: rate as f32,
                    }))
                }
                _ => Err(D::Error::custom(format!(
                    "body_rotation: degrees_per_tick is a number from 0.1 to 90, not {rate}"
                ))),
            }
        }
        _ => Err(D::Error::custom(
            "body_rotation is \"vanilla\", \"smooth\", \"frozen\" or {\"mode\": \"smooth\", \"degrees_per_tick\": 5}",
        )),
    }
}

/// the smallest and largest `width` and `height` a living mod type may set, in blocks.
pub const SIZE_BOUNDS: std::ops::RangeInclusive<f32> = 0.1..=16.0;

/// vanilla's eye height of a type sized without one: `EntityDimensions.defaultEyeHeight`.
pub const DEFAULT_EYE_HEIGHT: f32 = 0.85;

/// one entry of `part_scales`: a part's scale from an attachment's field.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PartScale {
    /// `<namespace>:<name>` of the attachment, in a namespace the mod owns.
    pub attachment: String,
    /// the attachment's field the scale reads.
    pub field: String,
    #[serde(default = "one")]
    pub base: f64,
    #[serde(default)]
    pub per_unit: f64,
    #[serde(default = "tenth")]
    pub min: f64,
    #[serde(default = "four")]
    pub max: f64,
}

fn one() -> f64 {
    1.0
}

fn tenth() -> f64 {
    0.1
}

fn four() -> f64 {
    4.0
}

fn deserialize_passenger_attachments<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<[f32; 3]>, D::Error> {
    use serde_json::Value;
    match Value::deserialize(d)? {
        Value::Number(n) => Ok(vec![[0.0, n.as_f64().unwrap_or(0.0) as f32, 0.0]]),
        Value::Array(a) if a.len() == 3 && a.iter().all(|v| v.is_number()) => {
            let p = [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
            ];
            Ok(vec![p])
        }
        Value::Array(a) => a
            .into_iter()
            .map(|v| match v {
                Value::Number(n) => Ok([0.0, n.as_f64().unwrap_or(0.0) as f32, 0.0]),
                Value::Array(coords) if coords.len() == 3 => Ok([
                    coords[0]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                    coords[1]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                    coords[2]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                ]),
                _ => Err(serde::de::Error::custom(
                    "expected attachment point [x, y, z] or height y",
                )),
            })
            .collect(),
        _ => Err(serde::de::Error::custom(
            "expected attachment point or list",
        )),
    }
}

impl EntityType {
    /// whether the type copies a living mob ([`LIVING_TEMPLATES`]).
    pub fn is_living(&self) -> bool {
        LIVING_TEMPLATES.contains(&self.template.as_str())
    }

    /// a living type's `width`, `height` and `eye_height` are within bounds. An eye height
    /// without a height is checked against the template's when the content root builds.
    pub(super) fn validate_size(&self, name: &str) -> Result<(), String> {
        let (low, high) = (SIZE_BOUNDS.start(), SIZE_BOUNDS.end());
        for (key, value) in [("width", self.width), ("height", self.height)] {
            if let Some(value) = value
                && !SIZE_BOUNDS.contains(&value)
            {
                return Err(format!(
                    "{name}: {key} {value} is out of bounds ({low} to {high} blocks)"
                ));
            }
        }
        if let Some(eye) = self.eye_height {
            let top = self.height.unwrap_or(*high);
            if !(0.0..=top).contains(&eye) {
                return Err(format!(
                    "{name}: eye_height {eye} is out of bounds (0 to the height, {top} blocks)"
                ));
            }
        }
        Ok(())
    }
}

impl EntityType {
    pub(super) fn validate_thrown_attachments_and_sounds(&self, name: &str) -> Result<(), String> {
        if self.shadow_radius.is_some() || self.shadow_strength.is_some() {
            return Err(format!(
                "{name}: only a living type has renderer shadow overrides"
            ));
        }
        if !self.passenger_attachments.is_empty() {
            return Err(format!(
                "{name}: only a living type has passenger attachments (its template is {})",
                self.template
            ));
        }
        if self.sounds != EntitySounds::default() {
            return Err(format!(
                "{name}: only a living type has sounds (its template is {})",
                self.template
            ));
        }
        if self.texture.is_some() {
            return Err(format!(
                "{name}: only a living type has a texture (its template is {})",
                self.template
            ));
        }
        if self.fire_immune.is_some() {
            return Err(format!(
                "{name}: only a living type has fire_immune (its template is {})",
                self.template
            ));
        }
        if !self.part_scales.is_empty() {
            return Err(format!(
                "{name}: only a living type has part_scales (its template is {})",
                self.template
            ));
        }
        if self.width.is_some() || self.height.is_some() || self.eye_height.is_some() {
            return Err(format!(
                "{name}: only a living type has width, height or eye_height (its template is {})",
                self.template
            ));
        }
        if self.body_rotation.is_some() {
            return Err(format!(
                "{name}: only a living type has body_rotation (its template is {})",
                self.template
            ));
        }
        Ok(())
    }
}

fn deserialize_shadow<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    let value = f32::deserialize(d)?;
    if !value.is_finite() || value < 0.0 {
        return Err(serde::de::Error::custom(
            "shadow value must be finite and nonnegative",
        ));
    }
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use super::{BodyRotation, EntityType};
    use crate::{Package, content::Content};

    #[test]
    fn body_rotation_takes_a_mode_or_a_smooth_rate_from_a_tenth_to_ninety() {
        let parse = |value: &str| {
            serde_json::from_str::<EntityType>(&format!(
                r#"{{"template":"minecraft:zombie","body_rotation":{value}}}"#
            ))
            .map(|t| t.body_rotation)
            .map_err(|e| e.to_string())
        };
        let at = |rate: &str| parse(&format!(r#"{{"mode":"smooth","degrees_per_tick":{rate}}}"#));
        let smooth = |degrees_per_tick| Ok(Some(BodyRotation::Smooth { degrees_per_tick }));
        assert_eq!(parse(r#""vanilla""#), Ok(Some(BodyRotation::Vanilla)));
        assert_eq!(parse(r#""frozen""#), Ok(Some(BodyRotation::Frozen)));
        assert_eq!(
            parse(r#"{"mode":"frozen"}"#),
            Ok(Some(BodyRotation::Frozen))
        );
        assert_eq!(parse(r#""smooth""#), smooth(5.0));
        assert_eq!(at("7"), smooth(7.0));
        assert_eq!(at("0.1"), smooth(0.1));
        assert_eq!(at("90"), smooth(90.0));
        for rate in ["0.09", "90.5", "-5", "\"5\""] {
            let error = at(rate).unwrap_err();
            assert!(error.contains("from 0.1 to 90"), "{rate}: {error}");
        }
        for (value, why) in [
            (
                r#"{"mode":"frozen","degrees_per_tick":5}"#,
                "only the smooth mode",
            ),
            (r#"{"mode":"smooth","rate":5}"#, "no key \"rate\""),
            (r#"{"degrees_per_tick":5}"#, "names its mode"),
            (r#""spin""#, "mode \"spin\""),
            ("true", "body_rotation is"),
        ] {
            let error = parse(value).unwrap_err();
            assert!(error.contains(why), "{value}: {error}");
        }
        let omitted = r#"{"template":"minecraft:zombie"}"#;
        let omitted: EntityType = serde_json::from_str(omitted).unwrap();
        assert_eq!(omitted.body_rotation, None);
    }

    #[test]
    fn shadow_admission_rejects_negative_and_nonfinite_values_with_filename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shadow.hmod");
        let name = "data/bird/horizon/entity_type/mob.json";
        let manifest = r#"id = "bird"
name = "Bird"
version = "1.0"
api = "0.2"
side = "both"
capabilities = ["registries"]
"#;
        for key in ["shadow_radius", "shadow_strength"] {
            for value in ["-1", "1e100", "1e999", "NaN"] {
                let file = format!(r#"{{"template":"minecraft:zombie","{key}":{value}}}"#);
                std::fs::write(
                    &path,
                    Package::write_files(manifest, &[(name, file.as_bytes())]).unwrap(),
                )
                .unwrap();
                let package = Package::read(&path).unwrap();
                let error = Content::read(&path, &package.manifest).unwrap_err();
                assert!(error.contains(name), "{error}");
            }
        }
    }

    /// `width` and `height` from 0.1 to 16 blocks and `eye_height` from 0 to the height are
    /// read; a value outside refuses the package, naming the file and the key.
    #[test]
    fn size_keys_are_read_within_bounds_and_refused_outside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("leech.hmod");
        let name = "data/bird/horizon/entity_type/leech.json";
        let manifest = r#"id = "bird"
name = "Bird"
version = "1.0"
api = "0.2"
side = "both"
capabilities = ["registries"]
"#;
        let read = |keys: &str| {
            let file = format!(r#"{{"template":"minecraft:zombie"{keys}}}"#);
            std::fs::write(
                &path,
                Package::write_files(manifest, &[(name, file.as_bytes())]).unwrap(),
            )
            .unwrap();
            let package = Package::read(&path).unwrap();
            Content::read(&path, &package.manifest)
        };
        let content = read(r#","width":0.4,"height":0.3,"eye_height":0.2"#).unwrap();
        let t = &content.entity_types[0];
        assert_eq!(
            (t.width, t.height, t.eye_height),
            (Some(0.4), Some(0.3), Some(0.2))
        );
        let edges = read(r#","width":0.1,"height":16,"eye_height":16"#).unwrap();
        let t = &edges.entity_types[0];
        assert_eq!(
            (t.width, t.height, t.eye_height),
            (Some(0.1), Some(16.0), Some(16.0))
        );
        let plain = read("").unwrap();
        let t = &plain.entity_types[0];
        assert_eq!((t.width, t.height, t.eye_height), (None, None, None));
        for (keys, key) in [
            (r#","width":0.05"#, "width"),
            (r#","width":16.5"#, "width"),
            (r#","height":0"#, "height"),
            (r#","height":-1"#, "height"),
            (r#","height":1e100"#, "height"),
            (r#","eye_height":-0.1"#, "eye_height"),
            (r#","eye_height":17"#, "eye_height"),
            (r#","height":0.3,"eye_height":0.4"#, "eye_height"),
        ] {
            let error = read(keys).unwrap_err();
            assert!(
                error.contains(name) && error.contains(key),
                "{keys}: {error}"
            );
            assert!(error.contains("out of bounds"), "{keys}: {error}");
        }
    }
}
