//! Recognising opponent icons at team preview.
//!
//! The preview tints the icons, so colours cannot be compared. Edges can:
//! both the slot and each cached icon become Laplacian edge maps, the icon's
//! alpha marks which pixels count, and the best normalised cross-correlation
//! over small shifts wins. Icons come only from the user's local cache.

use crate::image::Image;
use rayon::prelude::*;

/// A cached icon, decoded: 8-bit RGBA, row by row.
#[derive(Clone)]
pub struct IconRgba {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl IconRgba {
    /// Decodes a PNG from the cache.
    pub fn from_png(name: &str, bytes: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        let (w, h) = (info.width, info.height);
        let px = (w * h) as usize;
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf[..px * 4].to_vec(),
            png::ColorType::Rgb => buf[..px * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => buf[..px * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => buf[..px].iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => return None,
        };
        Some(IconRgba {
            name: name.to_string(),
            width: w,
            height: h,
            rgba,
        })
    }
}

/// A grey image as floats.
#[derive(Clone)]
struct Grey {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

impl Grey {
    fn from_rgb(image: &Image) -> Self {
        let px = image
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.)
            .collect();
        Grey {
            w: image.width as usize,
            h: image.height as usize,
            px,
        }
    }
}

/// Edge strength from colour, not only brightness: each channel's absolute
/// Laplacian, added up. A blue battler on a purple box has hardly any
/// brightness edge, but a clear one in red and green.
fn colour_edges(image: &Image) -> Grey {
    let (w, h) = (image.width as usize, image.height as usize);
    let mut out = vec![0f32; w * h];
    let px = image.rgb.as_chunks::<3>().0;
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let (c, l, r, u, d) = (px[i], px[i - 1], px[i + 1], px[i - w], px[i + w]);
            out[i] = (0..3)
                .map(|k| {
                    let v = 4. * f32::from(c[k])
                        - f32::from(l[k])
                        - f32::from(r[k])
                        - f32::from(u[k])
                        - f32::from(d[k]);
                    v.abs()
                })
                .sum::<f32>()
                / 3.;
        }
    }
    Grey { w, h, px: out }
}

/// Masked zero-mean RGB pixels + L2 norm for untinted full-colour HUD icons.
struct RgbPoints {
    points: Vec<(usize, [f32; 3])>,
    norm: f32,
}

/// One icon at one scale: its edge values where the icon is solid, plus
/// optional zero-mean RGB pixels for untinted HUD portrait matching.
struct Template {
    w: usize,
    h: usize,
    /// (offset in the template, edge value), mean removed.
    points: Vec<(usize, f32)>,
    norm: f32,
    rgb: Option<RgbPoints>,
}

