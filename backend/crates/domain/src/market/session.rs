/// The state of an exchange when an order arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarketSession {
    PreOpen,
    Open,
    Closed,
    /// Demo mode: the market is always open and holidays are ignored.
    Demo,
}
