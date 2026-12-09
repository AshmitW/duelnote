//! Stat formulas at level 50 with Stat Points (SP) instead of EVs and IVs.

/// Total SP one team member may have.
pub const SP_TOTAL: u16 = 66;
/// Most SP allowed in one stat.
pub const SP_MAX_PER_STAT: u16 = 32;

/// Effect of the nature on one stat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NatureEffect {
    Raised,
    Neutral,
    Lowered,
}

/// HP stat: base + SP + 75.
pub fn hp_stat(base: u16, sp: u16) -> u16 {
    base + sp + 75
}

/// Any stat other than HP: (base + SP + 20) times the nature multiplier, rounded down.
pub fn other_stat(base: u16, sp: u16, nature: NatureEffect) -> u16 {
    let raw = u32::from(base + sp + 20);
    let value = match nature {
        NatureEffect::Raised => raw * 11 / 10,
        NatureEffect::Neutral => raw,
        NatureEffect::Lowered => raw * 9 / 10,
    };
    value as u16
}

/// Checks a full SP spread (HP, Atk, Def, SpA, SpD, Spe) against the limits.
pub fn spread_is_valid(sps: [u16; 6]) -> bool {
    sps.iter().all(|&sp| sp <= SP_MAX_PER_STAT) && sps.iter().sum::<u16>() <= SP_TOTAL
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hp_formula() {
        assert_eq!(hp_stat(108, 32), 215);
        assert_eq!(hp_stat(80, 0), 155);
    }

    #[test]
    fn other_stat_formula() {
        assert_eq!(other_stat(102, 32, NatureEffect::Raised), 169);
        assert_eq!(other_stat(102, 32, NatureEffect::Neutral), 154);
        assert_eq!(other_stat(102, 32, NatureEffect::Lowered), 138);
    }

    #[test]
    fn spread_limits() {
        assert!(spread_is_valid([2, 32, 0, 0, 0, 32]));
        assert!(!spread_is_valid([33, 0, 0, 0, 0, 0]));
        assert!(!spread_is_valid([32, 32, 32, 0, 0, 0]));
    }
}
