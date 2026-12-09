//! The looks of a declared screen that vanilla's GUI calls cannot draw: TrueType text a mod ships,
//! rounded rectangles with borders of any width, and sprites at fractional GUI positions
//! (docs/event-horizon/design-ui-screens.md, "Looks"). Everything here is placed in GUI pixels at
//! any precision and snapped to the window's physical pixels when painted, so a `"units": "dp"`
//! screen is as sharp as Horizon's own overlays (`ui_theme`).
//!
//! Fonts are registered by id (`<namespace>:<path>`) when the game loads the mods' resources;
//! glyphs and corner masks are rasterized on first use into the atlas region
//! [`ATLAS_REGION`], uploaded with the batch's patches.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{LazyLock, RwLock};

use ab_glyph::{Font as _, FontArc, GlyphId, PxScale, ScaleFont as _};

use crate::hud::{HudAtlas, HudBatch, Rect};

/// The run-time atlas region the glyphs and corner masks go in (`HudAtlas` reserves it).
pub const ATLAS_REGION: &str = "horizon/screen-text";

/// A look of a declared screen, in GUI pixels at any precision. Colours are ARGB.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// A rectangle `[x, y, w, h]` filled with `fill`, its corners rounded by `radius` (top left,
    /// top right, bottom right, bottom left), and a `border` of `widths` (top, right, bottom,
    /// left) inside its edge.
    Shape {
        rect: [f32; 4],
        radius: [f32; 4],
        fill: u32,
        border: u32,
        widths: [f32; 4],
    },
    /// `text` in the registered font `font` at `size` GUI pixels to the em, its line's top left
    /// at `(x, y)`: the baseline sits half the line gap below the font's ascent, as Figma's "auto"
    /// line height places it.
    Text {
        text: String,
        font: String,
        size: f32,
        x: f32,
        y: f32,
        color: u32,
    },
    /// A GUI sprite (`<namespace>:<path>`) over `rect`, tinted. With `slice` a sprite without
    /// `gui.scaling` metadata keeps a one-pixel nine-slice border (a panel's background);
    /// without it, it stretches as vanilla's `blitSprite` does (an `image` node's icon).
    Image {
        sprite: String,
        rect: [f32; 4],
        color: u32,
        slice: bool,
    },
}

struct Registered {
    fonts: Vec<(String, FontArc)>,
    /// Bumped on every registration, so cached glyphs of a replaced font are dropped.
    generation: u64,
}

static FONTS: LazyLock<RwLock<Registered>> = LazyLock::new(|| {
    RwLock::new(Registered {
        fonts: Vec::new(),
        generation: 0,
    })
});

/// The largest font file a screen may register (a mod's content files are capped at the same).
pub const MAX_FONT_BYTES: usize = 16 << 20;

/// Registers (or replaces) the TrueType or OpenType font `id` from its file's bytes.
pub fn register(id: &str, bytes: Vec<u8>) -> Result<(), String> {
    if bytes.len() > MAX_FONT_BYTES {
        return Err(format!("font {id}: over {} MiB", MAX_FONT_BYTES >> 20));
    }
    let font = FontArc::try_from_vec(bytes).map_err(|e| format!("font {id}: {e}"))?;
    let mut fonts = FONTS.write().unwrap_or_else(|e| e.into_inner());
    match fonts.fonts.iter_mut().find(|(name, _)| name == id) {
        Some(slot) => slot.1 = font,
        None => fonts.fonts.push((id.to_owned(), font)),
    }
    fonts.generation += 1;
    Ok(())
}

/// Forgets every registered font (a resource reload registers them again).
pub fn clear() {
    let mut fonts = FONTS.write().unwrap_or_else(|e| e.into_inner());
    fonts.fonts.clear();
    fonts.generation += 1;
}

/// The font registered as `id`, with its index (the glyph cache's key) and the registry's
/// generation.
fn font(id: &str) -> Option<(u16, FontArc, u64)> {
    let fonts = FONTS.read().unwrap_or_else(|e| e.into_inner());
    let index = fonts.fonts.iter().position(|(name, _)| name == id)?;
    Some((index as u16, fonts.fonts[index].1.clone(), fonts.generation))
}

/// Whether a font `id` is registered.
pub fn is_registered(id: &str) -> bool {
    font(id).is_some()
}

