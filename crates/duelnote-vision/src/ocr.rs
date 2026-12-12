//! OCR engine: PaddleOCR PP-OCRv6 small text recognition through ONNX Runtime.
//! It reads one line from a crop; finding where the text is happens elsewhere.

use std::path::Path;

use ort::{session::Session, value::Tensor};

use crate::{
    image::Image,
    read::{ReadError, Reading, ReadingEngine},
};

const HEIGHT: u32 = 48;
const MIN_WIDTH: u32 = 320;
/// Long crops are capped, so a stray full-width crop cannot stall a frame.
const MAX_WIDTH: u32 = 1600;

pub struct PaddleOcr {
    session: Session,
    /// Index 0 is the CTC blank; the dictionary follows, then a space.
    classes: Vec<String>,
    /// The model folder's name, for error reports.
    model: String,
}

impl PaddleOcr {
    /// Loads `inference.onnx` and `keys.txt` from a model folder.
    pub fn load(dir: &Path) -> Result<Self, ReadError> {
        let load_err = |path: &Path, reason: String| ReadError::Load {
            path: path.display().to_string(),
            reason,
        };
        let keys_path = dir.join("keys.txt");
        let keys =
            std::fs::read_to_string(&keys_path).map_err(|e| load_err(&keys_path, e.to_string()))?;
        let mut classes = vec![String::new()];
        classes.extend(keys.lines().map(str::to_string));
        classes.push(" ".into());
        let model_path = dir.join("inference.onnx");
        let session = crate::runtime::load_session(&model_path)?;
        let model = dir
            .file_name()
            .map_or("unknown".into(), |n| n.to_string_lossy().into_owned());
        Ok(PaddleOcr {
            session,
            classes,
            model,
        })
    }

    /// The model's input: height 48, width following the crop's shape, BGR,
    /// scaled to -1..1, padded with zeros on the right.
    fn input(crop: &Image) -> (u32, Vec<f32>) {
        let ratio = crop.width.max(1) as f32 / crop.height.max(1) as f32;
        let resized_w = ((HEIGHT as f32 * ratio).ceil() as u32).clamp(1, MAX_WIDTH);
        let width = resized_w.max(MIN_WIDTH);
        let img = crop.resize(resized_w, HEIGHT);
        let plane = (HEIGHT * width) as usize;
        let mut data = vec![0f32; plane * 3];
        for y in 0..HEIGHT {
            for x in 0..resized_w {
                let px = img.pixel(x, y);
                let at = (y * width + x) as usize;
                for (c, value) in [px[2], px[1], px[0]].into_iter().enumerate() {
                    data[c * plane + at] = value as f32 / 127.5 - 1.;
                }
            }
        }
        (width, data)
    }
}

/// Greedy CTC decoding: best class per step, repeats merged, blanks dropped.
/// Confidence is the mean probability of the kept characters.
pub(crate) fn ctc_decode(probs: &[f32], steps: usize, classes: &[String]) -> Reading {
    let n = classes.len();
    let mut text = String::new();
    let mut scores = Vec::new();
    let mut last = 0usize;
    for t in 0..steps {
        let row = &probs[t * n..(t + 1) * n];
        let (best, p) =
            row.iter().enumerate().fold(
                (0, f32::MIN),
                |acc, (i, &p)| if p > acc.1 { (i, p) } else { acc },
            );
        if best != 0 && best != last {
            text.push_str(&classes[best]);
            scores.push(p);
        }
        last = best;
    }
    let confidence = if scores.is_empty() {
        0.
    } else {
        scores.iter().sum::<f32>() / scores.len() as f32
    };
    Reading {
        text: text.trim().to_string(),
        confidence,
    }
}

impl ReadingEngine for PaddleOcr {
    fn name(&self) -> &str {
        "OCR (PP-OCRv6 small)"
    }

    fn read_line(&mut self, crop: &Image) -> Result<Reading, ReadError> {
        if crop.width == 0 || crop.height == 0 {
            return Ok(Reading {
                text: String::new(),
                confidence: 0.,
            });
        }
        let (width, data) = Self::input(crop);
        // Which model and input size, so a failure in a bug report says where.
        let run_err = |e: ort::Error| {
            ReadError::Run(format!(
                "{} on a {}x{} crop (input {width}x{HEIGHT}): {e}",
                self.model, crop.width, crop.height
            ))
        };
        let tensor = Tensor::from_array(([1usize, 3, HEIGHT as usize, width as usize], data))
            .map_err(run_err)?;
        let outputs = self.session.run(ort::inputs![tensor]).map_err(run_err)?;
        let (shape, probs) = outputs[0].try_extract_tensor::<f32>().map_err(run_err)?;
        let dims: Vec<i64> = shape.iter().copied().collect();
        if dims.len() != 3 || dims[2] as usize != self.classes.len() {
            return Err(ReadError::Run(format!("unexpected model output {dims:?}")));
        }
        Ok(ctc_decode(probs, dims[1] as usize, &self.classes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_ctc() {
        let classes: Vec<String> = ["", "a", "b", " "].iter().map(|s| s.to_string()).collect();
        // a a _ a b b _  ->  "aab"
        let path = [1, 1, 0, 1, 2, 2, 0];
        let mut probs = vec![0f32; path.len() * 4];
        for (t, c) in path.iter().enumerate() {
            probs[t * 4 + c] = 0.9;
        }
        let r = ctc_decode(&probs, path.len(), &classes);
        assert_eq!(r.text, "aab");
        assert!((r.confidence - 0.9).abs() < 1e-6);
    }

    #[test]
    fn short_crops_pad_to_the_minimum_width() {
        let (w, data) = PaddleOcr::input(&Image::filled(20, 10, [255, 255, 255]));
        assert_eq!(w, MIN_WIDTH);
        assert_eq!(data.len(), (3 * HEIGHT * MIN_WIDTH) as usize);
        assert_eq!(data[0], 1.);
        assert_eq!(data[(MIN_WIDTH - 1) as usize], 0.);
    }
}
