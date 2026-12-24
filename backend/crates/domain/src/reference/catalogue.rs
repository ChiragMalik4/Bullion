use std::collections::HashSet;
use std::hash::Hash;

use super::{Exchange, Isin, ListingStatus, SecurityType};
use crate::{
    CompanyKey, DisplayName, DomainError, Price, Provenance, ProviderKey, Quantity, Symbol,
};

/// A business.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompanyRecord {
    pub key: CompanyKey,
    pub legal_name: DisplayName,
    pub display_name: DisplayName,
    pub sector: Option<DisplayName>,
    pub industry: Option<DisplayName>,
}

/// One share class of a company.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityRecord {
    pub isin: Isin,
    pub company: CompanyKey,
    pub display_name: DisplayName,
    pub security_type: SecurityType,
}

/// A security on one exchange.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingRecord {
    pub isin: Isin,
    pub exchange: Exchange,
    pub symbol: Symbol,
    /// The exchange's own number, such as a BSE scrip code.
    pub exchange_security_code: Option<Symbol>,
    pub series: Option<Symbol>,
    pub display_name: DisplayName,
    pub tick_size: Price,
    /// At least one share.
    pub lot_size: Quantity,
    pub status: ListingStatus,
    pub provider_key: ProviderKey,
}

/// A simulated index. Its constituents are added when OQ-090 is settled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexRecord {
    pub symbol: Symbol,
    pub display_name: DisplayName,
    pub provider_key: ProviderKey,
}

/// The parts of an [`InstrumentCatalogue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueData {
    pub companies: Vec<CompanyRecord>,
    pub securities: Vec<SecurityRecord>,
    pub listings: Vec<ListingRecord>,
    pub indices: Vec<IndexRecord>,
    pub provenance: Provenance,
}

/// Everything an instrument provider knows, free of duplicates and broken references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentCatalogue(CatalogueData);

impl InstrumentCatalogue {
    pub fn new(data: CatalogueData) -> Result<Self, DomainError> {
        let companies = unique("company", data.companies.iter().map(|c| &c.key))?;
        let securities = unique("security", data.securities.iter().map(|s| &s.isin))?;
        unique(
            "listing",
            data.listings.iter().map(|l| (&l.isin, l.exchange)),
        )?;
        unique(
            "symbol",
            data.listings.iter().map(|l| (l.exchange, &l.symbol)),
        )?;
        unique("index", data.indices.iter().map(|i| &i.symbol))?;
        let listing_keys = data.listings.iter().map(|l| &l.provider_key);
        let index_keys = data.indices.iter().map(|i| &i.provider_key);
        unique("provider key", listing_keys.chain(index_keys))?;

        if data
            .securities
            .iter()
            .any(|s| !companies.contains(&s.company))
        {
            return Err(DomainError::UnknownRecord { kind: "company" });
        }
        if data.listings.iter().any(|l| !securities.contains(&l.isin)) {
            return Err(DomainError::UnknownRecord { kind: "security" });
        }
        if data.listings.iter().any(|l| l.lot_size.is_zero()) {
            return Err(DomainError::ZeroLotSize);
        }
        Ok(Self(data))
    }

    pub const fn data(&self) -> &CatalogueData {
        &self.0
    }

    pub fn into_data(self) -> CatalogueData {
        self.0
    }
}

