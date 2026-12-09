//! Screens and components take colours and type from the theme module by token
//! name. This fails if a raw colour or another typeface turns up anywhere else.

use std::{fs, path::Path};

const RAW: &[&str] = &["rgb(0x", "rgba(0x", "hsla(", "hex(0x", "#[a-f0-9]{6}"];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn has_hex_literal(line: &str) -> bool {
    line.match_indices('#').any(|(i, _)| {
        let rest = &line[i + 1..];
        rest.len() >= 6
            && rest[..6].chars().all(|c| c.is_ascii_hexdigit())
            && !rest[..6].chars().all(|c| c.is_ascii_digit())
    })
}

#[test]
fn colours_and_fonts_only_come_from_the_theme() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    let mut problems = Vec::new();
    for file in files {
        if file.file_name().is_some_and(|n| n == "theme.rs") {
            continue;
        }
        let text = fs::read_to_string(&file).unwrap();
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let raw = RAW[..4].iter().any(|p| code.contains(p)) || has_hex_literal(code);
            let font = code.contains("font_family(") && !code.contains("theme::FONT_FAMILY");
            if raw || font {
                problems.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "use theme tokens instead:\n{}",
        problems.join("\n")
    );
}