/// The ab_glyph scale for an em of `px` pixels.
fn scale(font: &FontArc, px: f32) -> PxScale {
    let upem = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(px * font.height_unscaled() / upem)
}

/// The size of `text` in font `id` at `size` to the em, in the same unit as `size`: its advance
/// and its line's height (ascent, descent and line gap). `None` when the font is not registered.
pub fn measure(id: &str, size: f32, text: &str) -> Option<(f32, f32)> {
    let (_, font, _) = font(id)?;
    let scaled = font.as_scaled(scale(&font, size));
    let mut prev: Option<GlyphId> = None;
    let mut width = 0.0;
    for ch in text.chars() {
        let glyph = font.glyph_id(ch);
        width += prev.map_or(0.0, |p| scaled.kern(p, glyph)) + scaled.h_advance(glyph);
        prev = Some(glyph);
    }
    let line = scaled.ascent() - scaled.descent() + scaled.line_gap();
    Some((width, line))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// Font index, glyph, size in quarter physical pixels.
    Glyph(u16, u16, u16),
    /// A quarter disc of this radius in physical pixels, or a quarter ring of this thickness.
    Corner(u16, u16),
}

#[derive(Clone, Copy)]
struct Cached {
    rect: Option<Rect>,
    left: f32,
    top: f32,
}

struct Cache {
    entries: HashMap<Key, Cached>,
    shelf: (u32, u32, u32),
    pending: Vec<crate::font::Patch>,
    atlas: usize,
    generation: u64,
    /// A glyph or corner found no room this frame: the region starts over at the frame's end.
    full: bool,
    /// The frame began with an empty region: when it fills anyway, what the screen shows needs
    /// more than the region holds, so starting over would only rasterize it all again.
    started_empty: bool,
}

thread_local! {
    static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) };
}

fn with_cache<R>(atlas: &HudAtlas, generation: u64, f: impl FnOnce(&mut Cache) -> R) -> R {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let id = atlas as *const HudAtlas as usize;
        let cache = c.get_or_insert_with(|| Cache {
            entries: HashMap::new(),
            shelf: (0, 0, 0),
            pending: Vec::new(),
            atlas: id,
            generation,
            full: false,
            started_empty: true,
        });
        if cache.atlas != id || cache.generation != generation {
            cache.atlas = id;
            cache.generation = generation;
            cache.pending.clear();
            cache.start_over();
        }
        f(cache)
    })
}

/// Whether a `w x h` mask fits the region at all: anything larger is refused before its pixels
/// are allocated.
fn fits(atlas: &HudAtlas, w: u32, h: u32) -> bool {
    atlas
        .sprites
        .get(ATLAS_REGION)
        .is_some_and(|region| w <= region.w && h <= region.h)
}

impl Cache {
    fn start_over(&mut self) {
        self.entries.clear();
        self.shelf = (0, 0, 0);
        self.full = false;
        self.started_empty = true;
    }

    /// The end of a frame: a region that filled up starts over, unless it was already empty
    /// when the frame began. What did not fit stays undrawn (cached as such, so it is not
    /// rasterized again every frame) until a glyph not seen yet misses.
    fn end_frame(&mut self) {
        if self.full && !self.started_empty {
            self.start_over();
        } else {
            self.full = false;
            self.started_empty = false;
        }
    }

    /// Reserves `w x h` pixels of the region. When it is full, nothing is forgotten until the
    /// frame ends: the glyphs already drawn this frame keep their pixels.
    fn place(&mut self, atlas: &HudAtlas, w: u32, h: u32) -> Option<(u32, u32, Rect)> {
        let region = atlas.sprites.get(ATLAS_REGION).copied()?;
        if !fits(atlas, w, h) {
            // Larger than the whole region: starting over would not make room.
            return None;
        }
        let (mut x, mut y, mut row) = self.shelf;
        if x + w + 1 > region.w {
            x = 0;
            y += row + 1;
            row = 0;
        }
        if y + h > region.h {
            self.full = true;
            return None;
        }
        self.shelf = (x + w + 1, y, row.max(h));
        Some((x, y, region))
    }

