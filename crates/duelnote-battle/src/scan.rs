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

/// What a summary screen showed. The game's own summary shows stats and
/// moves together; the in-battle one shows one half at a time.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Summary {
    pub moves: Vec<String>,
    pub ability: Option<String>,
    pub item: Option<String>,
    pub nature: Option<String>,
    /// Each stat as shown, HP to Speed.
    pub stats: [Option<u16>; 6],
    /// Stat points, when the screen prints them.
    pub sps: [Option<u16>; 6],
}

impl Summary {
    pub fn has_stats(&self) -> bool {
        self.stats.iter().filter(|s| s.is_some()).count() >= 4
    }

    pub fn has_moves(&self) -> bool {
        !self.moves.is_empty()
    }
}

/// "7 /8", "15/16", or italic slash-as-`1` misreads like "818" / "16116":
/// a move's PP, as the in-battle and Moves & More screens write it.
fn is_pp(text: &str) -> bool {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some((a, b)) = t.split_once('/') {
        return !a.is_empty()
            && !b.is_empty()
            && a.chars().all(|c| c.is_ascii_digit())
            && b.chars().all(|c| c.is_ascii_digit());
    }
    // Italic PP like "8/8" or "16/16" is sometimes OCR'd with "/" as "1", "l" or "I".
    if t.len() >= 3 && t.len() <= 5 && t.len() % 2 == 1 {
        let mid = t.len() / 2;
        let bytes = t.as_bytes();
        if matches!(bytes[mid], b'1' | b'l' | b'I' | b'|') {
            let (a, b) = (&t[..mid], &t[mid + 1..]);
            if a == b
                && a.chars().all(|c| c.is_ascii_digit())
                && a.parse::<u16>().is_ok_and(|n| (1..=64).contains(&n))
            {
                return true;
            }
        }
    }
    false
}

/// "/12": the maximum PP, which the move menu writes under the current PP.
fn is_max_pp(text: &str) -> bool {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    t.strip_prefix('/')
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn is_number(text: &str) -> bool {
    let t = text.trim();
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// The line for a label, ignoring icons read as stray characters.
fn label<'a>(lines: &'a [Line], names: &[&str]) -> Option<&'a Line> {
    lines
        .iter()
        .find(|l| names.iter().any(|n| normalize(&l.text) == normalize(n)))
}

/// UI headings and button text that can sit near the moves column during
/// screen transitions and must never be taken for move names.
const UI_LABELS: &[&str] = &[
    "Moves",
    "Moves & More",
    "Ability",
    "Held Item",
    "Held Items",
    "Stats",
    "Stat Alignment",
    "Show Summary",
    "Hide Summary",
    "Battle Info",
    "Back",
    "Done",
    "Additional Settings",
    "Permanently Recruited",
    "Effective",
    "Not very effective",
    "Super effective",
    "No effect",
    "None",
];

fn is_ui_label(text: &str) -> bool {
    let n = normalize(text);
    n.is_empty() || UI_LABELS.iter().any(|u| normalize(u) == n)
}

/// The value for a label: beside it on the right, or else just under it.
fn value_of_any(lines: &[Line], names: &[&str]) -> Option<String> {
    let at = label(lines, names)?;
    let beside = lines
        .iter()
        .filter(|l| l.x > at.x && l.beside(at))
        .min_by_key(|l| l.x);
    let under = || {
        lines
            .iter()
            .filter(|l| l.y > at.y && l.y < at.y + at.height * 3)
            .filter(|l| l.x < at.x + at.width && l.x + l.width > at.x)
            .min_by_key(|l| l.y)
    };
    beside.or_else(under).map(|l| l.text.trim().to_string())
}

fn value_of(lines: &[Line], name: &str) -> Option<String> {
    value_of_any(lines, &[name])
}

fn clean_item(raw: Option<String>) -> Option<String> {
    raw.filter(|s| {
        let n = normalize(s);
        !n.is_empty() && n != "none" && n != "noitem"
    })
}