impl Template {
    fn new(icon: &IconRgba, size: u32, with_colour: bool) -> Option<Self> {
        // Composite on mid grey so the outline becomes an edge like in game.
        let rgb: Vec<u8> = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let a = p[3] as f32 / 255.;
                [0, 1, 2].map(|c| (p[c] as f32 * a + 128. * (1. - a)).round() as u8)
            })
            .collect();
        let alpha: Vec<u8> = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[3], p[3], p[3]])
            .collect();
        let image = Image::new(icon.width, icon.height, rgb).resize(size, size);
        let mask = Image::new(icon.width, icon.height, alpha).resize(size, size);
        let edges = colour_edges(&image);
        // Keep the solid part plus a rim, where the outline edge lies.
        let solid = Grey::from_rgb(&mask);
        let (w, h) = (size as usize, size as usize);
        let near_solid = |x: usize, y: usize| {
            let (x0, x1, y0, y1) = (
                x.saturating_sub(1),
                (x + 1).min(w - 1),
                y.saturating_sub(1),
                (y + 1).min(h - 1),
            );
            (y0..=y1).any(|yy| (x0..=x1).any(|xx| solid.px[yy * w + xx] > 64.))
        };
        let mut points: Vec<(usize, f32)> = (0..w * h)
            .filter(|&i| near_solid(i % w, i / w))
            .map(|i| (i, edges.px[i]))
            .collect();
        if points.len() < 20 {
            return None;
        }
        let mean = points.iter().map(|p| p.1).sum::<f32>() / points.len() as f32;
        for p in &mut points {
            p.1 -= mean;
        }
        let norm = points.iter().map(|p| p.1 * p.1).sum::<f32>().sqrt();
        if norm <= 0. {
            return None;
        }
        let rgb = if with_colour {
            let px = image.rgb.as_chunks::<3>().0;
            let mut cpts: Vec<(usize, [f32; 3])> = (0..w * h)
                .filter(|&i| solid.px[i] > 64.)
                .map(|i| {
                    let p = px[i];
                    (i, [f32::from(p[0]), f32::from(p[1]), f32::from(p[2])])
                })
                .collect();
            if cpts.len() >= 16 {
                let n = cpts.len() as f32;
                let mut mean_c = [0f32; 3];
                for (_, c) in &cpts {
                    for k in 0..3 {
                        mean_c[k] += c[k];
                    }
                }
                for m in &mut mean_c {
                    *m /= n;
                }
                let mut cnorm_sq = 0f32;
                for (_, c) in &mut cpts {
                    for k in 0..3 {
                        c[k] -= mean_c[k];
                        cnorm_sq += c[k] * c[k];
                    }
                }
                let cnorm = cnorm_sq.sqrt();
                (cnorm > 0.).then_some(RgbPoints {
                    points: cpts,
                    norm: cnorm,
                })
            } else {
                None
            }
        } else {
            None
        };
        Some(Template {
            w,
            h,
            points,
            norm,
            rgb,
        })
    }

    /// Cosine similarity with another template of the same dimensions, used to
    /// drop redundant shiny variants whose edge map matches the normal icon.
    fn similarity(&self, other: &Template) -> f32 {
        if self.w != other.w || self.h != other.h || self.norm == 0. || other.norm == 0. {
            return 0.;
        }
        let (mut i, mut j, mut dot) = (0, 0, 0f32);
        while i < self.points.len() && j < other.points.len() {
            let (pi, vi) = self.points[i];
            let (pj, vj) = other.points[j];
            if pi == pj {
                dot += vi * vj;
                i += 1;
                j += 1;
            } else if pi < pj {
                i += 1;
            } else {
                j += 1;
            }
        }
        dot / (self.norm * other.norm)
    }

    /// Normalised cross-correlation with the edge map at (ox, oy).
    fn score(&self, edges: &Grey, ox: usize, oy: usize) -> f32 {
        let n = self.points.len() as f32;
        let (mut sum, mut sum_sq, mut dot) = (0f32, 0f32, 0f32);
        for &(i, t) in &self.points {
            let (x, y) = (i % self.w, i / self.w);
            let v = edges.px[(oy + y) * edges.w + ox + x];
            sum += v;
            sum_sq += v * v;
            dot += t * v;
        }
        let var = sum_sq - sum * sum / n;
        if var <= 0. {
            0.
        } else {
            dot / (self.norm * var.sqrt())
        }
    }

    /// Masked per-channel zero-mean RGB cross-correlation at (ox, oy).
    fn rgb_score(&self, slot: &Image, ox: usize, oy: usize) -> f32 {
        let Some(RgbPoints {
            points: cpts,
            norm: cnorm,
        }) = &self.rgb
        else {
            return 0.;
        };
        let n = cpts.len() as f32;
        let sw = slot.width as usize;
        let px = slot.rgb.as_chunks::<3>().0;
        let mut sum = [0f32; 3];
        let mut sum_sq = 0f32;
        let mut dot = 0f32;
        for &(i, t) in cpts {
            let (x, y) = (i % self.w, i / self.w);
            let p = px[(oy + y) * sw + ox + x];
            for k in 0..3 {
                let v = f32::from(p[k]);
                sum[k] += v;
                sum_sq += v * v;
                dot += t[k] * v;
            }
        }
        let var = sum_sq - (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]) / n;
        if var <= 0. {
            0.
        } else {
            dot / (*cnorm * var.sqrt())
        }
    }
}

/// A ranked guess for one slot.
#[derive(Clone, Debug, PartialEq)]
pub struct IconMatch {
    pub name: String,
    pub score: f32,
}

/// Below this score a guess is never sure.
const SURE_SCORE: f32 = 0.35;
/// A sure guess leads the next different species by at least this.
const SURE_MARGIN: f32 = 0.08;

/// The species part of a Showdown-style name: `tatsugiri-droopy` -> `tatsugiri`.
pub fn base_species(name: &str) -> &str {
    name.split('-').next().unwrap_or(name)
}

/// Whether the best guess can be trusted without asking. Forms of one species
/// (Tatsugiri's differ only in colour) don't count as rivals.
pub fn is_sure(ranked: &[IconMatch]) -> bool {
    let Some(best) = ranked.first() else {
        return false;
    };
    let rival = ranked
        .iter()
        .skip(1)
        .find(|m| base_species(&m.name) != base_species(&best.name));
    best.score >= SURE_SCORE && rival.is_none_or(|r| best.score - r.score >= SURE_MARGIN)
}

/// Collects matches for one slot over many frames: icons slide in when a
/// preview opens, so a single frame can catch them half drawn. Each
/// species keeps its best score.
#[derive(Default)]
pub struct SlotVotes {
    best: Vec<IconMatch>,
}

impl SlotVotes {
    pub fn add(&mut self, ranked: &[IconMatch]) {
        for m in ranked {
            match self.best.iter_mut().find(|b| b.name == m.name) {
                Some(b) => b.score = b.score.max(m.score),
                None => self.best.push(m.clone()),
            }
        }
    }