    fn upload(&mut self, atlas: &HudAtlas, w: u32, h: u32, alpha: &[f32]) -> Option<Rect> {
        let (x, y, region) = self.place(atlas, w, h)?;
        let (ax, ay) = (
            (region.u0 * atlas.width as f32).round() as u32 + x,
            (region.v0 * atlas.height as f32).round() as u32 + y,
        );
        let rgba = alpha
            .iter()
            .flat_map(|a| [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8])
            .collect();
        self.pending.push(crate::font::Patch {
            x: ax,
            y: ay,
            width: w,
            height: h,
            rgba,
        });
        let (aw, ah) = (atlas.width as f32, atlas.height as f32);
        Some(Rect {
            u0: ax as f32 / aw,
            v0: ay as f32 / ah,
            u1: (ax + w) as f32 / aw,
            v1: (ay + h) as f32 / ah,
            w,
            h,
        })
    }

    fn glyph(
        &mut self,
        atlas: &HudAtlas,
        (index, font): (u16, &FontArc),
        id: GlyphId,
        px: f32,
    ) -> Cached {
        let size = (px * 4.0).round().clamp(1.0, f32::from(u16::MAX)) as u16;
        let key = Key::Glyph(index, id.0, size);
        if let Some(c) = self.entries.get(&key) {
            return *c;
        }
        let glyph = id.with_scale_and_position(
            scale(font, f32::from(size) / 4.0),
            ab_glyph::point(0.0, 0.0),
        );
        let made = match font.outline_glyph(glyph) {
            Some(outline) => {
                let b = outline.px_bounds();
                let (w, h) = (b.width() as u32, b.height() as u32);
                // A glyph larger than the whole region is never drawn: its pixels are not even
                // allocated.
                let rect = fits(atlas, w, h).then(|| {
                    let mut alpha = vec![0.0; (w * h) as usize];
                    outline.draw(|x, y, c| {
                        if x < w && y < h {
                            alpha[(y * w + x) as usize] = c;
                        }
                    });
                    self.upload(atlas, w, h, &alpha)
                });
                Cached {
                    rect: rect.flatten(),
                    left: b.min.x,
                    top: b.min.y,
                }
            }
            // A space: nothing to draw, nothing to retry.
            None => Cached {
                rect: None,
                left: 0.0,
                top: 0.0,
            },
        };
        self.entries.insert(key, made);
        made
    }

    /// The top-left quadrant of a disc of radius `r` centred at `(r, r)` (`ring` 0), or of a
    /// ring `ring` pixels thick inside it, 4x4 supersampled.
    fn corner(&mut self, atlas: &HudAtlas, r: u16, ring: u16) -> Option<Rect> {
        let key = Key::Corner(r, ring);
        if let Some(c) = self.entries.get(&key) {
            return c.rect;
        }
        let n = u32::from(r);
        if !fits(atlas, n, n) {
            self.entries.insert(
                key,
                Cached {
                    rect: None,
                    left: 0.0,
                    top: 0.0,
                },
            );
            return None;
        }
        let (rf, inner) = (f32::from(r), f32::from(r) - f32::from(ring));
        let mut alpha = vec![0.0; (n * n) as usize];
        for y in 0..n {
            for x in 0..n {
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                        let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                        let d = ((px - rf).powi(2) + (py - rf).powi(2)).sqrt();
                        if d <= rf && (ring == 0 || d >= inner) {
                            hits += 1;
                        }
                    }
                }
                alpha[(y * n + x) as usize] = hits as f32 / 16.0;
            }
        }
        let rect = self.upload(atlas, n, n, &alpha);
        self.entries.insert(
            key,
            Cached {
                rect,
                left: 0.0,
                top: 0.0,
            },
        );
        rect
    }
}

/// Paints one look into `batch`, snapped to its physical pixels.
pub fn paint(batch: &mut HudBatch, atlas: &HudAtlas, look: &Look) {
    match look {
        Look::Shape {
            rect,
            radius,
            fill,
            border,
            widths,
        } => {
            let mut p = Painter::new(batch, atlas);
            p.shape(*rect, *radius, *fill, *border, *widths);
        }
        Look::Text {
            text,
            font,
            size,
            x,
            y,
            color,
        } => {
            let mut p = Painter::new(batch, atlas);
            p.text(font, *size, (*x, *y), *color, text);
        }
        Look::Image {
            sprite,
            rect: [x, y, w, h],
            color,
            slice,
        } => {
            let s = batch.scale.max(f32::EPSILON);
            let snap = |v: f32| (v * s).round() / s;
            let (x0, y0) = (snap(*x), snap(*y));
            let draw = if *slice {
                crate::ui::nine_slice
            } else {
                crate::ui::blit_sprite
            };
            draw(
                batch,
                atlas,
                &crate::screen_draw::sprite_atlas_key(sprite),
                x0,
                y0,
                snap(x + w) - x0,
                snap(y + h) - y0,
                crate::hud_layout::abgr(*color),
            );
        }
    }
}

