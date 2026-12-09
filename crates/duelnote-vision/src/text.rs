//! Fuzzy text matching, so small reading errors still land on the right word.

/// Lowercase, accents folded and everything but letters and digits dropped.
pub fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'é' | 'É' | 'è' | 'ê' => 'e',
            other => other,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Edit distance between two strings, counted in characters.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != *cb);
            let next = (row[j] + 1).min(row[j + 1] + 1).min(prev + cost);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// 1 for the same text after [`normalize`], falling towards 0 with each edit.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (normalize(a), normalize(b));
    let longest = a.chars().count().max(b.chars().count());
    if longest == 0 {
        return 1.;
    }
    1. - levenshtein(&a, &b) as f32 / longest as f32
}

/// The closest entry of a word list, if it is at least `min` similar.
pub fn best_match<'a, I>(text: &str, candidates: I, min: f32) -> Option<(&'a str, f32)>
where
    I: IntoIterator<Item = &'a str>,
{
    candidates
        .into_iter()
        .map(|c| (c, similarity(text, c)))
        .filter(|(_, s)| *s >= min)
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        assert_eq!(levenshtein("same", "same"), 0);
    }

    #[test]
    fn similarity_ignores_case_accents_and_punctuation() {
        assert_eq!(similarity("FLABÉBÉ", "Flabebe"), 1.);
        assert_eq!(similarity("O Effective", "Effective"), 1. - 1. / 10.);
    }

    #[test]
    fn picks_the_closest_word() {
        let words = ["Garchomp", "Gardevoir", "Greninja"];
        assert_eq!(
            best_match("Garchornp", words, 0.7).map(|m| m.0),
            Some("Garchomp")
        );
        assert_eq!(best_match("Pikachu", words, 0.7), None);
    }
}
