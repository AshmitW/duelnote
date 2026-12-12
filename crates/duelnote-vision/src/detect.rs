//! Text detection: PaddleOCR PP-OCRv6 detection finds where lines of text are.
//! Used to find battle messages, which move around the screen.

use std::path::Path;

use ort::{session::Session, value::Tensor};

use crate::{
    image::{Image, PixelRect},
    read::ReadError,
};

const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
/// A pixel is text when its probability is above this.
const PIXEL_THRESHOLD: f32 = 0.2;
/// A region is kept when its mean probability is above this.
const BOX_THRESHOLD: f32 = 0.45;
const UNCLIP_RATIO: f32 = 1.4;

pub struct TextDetector {
    session: Session,
}

/// A line of text found on the image, in the image's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextBox {
    pub rect: PixelRect,
    pub score: f32,
}

impl TextDetector {
    pub fn load(dir: &Path) -> Result<Self, ReadError> {
        let model_path = dir.join("inference.onnx");
        let session = crate::runtime::load_session(&model_path)?;
        Ok(TextDetector { session })
    }

    /// Finds text lines. `scale` shrinks the image first (0.5 halves it),
    /// trading small text for speed; boxes come back in full-size pixels.
    pub fn detect(&mut self, image: &Image, scale: f32) -> Result<Vec<TextBox>, ReadError> {
        let w = (((image.width as f32 * scale) / 32.).round().max(1.) * 32.) as u32;
        let h = (((image.height as f32 * scale) / 32.).round().max(1.) * 32.) as u32;
        let run_err = |e: ort::Error| {
            ReadError::Run(format!(
                "text finding on a {}x{} image (input {w}x{h}): {e}",
                image.width, image.height
            ))
        };
        let small = image.resize(w, h);
        let plane = (w * h) as usize;
        let mut data = vec![0f32; plane * 3];
        for (i, px) in small.rgb.as_chunks::<3>().0.iter().enumerate() {
            for (c, value) in [px[2], px[1], px[0]].into_iter().enumerate() {
                data[c * plane + i] = (value as f32 / 255. - MEAN[c]) / STD[c];
            }
        }
        let tensor =
            Tensor::from_array(([1usize, 3, h as usize, w as usize], data)).map_err(run_err)?;
        let outputs = self.session.run(ort::inputs![tensor]).map_err(run_err)?;
        let (_, probs) = outputs[0].try_extract_tensor::<f32>().map_err(run_err)?;
        let sx = image.width as f32 / w as f32;
        let sy = image.height as f32 / h as f32;
        Ok(boxes_from_map(probs, w as usize, h as usize)
            .into_iter()
            .map(|(x0, y0, x1, y1, score)| {
                let rect = PixelRect {
                    x: (x0 * sx).max(0.) as u32,
                    y: (y0 * sy).max(0.) as u32,
                    width: ((x1 - x0) * sx).round() as u32,
                    height: ((y1 - y0) * sy).round() as u32,
                };
                TextBox { rect, score }
            })
            .collect())
    }
}

/// Connected regions of the probability map as expanded boxes
/// `(x0, y0, x1, y1, score)` in map pixels.
pub(crate) fn boxes_from_map(probs: &[f32], w: usize, h: usize) -> Vec<(f32, f32, f32, f32, f32)> {
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if seen[start] || probs[start] <= PIXEL_THRESHOLD {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        let (mut sum, mut count) = (0f32, 0usize);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
            sum += probs[i];
            count += 1;
            let neighbours = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                (y > 0).then(|| i - w),
                (y + 1 < h).then(|| i + w),
            ];
            for n in neighbours.into_iter().flatten() {
                if !seen[n] && probs[n] > PIXEL_THRESHOLD {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
        let score = sum / count as f32;
        let (bw, bh) = ((x1 - x0 + 1) as f32, (y1 - y0 + 1) as f32);
        if score < BOX_THRESHOLD || bw < 3. || bh < 3. {
            continue;
        }
        // The model marks a shrunken core of each line; grow it back.
        let d = bw * bh * UNCLIP_RATIO / (2. * (bw + bh));
        out.push((
            (x0 as f32 - d).max(0.),
            (y0 as f32 - d).max(0.),
            (x1 as f32 + 1. + d).min(w as f32),
            (y1 as f32 + 1. + d).min(h as f32),
            score,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_separate_regions() {
        let (w, h) = (20, 10);
        let mut probs = vec![0f32; w * h];
        for y in 2..5 {
            for x in 2..12 {
                probs[y * w + x] = 0.9;
            }
        }
        for y in 7..9 {
            for x in 15..18 {
                probs[y * w + x] = 0.3;
            }
        }
        let boxes = boxes_from_map(&probs, w, h);
        assert_eq!(boxes.len(), 1, "the faint region is dropped");
        let (x0, y0, x1, y1, s) = boxes[0];
        assert!(x0 < 2. && y0 < 2. && x1 > 12. && y1 > 5.);
        assert!((s - 0.9).abs() < 1e-6);
    }
}
