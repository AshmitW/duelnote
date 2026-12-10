//! Prints every line read off a saved frame, then what the summary reader
//! makes of it. For checking Scan from game against real screens.
//!
//! Usage: scan <models dir> <frame.rgb> <width> <height> [species...]
//! (make the raw file with: magick frame.png -depth 8 rgb:frame.rgb)

use duelnote_pipeline::{Config, Pipeline};
use duelnote_vision::Image;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [models, raw, w, h, species @ ..] = args.as_slice() else {
        return Err("usage: scan <models> <frame.rgb> <width> <height> [species...]".into());
    };
    let rgb = std::fs::read(raw).map_err(|e| e.to_string())?;
    let image = Image::new(
        w.parse().map_err(|_| "width")?,
        h.parse().map_err(|_| "height")?,
        rgb,
    );
    let mut pipeline = Pipeline::new(Config {
        models: models.into(),
        icons: None,
        keep_crops: false,
        fixes: Default::default(),
        learned: Vec::new(),
    })?;
    for l in pipeline.scan_lines(&image)? {
        println!(
            "{:5} {:5} {:4}x{:<3} {}",
            l.x, l.y, l.width, l.height, l.text
        );
    }
    println!("{:?}", pipeline.scan_frame(&image, species)?);
    Ok(())
}
