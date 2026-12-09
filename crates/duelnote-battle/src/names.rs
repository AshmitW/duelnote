//! Matching names as read off the screen, which can be a letter or two off.

/// Lowercase letters and digits only, accents dropped.
pub fn normalize(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            let c = match c {
                'à'..='å' | 'À'..='Å' => 'a',
                'è'..='ë' | 'È'..='Ë' => 'e',
                'ì'..='ï' | 'Ì'..='Ï' => 'i',
                'ò'..='ö' | 'Ò'..='Ö' => 'o',
                'ù'..='ü' | 'Ù'..='Ü' => 'u',
                c => c,
            };
            c.is_alphanumeric()
                .then(|| c.to_lowercase())
                .map(|mut l| l.next().unwrap_or(c))
        })
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diag + usize::from(ca != cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// 1 for the same name, falling towards 0 as letters differ.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b): (Vec<char>, Vec<char>) = (
        normalize(a).chars().collect(),
        normalize(b).chars().collect(),
    );
    let longest = a.len().max(b.len());
    if longest == 0 {
        return 0.;
    }
    1. - levenshtein(&a, &b) as f32 / longest as f32
}

/// Whether a read name and a known one are the same battler. Icon names
/// carry a form ("ninetales-alola") that the HUD leaves out ("Ninetales").
pub fn same_mon(read: &str, known: &str) -> bool {
    mon_similarity(read, known) >= 0.75
}

fn mon_similarity(read: &str, known: &str) -> f32 {
    let species = known.split('-').next().unwrap_or(known);
    similarity(read, known).max(similarity(read, species))
}

/// The known name a read one most likely means, if any is close enough.
/// Picking the closest keeps Latios and Latias apart.
pub fn closest<'a>(read: &str, known: impl IntoIterator<Item = &'a str>) -> Option<usize> {
    known
        .into_iter()
        .enumerate()
        .map(|(i, k)| (i, mon_similarity(read, k)))
        .filter(|&(_, s)| s >= 0.75)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_reads_match() {
        assert!(same_mon("Aggion", "Aggron"));
        assert!(same_mon("Ninetales", "ninetales-alola"));
        assert!(same_mon("Flabébé", "flabebe"));
        assert_eq!(closest("Latios", ["Latias", "Latios"]), Some(1));
        assert_eq!(closest("Latlas", ["Latias", "Latios"]), Some(0));
        assert_eq!(closest("Garchomp", ["Latias", "Latios"]), None);
        assert!(!same_mon("Raichu", "Rillaboom"));
    }
}
