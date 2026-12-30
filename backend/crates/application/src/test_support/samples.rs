//! Valid records to test with. Companies, symbols and prices are invented.

use domain::{
    AccountId, AuditEntryId, Balances, Candle, CandleSeries, Candles, CatalogueData, ChargeBasis,
    ChargeBreakdown, ChargeComponent, ChargeLine, ChargeScheduleVersion, ClientOrderId,
    ClosingQuote, CodeHash, CompanyKey, CompanyRecord, DepthBook, DepthLevel, DepthUpdate,
    DeviceLabel, DisplayName, EmailAddress, EmailCodeId, Exchange, FIRST_WATCHLIST_NAME, Fill,
    Freshness, Holding, HoldingData, IndexRecord, InstrumentCatalogue, InstrumentId, Interval,
    Isin, LedgerEntry, LedgerEntryData, LedgerEntryId, LedgerEntryKind, ListingRecord,
    ListingStatus, MarketSession, Money, NOTICE_VERSION, NewOrder, Order, OrderEvent, OrderEventId,
    OrderId, OrderType, Origin, PasswordHash, Portfolio, PortfolioData, PortfolioId,
    PortfolioStatus, Price, ProductType, Provenance, ProviderCode, ProviderKey, Quantity, Quote,
    QuotePrices, QuoteUpdate, QuotedPrice, RefreshTokenHash, RefreshTokenId, RejectionCode,
    SaleResult, SecurityId, SecurityRecord, SecurityType, SessionId, Side, SourceType, Symbol,
    Trade, TradeData, TradeId, UserId, UserName, WatchlistId, WrongCodeId,
};
use rust_decimal::Decimal;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::fakes::SequentialIds;
use crate::ports::{
    CodeRecord, IdGenerator as _, NewAccount, NewCode, NewSession, NewUser, NewWatchlist,
    OrderDetails, RegistrationRecord, RequestHash, SessionRecord, WrongCode,
};

/// Best ask of every sample quote, in paise.
pub const ASK: i64 = 10_000;
/// Best bid of every sample quote, in paise.
pub const BID: i64 = 9_995;
/// Total charges of every sample trade, in paise.
pub const CHARGES: i64 = 150;

/// The password hash of a user that `prepare_user` stores.
pub const PREPARED_HASH: &str = "$argon2id$none";

/// A whole number of seconds after a fixed start.
pub fn at(seconds: i64) -> OffsetDateTime {
    OffsetDateTime::UNIX_EPOCH + Duration::days(20_000) + Duration::seconds(seconds)
}

pub fn price(paise: i64) -> Price {
    Price::from_paise(paise).unwrap()
}

pub fn quantity(shares: i64) -> Quantity {
    Quantity::new(shares).unwrap()
}

pub fn origin(source_type: SourceType, as_of: OffsetDateTime) -> Origin {
    let provider = ProviderCode::new("sample").unwrap();
    Origin::new(source_type, provider, 0, as_of).unwrap()
}

pub fn quote_update(instrument_id: InstrumentId, as_of: OffsetDateTime) -> QuoteUpdate {
    let origin = origin(SourceType::SimulatedLive, as_of);
    QuoteUpdate::new(instrument_id, prices(0), origin).unwrap()
}

/// Every price is higher by `shift` paise than in the other sample quotes.
fn prices(shift: i64) -> QuotePrices {
    let level = |paise| {
        Some(QuotedPrice {
            price: price(paise + shift),
            quantity: quantity(500),
        })
    };
    QuotePrices {
        ltp: price(9_998 + shift),
        open: price(9_900 + shift),
        high: price(10_100 + shift),
        low: price(9_800 + shift),
        prev_close: price(9_850 + shift),
        volume: quantity(10_000),
        last_trade_quantity: quantity(5),
        best_bid: level(BID),
        best_ask: level(ASK),
    }
}

pub fn quote(instrument_id: InstrumentId) -> Quote {
    let update = quote_update(instrument_id, at(0));
    update.into_quote(1, Freshness::Fresh).unwrap()
}

