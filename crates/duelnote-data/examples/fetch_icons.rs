//! Fills an icon cache folder, for development: fetch_icons <folder>

use duelnote_data::icons::{IconCache, IconManifest};

fn main() {
    let dir = std::env::args()
        .nth(1)
        .expect("usage: fetch_icons <folder>");
    let manifest = IconManifest::builtin();
    let cache = IconCache::new(dir);
    let started = std::time::Instant::now();
    cache
        .download(&manifest, |done, total| {
            if done % 50 == 0 || done == total {
                println!("{done}/{total}");
            }
        })
        .expect("download the icons");
    println!(
        "{:?} in {:.1}s",
        cache.status(&manifest),
        started.elapsed().as_secs_f64()
    );
}
