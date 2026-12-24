use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::InstrumentId;
use futures_core::stream::BoxStream;
use futures_util::StreamExt as _;
use futures_util::stream;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use super::mode::{Mode, Switch};
use crate::ports::{
    Channel, LiveMarketDataProvider, MarketEvent, MarketSnapshot, ProviderError, ProviderErrorKind,
    SubscriptionRequest,
};
use crate::{DataKind, DepthFeatures, LiveCapabilities, LiveFeatures, QuoteFeatures, UpdateModel};

/// Sends the events that a test publishes to whoever subscribed to them.
#[derive(Debug)]
pub struct FakeLiveProvider {
    switch: Switch,
    instruments: HashSet<InstrumentId>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    subscriptions: Vec<Subscription>,
    latest: HashMap<InstrumentId, MarketSnapshot>,
}

#[derive(Debug)]
struct Subscription {
    request: SubscriptionRequest,
    events: UnboundedSender<MarketEvent>,
}

impl Subscription {
    fn wants(&self, event: &MarketEvent) -> bool {
        let (id, channel) = match event {
            MarketEvent::Quote(quote) => (quote.instrument_id(), Channel::Quote),
            MarketEvent::Depth(depth) => (depth.instrument_id(), Channel::Depth),
            MarketEvent::Status(_) => return true,
        };
        self.request.instruments.contains(&id) && self.request.channels.contains(&channel)
    }
}

impl FakeLiveProvider {
    pub fn new(instruments: impl IntoIterator<Item = InstrumentId>) -> Self {
        Self {
            switch: Switch::working("fake-live"),
            instruments: instruments.into_iter().collect(),
            state: Mutex::default(),
        }
    }

    pub fn set_mode(&self, mode: Mode) {
        self.switch.set(mode);
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn publish(&self, event: MarketEvent) {
        let mut state = self.state();
        let empty = MarketSnapshot {
            quote: None,
            depth: None,
        };
        match &event {
            MarketEvent::Quote(quote) => {
                let latest = state.latest.entry(quote.instrument_id()).or_insert(empty);
                latest.quote = Some(quote.clone());
            }
            MarketEvent::Depth(depth) => {
                let latest = state.latest.entry(depth.instrument_id()).or_insert(empty);
                latest.depth = Some(depth.clone());
            }
            MarketEvent::Status(_) => {}
        }
        for subscription in state.subscriptions.iter().filter(|s| s.wants(&event)) {
            // Fails only if the stream was dropped, which is no error.
            let _ = subscription.events.send(event.clone());
        }
    }

    /// Ends every stream, as a provider does that loses its feed.
    pub fn lose_feed(&self) {
        self.state().subscriptions.clear();
    }

    /// Subscriptions whose stream still exists.
    pub fn active_subscriptions(&self) -> usize {
        let mut state = self.state();
        state.subscriptions.retain(|s| !s.events.is_closed());
        state.subscriptions.len()
    }
}

#[async_trait]
impl LiveMarketDataProvider for FakeLiveProvider {
    fn capabilities(&self) -> LiveCapabilities {
        let features = self.switch.capability(|| LiveFeatures {
            quotes: Some(QuoteFeatures { best_bid_ask: true }),
            depth: Some(DepthFeatures { levels: 5 }),
            snapshots: true,
            update_model: UpdateModel::Tick,
            max_subscriptions: None,
            delay_seconds: 0,
        });
        LiveCapabilities {
            data_kind: DataKind::Simulated,
            features,
        }
    }

    async fn subscribe(
        &self,
        request: SubscriptionRequest,
    ) -> Result<BoxStream<'static, MarketEvent>, ProviderError> {
        self.switch.check()?;
        if !request.instruments.is_subset(&self.instruments) {
            return Err(self.switch.error(ProviderErrorKind::NotFound));
        }
        let (events, received) = unbounded_channel();
        let subscription = Subscription { request, events };
        self.state().subscriptions.push(subscription);
        let next = |mut received: tokio::sync::mpsc::UnboundedReceiver<MarketEvent>| async move {
            received.recv().await.map(|event| (event, received))
        };
        Ok(stream::unfold(received, next).boxed())
    }

    async fn snapshot(&self, instrument_id: InstrumentId) -> Result<MarketSnapshot, ProviderError> {
        self.switch.check()?;
        if !self.instruments.contains(&instrument_id) {
            return Err(self.switch.error(ProviderErrorKind::NotFound));
        }
        let latest = self.state().latest.get(&instrument_id).cloned();
        Ok(latest.unwrap_or(MarketSnapshot {
            quote: None,
            depth: None,
        }))
    }
}