/// A quote with other prices, and with a best bid or ask only if asked for.
pub fn quote_with(instrument_id: InstrumentId, shift: i64, bid: bool, ask: bool) -> Quote {
    let all = prices(shift);
    let prices = QuotePrices {
        best_bid: all.best_bid.filter(|_| bid),
        best_ask: all.best_ask.filter(|_| ask),
        ..all
    };
    let origin = origin(SourceType::SimulatedLive, at(0));
    let update = QuoteUpdate::new(instrument_id, prices, origin).unwrap();
    update.into_quote(1, Freshness::Fresh).unwrap()
}

pub fn depth_update(instrument_id: InstrumentId, as_of: OffsetDateTime) -> DepthUpdate {
    let level = |paise| DepthLevel {
        price: price(paise),
        quantity: quantity(100),
        orders: 2,
    };
    let book = DepthBook::new(vec![level(BID)], vec![level(ASK)]).unwrap();
    DepthUpdate::new(
        instrument_id,
        book,
        origin(SourceType::SimulatedLive, as_of),
    )
    .unwrap()
}

/// `count` one-minute price candles, starting at `at(0)`.
pub fn minute_candles(instrument_id: InstrumentId, count: i64) -> CandleSeries {
    let candle = |minute| Candle {
        bucket_start: at(minute * 60),
        open: price(10_000 + minute),
        high: price(10_010 + minute),
        low: price(9_990 + minute),
        close: price(10_005 + minute),
        volume: quantity(100),
        is_complete: true,
    };
    let origin = origin(SourceType::SyntheticHistorical, at(count * 60));
    CandleSeries::new(
        instrument_id,
        Interval::OneMinute,
        Candles::Price((0..count).map(candle).collect()),
        Provenance::new(origin, Freshness::NotApplicable).unwrap(),
    )
    .unwrap()
}

/// Two companies, three listings and one index.
pub fn catalogue() -> InstrumentCatalogue {
    let name = |text: &str| DisplayName::new(text).unwrap();
    let company = |key: &str, display: &str| CompanyRecord {
        key: CompanyKey::new(key).unwrap(),
        legal_name: name(&format!("{display} Limited")),
        display_name: name(display),
        sector: None,
        industry: None,
    };
    let security = |isin: &str, key: &str, display: &str| SecurityRecord {
        isin: Isin::new(isin).unwrap(),
        company: CompanyKey::new(key).unwrap(),
        display_name: name(display),
        security_type: SecurityType::EquityShare,
    };
    let listing = |isin: &str, exchange, symbol: &str, key: &str| ListingRecord {
        isin: Isin::new(isin).unwrap(),
        exchange,
        symbol: Symbol::new(symbol).unwrap(),
        exchange_security_code: None,
        series: None,
        display_name: name(symbol),
        tick_size: price(5),
        lot_size: quantity(1),
        status: ListingStatus::Active,
        provider_key: ProviderKey::new(key).unwrap(),
    };
    let origin = origin(SourceType::RealReference, at(0));
    InstrumentCatalogue::new(CatalogueData {
        companies: vec![company("a", "Example Mills"), company("b", "Example Foods")],
        securities: vec![
            security("INE000A01010", "a", "Example Mills"),
            security("INE000B01010", "b", "Example Foods"),
        ],
        listings: vec![
            listing("INE000A01010", Exchange::Nse, "EXMILLS", "1"),
            listing("INE000A01010", Exchange::Bse, "EXMILLS", "2"),
            listing("INE000B01010", Exchange::Bse, "EXFOODS", "3"),
        ],
        indices: vec![IndexRecord {
            symbol: Symbol::new("EXINDEX").unwrap(),
            display_name: name("Example Index"),
            provider_key: ProviderKey::new("4").unwrap(),
        }],
        provenance: Provenance::new(origin, Freshness::NotApplicable).unwrap(),
    })
    .unwrap()
}

/// Someone with an account, a portfolio and a listing to trade.
#[derive(Debug, Clone)]
pub struct Trader {
    pub account: NewAccount,
    pub portfolio: Portfolio,
    pub instrument_id: InstrumentId,
    pub security_id: SecurityId,
}

/// Every record that one purchase stores.
#[derive(Debug, Clone)]
pub struct Purchase {
    pub received: Order,
    pub received_event: OrderEvent,
    pub details: OrderDetails,
    pub trade: Trade,
    pub entries: Vec<LedgerEntry>,
    pub holding: Holding,
    pub portfolio_before: Portfolio,
    pub portfolio: Portfolio,
    pub filled: Order,
    pub filled_event: OrderEvent,
}