fn first_number(text: &str) -> Option<u16> {
    let digits: String = text
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// What a summary screen shows, if it is one.
pub fn read_summary(lines: &[Line]) -> Option<Summary> {
    read_summary_with(lines, true)
}

/// Reads a summary screen; when `allow_move_menu` is `false`, ignores bare
/// in-battle move menus (used in Doubles where HUD greenness can't tell which
/// partner's move menu is open).
pub fn read_summary_with(lines: &[Line], allow_move_menu: bool) -> Option<Summary> {
    let mut out = Summary {
        ability: value_of(lines, "Ability").filter(|s| !is_ui_label(s)),
        item: clean_item(value_of_any(lines, &["Held Item", "Held Items"])),
        ..Summary::default()
    };
    // Stats: the shown value, then the stat points, to the label's right.
    for (i, names) in STAT_LABELS.iter().enumerate() {
        let Some(at) = label(lines, names) else {
            continue;
        };
        let mut row: Vec<&Line> = lines
            .iter()
            .filter(|l| l.x > at.x && l.beside(at) && first_number(&l.text).is_some())
            .collect();
        row.sort_by_key(|l| l.x);
        out.stats[i] = row.first().and_then(|l| first_number(&l.text));
        out.sps[i] = row
            .get(1)
            .and_then(|l| first_number(&l.text))
            .filter(|v| *v <= 32);
    }
    out.nature = value_of(lines, "Stat Alignment")
        .and_then(|v| {
            NATURES
                .iter()
                .find(|n| normalize(&v) == normalize(n))
                .map(|n| n.to_string())
        })
        .or_else(|| {
            // Exact match only, so moves like "Calm Mind" or "Brave Bird" never
            // falsely match a nature name.
            lines.iter().find_map(|l| {
                let norm = normalize(&l.text);
                let trimmed = norm.strip_suffix("nature").unwrap_or(&norm);
                NATURES
                    .iter()
                    .find(|n| trimmed == normalize(n))
                    .map(|n| n.to_string())
            })
        });
    // Moves: under a "Moves" heading and above "Ability" / "Held Item(s)", in its column.
    if let Some(head) = label(lines, &["Moves"]) {
        let bottom = label(
            lines,
            &["Ability", "Held Item", "Held Items", "Stat Alignment"],
        )
        .filter(|a| a.y > head.y)
        .map_or(u32::MAX, |a| a.y);
        let mut moves: Vec<&Line> = lines
            .iter()
            .filter(|l| l.y > head.y + head.height / 2 && l.y < bottom)
            .filter(|l| l.x + 200 > head.x && l.x < head.x + head.width + 200)
            .filter(|l| !is_number(&l.text) && !is_pp(&l.text) && !is_ui_label(&l.text))
            .collect();
        moves.sort_by_key(|l| l.y);
        out.moves = moves.iter().map(|l| l.text.trim().to_string()).collect();
    } else if allow_move_menu {
        // In battle: each move sits on a row with its PP ("7 /8"), or, in the
        // move menu, just above-left of its maximum PP ("/12").
        let mut found: Vec<&Line> = lines
            .iter()
            .filter(|l| is_pp(&l.text))
            .filter_map(|p| {
                lines
                    .iter()
                    .filter(|l| {
                        l.x < p.x
                            && l.beside(p)
                            && !is_pp(&l.text)
                            && !is_number(&l.text)
                            && !is_ui_label(&l.text)
                    })
                    .max_by_key(|l| l.x)
            })
            .collect();
        for p in lines.iter().filter(|l| is_max_pp(&l.text)) {
            let near = lines
                .iter()
                .filter(|l| {
                    l.x < p.x && !is_number(&l.text) && !is_max_pp(&l.text) && !is_ui_label(&l.text)
                })
                .filter(|l| l.y + l.height / 2 <= p.y + p.height && l.y + 2 * p.height >= p.y)
                .max_by_key(|l| (l.y, l.x));
            if let Some(name) = near
                && !found.contains(&name)
            {
                found.push(name);
            }
        }
        found.sort_by_key(|l| l.y);
        out.moves = found.iter().map(|l| l.text.trim().to_string()).collect();
    } else if out.ability.is_some() || out.item.is_some() || out.has_stats() {
        // In-battle "Moves & More" summary page (has Ability/Held Item/Stats
        // alongside `7 /8` PP rows, never bare `/12` MoveMenu buttons).
        let mut found: Vec<&Line> = lines
            .iter()
            .filter(|l| is_pp(&l.text))
            .filter_map(|p| {
                lines
                    .iter()
                    .filter(|l| {
                        l.x < p.x
                            && l.beside(p)
                            && !is_pp(&l.text)
                            && !is_number(&l.text)
                            && !is_ui_label(&l.text)
                    })
                    .max_by_key(|l| l.x)
            })
            .collect();
        found.sort_by_key(|l| l.y);
        out.moves = found.iter().map(|l| l.text.trim().to_string()).collect();
    }
    out.moves.truncate(4);
    (out.has_stats() || out.has_moves()).then_some(out)
}

/// Reads `(species, optional held_item)` rows from a team list (Team Preview's
/// left column, Show Summary's left rail, or Box team lists), ordered top to
/// bottom. Includes members even when they hold no item.
pub fn read_team_list(
    lines: &[Line],
    species: &[String],
    items: &[String],
) -> Vec<(String, Option<String>)> {
    use crate::names::similarity;
    if species.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<(u32, String, Option<String>)> = Vec::new();
    let mut seen_species = std::collections::HashSet::new();
    for sp_line in lines {
        let Some(sp) = species_on_line(sp_line, lines, species) else {
            continue;
        };
        let norm_sp = normalize(&sp);
        if !seen_species.insert(norm_sp) {
            continue;
        }
        let item = if items.is_empty() {
            None
        } else {
            let max_dy = (sp_line.height.max(16) * 3).max(90);
            let candidate = lines
                .iter()
                .filter(|l| l.y > sp_line.y && l.y <= sp_line.y + max_dy)
                .filter(|l| {
                    l.x + 120 >= sp_line.x && l.x <= sp_line.x + sp_line.width.max(180) + 160
                })
                .min_by_key(|l| l.y - sp_line.y);
            candidate.and_then(|item_line| {
                let text = item_line.text.trim();
                if text.is_empty() || is_ui_label(text) {
                    return None;
                }
                let norm_item = normalize(text);
                items
                    .iter()
                    .find(|it| normalize(it) == norm_item)
                    .or_else(|| {
                        items
                            .iter()
                            .filter_map(|it| {
                                let s = similarity(text, it);
                                (s >= 0.86).then_some((it, s))
                            })
                            .max_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(it, _)| it)
                    })
                    .cloned()
            })
        };
        rows.push((sp_line.y, sp, item));
    }
    rows.sort_by_key(|(y, _, _)| *y);
    rows.into_iter().map(|(_, sp, it)| (sp, it)).collect()
}