    pub fn ranked(&self, top: usize) -> Vec<IconMatch> {
        let mut all = self.best.clone();
        all.sort_by(|a, b| b.score.total_cmp(&a.score));
        all.truncate(top);
        all
    }
}

/// Cores picture matching may use: half of them, from 1 to 8, so a small
/// machine matches as it always did and a large one keeps room for the text
/// reader and everything else running.
pub fn matching_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    (cores / 2).clamp(1, 8)
}

fn matching_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(matching_threads())
            .thread_name(|i| format!("duelnote-match-{i}"))
            .build()
            .expect("a thread pool")
    })
}

pub struct IconMatcher {
    /// Templates per icon, one per scale.
    icons: Vec<(String, Vec<Template>)>,
    /// Slots are shrunk by this before matching, for speed.
    shrink: f32,
}

impl IconMatcher {
    /// Builds edge-only templates for tinted slots (such as Team Preview).
    /// Multiple variants sharing the same `name` (such as normal + shiny
    /// portraits of one species) merge into one entry whose score is the best
    /// match across its variants.
    pub fn new(icons: &[IconRgba], sizes: &[f32], shrink: f32) -> Self {
        Self::build(icons, sizes, shrink, false)
    }

    /// Builds edge + RGB templates for untinted full-colour HUD health boxes.
    /// Keeps shiny variants separate from normal ones so both match with high
    /// colour confidence.
    pub fn new_coloured(icons: &[IconRgba], sizes: &[f32], shrink: f32) -> Self {
        Self::build(icons, sizes, shrink, true)
    }

    fn build(icons: &[IconRgba], sizes: &[f32], shrink: f32, with_colour: bool) -> Self {
        let mut merged: Vec<(String, Vec<Template>)> = Vec::new();
        for icon in icons {
            let templates: Vec<Template> = sizes
                .iter()
                .filter_map(|s| Template::new(icon, (s * shrink).round() as u32, with_colour))
                .collect();
            if templates.is_empty() {
                continue;
            }
            if let Some((_, existing)) = merged.iter_mut().find(|(n, _)| n == &icon.name) {
                for t in templates {
                    if with_colour || !existing.iter().any(|e| e.similarity(&t) >= 0.95) {
                        existing.push(t);
                    }
                }
            } else {
                merged.push((icon.name.clone(), templates));
            }
        }
        IconMatcher {
            icons: merged,
            shrink,
        }
    }

    pub fn len(&self) -> usize {
        self.icons.len()
    }

    pub fn is_empty(&self) -> bool {
        self.icons.is_empty()
    }

    /// The best guesses for a slot crop, best first.
    pub fn rank(&self, slot: &Image, top: usize) -> Vec<IconMatch> {
        let w = (slot.width as f32 * self.shrink).round() as u32;
        let h = (slot.height as f32 * self.shrink).round() as u32;
        let resized = slot.resize(w, h);
        let edges = colour_edges(&resized);
        let mut ranked: Vec<IconMatch> = matching_pool().install(|| {
            self.icons
                .par_iter()
                .map(|(name, templates)| {
                    let mut best = f32::MIN;
                    for t in templates {
                        if t.w > edges.w || t.h > edges.h {
                            continue;
                        }
                        let (max_x, max_y) = (edges.w - t.w, edges.h - t.h);
                        // Every second shift first, then the neighbours of the best one.
                        let mut coarse = (f32::MIN, 0, 0);
                        for oy in (0..=max_y).step_by(2) {
                            for ox in (0..=max_x).step_by(2) {
                                let s = t.score(&edges, ox, oy);
                                if s > coarse.0 {
                                    coarse = (s, ox, oy);
                                }
                            }
                        }
                        let mut best_t = coarse;
                        let (cx, cy) = (coarse.1, coarse.2);
                        for oy in cy.saturating_sub(1)..=(cy + 1).min(max_y) {
                            for ox in cx.saturating_sub(1)..=(cx + 1).min(max_x) {
                                let s = t.score(&edges, ox, oy);
                                if s > best_t.0 {
                                    best_t = (s, ox, oy);
                                }
                            }
                        }
                        let combined = if t.rgb.is_some() {
                            0.5 * best_t.0 + 0.5 * t.rgb_score(&resized, best_t.1, best_t.2).max(0.)
                        } else {
                            best_t.0
                        };
                        best = best.max(combined);
                    }
                    IconMatch {
                        name: name.clone(),
                        score: best,
                    }
                })
                .collect()
        });
        ranked.sort_by(|a, b| b.score.total_cmp(&a.score));
        ranked.truncate(top);
        ranked
    }
}