/// Makes records whose IDs are unique within one test.
#[derive(Debug)]
pub struct Samples {
    ids: SequentialIds,
}

impl Default for Samples {
    fn default() -> Self {
        Self {
            ids: SequentialIds::new(1),
        }
    }
}

impl Samples {
    pub fn id<T>(&self, wrap: impl FnOnce(Uuid) -> T) -> T {
        wrap(self.ids.new_id())
    }

    pub fn account(&self) -> NewAccount {
        NewAccount {
            id: self.id(AccountId::from_uuid),
            user_id: self.id(UserId::from_uuid),
            created_at: at(0),
        }
    }

    /// A user that nobody has stored. The address is not checked for being unused.
    pub fn new_user(&self, email: &str) -> NewUser {
        NewUser {
            id: self.id(UserId::from_uuid),
            email: EmailAddress::parse(email).unwrap(),
            password_hash: PasswordHash::from_stored("$argon2id$sample".to_owned()),
            name: Some(UserName::parse("Asha Rao").unwrap()),
            adult_declared_at: at(0),
            notice_version: NOTICE_VERSION,
            notice_accepted_at: at(0),
            created_at: at(0),
        }
    }

    pub fn watchlist(&self) -> NewWatchlist {
        NewWatchlist {
            id: self.id(WatchlistId::from_uuid),
            name: FIRST_WATCHLIST_NAME,
            created_at: at(0),
        }
    }

    /// The hash is made from the ID, so no two are equal.
    pub fn session(&self) -> NewSession {
        let refresh_token_id = self.id(RefreshTokenId::from_uuid);
        let mut hash = [0; 32];
        hash[..16].copy_from_slice(refresh_token_id.as_uuid().as_bytes());
        NewSession {
            id: self.id(SessionId::from_uuid),
            device_label: Some(DeviceLabel::parse("Pixel 9").unwrap()),
            created_at: at(0),
            expires_at: at(60),
            refresh_token_id,
            refresh_token_hash: RefreshTokenHash::from_bytes(hash),
        }
    }

    pub fn session_record(&self, second: i64) -> SessionRecord {
        SessionRecord {
            id: self.id(AuditEntryId::from_uuid),
            request_id: "req_sample".to_owned(),
            created_at: at(second),
        }
    }

    /// The hash is made from the ID, so no two are equal.
    pub fn code(&self, second: i64) -> NewCode {
        let id = self.id(EmailCodeId::from_uuid);
        let mut hash = [0; 32];
        hash[..16].copy_from_slice(id.as_uuid().as_bytes());
        NewCode {
            id,
            hash: CodeHash::from_bytes(hash),
            created_at: at(second),
        }
    }

    pub fn wrong_code(&self, second: i64) -> WrongCode {
        WrongCode {
            id: self.id(WrongCodeId::from_uuid),
            attempted_at: at(second),
        }
    }

    pub fn code_record(&self, second: i64) -> CodeRecord {
        CodeRecord {
            id: self.id(AuditEntryId::from_uuid),
            request_id: "req_sample".to_owned(),
            created_at: at(second),
        }
    }

    pub fn registration_record(&self) -> RegistrationRecord {
        RegistrationRecord {
            id: self.id(AuditEntryId::from_uuid),
            request_id: "req_sample".to_owned(),
            created_at: at(0),
        }
    }

    pub fn portfolio(&self, account_id: AccountId, capital: i64) -> Portfolio {
        Portfolio::new(PortfolioData {
            id: self.id(PortfolioId::from_uuid),
            account_id,
            status: PortfolioStatus::Active,
            initial_capital: Money::from_paise(capital),
            balances: Balances {
                cash: Money::from_paise(capital),
                realized_pnl_gross: Money::ZERO,
                realized_pnl_net: Money::ZERO,
                charges_total: Money::ZERO,
            },
            version: 1,
            created_at: at(0),
        })
        .unwrap()
    }

    pub fn entry(
        &self,
        portfolio_id: PortfolioId,
        kind: LedgerEntryKind,
        amount: Money,
        balance_after: Money,
    ) -> LedgerEntry {
        LedgerEntry::new(LedgerEntryData {
            id: self.id(LedgerEntryId::from_uuid),
            portfolio_id,
            kind,
            amount,
            balance_after,
            created_at: at(0),
        })
        .unwrap()
    }

