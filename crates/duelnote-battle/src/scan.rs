//! Reading your team from the game's own summary screens: each member's
//! "Moves & More" page (moves, ability, held item) and "Stats" page (nature
//! and stats). Works from the screen's lines of text and where they sit, not
//! from a fixed layout, so small layout changes don't break it.

use crate::names::normalize;

/// One line of text read off the screen, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub text: String,
}

impl Line {
    fn mid_y(&self) -> u32 {
        self.y + self.height / 2
    }

    /// On the same row as `other`.
    fn beside(&self, other: &Line) -> bool {
        let tolerance = self.height.max(other.height) / 2 + 2;
        self.mid_y().abs_diff(other.mid_y()) <= tolerance
    }
}

pub const NATURES: [&str; 25] = [
    "Hardy", "Lonely", "Brave", "Adamant", "Naughty", "Bold", "Docile", "Relaxed", "Impish", "Lax",
    "Timid", "Hasty", "Serious", "Jolly", "Naive", "Modest", "Mild", "Quiet", "Bashful", "Rash",
    "Calm", "Gentle", "Sassy", "Careful", "Quirky",
];

/// Stat labels as the game writes them, in the calculator's order.
const STAT_LABELS: [&[&str]; 6] = [
    &["HP"],
    &["Attack", "Atk"],
    &["Defense", "Def"],
    &["Sp. Atk", "Sp Atk", "Special Attack", "SpA"],
    &["Sp. Def", "Sp Def", "Special Defense", "SpD"],
    &["Speed", "Spe"],
];

/// What one summary page showed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MovesPage {
    pub moves: Vec<String>,
    pub ability: Option<String>,
    pub item: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StatsPage {
    pub nature: Option<String>,
    /// Each stat as shown, HP to Speed.
    pub stats: [Option<u16>; 6],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Page {
    Moves(MovesPage),
    Stats(StatsPage),
}

/// "7 /8", "15/16": a move's PP.
fn is_pp(text: &str) -> bool {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let Some((a, b)) = t.split_once('/') else {
        return false;
    };
    !a.is_empty()
        && !b.is_empty()
        && a.chars().all(|c| c.is_ascii_digit())
        && b.chars().all(|c| c.is_ascii_digit())
}

/// The text beside a label on the same row, to its right.
fn value_of(lines: &[Line], label: &str) -> Option<String> {
    let key = normalize(label);
    let at = lines.iter().find(|l| normalize(&l.text) == key)?;
    lines
        .iter()
        .filter(|l| l.x > at.x && l.beside(at))
        .min_by_key(|l| l.x)
        .map(|l| l.text.trim().to_string())
}

fn first_number(text: &str) -> Option<u16> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// What a summary page shows, if it's one of the two.
pub fn read_page(lines: &[Line]) -> Option<Page> {
    let has = |label: &str| lines.iter().any(|l| normalize(&l.text) == normalize(label));
    let pp: Vec<&Line> = lines.iter().filter(|l| is_pp(&l.text)).collect();
    if !pp.is_empty() || has("Held Item") {
        let moves = pp
            .iter()
            .filter_map(|p| {
                lines
                    .iter()
                    .filter(|l| l.x < p.x && l.beside(p) && !is_pp(&l.text))
                    .max_by_key(|l| l.x)
                    .map(|l| l.text.trim().to_string())
            })
            .collect();
        return Some(Page::Moves(MovesPage {
            moves,
            ability: value_of(lines, "Ability"),
            item: value_of(lines, "Held Item"),
        }));
    }
    let mut stats = [None; 6];
    for (i, labels) in STAT_LABELS.iter().enumerate() {
        let label = lines
            .iter()
            .find(|l| labels.iter().any(|n| normalize(&l.text) == normalize(n)));
        if let Some(at) = label {
            stats[i] = lines
                .iter()
                .filter(|l| l.x > at.x && l.beside(at))
                .min_by_key(|l| l.x)
                .and_then(|l| first_number(&l.text));
        }
    }
    let nature = lines.iter().find_map(|l| {
        NATURES
            .iter()
            .find(|n| normalize(&l.text).contains(&normalize(n)))
            .map(|n| n.to_string())
    });
    (stats.iter().filter(|s| s.is_some()).count() >= 4)
        .then_some(Page::Stats(StatsPage { nature, stats }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(x: u32, y: u32, text: &str) -> Line {
        Line {
            x,
            y,
            width: 200,
            height: 40,
            text: text.into(),
        }
    }

    #[test]
    fn reads_the_moves_page() {
        let lines = [
            line(1200, 100, "Moves & More"),
            line(1700, 100, "Stats"),
            line(1250, 360, "Double Shock"),
            line(1850, 362, "7 /8"),
            line(1250, 500, "Ice Punch"),
            line(1850, 498, "15/16"),
            line(1250, 900, "Ability"),
            line(1700, 902, "Iron Fist"),
            line(1250, 1020, "Held Item"),
            line(1700, 1018, "Life Orb"),
        ];
        let Some(Page::Moves(p)) = read_page(&lines) else {
            panic!("not read as a moves page");
        };
        assert_eq!(p.moves, ["Double Shock", "Ice Punch"]);
        assert_eq!(p.ability.as_deref(), Some("Iron Fist"));
        assert_eq!(p.item.as_deref(), Some("Life Orb"));
    }

    #[test]
    fn reads_the_stats_page() {
        let lines = [
            line(1200, 100, "Moves & More"),
            line(1700, 100, "Stats"),
            line(1250, 300, "HP"),
            line(1700, 300, "147"),
            line(1250, 380, "Attack"),
            line(1700, 380, "137"),
            line(1250, 460, "Defense"),
            line(1700, 460, "70"),
            line(1250, 540, "Sp. Atk"),
            line(1700, 540, "56"),
            line(1250, 620, "Sp. Def"),
            line(1700, 620, "60"),
            line(1250, 700, "Speed"),
            line(1700, 700, "172"),
            line(1250, 800, "Jolly Nature"),
        ];
        let Some(Page::Stats(p)) = read_page(&lines) else {
            panic!("not read as a stats page");
        };
        assert_eq!(
            p.stats,
            [
                Some(147),
                Some(137),
                Some(70),
                Some(56),
                Some(60),
                Some(172)
            ]
        );
        assert_eq!(p.nature.as_deref(), Some("Jolly"));
        assert!(read_page(&[line(0, 0, "Battle Info")]).is_none());
    }
}
