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

/// One icon at one scale: its edge values where the icon is solid.
struct Template {
    w: usize,
    h: usize,
    /// (offset in the template, edge value), mean removed.
    points: Vec<(usize, f32)>,
    norm: f32,
}

impl Template {
    fn new(icon: &IconRgba, size: u32) -> Option<Self> {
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
        (norm > 0.).then_some(Template { w, h, points, norm })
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
    /// Builds templates for icons drawn `sizes` pixels wide on the frame.
    /// Multiple variants sharing the same `name` (such as normal + shiny
    /// portraits of one species) merge into one entry whose score is the best
    /// match across its variants.
    pub fn new(icons: &[IconRgba], sizes: &[f32], shrink: f32) -> Self {
        let mut merged: Vec<(String, Vec<Template>)> = Vec::new();
        for icon in icons {
            let templates: Vec<Template> = sizes
                .iter()
                .filter_map(|s| Template::new(icon, (s * shrink).round() as u32))
                .collect();
            if templates.is_empty() {
                continue;
            }
            if let Some((_, existing)) = merged.iter_mut().find(|(n, _)| n == &icon.name) {
                for t in templates {
                    if !existing.iter().any(|e| e.similarity(&t) >= 0.95) {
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
        let edges = colour_edges(&slot.resize(w, h));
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
                        best = best.max(coarse.0);
                        let (cx, cy) = (coarse.1, coarse.2);
                        for oy in cy.saturating_sub(1)..=(cy + 1).min(max_y) {
                            for ox in cx.saturating_sub(1)..=(cx + 1).min(max_x) {
                                best = best.max(t.score(&edges, ox, oy));
                            }
                        }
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
}