fn unique<T: Eq + Hash>(
    kind: &'static str,
    keys: impl Iterator<Item = T>,
) -> Result<HashSet<T>, DomainError> {
    let mut seen = HashSet::new();
    for key in keys {
        if !seen.insert(key) {
            return Err(DomainError::DuplicateRecord { kind });
        }
    }
    Ok(seen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::market::test_support::{origin, price, quantity};
    use crate::{Freshness, SourceType};

    // Invented companies and identifiers.
    const FIRST: &str = "INE000A01010";
    const SECOND: &str = "INE000B01010";

    fn company(key: &str) -> CompanyRecord {
        CompanyRecord {
            key: CompanyKey::new(key).unwrap(),
            legal_name: DisplayName::new("Example Industries Limited").unwrap(),
            display_name: DisplayName::new("Example Industries").unwrap(),
            sector: None,
            industry: None,
        }
    }

    fn security(isin: &str, company: &str) -> SecurityRecord {
        SecurityRecord {
            isin: Isin::new(isin).unwrap(),
            company: CompanyKey::new(company).unwrap(),
            display_name: DisplayName::new("Example Industries").unwrap(),
            security_type: SecurityType::EquityShare,
        }
    }

    fn listing(isin: &str, exchange: Exchange, symbol: &str, key: &str) -> ListingRecord {
        ListingRecord {
            isin: Isin::new(isin).unwrap(),
            exchange,
            symbol: Symbol::new(symbol).unwrap(),
            exchange_security_code: None,
            series: None,
            display_name: DisplayName::new("Example Industries").unwrap(),
            tick_size: price(5),
            lot_size: quantity(1),
            status: ListingStatus::Active,
            provider_key: ProviderKey::new(key).unwrap(),
        }
    }

    fn index(symbol: &str, key: &str) -> IndexRecord {
        IndexRecord {
            symbol: Symbol::new(symbol).unwrap(),
            display_name: DisplayName::new("Example Index").unwrap(),
            provider_key: ProviderKey::new(key).unwrap(),
        }
    }

    fn valid() -> CatalogueData {
        let provenance =
            Provenance::new(origin(SourceType::RealReference), Freshness::NotApplicable);
        CatalogueData {
            companies: vec![company("a"), company("b")],
            securities: vec![security(FIRST, "a"), security(SECOND, "b")],
            listings: vec![
                listing(FIRST, Exchange::Nse, "AAA", "1"),
                // The same symbol may exist on both exchanges.
                listing(FIRST, Exchange::Bse, "AAA", "2"),
                listing(SECOND, Exchange::Bse, "BBB", "3"),
            ],
            indices: vec![index("IDX", "4")],
            provenance: provenance.unwrap(),
        }
    }

    fn check(change: impl FnOnce(&mut CatalogueData)) -> Result<(), DomainError> {
        let mut data = valid();
        change(&mut data);
        InstrumentCatalogue::new(data).map(|_| ())
    }

    #[test]
    fn accepts_a_consistent_catalogue() {
        assert_eq!(check(|_| ()), Ok(()));
    }

    #[test]
    fn refuses_duplicates() {
        let duplicate = |kind| Err(DomainError::DuplicateRecord { kind });
        assert_eq!(
            check(|d| d.companies.push(company("a"))),
            duplicate("company")
        );
        assert_eq!(
            check(|d| d.securities.push(security(FIRST, "b"))),
            duplicate("security")
        );
        assert_eq!(
            check(|d| d.listings.push(listing(FIRST, Exchange::Nse, "NEW", "9"))),
            duplicate("listing")
        );
        assert_eq!(
            check(|d| d.listings.push(listing(SECOND, Exchange::Nse, "AAA", "9"))),
            duplicate("symbol")
        );
        assert_eq!(
            check(|d| d.indices.push(index("IDX", "9"))),
            duplicate("index")
        );
        assert_eq!(
            check(|d| d.indices.push(index("NEW", "1"))),
            duplicate("provider key")
        );
    }

    #[test]
    fn refuses_broken_references_and_empty_lots() {
        let unknown = |kind| Err(DomainError::UnknownRecord { kind });
        assert_eq!(check(|d| d.companies.truncate(1)), unknown("company"));
        assert_eq!(check(|d| d.securities.truncate(1)), unknown("security"));
        assert_eq!(
            check(|d| d.listings[0].lot_size = Quantity::ZERO),
            Err(DomainError::ZeroLotSize)
        );
    }
}