/// Reads `(species, held_item)` pairs from team-list rows (such as Team
/// Preview, Show Summary's left rail, or Box team lists) where each Pokemon's
/// held item sits directly underneath its species name.
pub fn read_team_items(
    lines: &[Line],
    species: &[String],
    items: &[String],
) -> Vec<(String, String)> {
    if items.is_empty() {
        return Vec::new();
    }
    read_team_list(lines, species, items)
        .into_iter()
        .filter_map(|(sp, it)| Some((sp, it?)))
        .collect()
}

/// The species a line names, from `species`. Forms count: a form word on
/// the same row ("Floette", then "Eternal Flower") picks that form, and a
/// base name whose only form in `species` (Megas aside) is one form means
/// that form ("Floette" when only Floette-Eternal is in the game).
pub fn species_on_line(line: &Line, lines: &[Line], species: &[String]) -> Option<String> {
    use crate::names::similarity;
    let direct = species.iter().find(|s| similarity(&line.text, s) >= 0.9);
    let base = |s: &str| s.split('-').next().unwrap_or(s).to_string();
    let forms: Vec<&String> = species
        .iter()
        .filter(|s| s.contains('-') && !s.contains("-Mega") && !s.contains("-Gmax"))
        .filter(|s| similarity(&line.text, &base(s)) >= 0.9)
        .collect();
    // Words to the right on the same row, where the summary names the form.
    let row: Vec<String> = lines
        .iter()
        .filter(|l| l.x > line.x && l.y.abs_diff(line.y) < line.height.max(1))
        .flat_map(|l| {
            l.text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        })
        .collect();
    let by_word = forms.iter().find(|f| {
        f.split('-')
            .skip(1)
            .any(|w| row.iter().any(|r| r == &w.to_lowercase()))
    });
    by_word
        .copied()
        .or(direct)
        .or_else(|| (forms.len() == 1).then(|| forms[0]))
        .cloned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn form_names_come_from_the_row_or_the_only_form() {
        use super::{Line, species_on_line};
        let at = |x: u32, y: u32, text: &str| Line {
            x,
            y,
            width: 160,
            height: 50,
            text: text.into(),
        };
        let species: Vec<String> = [
            "Floette-Eternal",
            "Floette-Mega",
            "Rotom",
            "Rotom-Wash",
            "Rotom-Heat",
            "Latias",
        ]
        .map(String::from)
        .into();
        let floette = [at(870, 1049, "Floette"), at(1007, 1052, "Eternal Flower")];
        assert_eq!(
            species_on_line(&floette[0], &floette, &species).as_deref(),
            Some("Floette-Eternal")
        );
        // Without the form line: still the only form besides the Mega.
        assert_eq!(
            species_on_line(&floette[0], &floette[..1], &species).as_deref(),
            Some("Floette-Eternal")
        );
        let rotom = [at(870, 1049, "Rotom"), at(1040, 1050, "Wash Rotom")];
        assert_eq!(
            species_on_line(&rotom[0], &rotom, &species).as_deref(),
            Some("Rotom-Wash")
        );
        assert_eq!(
            species_on_line(&rotom[0], &rotom[..1], &species).as_deref(),
            Some("Rotom")
        );
        let latias = [at(870, 1049, "Latias")];
        assert_eq!(
            species_on_line(&latias[0], &latias, &species).as_deref(),
            Some("Latias")
        );
        let nothing = [at(870, 1049, "No.670")];
        assert_eq!(species_on_line(&nothing[0], &nothing, &species), None);
    }
    use super::*;

    fn line(x: u32, y: u32, w: u32, text: &str) -> Line {
        Line {
            x,
            y,
            width: w,
            height: 50,
            text: text.into(),
        }
    }

    /// Lines as read off the game's summary screen (positions from a real
    /// 2992x1224 frame).
    fn summary_screen() -> Vec<Line> {
        vec![
            line(722, 22, 255, "Additional Settings"),
            line(2160, 155, 99, "Moves"),
            line(493, 239, 236, "Permanently Recruited"),
            line(2442, 240, 37, "8"),
            line(2025, 241, 227, "Double Shock"),
            line(2428, 364, 62, "16"),
            line(2021, 365, 164, "Ice Punch"),
            line(817, 398, 93, "147"),
            line(535, 401, 55, "HP"),
            line(1095, 404, 26, "2"),
            line(486, 451, 151, "*Attack"),
            line(817, 454, 66, "167"),
            line(1085, 455, 46, "32"),
            line(2027, 493, 231, "Close Combat"),
            line(2442, 494, 37, "8"),
            line(482, 504, 176, "* Defense"),
            line(831, 507, 54, "90"),
            line(1096, 513, 26, "0"),
            line(487, 561, 158, "© Sp. Atk"),
            line(832, 564, 48, "81"),
            line(1096, 566, 23, "0"),
            line(484, 612, 166, "Sp. Def"),
            line(833, 615, 52, "80"),
            line(2431, 616, 59, "12"),
            line(2023, 617, 158, "Fake Out"),
            line(1096, 622, 23, "0"),
            line(487, 670, 149, "Speed"),
            line(771, 670, 114, "172"),
            line(1082, 672, 51, "32"),
            line(1063, 719, 76, "Jolly"),
            line(535, 725, 202, "Stat Alignment"),
            line(2161, 735, 98, "Ability"),
            line(2146, 815, 141, "Iron Fist"),
            line(1426, 982, 139, "Pawmot"),
            line(869, 1047, 139, "Pawmot"),
        ]
    }

    #[test]
    fn reads_the_summary_screen() {
        let s = read_summary(&summary_screen()).unwrap();
        assert_eq!(
            s.moves,
            ["Double Shock", "Ice Punch", "Close Combat", "Fake Out"]
        );
        assert_eq!(s.ability.as_deref(), Some("Iron Fist"));
        assert_eq!(s.nature.as_deref(), Some("Jolly"));
        assert_eq!(
            s.stats,
            [
                Some(147),
                Some(167),
                Some(90),
                Some(81),
                Some(80),
                Some(172)
            ]
        );
        assert_eq!(
            s.sps,
            [Some(2), Some(32), Some(0), Some(0), Some(0), Some(32)]
        );
    }

    #[test]
    fn reads_the_move_menu() {
        // Lines as read off the move menu (positions from a real frame).
        let lines = [
            line(2576, 388, 145, "Battle Info"),
            line(2745, 569, 82, "12"),
            line(2412, 591, 180, "Meteor Mash"),
            line(2778, 617, 73, "/12"),
            line(2387, 650, 246, "△ Not very effective"),
            line(2745, 717, 78, "16"),
            line(2412, 737, 135, "Ice Punch"),
            line(2780, 762, 71, "/16"),
            line(2410, 792, 122, "Effective"),
            line(2738, 861, 86, "20"),
            line(2408, 877, 106, "Agility"),
            line(2784, 909, 64, "/20"),
            line(2745, 1008, 79, "12"),
            line(2411, 1029, 156, "Earthquake"),
            line(2779, 1052, 74, "/12"),
            line(264, 1086, 160, "Metagross"),
            line(2383, 1087, 149, "O Effective"),
            line(2610, 1155, 77, "Back"),
        ];
        let s = read_summary(&lines).unwrap();
        assert_eq!(
            s.moves,
            ["Meteor Mash", "Ice Punch", "Agility", "Earthquake"]
        );
    }

    #[test]
    fn reads_the_in_battle_moves_tab() {
        let lines = [
            line(1250, 360, 200, "Double Shock"),
            line(1850, 362, 80, "7 /8"),
            line(1250, 500, 200, "Ice Punch"),
            line(1850, 498, 80, "15/16"),
            line(1250, 900, 200, "Ability"),
            line(1700, 902, 200, "Iron Fist"),
            line(1250, 1020, 200, "Held Item"),
            line(1700, 1018, 200, "Life Orb"),
        ];
        let s = read_summary(&lines).unwrap();
        assert_eq!(s.moves, ["Double Shock", "Ice Punch"]);
        assert_eq!(s.ability.as_deref(), Some("Iron Fist"));
        assert_eq!(s.item.as_deref(), Some("Life Orb"));
        assert!(read_summary(&[line(0, 0, 100, "Battle Info")]).is_none());
    }

    #[test]
    fn ignores_held_items_label_and_move_name_nature_substrings() {
        // Point 25: "Held Items" under "Moves" must never be read as a move.
        let held_items_screen = [
            line(2160, 155, 100, "Moves"),
            line(2025, 260, 180, "Held Items"),
            line(2161, 735, 98, "Ability"),
            line(2146, 815, 120, "Blaze"),
        ];
        assert!(read_summary(&held_items_screen).is_none());

        // "Calm Mind" and "Brave Bird" must not falsely set Calm / Brave nature,
        // and italic PP "8 /8" misread as "818" still picks up "Slack Off".
        let moves_only = [
            line(1314, 333, 92, "Scald"),
            line(1818, 330, 156, "16/16"),
            line(1236, 474, 55, "O"),
            line(1314, 470, 141, "Slack Off"),
            line(1849, 472, 104, "818"),
            line(1317, 606, 155, "Calm Mind"),
            line(1814, 602, 158, "20 /20"),
            line(1315, 741, 159, "Grass Knot"),
            line(1814, 736, 160, "20 /20"),
            line(1329, 870, 103, "Ability"),
            line(1672, 872, 211, "Regenerator"),
            line(1311, 992, 141, "Held Item"),
            line(1677, 988, 200, "Slowbronite"),
        ];
        let s = read_summary(&moves_only).unwrap();
        assert_eq!(s.moves, ["Scald", "Slack Off", "Calm Mind", "Grass Knot"]);
        assert_eq!(s.nature, None);
        assert_eq!(s.item.as_deref(), Some("Slowbronite"));
    }

    #[test]
    fn reads_team_list_held_items() {
        let species: Vec<String> = [
            "Slowbro",
            "Garchomp",
            "Incineroar",
            "Greninja",
            "Maushold",
            "Charizard",
        ]
        .map(String::from)
        .into();
        let items: Vec<String> = [
            "Slowbronite",
            "Choice Scarf",
            "Sitrus Berry",
            "Life Orb",
            "Wide Lens",
            "Charizardite Y",
        ]
        .map(String::from)
        .into();
        let lines = [
            line(560, 185, 160, "Slowbro"),
            line(615, 240, 200, "Slowbronite"),
            line(560, 325, 180, "Garchomp"),
            line(615, 380, 210, "Choice Scarf"),
            line(560, 465, 180, "Incineroar"),
            line(615, 520, 195, "Sitrus Berry"),
            line(560, 605, 170, "Greninja"),
            line(615, 660, 160, "Life Orb"),
            line(560, 745, 180, "Maushold"),
            line(615, 800, 175, "Wide Lens"),
            line(560, 885, 180, "Charizard"),
            line(615, 940, 220, "Charizardite Y"),
        ];
        let found = read_team_items(&lines, &species, &items);
        assert_eq!(
            found,
            [
                ("Slowbro".into(), "Slowbronite".into()),
                ("Garchomp".into(), "Choice Scarf".into()),
                ("Incineroar".into(), "Sitrus Berry".into()),
                ("Greninja".into(), "Life Orb".into()),
                ("Maushold".into(), "Wide Lens".into()),
                ("Charizard".into(), "Charizardite Y".into()),
            ]
        );
        // read_team_list keeps members even when they hold no item.
        let list = read_team_list(&lines, &species, &[]);
        assert_eq!(list.len(), 6);
        assert_eq!(list[0], ("Slowbro".into(), None));
    }

    #[test]
    fn strict_summary_skips_bare_move_menu_in_doubles() {
        let move_menu = [
            line(2576, 388, 145, "Battle Info"),
            line(2745, 569, 82, "12"),
            line(2412, 591, 180, "Earthquake"),
            line(2778, 617, 73, "/12"),
            line(264, 1086, 160, "Slowbro"),
            line(710, 1086, 160, "Garchomp"),
        ];
        assert!(read_summary_with(&move_menu, true).is_some());
        assert!(read_summary_with(&move_menu, false).is_none());
    }
}