    pub fn initial_credit(&self, portfolio: &Portfolio) -> LedgerEntry {
        let data = portfolio.data();
        let capital = data.initial_capital;
        self.entry(data.id, LedgerEntryKind::InitialCredit, capital, capital)
    }

    pub fn order(&self, trader: &Trader, side: Side, shares: i64) -> (Order, OrderEvent) {
        let key = self.id(ClientOrderId::from_uuid);
        self.order_with_key(trader, side, shares, key)
    }

    pub fn order_with_key(
        &self,
        trader: &Trader,
        side: Side,
        shares: i64,
        client_order_id: ClientOrderId,
    ) -> (Order, OrderEvent) {
        let new = NewOrder {
            id: self.id(OrderId::from_uuid),
            account_id: trader.account.id,
            portfolio_id: trader.portfolio.data().id,
            instrument_id: trader.instrument_id,
            client_order_id,
            side,
            order_type: OrderType::Market,
            product_type: ProductType::Delivery,
            quantity: quantity(shares),
        };
        Order::receive(new, self.id(OrderEventId::from_uuid), at(1)).unwrap()
    }

    /// The same order after a rejection.
    pub fn rejected(&self, order: &Order) -> (Order, OrderEvent) {
        let mut order = order.clone();
        let id = self.id(OrderEventId::from_uuid);
        let event = order.reject(RejectionCode::InsufficientFunds, id, at(2));
        (order, event.unwrap())
    }

    pub fn details(&self) -> OrderDetails {
        let mut hash = [0; 32];
        hash[..16].copy_from_slice(self.ids.new_id().as_bytes());
        OrderDetails {
            request_hash: RequestHash(hash),
            execution_provider: ProviderCode::new("sample").unwrap(),
            market_session: MarketSession::Open,
        }
    }

    /// Executes the whole order at the best ask. The figures of a sale are made up.
    pub fn trade(&self, trader: &Trader, order: &Order, executed_at: OffsetDateTime) -> Trade {
        let sale = SaleResult {
            cost_removed: Money::from_paise(9_000),
            buy_charges_allocated: Money::from_paise(10),
            realized_pnl_gross: Money::from_paise(1_000),
            realized_pnl_net: Money::from_paise(840),
        };
        Trade::new(TradeData {
            id: self.id(TradeId::from_uuid),
            order_id: order.id(),
            portfolio_id: order.portfolio_id(),
            instrument_id: order.instrument_id(),
            security_id: trader.security_id,
            side: order.side(),
            fill: Fill::new(price(ASK), order.quantity(), executed_at).unwrap(),
            charges: charges(),
            sale: (order.side() == Side::Sell).then_some(sale),
            reference_quote: quote(order.instrument_id()),
            execution_provider: ProviderCode::new("sample").unwrap(),
        })
        .unwrap()
    }

    pub fn holding(&self, trader: &Trader, shares: i64) -> Holding {
        let held = shares > 0;
        Holding::new(HoldingData {
            portfolio_id: trader.portfolio.data().id,
            security_id: trader.security_id,
            quantity: quantity(shares),
            cost_basis: Money::from_paise(shares * ASK),
            open_buy_charges: Money::from_paise(if held { CHARGES } else { 0 }),
            realized_pnl_gross: Money::ZERO,
            realized_pnl_net: Money::ZERO,
            closing_quote: None,
            first_bought_at: at(1),
            updated_at: at(1),
        })
        .unwrap()
    }

