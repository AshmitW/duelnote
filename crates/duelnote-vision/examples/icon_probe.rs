//! Matches team preview slots against an icon cache folder.
//! Usage: icon_probe <cache dir> <frame.ppm> <sizes, e.g. 110,120,130> <x,y,w,h>...

use std::{path::Path, time::Instant};

use duelnote_vision::{IconMatcher, IconRgba, Image, PixelRect};

fn load_ppm(path: &Path) -> Image {
    let data = std::fs::read(path).expect("read the frame");
    let text = String::from_utf8_lossy(&data[..64.min(data.len())]).into_owned();
    let fields: Vec<&str> = text.split_whitespace().take(4).collect();
    let header_len = fields.iter().map(|f| f.len() + 1).sum::<usize>();
    Image::new(
        fields[1].parse().unwrap(),
        fields[2].parse().unwrap(),
        data[header_len..].to_vec(),
    )
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut icons = Vec::new();
    for entry in std::fs::read_dir(&args[0]).expect("read the cache") {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if name.contains("-mega") {
            continue;
        }
        if let Some(icon) = IconRgba::from_png(&name, &std::fs::read(&path).unwrap()) {
            icons.push(icon);
        }
    }
    let frame = load_ppm(Path::new(&args[1]));
    let sizes: Vec<f32> = args[2].split(',').map(|s| s.parse().unwrap()).collect();
    let t = Instant::now();
    let matcher = IconMatcher::new(&icons, &sizes, 0.5);
    println!(
        "{} icons at sizes {sizes:?}, templates built in {:.0} ms",
        matcher.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
    for spec in &args[3..] {
        let v: Vec<u32> = spec.split(',').map(|n| n.parse().unwrap()).collect();
        let slot = frame.crop(PixelRect {
            x: v[0],
            y: v[1],
            width: v[2],
            height: v[3],
        });
        let t = Instant::now();
        let ranked = matcher.rank(&slot, 3);
        let list: Vec<String> = ranked
            .iter()
            .map(|m| format!("{} {:.3}", m.name, m.score))
            .collect();
        println!(
            "{spec:>20}  {:>4.0} ms  {}",
            t.elapsed().as_secs_f64() * 1e3,
            list.join(", ")
        );
    }
}
