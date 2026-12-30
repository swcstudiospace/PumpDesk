//! PumpDesk 2.0 core. Money is integer lamports and every operation is checked
//! (ADR-0002, P2-CORE-01). Curve, fee and risk maths arrive in phase 3.

#![deny(clippy::float_arithmetic)]

/// An amount of SOL in lamports.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Lamports(pub u64);

impl Lamports {
    /// Adds, returning `None` on overflow.
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        self.0.checked_add(other.0).map(Self)
    }

    /// Subtracts, returning `None` when `other` is the larger amount.
    #[must_use]
    pub fn checked_sub(self, other: Self) -> Option<Self> {
        self.0.checked_sub(other.0).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::Lamports;

    #[test]
    fn overflow_and_underflow_are_refused() {
        assert_eq!(Lamports(u64::MAX).checked_add(Lamports(1)), None);
        assert_eq!(Lamports(1).checked_sub(Lamports(2)), None);
    }

    #[test]
    fn in_range_arithmetic_is_exact() {
        assert_eq!(Lamports(2).checked_add(Lamports(3)), Some(Lamports(5)));
        assert_eq!(Lamports(5).checked_sub(Lamports(3)), Some(Lamports(2)));
    }
}
