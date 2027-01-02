//! Money: checked i64 lamports. Overflow/underflow is a typed error,
//! never a wrap or a panic on feed-derived input.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum MoneyError {
    #[error("money arithmetic overflow")]
    Overflow,
    #[error("money arithmetic underflow")]
    Underflow,
}

/// Lamports, checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Money = Money(0);

    pub fn from_lamports(v: i64) -> Money {
        Money(v)
    }

    pub fn lamports(self) -> i64 {
        self.0
    }

    pub fn checked_add(self, other: Money) -> Result<Money, MoneyError> {
        self.0
            .checked_add(other.0)
            .map(Money)
            .ok_or(MoneyError::Overflow)
    }

    pub fn checked_sub(self, other: Money) -> Result<Money, MoneyError> {
        self.0
            .checked_sub(other.0)
            .map(Money)
            .ok_or(MoneyError::Underflow)
    }

    /// `self * numer / denom` with an i128 intermediate (exact floor for
    /// non-negative values, matching the Python integer arithmetic).
    pub fn fraction(self, numer: i64, denom: i64) -> Result<Money, MoneyError> {
        if denom == 0 {
            return Err(MoneyError::Overflow);
        }
        let v = self.0 as i128 * numer as i128 / denom as i128;
        i64::try_from(v)
            .map(Money)
            .map_err(|_| MoneyError::Overflow)
    }

    pub fn is_negative(self) -> bool {
        self.0 < 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_is_typed() {
        assert_eq!(
            Money(i64::MAX).checked_add(Money(1)),
            Err(MoneyError::Overflow)
        );
        assert_eq!(
            Money(i64::MIN).checked_sub(Money(1)),
            Err(MoneyError::Underflow)
        );
    }

    #[test]
    fn fraction_exact() {
        assert_eq!(Money(10_000).fraction(2, 100).unwrap(), Money(200));
        assert_eq!(Money(101).fraction(30, 100).unwrap(), Money(30));
    }
}
