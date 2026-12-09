//! Reads rectangles from a saved PPM frame with the OCR engine.
//! Usage: ocr_probe <model dir> <frame.ppm> <x,y,w,h>...
//!    or: ocr_probe <model dir> <frame.ppm> --detect <detector dir> <scale>

use std::{path::Path, time::Instant};

use duelnote_vision::{Image, PaddleOcr, PixelRect, ReadingEngine, TextDetector};

fn load_ppm(path: &Path) -> Image {
    let data = std::fs::read(path).expect("read the frame");
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while data[at].is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while !data[at].is_ascii_whitespace() {
            at += 1;
        }
        fields.push(String::from_utf8_lossy(&data[start..at]).into_owned());
    }
    let (w, h): (u32, u32) = (fields[1].parse().unwrap(), fields[2].parse().unwrap());
    Image::new(w, h, data[at + 1..].to_vec())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut ocr = PaddleOcr::load(Path::new(&args[0])).expect("load the model");
    let frame = load_ppm(Path::new(&args[1]));
    if args[2] == "--detect" {
        let mut det = TextDetector::load(Path::new(&args[3])).expect("load the detector");
        let scale: f32 = args[4].parse().unwrap();
        let t = Instant::now();
        let boxes = det.detect(&frame, scale).expect("detect");
        println!(
            "detected {} lines in {:.0} ms",
            boxes.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        for b in boxes {
            let r = ocr.read_line(&frame.crop(b.rect)).expect("read");
            let PixelRect {
                x,
                y,
                width,
                height,
            } = b.rect;
            println!(
                "{:>22}  {:.2}  {:.2}  {:?}",
                format!("{x},{y},{width},{height}"),
                b.score,
                r.confidence,
                r.text
            );
        }
        return;
    }
    for spec in &args[2..] {
        let v: Vec<u32> = spec.split(',').map(|n| n.parse().unwrap()).collect();
        let crop = frame.crop(PixelRect {
            x: v[0],
            y: v[1],
            width: v[2],
            height: v[3],
        });
        let t = Instant::now();
        let r = ocr.read_line(&crop).expect("read");
        println!(
            "{spec:>22}  {:>5.1} ms  {:.2}  {:?}",
            t.elapsed().as_secs_f64() * 1e3,
            r.confidence,
            r.text
        );
    }
}
