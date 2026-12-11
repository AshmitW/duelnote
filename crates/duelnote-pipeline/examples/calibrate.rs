//! Feeds one saved frame through the pipeline and shows whether the layout
//! needed correcting, with a few regions read before and after.
//!
//! Usage: calibrate <models dir> <frame.rgb> <width> <height>

use std::time::Duration;

use duelnote_pipeline::{Config, Output, Pipeline};
use duelnote_vision::Image;

const REGIONS: [&str; 4] = ["opp_hp_right", "opp_name_right", "own_hp_a", "battle_info"];

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [models, raw, w, h] = args.as_slice() else {
        return Err("usage: calibrate <models> <frame.rgb> <width> <height>".into());
    };
    let image = Image::new(
        w.parse().map_err(|_| "width")?,
        h.parse().map_err(|_| "height")?,
        std::fs::read(raw).map_err(|e| e.to_string())?,
    );
    let mut pipeline = Pipeline::new(Config {
        models: models.into(),
        icons: None,
        keep_crops: false,
        fixes: Default::default(),
        learned: Vec::new(),
    })?;
    let read = |p: &mut Pipeline| {
        REGIONS
            .iter()
            .map(|r| format!("{r}={:?}", p.read_region(&image, r)))
            .collect::<Vec<_>>()
            .join("  ")
    };
    let outputs = pipeline.frame(Duration::ZERO, &image)?;
    for out in outputs {
        if let Output::Note(n) = out {
            println!("{n}");
        }
    }
    println!("after: {}", read(&mut pipeline));
    Ok(())
}
