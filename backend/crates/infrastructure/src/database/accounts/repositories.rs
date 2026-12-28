use application::ports::{
    AccountReader, LedgerRepository, NewAccount, PortfolioRepository, RepositoryError,
};
use async_trait::async_trait;
use domain::{
    AccountId, Balances, DomainError, Holding, LedgerEntry, LedgerEntryKind, Money, Portfolio,
    PortfolioData, PortfolioId, PortfolioStatus, SecurityId,
};
use sqlx::PgConnection;
use time::OffsetDateTime;
use uuid::Uuid;

use super::error::Failure;
use super::transaction::AccountTransaction;

const ACTIVE: &str = "ACTIVE";
const ARCHIVED: &str = "ARCHIVED";
const INITIAL_CREDIT: &str = "INITIAL_CREDIT";

/// The kind is part of the statement, so no caller can choose another one.
pub(super) async fn insert_account(
    connection: &mut PgConnection,
    account: NewAccount,
) -> Result<(), Failure> {
    sqlx::query!(
        "INSERT INTO accounts (id, user_id, account_kind, created_at) VALUES ($1, $2, 'PAPER', $3)",
        account.id.as_uuid(),
        account.user_id.as_uuid(),
        account.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn read_balances(
    connection: &mut PgConnection,
    account_id: AccountId,
    portfolio_id: PortfolioId,
) -> Result<Option<Balances>, sqlx::Error> {
    let row = sqlx::query!(
        "SELECT cash_balance_paise, realized_pnl_gross_paise, realized_pnl_net_paise,
                charges_total_paise
         FROM portfolios WHERE id = $1 AND account_id = $2",
        portfolio_id.as_uuid(),
        account_id.as_uuid()
    )
    .fetch_optional(connection)
    .await?;
    Ok(row.map(|row| Balances {
        cash: Money::from_paise(row.cash_balance_paise),
        realized_pnl_gross: Money::from_paise(row.realized_pnl_gross_paise),
        realized_pnl_net: Money::from_paise(row.realized_pnl_net_paise),
        charges_total: Money::from_paise(row.charges_total_paise),
    }))
}

struct PortfolioRow {
    id: Uuid,
    account_id: Uuid,
    status: String,
    initial_capital_paise: i64,
    cash_balance_paise: i64,
    realized_pnl_gross_paise: i64,
    realized_pnl_net_paise: i64,
    charges_total_paise: i64,
    version: i64,
    created_at: OffsetDateTime,
    archived_at: Option<OffsetDateTime>,
}

impl TryFrom<PortfolioRow> for Portfolio {
    type Error = DomainError;

    fn try_from(row: PortfolioRow) -> Result<Self, DomainError> {
        let status = match (&*row.status, row.archived_at) {
            (ACTIVE, None) => PortfolioStatus::Active,
            (ARCHIVED, Some(at)) => PortfolioStatus::Archived { at },
            _ => {
                let kind = "portfolio status";
                return Err(DomainError::InvalidText { kind });
            }
        };
        Self::new(PortfolioData {
            id: PortfolioId::from_uuid(row.id),
            account_id: AccountId::from_uuid(row.account_id),
            status,
            initial_capital: Money::from_paise(row.initial_capital_paise),
            balances: Balances {
                cash: Money::from_paise(row.cash_balance_paise),
                realized_pnl_gross: Money::from_paise(row.realized_pnl_gross_paise),
                realized_pnl_net: Money::from_paise(row.realized_pnl_net_paise),
                charges_total: Money::from_paise(row.charges_total_paise),
            },
            version: u64::try_from(row.version).map_err(|_| DomainError::Overflow)?,
            created_at: row.created_at,
        })
    }
}

fn stored_status(status: PortfolioStatus) -> (&'static str, Option<OffsetDateTime>) {
    match status {
        PortfolioStatus::Active => (ACTIVE, None),
        PortfolioStatus::Archived { at } => (ARCHIVED, Some(at)),
    }
}

fn stored_version(version: u64) -> Result<i64, DomainError> {
    i64::try_from(version).map_err(|_| DomainError::Overflow)
}

/// What a portfolio is to the account of the transaction.
enum Standing {
    Active {
        version: i64,
    },
    Archived,
    /// Another account has it. Only an error for the program: users learn that it does not
    /// exist.
    Foreign,
    Unknown,
}

/// The only statement that looks beyond the account of the transaction.
async fn standing(
    connection: &mut PgConnection,
    account_id: AccountId,
    id: PortfolioId,
) -> Result<Standing, Failure> {
    let row = sqlx::query!(
        "SELECT account_id, status, version FROM portfolios WHERE id = $1",
        id.as_uuid()
    )
    .fetch_optional(connection)
    .await?;
    Ok(match row {
        None => Standing::Unknown,
        Some(row) if row.account_id != account_id.as_uuid() => Standing::Foreign,
        Some(row) if row.status == ACTIVE => Standing::Active {
            version: row.version,
        },
        Some(_) => Standing::Archived,
    })
}

async fn insert_portfolio(
    connection: &mut PgConnection,
    portfolio: &Portfolio,
) -> Result<(), Failure> {
    let new = portfolio.data();
    let (status, archived_at) = stored_status(new.status);
    sqlx::query!(
        "INSERT INTO portfolios (id, account_id, status, initial_capital_paise,
             cash_balance_paise, realized_pnl_gross_paise, realized_pnl_net_paise,
             charges_total_paise, version, created_at, archived_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        new.id.as_uuid(),
        new.account_id.as_uuid(),
        status,
        new.initial_capital.paise(),
        new.balances.cash.paise(),
        new.balances.realized_pnl_gross.paise(),
        new.balances.realized_pnl_net.paise(),
        new.balances.charges_total.paise(),
        stored_version(new.version)?,
        new.created_at,
        archived_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

async fn save_portfolio(
    connection: &mut PgConnection,
    portfolio: &Portfolio,
    expected_version: u64,
) -> Result<(), Failure> {
    let new = portfolio.data();
    let (status, archived_at) = stored_status(new.status);
    let expected_version = stored_version(expected_version)?;
    let saved = sqlx::query!(
        "UPDATE portfolios SET status = $4, cash_balance_paise = $5,
             realized_pnl_gross_paise = $6, realized_pnl_net_paise = $7,
             charges_total_paise = $8, version = $9, archived_at = $10
         WHERE id = $1 AND account_id = $2 AND version = $3 AND status = 'ACTIVE'
             AND initial_capital_paise = $11 AND created_at = $12",
        new.id.as_uuid(),
        new.account_id.as_uuid(),
        expected_version,
        status,
        new.balances.cash.paise(),
        new.balances.realized_pnl_gross.paise(),
        new.balances.realized_pnl_net.paise(),
        new.balances.charges_total.paise(),
        stored_version(new.version)?,
        archived_at,
        new.initial_capital.paise(),
        new.created_at
    )
    .execute(&mut *connection)
    .await?;
    if saved.rows_affected() == 1 {
        return Ok(());
    }
    let reason = match standing(connection, new.account_id, new.id).await? {
        Standing::Foreign => RepositoryError::WrongAccount,
        Standing::Unknown => RepositoryError::NotFound,
        Standing::Archived => RepositoryError::NotWritable,
        Standing::Active { version } if version != expected_version => {
            RepositoryError::VersionConflict
        }
        // The capital or the time of creation is different.
        Standing::Active { .. } => RepositoryError::NotWritable,
    };
    Err(reason.into())
}

async fn append_entry(
    connection: &mut PgConnection,
    account_id: AccountId,
    entry: &LedgerEntry,
) -> Result<(), Failure> {
    let new = entry.data();
    match standing(connection, account_id, new.portfolio_id).await? {
        Standing::Active { .. } => {}
        Standing::Archived => return Err(RepositoryError::NotWritable.into()),
        Standing::Foreign => return Err(RepositoryError::WrongAccount.into()),
        Standing::Unknown => return Err(RepositoryError::MissingReference.into()),
    }
    let entry_type = match new.kind {
        LedgerEntryKind::InitialCredit => INITIAL_CREDIT,
        // No trade is stored before Phase 7, so the entry refers to an unknown one.
        LedgerEntryKind::BuyDebit { .. }
        | LedgerEntryKind::SellCredit { .. }
        | LedgerEntryKind::ChargesDebit { .. } => {
            return Err(RepositoryError::MissingReference.into());
        }
    };
    sqlx::query!(
        "INSERT INTO cash_ledger_entries (id, portfolio_id, entry_type, amount_paise,
             balance_after_paise, created_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
        new.id.as_uuid(),
        new.portfolio_id.as_uuid(),
        entry_type,
        new.amount.paise(),
        new.balance_after.paise(),
        new.created_at
    )
    .execute(connection)
    .await?;
    Ok(())
}

#[async_trait]
impl PortfolioRepository for AccountTransaction {
    async fn insert(&mut self, portfolio: &Portfolio) -> Result<(), RepositoryError> {
        if portfolio.data().account_id != self.account_id {
            return self.session.refuse(RepositoryError::WrongAccount);
        }
        let insert = async |c: &mut _| insert_portfolio(c, portfolio).await;
        self.session.run("insert a portfolio", insert).await
    }

    async fn save(
        &mut self,
        portfolio: &Portfolio,
        expected_version: u64,
    ) -> Result<(), RepositoryError> {
        if portfolio.data().account_id != self.account_id {
            return self.session.refuse(RepositoryError::WrongAccount);
        }
        let save = async |c: &mut _| save_portfolio(c, portfolio, expected_version).await;
        self.session.run("save a portfolio", save).await
    }
}

#[async_trait]
impl LedgerRepository for AccountTransaction {
    async fn append(&mut self, entries: &[LedgerEntry]) -> Result<(), RepositoryError> {
        let account_id = self.account_id;
        let append = async |c: &mut PgConnection| {
            for entry in entries {
                append_entry(c, account_id, entry).await?;
            }
            Ok(())
        };
        self.session.run("append ledger entries", append).await
    }

    async fn balance(&mut self, portfolio_id: PortfolioId) -> Result<Money, RepositoryError> {
        let (id, account_id) = (portfolio_id.as_uuid(), self.account_id.as_uuid());
        let sum = async |c: &mut PgConnection| {
            // A sum of bigint is a numeric in PostgreSQL. The cast fails if it does not fit.
            let sum = sqlx::query_scalar!(
                r#"SELECT coalesce(sum(e.amount_paise), 0)::bigint AS "sum!"
                   FROM portfolios p LEFT JOIN cash_ledger_entries e ON e.portfolio_id = p.id
                   WHERE p.id = $1 AND p.account_id = $2 GROUP BY p.id"#,
                id,
                account_id
            )
            .fetch_optional(c)
            .await?;
            Ok(sum.ok_or(RepositoryError::NotFound)?)
        };
        let sum = self.session.run("add up the ledger", sum).await?;
        Ok(Money::from_paise(sum))
    }
}

#[async_trait]
impl AccountReader for AccountTransaction {
    async fn find_portfolio(
        &mut self,
        id: PortfolioId,
    ) -> Result<Option<Portfolio>, RepositoryError> {
        let (id, account_id) = (id.as_uuid(), self.account_id.as_uuid());
        let find = async |c: &mut PgConnection| {
            let row = sqlx::query_as!(
                PortfolioRow,
                "SELECT * FROM portfolios WHERE id = $1 AND account_id = $2",
                id,
                account_id
            )
            .fetch_optional(c)
            .await?;
            Ok(row.map(Portfolio::try_from).transpose()?)
        };
        self.session.run("find a portfolio", find).await
    }

    async fn active_portfolio(&mut self) -> Result<Option<Portfolio>, RepositoryError> {
        let account_id = self.account_id.as_uuid();
        let find = async |c: &mut PgConnection| {
            let row = sqlx::query_as!(
                PortfolioRow,
                "SELECT * FROM portfolios WHERE account_id = $1 AND status = 'ACTIVE'",
                account_id
            )
            .fetch_optional(c)
            .await?;
            Ok(row.map(Portfolio::try_from).transpose()?)
        };
        self.session.run("find the active portfolio", find).await
    }

    async fn find_holding(
        &mut self,
        _: PortfolioId,
        _: SecurityId,
    ) -> Result<Option<Holding>, RepositoryError> {
        self.unsupported()
    }

    async fn open_holdings(&mut self, _: PortfolioId) -> Result<Vec<Holding>, RepositoryError> {
        self.unsupported()
    }
}
