#[derive(Clone, Copy)]
pub(super) enum BodyRotation {
    Vanilla,
    Smooth { degrees_per_tick: f32 },
    Frozen,
}