/// Minimum combined score for a Box held-item icon match.
const SURE_ITEM_SCORE: f32 = 0.80;
/// Minimum lead over the second-best item icon.
const SURE_ITEM_MARGIN: f32 = 0.035;
/// Near-twin icons (e.g. Expert Belt vs Black Belt) share >93% of pixels;
/// accept a tighter margin when the full-resolution match itself is >= 0.91.
const HIGH_ITEM_SCORE: f32 = 0.91;
const HIGH_ITEM_MARGIN: f32 = 0.012;
/// Minimum RGB distance from the card's border background so flat empty cards
/// (lavender or bright green) are never mistaken for an item icon.
const MIN_ITEM_BG_DIST: f32 = 35.0;

/// Whether the top held-item icon match is confident enough to accept.
pub fn is_sure_item(ranked: &[IconMatch]) -> bool {
    let Some(best) = ranked.first() else {
        return false;
    };
    let margin = ranked.get(1).map_or(best.score, |r| best.score - r.score);
    (best.score >= SURE_ITEM_SCORE && margin >= SURE_ITEM_MARGIN)
        || (best.score >= HIGH_ITEM_SCORE && margin >= HIGH_ITEM_MARGIN)
}

struct ColourTemplate {
    w: usize,
    h: usize,
    /// Premultiplied RGB (`fg * alpha`) per pixel so resizing never bleeds black.
    pm: Vec<[f32; 3]>,
    /// Alpha in `0.0..=1.0` per pixel for compositing onto the card's background.
    alpha: Vec<f32>,
    /// Pixel indices with `alpha > 0.5`, used for foreground-only colour closeness.
    fg: Vec<usize>,
}

struct CompositedTemplate {
    w: usize,
    h: usize,
    rgb: Vec<[f32; 3]>,
    centered: Vec<f32>,
    norm: f32,
}

impl ColourTemplate {
    fn new(icon: &IconRgba, size: u32) -> Option<Self> {
        if size < 4 || icon.width == 0 || icon.height == 0 {
            return None;
        }
        // Crop transparent margins so padded Mega Stones (128x128 with margin)
        // scale identically to tight regular items (48x48).
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (icon.width, icon.height, 0u32, 0u32);
        let px = icon.rgba.as_chunks::<4>().0;
        for y in 0..icon.height {
            for x in 0..icon.width {
                if px[(y * icon.width + x) as usize][3] > 20 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        if min_x > max_x || min_y > max_y {
            return None;
        }
        let cw = max_x - min_x + 1;
        let ch = max_y - min_y + 1;
        let mut premul = Vec::with_capacity((cw * ch * 3) as usize);
        let mut alpha_rgb = Vec::with_capacity((cw * ch * 3) as usize);
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let p = px[(y * icon.width + x) as usize];
                let a = f32::from(p[3]) / 255.;
                premul.extend_from_slice(&[
                    (f32::from(p[0]) * a).round() as u8,
                    (f32::from(p[1]) * a).round() as u8,
                    (f32::from(p[2]) * a).round() as u8,
                ]);
                alpha_rgb.extend_from_slice(&[p[3], p[3], p[3]]);
            }
        }
        let scale = size as f32 / cw.max(ch) as f32;
        let nw = (cw as f32 * scale).round().max(1.) as u32;
        let nh = (ch as f32 * scale).round().max(1.) as u32;
        let img = Image::new(cw, ch, premul).resize(nw, nh);
        let mask = Image::new(cw, ch, alpha_rgb).resize(nw, nh);
        let (w, h) = (nw as usize, nh as usize);
        let img_px = img.rgb.as_chunks::<3>().0;
        let mask_px = mask.rgb.as_chunks::<3>().0;
        let mut pm = Vec::with_capacity(w * h);
        let mut alpha = Vec::with_capacity(w * h);
        let mut fg = Vec::new();
        for i in 0..w * h {
            let p = img_px[i];
            let a = f32::from(mask_px[i][0]) / 255.;
            pm.push([f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]);
            alpha.push(a);
            if a > 0.5 {
                fg.push(i);
            }
        }
        if fg.len() < 8 {
            return None;
        }
        Some(ColourTemplate {
            w,
            h,
            pm,
            alpha,
            fg,
        })
    }

    fn composite(&self, bg: [f32; 3]) -> Option<CompositedTemplate> {
        let len = self.w * self.h;
        let mut rgb = Vec::with_capacity(len);
        let mut sum = 0f32;
        for i in 0..len {
            let inv = 1. - self.alpha[i];
            let c = [
                self.pm[i][0] + inv * bg[0],
                self.pm[i][1] + inv * bg[1],
                self.pm[i][2] + inv * bg[2],
            ];
            sum += c[0] + c[1] + c[2];
            rgb.push(c);
        }
        let mean = sum / (len * 3) as f32;
        let mut centered = Vec::with_capacity(len * 3);
        let mut norm_sq = 0f32;
        for c in &rgb {
            for &ch_val in c {
                let d = ch_val - mean;
                centered.push(d);
                norm_sq += d * d;
            }
        }
        let norm = norm_sq.sqrt();
        (norm > 1e-3).then_some(CompositedTemplate {
            w: self.w,
            h: self.h,
            rgb,
            centered,
            norm,
        })
    }