    /// A purchase on top of the current state, with matching figures everywhere. Costs
    /// `shares × ASK + CHARGES`.
    pub fn purchase(
        &self,
        trader: &Trader,
        current: &Portfolio,
        held: Option<&Holding>,
        shares: i64,
    ) -> Purchase {
        let (received, received_event) = self.order(trader, Side::Buy, shares);
        let trade = self.trade(trader, &received, at(2));
        let mut filled = received.clone();
        let event_id = self.id(OrderEventId::from_uuid);
        let filled_event = filled.fill(price(ASK), quantity(shares), event_id, at(2));

        let before = current.data();
        let trade_id = trade.data().id;
        let after_buy = before
            .balances
            .cash
            .checked_sub(trade.gross_value())
            .unwrap();
        let cash = before.balances.cash.checked_sub(trade.net_value()).unwrap();
        let debit = |amount: Money| amount.checked_neg().unwrap();
        let entries = vec![
            self.entry(
                before.id,
                LedgerEntryKind::BuyDebit { trade_id },
                debit(trade.gross_value()),
                after_buy,
            ),
            self.entry(
                before.id,
                LedgerEntryKind::ChargesDebit { trade_id },
                debit(trade.data().charges.total()),
                cash,
            ),
        ];

        let empty = self.holding(trader, 0);
        let held = held.unwrap_or(&empty).data();
        let add = |a: Money, b: Money| a.checked_add(b).unwrap();
        let holding = Holding::new(HoldingData {
            quantity: held.quantity.checked_add(quantity(shares)).unwrap(),
            cost_basis: add(held.cost_basis, trade.gross_value()),
            open_buy_charges: add(held.open_buy_charges, trade.data().charges.total()),
            ..held.clone()
        });
        let portfolio = Portfolio::new(PortfolioData {
            balances: Balances {
                cash,
                charges_total: add(before.balances.charges_total, trade.data().charges.total()),
                ..before.balances
            },
            version: before.version + 1,
            ..*before
        });
        Purchase {
            received,
            received_event,
            details: self.details(),
            trade,
            entries,
            holding: holding.unwrap(),
            portfolio_before: *current,
            portfolio: portfolio.unwrap(),
            filled,
            filled_event: filled_event.unwrap(),
        }
    }
}

/// The same portfolio with less cash and the next version.
pub fn spend(portfolio: &Portfolio, paise: i64) -> Portfolio {
    let data = *portfolio.data();
    let cash = data.balances.cash.checked_sub(Money::from_paise(paise));
    Portfolio::new(PortfolioData {
        balances: Balances {
            cash: cash.unwrap(),
            ..data.balances
        },
        version: data.version + 1,
        ..data
    })
    .unwrap()
}

pub fn archived(portfolio: &Portfolio) -> Portfolio {
    let data = *portfolio.data();
    Portfolio::new(PortfolioData {
        status: PortfolioStatus::Archived { at: at(100) },
        version: data.version + 1,
        ..data
    })
    .unwrap()
}

pub fn closing_quote(instrument_id: InstrumentId) -> ClosingQuote {
    let quote = quote(instrument_id);
    ClosingQuote {
        price: quote.prices().ltp,
        provenance: quote.provenance().clone(),
    }
}

/// Invented amounts and rates, not those of any broker or authority.
fn charges() -> ChargeBreakdown {
    let line = |component| {
        let (amount, basis) = match component {
            ChargeComponent::Brokerage => (100, None),
            ChargeComponent::Gst => {
                let rate = Decimal::new(5, 1);
                let basis = ChargeBasis::new(Money::from_paise(100), rate);
                (50, Some(basis.unwrap()))
            }
            _ => (0, None),
        };
        ChargeLine {
            component,
            amount: Money::from_paise(amount),
            basis,
        }
    };
    let version = ChargeScheduleVersion::new("sample-1").unwrap();
    ChargeBreakdown::new(version, ChargeComponent::ALL.map(line)).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPITAL: i64 = 1_000_000;

    /// Several cases rely on it.
    #[test]
    fn a_sample_purchase_adds_up() {
        let samples = Samples::default();
        let account = samples.account();
        let trader = Trader {
            account,
            portfolio: samples.portfolio(account.id, CAPITAL),
            instrument_id: samples.id(InstrumentId::from_uuid),
            security_id: samples.id(SecurityId::from_uuid),
        };
        let first = samples.purchase(&trader, &trader.portfolio, None, 3);
        let second = samples.purchase(&trader, &first.portfolio, Some(&first.holding), 2);
        let cash = second.portfolio.data().balances.cash.paise();
        assert_eq!(cash, CAPITAL - 5 * ASK - 2 * CHARGES);
        let entries = first.entries.iter().chain(&second.entries);
        let change: i64 = entries.map(|e| e.data().amount.paise()).sum();
        assert_eq!(cash, CAPITAL + change);
        assert_eq!(second.holding.data().quantity, quantity(5));
        assert_eq!(second.portfolio.data().version, 3);
        assert_ne!(first.received, first.filled);
    }
}
