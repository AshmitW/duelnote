//! Downloads and checks packs from a source into a cache folder.
//! Usage: packs <manifest url or path> <public key, base64> <cache dir> [--code] [--flat]

use duelnote_data::packs::{Kind, Packs, Source, update};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [manifest, key, cache, ..] = args.as_slice() else {
        eprintln!("usage: packs <manifest> <key> <cache dir> [--code]");
        std::process::exit(2);
    };
    let source = Source {
        name: "local".into(),
        manifest: manifest.clone(),
        key: key.clone(),
        allow_code: args.iter().any(|a| a == "--code"),
        flat: args.iter().any(|a| a == "--flat"),
    };
    let cache = std::path::Path::new(cache);
    match update(&source, cache, &|_| false) {
        Ok(done) => println!(
            "{} downloaded, {} kept, {} skipped",
            done.downloaded, done.kept, done.skipped
        ),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    let packs = Packs::open(&source, cache).expect("just updated");
    println!(
        "{} shards checked; calc {}, newest doubles usage {:?}",
        packs.manifest.shards.len(),
        packs.first(Kind::Calc).is_some(),
        packs.usage("doubles", 1760).and_then(|s| s.month.clone())
    );
}