    fn score(&self, comp: &CompositedTemplate, crop: &Image, ox: usize, oy: usize) -> f32 {
        let cw = crop.width as usize;
        let px = crop.rgb.as_chunks::<3>().0;
        let total = (comp.w * comp.h * 3) as f32;
        let mut sum = 0f32;
        let mut sum_sq = 0f32;
        let mut dot = 0f32;
        let mut idx = 0usize;
        for y in 0..comp.h {
            let row = (oy + y) * cw + ox;
            for x in 0..comp.w {
                let p = px[row + x];
                let r = f32::from(p[0]);
                let g = f32::from(p[1]);
                let b = f32::from(p[2]);
                sum += r + g + b;
                sum_sq += r * r + g * g + b * b;
                dot += comp.centered[idx] * r
                    + comp.centered[idx + 1] * g
                    + comp.centered[idx + 2] * b;
                idx += 3;
            }
        }
        let var = sum_sq - sum * sum / total;
        if var <= 1e-3 {
            return 0.;
        }
        let ncc = dot / (comp.norm * var.sqrt());
        let mut fg_mad = 0f32;
        for &i in &self.fg {
            let (x, y) = (i % comp.w, i / comp.w);
            let p = px[(oy + y) * cw + ox + x];
            let tc = comp.rgb[i];
            fg_mad += (f32::from(p[0]) - tc[0]).abs()
                + (f32::from(p[1]) - tc[1]).abs()
                + (f32::from(p[2]) - tc[2]).abs();
        }
        let fg_close = 1. - fg_mad / ((self.fg.len() * 3) as f32 * 255.);
        (0.65 * ncc + 0.35 * fg_close).max(0.)
    }
}

