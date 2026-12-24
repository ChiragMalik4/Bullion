//! Records of executed orders. Charges and profit are recorded here, not calculated:
//! the calculations arrive with the trading engine.

mod charges;
mod fill;
mod trade;

pub use charges::{ChargeBasis, ChargeBreakdown, ChargeComponent, ChargeLine};
pub use fill::Fill;
pub use trade::{SaleResult, Trade, TradeData};
