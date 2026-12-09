//! Reading the HP text in the own-side HUD box (`157/157`).

/// Parses the own HP text, given the max HP known from the imported team.
///
/// The OCR model sometimes reads the slash as a digit (`149/149` comes out as
/// `1497149`). Since the max is known, a text that ends with it has the max and
/// the character before it removed, whatever that character was read as.
pub fn parse_own_hp(text: &str, max: u16) -> Option<u16> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let max_text = max.to_string();

    let current = match text.strip_suffix(&max_text) {
        Some(rest) if rest.chars().count() >= 2 => {
            let mut rest = rest.chars();
            rest.next_back();
            rest.as_str().to_owned()
        }
        _ => text.split_once('/')?.0.to_owned(),
    };

    let current: u16 = current.parse().ok()?;
    (current <= max).then_some(current)
}

#[cfg(test)]
mod tests {
    use super::parse_own_hp;

    #[test]
    fn reads_clean_text() {
        assert_eq!(parse_own_hp("157/157", 157), Some(157));
        assert_eq!(parse_own_hp("42/157", 157), Some(42));
        assert_eq!(parse_own_hp("0/157", 157), Some(0));
    }

    #[test]
    fn slash_read_as_digit() {
        assert_eq!(parse_own_hp("1497149", 149), Some(149));
        assert_eq!(parse_own_hp("807149", 149), Some(80));
        assert_eq!(parse_own_hp("31l149", 149), Some(31));
    }

    #[test]
    fn rejects_impossible_values() {
        assert_eq!(parse_own_hp("200/157", 157), None);
        assert_eq!(parse_own_hp("abc", 157), None);
        assert_eq!(parse_own_hp("157", 157), None);
    }
}