/// Estimates the flat card background colour from the crop's top and left edges.
fn estimate_card_bg(crop: &Image) -> [f32; 3] {
    let (w, h) = (crop.width as usize, crop.height as usize);
    let px = crop.rgb.as_chunks::<3>().0;
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in 0..h.min(2) {
        for x in 0..w {
            let p = px[y * w + x];
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    }
    for y in 2..h {
        for x in 0..w.min(2) {
            let p = px[y * w + x];
            rs.push(p[0]);
            gs.push(p[1]);
            bs.push(p[2]);
        }
    }
    let median = |v: &mut Vec<u8>| -> f32 {
        if v.is_empty() {
            return 0.;
        }
        v.sort_unstable();
        f32::from(v[v.len() / 2])
    };
    [median(&mut rs), median(&mut gs), median(&mut bs)]
}

struct ItemEntry {
    name: String,
    coarse: Vec<ColourTemplate>,
    full: Vec<ColourTemplate>,
}

/// Colour-aware matcher for un-tinted held-item icons on the Box left rail.
/// Composites premultiplied RGBA icons onto each card's detected background
/// colour so hollow ribbons (Expert Belt, Choice Specs) and round stones match
/// both silhouette and foreground colours on grey and bright-green cards alike.
pub struct ItemMatcher {
    items: Vec<ItemEntry>,
    shrink: f32,
}

impl ItemMatcher {
    pub fn new(icons: &[IconRgba], sizes: &[f32], shrink: f32) -> Self {
        let items = icons
            .iter()
            .filter_map(|icon| {
                let coarse: Vec<ColourTemplate> = sizes
                    .iter()
                    .filter_map(|s| ColourTemplate::new(icon, (s * shrink).round() as u32))
                    .collect();
                let full: Vec<ColourTemplate> = if shrink < 0.99 {
                    sizes
                        .iter()
                        .filter_map(|s| ColourTemplate::new(icon, s.round() as u32))
                        .collect()
                } else {
                    Vec::new()
                };
                (!coarse.is_empty()).then(|| ItemEntry {
                    name: icon.name.clone(),
                    coarse,
                    full,
                })
            })
            .collect();
        ItemMatcher { items, shrink }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn rank(&self, crop: &Image, top: usize) -> Vec<IconMatch> {
        let w = (crop.width as f32 * self.shrink).round().max(1.) as u32;
        let h = (crop.height as f32 * self.shrink).round().max(1.) as u32;
        let small = if self.shrink < 0.99 {
            crop.resize(w, h)
        } else {
            crop.clone()
        };
        let bg = estimate_card_bg(&small);
        let max_dist_sq = small
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|p| {
                let dr = f32::from(p[0]) - bg[0];
                let dg = f32::from(p[1]) - bg[1];
                let db = f32::from(p[2]) - bg[2];
                dr * dr + dg * dg + db * db
            })
            .fold(0f32, f32::max);
        if max_dist_sq < MIN_ITEM_BG_DIST * MIN_ITEM_BG_DIST {
            return Vec::new();
        }
        let (cw, ch) = (small.width as usize, small.height as usize);
        let mut hits: Vec<(usize, f32, usize, usize)> = matching_pool().install(|| {
            self.items
                .par_iter()
                .enumerate()
                .map(|(idx, entry)| {
                    let mut best = (0f32, 0usize, 0usize);
                    for t in &entry.coarse {
                        if t.w > cw || t.h > ch {
                            continue;
                        }
                        let Some(comp) = t.composite(bg) else {
                            continue;
                        };
                        let (max_x, max_y) = (cw - t.w, ch - t.h);
                        for oy in (0..=max_y).step_by(2) {
                            for ox in (0..=max_x).step_by(2) {
                                let s = t.score(&comp, &small, ox, oy);
                                if s > best.0 {
                                    best = (s, ox, oy);
                                }
                            }
                        }
                        if self.shrink >= 0.99 && best.0 > 0.4 {
                            let (cx, cy) = (best.1, best.2);
                            for oy in cy.saturating_sub(1)..=(cy + 1).min(max_y) {
                                for ox in cx.saturating_sub(1)..=(cx + 1).min(max_x) {
                                    let s = t.score(&comp, &small, ox, oy);
                                    if s > best.0 {
                                        best = (s, ox, oy);
                                    }
                                }
                            }
                        }
                    }
                    (idx, best.0, best.1, best.2)
                })
                .collect()
        });
        hits.sort_by(|a, b| b.1.total_cmp(&a.1));
        if self.shrink < 0.99 {
            let refine_n = top.max(6).min(hits.len());
            let (fw, fh) = (crop.width as usize, crop.height as usize);
            let inv_scale = 1. / self.shrink;
            let mut refined: Vec<IconMatch> = hits[..refine_n]
                .iter()
                .map(|&(idx, coarse_score, cox, coy)| {
                    let entry = &self.items[idx];
                    let mut best = 0f32;
                    let fx = (cox as f32 * inv_scale).round() as usize;
                    let fy = (coy as f32 * inv_scale).round() as usize;
                    for t in &entry.full {
                        if t.w > fw || t.h > fh {
                            continue;
                        }
                        let Some(comp) = t.composite(bg) else {
                            continue;
                        };
                        let (max_x, max_y) = (fw - t.w, fh - t.h);
                        let x_lo = fx.saturating_sub(4).min(max_x);
                        let x_hi = (fx + 4).min(max_x);
                        let y_lo = fy.saturating_sub(4).min(max_y);
                        let y_hi = (fy + 4).min(max_y);
                        for oy in y_lo..=y_hi {
                            for ox in x_lo..=x_hi {
                                best = best.max(t.score(&comp, crop, ox, oy));
                            }
                        }
                    }
                    IconMatch {
                        name: entry.name.clone(),
                        score: if best > 0. { best } else { coarse_score },
                    }
                })
                .collect();
            refined.sort_by(|a, b| b.score.total_cmp(&a.score));
            refined.truncate(top);
            return refined;
        }
        hits.truncate(top);
        hits.into_iter()
            .map(|(idx, score, _, _)| IconMatch {
                name: self.items[idx].name.clone(),
                score,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A solid shape on transparency.
    fn shape(name: &str, draw: impl Fn(u32, u32) -> bool) -> IconRgba {
        let (w, h) = (40, 40);
        let rgba = (0..w * h)
            .flat_map(|i| {
                if draw(i % w, i / w) {
                    [200, 60, 60, 255]
                } else {
                    [0, 0, 0, 0]
                }
            })
            .collect();
        IconRgba {
            name: name.into(),
            width: w,
            height: h,
            rgba,
        }
    }

    /// The icon drawn on a coloured background, tinted, at an offset.
    fn slot(icon: &IconRgba, dx: u32, dy: u32) -> Image {
        let (w, h) = (52, 50);
        let mut rgb = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let inside = x >= dx && y >= dy && x - dx < icon.width && y - dy < icon.height && {
                    let i = (((y - dy) * icon.width + (x - dx)) * 4) as usize;
                    icon.rgba[i + 3] > 128
                };
                rgb.extend_from_slice(if inside {
                    &[230, 120, 160]
                } else {
                    &[170, 30, 80]
                });
            }
        }
        Image::new(w, h, rgb)
    }

    #[test]
    fn votes_keep_each_best_score() {
        let m = |name: &str, score| IconMatch {
            name: name.into(),
            score,
        };
        let mut v = SlotVotes::default();
        v.add(&[m("floette-eternal", 0.26), m("regidrago", 0.2)]);
        v.add(&[m("regidrago", 0.47), m("rotom", 0.26)]);
        let r = v.ranked(2);
        assert_eq!((r[0].name.as_str(), r[0].score), ("regidrago", 0.47));
        assert_eq!(r[1].name, "floette-eternal");
    }

    #[test]
    fn sureness() {
        let m = |name: &str, score| IconMatch {
            name: name.into(),
            score,
        };
        assert!(is_sure(&[m("regidrago", 0.47), m("rotom", 0.26)]));
        assert!(is_sure(&[
            m("tatsugiri-droopy", 0.63),
            m("tatsugiri-stretchy", 0.6),
            m("dondozo", 0.3)
        ]));
        assert!(!is_sure(&[m("pikachu", 0.21), m("lucario", 0.18)]));
        assert!(!is_sure(&[m("latios", 0.45), m("latias", 0.42)]));
        assert!(!is_sure(&[]));
    }

    #[test]
    fn finds_the_right_shape_despite_the_tint() {
        let square = shape("square", |x, y| {
            (8..32).contains(&x) && (8..32).contains(&y)
        });
        let disc = shape("disc", |x, y| {
            (x as i32 - 20).pow(2) + (y as i32 - 20).pow(2) < 144
        });
        let bar = shape("bar", |x, y| (4..36).contains(&x) && (16..24).contains(&y));
        let matcher = IconMatcher::new(&[square, disc, bar], &[40.], 1.);
        let target = shape("disc", |x, y| {
            (x as i32 - 20).pow(2) + (y as i32 - 20).pow(2) < 144
        });
        let ranked = matcher.rank(&slot(&target, 7, 4), 3);
        assert_eq!(ranked[0].name, "disc", "{ranked:?}");
        assert!(ranked[0].score > ranked[1].score + 0.1, "{ranked:?}");
    }

    #[test]
    fn normal_and_shiny_variants_merge_under_one_species() {
        let normal = shape("incineroar", |x, y| {
            (8..32).contains(&x) && (8..32).contains(&y)
        });
        let shiny = shape("incineroar", |x, y| {
            (x as i32 - 20).pow(2) + (y as i32 - 20).pow(2) < 144
        });
        let rival = shape("lucario", |x, y| {
            (4..36).contains(&x) && (16..24).contains(&y)
        });
        let matcher = IconMatcher::new(&[normal, shiny, rival], &[40.], 1.);
        assert_eq!(matcher.len(), 2);
        let shiny_target = shape("incineroar", |x, y| {
            (x as i32 - 20).pow(2) + (y as i32 - 20).pow(2) < 144
        });
        let ranked = matcher.rank(&slot(&shiny_target, 6, 4), 3);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].name, "incineroar", "{ranked:?}");
        assert!(is_sure(&ranked), "{ranked:?}");
    }

    #[test]
    fn item_matcher_distinguishes_same_shape_by_colour_and_rejects_blank_cards() {
        let marble = |name: &str, core: [u8; 3], rim: [u8; 3]| -> IconRgba {
            let (w, h) = (32, 32);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    let dx = x as i32 - 16;
                    let dy = y as i32 - 16;
                    let d2 = dx * dx + dy * dy;
                    if d2 < 49 {
                        rgba.extend_from_slice(&[core[0], core[1], core[2], 255]);
                    } else if d2 < 144 {
                        rgba.extend_from_slice(&[rim[0], rim[1], rim[2], 255]);
                    } else {
                        rgba.extend_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
            IconRgba {
                name: name.into(),
                width: w,
                height: h,
                rgba,
            }
        };
        let slowbronite = marble("slowbronite", [240, 120, 160], [250, 220, 190]);
        let charizardite = marble("charizardite-y", [240, 60, 30], [250, 200, 40]);
        let matcher = ItemMatcher::new(&[slowbronite.clone(), charizardite], &[24.], 1.);

        // Draw slowbronite on a bright lime-green selected Box card.
        let (cw, ch) = (44u32, 44u32);
        let mut rgb = Vec::with_capacity((cw * ch * 3) as usize);
        for y in 0..ch {
            for x in 0..cw {
                let (ix, iy) = (x.wrapping_sub(6), y.wrapping_sub(6));
                if ix < slowbronite.width && iy < slowbronite.height {
                    let p = ((iy * slowbronite.width + ix) * 4) as usize;
                    if slowbronite.rgba[p + 3] > 128 {
                        rgb.extend_from_slice(&slowbronite.rgba[p..p + 3]);
                        continue;
                    }
                }
                rgb.extend_from_slice(&[155, 220, 45]);
            }
        }
        let ranked = matcher.rank(&Image::new(cw, ch, rgb), 2);
        assert_eq!(ranked[0].name, "slowbronite", "{ranked:?}");
        assert!(is_sure_item(&ranked), "{ranked:?}");

        // A blank bright-green card with no item must never match.
        let blank = Image::new(cw, ch, [155u8, 220, 45].repeat((cw * ch) as usize));
        let blank_ranked = matcher.rank(&blank, 2);
        assert!(!is_sure_item(&blank_ranked), "{blank_ranked:?}");

        // Hollow dark ribbons with almost identical silhouettes (e.g. Expert Belt vs Black Belt)
        // must separate cleanly at full-resolution refinement without tripping over flat dark fills.
        let ribbon = |name: &str, jagged: bool| -> IconRgba {
            let (w, h) = (48u32, 48u32);
            let mut rgba = vec![0u8; (w * h * 4) as usize];
            for y in 0..h {
                for x in 0..w {
                    let top_bar = (6..=15).contains(&y) && (8..=40).contains(&x);
                    let diag = (8..=40).contains(&x)
                        && (y as i32 - (12 + (40 - x as i32) * 24 / 32)).abs() <= 4;
                    let bot_bar = (33..=42).contains(&y) && (8..=40).contains(&x);
                    let tips = jagged
                        && (((2..=6).contains(&y) && (x == 10 || x == 14 || x == 18))
                            || ((42..=46).contains(&y) && (x == 30 || x == 34 || x == 38)));
                    if top_bar || diag || bot_bar || tips {
                        let i = ((y * w + x) * 4) as usize;
                        rgba[i..i + 4].copy_from_slice(&[72, 68, 78, 255]);
                    }
                }
            }
            IconRgba {
                name: name.into(),
                width: w,
                height: h,
                rgba,
            }
        };
        let expert = ribbon("expert-belt", true);
        let black = ribbon("black-belt", false);
        let ribbon_matcher = ItemMatcher::new(&[expert.clone(), black], &[48.], 0.5);
        let (rw, rh) = (80u32, 80u32);
        let mut rrgb = Vec::with_capacity((rw * rh * 3) as usize);
        for y in 0..rh {
            for x in 0..rw {
                let (ix, iy) = (x.wrapping_sub(16), y.wrapping_sub(14));
                if ix < expert.width && iy < expert.height {
                    let p = ((iy * expert.width + ix) * 4) as usize;
                    if expert.rgba[p + 3] > 128 {
                        rrgb.extend_from_slice(&expert.rgba[p..p + 3]);
                        continue;
                    }
                }
                rrgb.extend_from_slice(&[230, 224, 242]);
            }
        }
        let rranked = ribbon_matcher.rank(&Image::new(rw, rh, rrgb), 2);
        assert_eq!(rranked[0].name, "expert-belt", "{rranked:?}");
        assert!(is_sure_item(&rranked), "{rranked:?}");
    }

    #[test]
    fn coloured_icon_matcher_separates_identical_shapes_and_keeps_shinies() {
        let two_tone = |name: &str, top: [u8; 3], bot: [u8; 3]| -> IconRgba {
            let (w, h) = (40, 40);
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for y in 0..h {
                for x in 0..w {
                    if (8..32).contains(&x) && (8..32).contains(&y) {
                        let c = if y < 20 { top } else { bot };
                        rgba.extend_from_slice(&[c[0], c[1], c[2], 255]);
                    } else {
                        rgba.extend_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
            IconRgba {
                name: name.into(),
                width: w,
                height: h,
                rgba,
            }
        };
        let normal = two_tone("sylveon", [250, 175, 205], [245, 245, 250]);
        let shiny = two_tone("sylveon", [110, 195, 245], [245, 245, 250]);
        let rival = two_tone("sharpedo", [20, 75, 145], [240, 215, 45]);
        let matcher = IconMatcher::new_coloured(&[normal, shiny.clone(), rival], &[40.], 1.);
        assert_eq!(matcher.len(), 2);

        // Render the shiny variant directly onto a magenta opponent HUD bar.
        let (sw, sh) = (64u32, 64u32);
        let mut rgb = Vec::with_capacity((sw * sh * 3) as usize);
        for y in 0..sh {
            for x in 0..sw {
                let (ix, iy) = (x.wrapping_sub(10), y.wrapping_sub(12));
                if ix < shiny.width && iy < shiny.height {
                    let p = ((iy * shiny.width + ix) * 4) as usize;
                    if shiny.rgba[p + 3] > 128 {
                        rgb.extend_from_slice(&shiny.rgba[p..p + 3]);
                        continue;
                    }
                }
                rgb.extend_from_slice(&[225, 55, 135]);
            }
        }
        let ranked = matcher.rank(&Image::new(sw, sh, rgb), 2);
        assert_eq!(ranked[0].name, "sylveon", "{ranked:?}");
        assert!(is_sure(&ranked), "{ranked:?}");
    }
}
