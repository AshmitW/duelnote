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

/// Names from team preview icons come lowercase with a form suffix
/// ("tatsugiri-droopy"): shown as "Tatsugiri-Droopy". Names already in
/// mixed case are left as they are.
pub fn display(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_string();
    }
    name.split('-')
        .map(|part| {
            let mut c = part.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .collect::<Vec<String>>()
        .join("-")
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
    let known: Vec<&str> = known.into_iter().collect();
    let best = known
        .iter()
        .enumerate()
        .map(|(i, k)| (i, mon_similarity(read, k)))
        .filter(|&(_, s)| s >= 0.75)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i);
    // A name clipped as its box slid in ("hold" for "Maushold"): accept it
    // when exactly one known name contains it.
    best.or_else(|| {
        let read = normalize(read);
        if read.chars().count() < 4 {
            return None;
        }
        let mut hits = known
            .iter()
            .enumerate()
            .filter(|(_, k)| normalize(k).contains(&read));
        match (hits.next(), hits.next()) {
            (Some((i, _)), None) => Some(i),
            _ => None,
        }
    })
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
        assert_eq!(closest("hold", ["Pawmot", "Maushold"]), Some(1));
        assert_eq!(closest("ti", ["Latias", "Latios"]), None);
        assert!(!same_mon("Raichu", "Rillaboom"));
    }
}
