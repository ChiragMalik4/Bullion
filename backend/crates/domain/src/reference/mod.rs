//! Reference data as an `InstrumentProvider` supplies it, before Bullion assigns IDs.

mod catalogue;
mod isin;

pub use catalogue::{
    CatalogueData, CompanyRecord, IndexRecord, InstrumentCatalogue, ListingRecord, SecurityRecord,
};
pub use isin::Isin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exchange {
    Nse,
    Bse,
}

/// The set is Proposed (OQ-003, OQ-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InstrumentType {
    /// A share listed on an exchange.
    Equity,
    /// Shown, never traded.
    Index,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecurityType {
    EquityShare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListingStatus {
    Active,
    Suspended,
    Delisted,
}