/// Moves the glyphs and corners rasterized this frame into the batch's atlas uploads.
pub fn flush(batch: &mut HudBatch, atlas: &HudAtlas) {
    let generation = FONTS.read().unwrap_or_else(|e| e.into_inner()).generation;
    let pending = with_cache(atlas, generation, |c| {
        c.end_frame();
        std::mem::take(&mut c.pending)
    });
    batch.patches.extend(pending);
}

/// Drawing in physical pixels: `scale` of them to a GUI pixel.
struct Painter<'a> {
    batch: &'a mut HudBatch,
    atlas: &'a HudAtlas,
    scale: f32,
}

impl<'a> Painter<'a> {
    fn new(batch: &'a mut HudBatch, atlas: &'a HudAtlas) -> Self {
        let scale = batch.scale.max(f32::EPSILON);
        Self {
            batch,
            atlas,
            scale,
        }
    }

    /// A fill of the physical-pixel rectangle `[x0, x1) x [y0, y1)`.
    fn fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
        if x1 > x0 && y1 > y0 {
            let s = self.scale;
            self.batch.fill(
                self.atlas,
                x0 / s,
                y0 / s,
                (x1 - x0) / s,
                (y1 - y0) / s,
                color,
            );
        }
    }

    /// The quad of a corner mask at the physical pixel `(x, y)`, mirrored by `flip`.
    fn corner(&mut self, rect: Rect, (x, y): (f32, f32), r: f32, flip: (bool, bool), color: u32) {
        let (u0, u1) = if flip.0 {
            (rect.u1, rect.u0)
        } else {
            (rect.u0, rect.u1)
        };
        let (v0, v1) = if flip.1 {
            (rect.v1, rect.v0)
        } else {
            (rect.v0, rect.v1)
        };
        let s = self.scale;
        let (gx, gy, gr) = (x / s, y / s, r / s);
        self.batch.quad(
            [[gx, gy], [gx + gr, gy], [gx + gr, gy + gr], [gx, gy + gr]],
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            color,
        );
    }

    /// The four corners `r` (top left, top right, bottom right, bottom left) of the box
    /// `[x0, x1) x [y0, y1)`, as discs (`ring` 0) or rings `ring[i]` thick.
    fn corners(&mut self, b: [f32; 4], r: [f32; 4], ring: [f32; 4], color: u32) {
        let [x0, y0, x1, y1] = b;
        let at = [
            ((x0, y0), (false, false)),
            ((x1 - r[1], y0), (true, false)),
            ((x1 - r[2], y1 - r[2]), (true, true)),
            ((x0, y1 - r[3]), (false, true)),
        ];
        let generation = FONTS.read().unwrap_or_else(|e| e.into_inner()).generation;
        for i in 0..4 {
            if r[i] < 1.0 {
                continue;
            }
            let (x, y) = at[i].0;
            let atlas = self.atlas;
            let mask = with_cache(atlas, generation, |c| {
                c.corner(atlas, r[i] as u16, ring[i] as u16)
            });
            if let Some(mask) = mask {
                self.corner(mask, (x, y), r[i], at[i].1, color);
            }
        }
    }

    fn shape(
        &mut self,
        rect: [f32; 4],
        radius: [f32; 4],
        fill: u32,
        border: u32,
        widths: [f32; 4],
    ) {
        let s = self.scale;
        let [x, y, w, h] = rect;
        let (x0, y0, x1, y1) = (
            (x * s).round(),
            (y * s).round(),
            ((x + w) * s).round(),
            ((y + h) * s).round(),
        );
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let half = ((x1 - x0) / 2.0).min((y1 - y0) / 2.0).floor();
        let r = radius.map(|v| (v * s).round().clamp(0.0, half));
        // A side of any width is at least one physical pixel.
        let bw = widths.map(|v| {
            if v > 0.0 {
                (v * s).round().max(1.0)
            } else {
                0.0
            }
        });
        let b = [x0, y0, x1, y1];
        if fill >> 24 != 0 {
            let fill = crate::hud_layout::abgr(fill);
            // The middle band and the two side bands between the corners.
            let (top, bottom) = (r[0].max(r[1]), r[2].max(r[3]));
            self.fill(x0, y0 + top, x1, y1 - bottom, fill);
            self.fill(x0 + r[0], y0, x1 - r[1], y0 + top, fill);
            self.fill(x0, y0 + r[0], x0 + r[0], y0 + top, fill);
            self.fill(x1 - r[1], y0 + r[1], x1, y0 + top, fill);
            self.fill(x0 + r[3], y1 - bottom, x1 - r[2], y1, fill);
            self.fill(x0, y1 - bottom, x0 + r[3], y1 - r[3], fill);
            self.fill(x1 - r[2], y1 - bottom, x1, y1 - r[2], fill);
            self.corners(b, r, [0.0; 4], fill);
        }
        if border >> 24 != 0 && bw.iter().any(|v| *v > 0.0) {
            let color = crate::hud_layout::abgr(border);
            let [t, rt, bt, l] = bw;
            self.fill(x0 + r[0], y0, x1 - r[1], y0 + t, color);
            self.fill(x0 + r[3], y1 - bt, x1 - r[2], y1, color);
            self.fill(x0, y0 + r[0], x0 + l, y1 - r[3], color);
            self.fill(x1 - rt, y0 + r[1], x1, y1 - r[2], color);
            // A rounded corner is a ring as thick as the wider of its two sides; a corner between
            // two sides without width has none.
            let ring = [t.max(l), t.max(rt), bt.max(rt), bt.max(l)];
            let r = [0, 1, 2, 3].map(|i| if ring[i] > 0.0 { r[i] } else { 0.0 });
            self.corners(b, r, ring.map(|v| v.max(1.0)), color);
        }
    }

    fn text(&mut self, id: &str, size: f32, (x, y): (f32, f32), color: u32, text: &str) {
        let Some((index, font, generation)) = font(id) else {
            return;
        };
        let s = self.scale;
        let px = size * s;
        let scaled = font.as_scaled(scale(&font, px));
        let (ascent, gap) = (scaled.ascent(), scaled.line_gap());
        let (x0, baseline) = ((x * s).round(), (y * s + gap / 2.0 + ascent).round());
        let color = crate::hud_layout::abgr(color);
        let atlas = self.atlas;
        let mut pen = 0.0;
        let mut prev: Option<GlyphId> = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            pen += prev.map_or(0.0, |p| scaled.kern(p, id));
            let g = with_cache(atlas, generation, |c| {
                c.glyph(atlas, (index, &font), id, px)
            });
            if let Some(rect) = g.rect {
                let gx = (x0 + pen + g.left).round();
                let gy = baseline + g.top.round();
                let (w, h) = (rect.w as f32, rect.h as f32);
                let (gx, gy, gw, gh) = (gx / s, gy / s, w / s, h / s);
                self.batch.quad(
                    [[gx, gy], [gx + gw, gy], [gx + gw, gy + gh], [gx, gy + gh]],
                    [
                        [rect.u0, rect.v0],
                        [rect.u1, rect.v0],
                        [rect.u1, rect.v1],
                        [rect.u0, rect.v1],
                    ],
                    color,
                );
            }
            pen += scaled.h_advance(id);
            prev = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas() -> HudAtlas {
        HudAtlas::build(&crate::resource_source::ResourceSource::directory(
            std::path::Path::new("/nonexistent/horizon-test-assets").to_owned(),
        ))
        .unwrap()
    }

    /// Text paints one quad per inked glyph at the window's pixels and uploads each glyph once;
    /// a rounded box keeps its corners inside its rect.
    #[test]
    fn looks_paint_glyphs_once_and_round_corners_inside_the_box() {
        register("test:paint", horizon_theme::fonts::GEIST_MONO.to_vec()).unwrap();
        let atlas = atlas();
        // GUI scale 2: two physical pixels to a GUI pixel.
        let mut batch = HudBatch::new(
            [800, 600],
            crate::hud::GuiScale {
                requested: 2,
                unicode: false,
            },
        );
        let text = Look::Text {
            text: "a b".into(),
            font: "test:paint".into(),
            size: 6.0,
            x: 10.25,
            y: 4.0,
            color: 0xFFE6_E6E6,
        };
        paint(&mut batch, &atlas, &text);
        flush(&mut batch, &atlas);
        // Two inked glyphs (the space has none): two quads of six vertices, two uploads.
        assert_eq!(batch.vertices.len(), 12);
        assert_eq!(batch.patches.len(), 2);
        // Each glyph sits on a whole physical pixel.
        for v in &batch.vertices {
            assert_eq!((v.pos[0] * 2.0).fract(), 0.0, "{:?}", v.pos);
        }
        paint(&mut batch, &atlas, &text);
        flush(&mut batch, &atlas);
        assert_eq!(
            batch.patches.len(),
            2,
            "cached glyphs are not uploaded again"
        );

        let before = batch.vertices.len();
        let rect = [20.0, 20.0, 40.0, 30.0];
        paint(
            &mut batch,
            &atlas,
            &Look::Shape {
                rect,
                radius: [6.0, 0.0, 6.0, 0.0],
                fill: 0xFF12_1212,
                border: 0xFF52_D77B,
                widths: [1.0; 4],
            },
        );
        let shape = &batch.vertices[before..];
        assert!(!shape.is_empty());
        for v in shape {
            let [x, y] = v.pos;
            assert!(
                (20.0..=60.0).contains(&x) && (20.0..=50.0).contains(&y),
                "{x},{y} outside the box"
            );
        }
    }

    /// A full region keeps what the frame already drew and draws nothing more; a screen that
    /// needs more than the region holds is not rasterized again every frame, and a glyph not seen
    /// yet starts the region over.
    #[test]
    fn a_full_glyph_region_starts_over_only_for_new_glyphs() {
        let mut atlas = atlas();
        // Room for a couple of 24-pixel glyphs.
        let region = atlas.sprites[ATLAS_REGION];
        atlas.sprites.insert(
            ATLAS_REGION.into(),
            Rect {
                w: 40,
                h: 26,
                ..region
            },
        );
        let font = FontArc::try_from_vec(horizon_theme::fonts::GEIST_MONO.to_vec()).unwrap();
        let mut cache = Cache {
            entries: HashMap::new(),
            shelf: (0, 0, 0),
            pending: Vec::new(),
            atlas: 0,
            generation: 0,
            full: false,
            started_empty: true,
        };
        let mut frame = |text: &str| {
            let drawn = text
                .chars()
                .filter(|&ch| {
                    cache
                        .glyph(&atlas, (0, &font), font.glyph_id(ch), 24.0)
                        .rect
                        .is_some()
                })
                .count();
            cache.end_frame();
            (drawn, std::mem::take(&mut cache.pending).len())
        };
        let (drawn, uploaded) = frame("ABCDEFGH");
        assert!((1..8).contains(&drawn), "{drawn} of 8 fit");
        assert_eq!(uploaded, drawn);
        assert_eq!(frame("ABCDEFGH"), (drawn, 0), "nothing rasterized again");
        assert_eq!(frame("XY").1, 0, "no room until the frame ends");
        assert!(frame("XY").1 > 0, "a new glyph started the region over");
    }

    /// An image node's icon, packed larger than it is drawn and without `gui.scaling`, shows
    /// whole: stretched over its rect, not the top-left corner of a nine-slice's tiled middle.
    #[test]
    fn an_unannotated_image_sprite_stretches_whole_over_a_smaller_rect() {
        let mut atlas = atlas();
        let r = crate::hud::Rect {
            u0: 0.5,
            v0: 0.25,
            u1: 0.5625,
            v1: 0.3125,
            w: 64,
            h: 64,
        };
        atlas.sprites.insert("test:gui/sprites/icon/add".into(), r);
        let mut batch = HudBatch::new(
            [800, 600],
            crate::hud::GuiScale {
                requested: 2,
                unicode: false,
            },
        );
        let image = |slice| Look::Image {
            sprite: "test:icon/add".into(),
            rect: [10.0, 10.0, 12.0, 12.0],
            color: u32::MAX,
            slice,
        };
        paint(&mut batch, &atlas, &image(false));
        assert_eq!(batch.vertices.len(), 6, "one quad");
        let us = batch.vertices.iter().map(|v| v.uv[0]);
        let (lo, hi) = us.fold((f32::MAX, f32::MIN), |(a, b), u| (a.min(u), b.max(u)));
        assert_eq!((lo, hi), (r.u0, r.u1), "the whole sprite's width");
        let xs = batch.vertices.iter().map(|v| v.pos[0]);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert_eq!((lo, hi), (10.0, 22.0));
    }
}
