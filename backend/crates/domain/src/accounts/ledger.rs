use time::OffsetDateTime;

use super::ensure_not_negative;
use crate::{DomainError, LedgerEntryId, Money, PortfolioId, TradeId};

/// Why cash moved. Entries caused by a trade always name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedgerEntryKind {
    InitialCredit,
    BuyDebit { trade_id: TradeId },
    SellCredit { trade_id: TradeId },
    ChargesDebit { trade_id: TradeId },
}

impl LedgerEntryKind {
    const fn is_credit(self) -> bool {
        match self {
            Self::InitialCredit | Self::SellCredit { .. } => true,
            Self::BuyDebit { .. } | Self::ChargesDebit { .. } => false,
        }
    }
}

/// The parts of a [`LedgerEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntryData {
    pub id: LedgerEntryId,
    pub portfolio_id: PortfolioId,
    pub kind: LedgerEntryKind,
    /// Above zero for a credit, below zero for a debit.
    pub amount: Money,
    /// The cash of the portfolio after this entry.
    pub balance_after: Money,
    pub created_at: OffsetDateTime,
}

/// One movement of virtual cash. Never changed after it is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerEntry(LedgerEntryData);

impl LedgerEntry {
    /// Fails if the sign does not fit the kind, or if cash would be negative.
    pub fn new(data: LedgerEntryData) -> Result<Self, DomainError> {
        let fits = if data.kind.is_credit() {
            data.amount > Money::ZERO
        } else {
            data.amount < Money::ZERO
        };
        if !fits {
            return Err(DomainError::InvalidLedgerAmount {
                paise: data.amount.paise(),
            });
        }
        ensure_not_negative(data.balance_after)?;
        Ok(Self(data))
    }

    pub const fn data(&self) -> &LedgerEntryData {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn entry(kind: LedgerEntryKind, amount: i64, after: i64) -> Result<LedgerEntry, DomainError> {
        LedgerEntry::new(LedgerEntryData {
            id: LedgerEntryId::from_uuid(Uuid::nil()),
            portfolio_id: PortfolioId::from_uuid(Uuid::nil()),
            kind,
            amount: Money::from_paise(amount),
            balance_after: Money::from_paise(after),
            created_at: OffsetDateTime::UNIX_EPOCH,
        })
    }

    #[test]
    fn the_sign_follows_the_kind() {
        let trade_id = TradeId::from_uuid(Uuid::nil());
        for (kind, right) in [
            (LedgerEntryKind::InitialCredit, 1),
            (LedgerEntryKind::SellCredit { trade_id }, 1),
            (LedgerEntryKind::BuyDebit { trade_id }, -1),
            (LedgerEntryKind::ChargesDebit { trade_id }, -1),
        ] {
            assert!(entry(kind, right, 0).is_ok(), "{kind:?}");
            for paise in [-right, 0] {
                assert_eq!(
                    entry(kind, paise, 0),
                    Err(DomainError::InvalidLedgerAmount { paise }),
                    "{kind:?}"
                );
            }
        }
    }

    #[test]
    fn cash_never_becomes_negative() {
        assert_eq!(
            entry(LedgerEntryKind::InitialCredit, 1, -1),
            Err(DomainError::NegativeAmount { paise: -1 })
        );
    }
}
