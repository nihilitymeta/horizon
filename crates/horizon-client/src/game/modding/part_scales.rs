//! A mod mob's `part_scales` (its entity type's key): each tick the window reads the synced
//! attachment value a scale names, off the copy the server sent (`remote.attachments`), and
//! hands the renderer the finished scale per model part (`Mob::part_scales`). The renderer
//! reads no attachment, so a mob without the key costs one empty check.

use super::Game;
use horizon_core::nbt::Tag;
use horizon_mod_runtime::attachments::{Attachments, Holder};

/// The string in `field` of the attachment `<namespace>:<name>` the server synced; none when it is
/// absent or not a string.
pub(super) fn synced_text(
    attachments: &Attachments,
    attachment: &str,
    field: &str,
) -> Option<String> {
    let (namespace, name) = attachment.split_once(':')?;
    match attachments
        .encoded_value(namespace, name)?
        .get(&field.into())?
    {
        Tag::String(s) => Some(s.to_string_lossy()),
        _ => None,
    }
}

/// A numeric tag as a number: what a Lua number or an integer becomes in an attachment value.
fn tag_number(tag: &Tag) -> Option<f64> {
    Some(match tag {
        Tag::Byte(v) => f64::from(*v),
        Tag::Short(v) => f64::from(*v),
        Tag::Int(v) => f64::from(*v),
        Tag::Long(v) => *v as f64,
        Tag::Float(bits) => f64::from(f32::from_bits(*bits)),
        Tag::Double(bits) => f64::from_bits(*bits),
        _ => return None,
    })
}

/// The number in `field` of the attachment `<namespace>:<name>` the server synced; none when it is absent.
pub(super) fn synced_number(
    attachments: &Attachments,
    attachment: &str,
    field: &str,
) -> Option<f64> {
    let (namespace, name) = attachment.split_once(':')?;
    attachments
        .encoded_value(namespace, name)?
        .get(&field.into())
        .and_then(tag_number)
}

impl Game<'_> {
    /// Sets each mob's current part scales from its attachments; an absent value reads as 0, so
    /// the scale is its `base`.
    pub(in crate::game) fn refresh_part_scales(&mut self) {
        let Some(remote) = self.remote.as_ref() else {
            return;
        };
        for mob in self.mobs.iter_mut() {
            if mob.kind.part_scales.is_empty() {
                if !mob.part_scales.is_empty() {
                    mob.part_scales.clear();
                }
                continue;
            }
            let attachments = remote.attachments.get(&Holder::Entity(mob.id));
            let scales: Vec<(String, f32)> = mob
                .kind
                .part_scales
                .iter()
                .map(|def| {
                    let value = attachments
                        .and_then(|a| synced_number(a, &def.attachment, &def.field))
                        .unwrap_or(0.0);
                    (def.part.clone(), def.scale(value))
                })
                .collect();
            if mob.part_scales != scales {
                mob.part_scales = scales;
            }
        }
    }
}
