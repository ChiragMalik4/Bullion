use std::collections::HashSet;
use std::time::Duration;

use domain::{InstrumentId, SourceType};
use futures_core::stream::BoxStream;
use futures_util::StreamExt as _;
use tokio::time::timeout;

use super::LiveHarness;
use crate::ports::{Channel, MarketEvent, ProviderErrorKind, SubscriptionRequest};
use crate::{Capability, DataKind, LiveFeatures};

const LIMIT: Duration = Duration::from_secs(5);

fn features(h: &impl LiveHarness) -> LiveFeatures {
    match h.provider().capabilities().features {
        Capability::Available(features) => features,
        Capability::Unavailable(reason) => panic!("the provider is unavailable: {reason:?}"),
    }
}

fn channels(features: &LiveFeatures) -> HashSet<Channel> {
    let quotes = features.quotes.map(|_| Channel::Quote);
    let depth = features.depth.map(|_| Channel::Depth);
    quotes.into_iter().chain(depth).collect()
}

async fn subscribe(
    h: &impl LiveHarness,
    ids: impl IntoIterator<Item = InstrumentId>,
    channels: HashSet<Channel>,
) -> BoxStream<'static, MarketEvent> {
    let request = SubscriptionRequest {
        instruments: ids.into_iter().collect(),
        channels,
    };
    h.provider().subscribe(request).await.unwrap()
}

/// The next event about an instrument, or `None` at the end of the stream.
async fn next(stream: &mut BoxStream<'static, MarketEvent>) -> Option<(InstrumentId, Channel)> {
    loop {
        let event = timeout(LIMIT, stream.next()).await;
        match event.expect("the stream sends nothing")? {
            MarketEvent::Quote(quote) => return Some((quote.instrument_id(), Channel::Quote)),
            MarketEvent::Depth(depth) => return Some((depth.instrument_id(), Channel::Depth)),
            MarketEvent::Status(_) => {}
        }
    }
}

pub async fn a_stream_carries_only_what_was_requested(h: &impl LiveHarness) {
    let [first, second] = h.instruments();
    for channel in channels(&features(h)) {
        let mut stream = subscribe(h, [second], HashSet::from([channel])).await;
        for _ in 0..3 {
            h.move_market(first).await;
            h.move_market(second).await;
            assert_eq!(next(&mut stream).await, Some((second, channel)));
        }
    }
}

pub async fn events_match_the_declared_data_kind(h: &impl LiveHarness) {
    let [id, _] = h.instruments();
    let channels = channels(&features(h));
    let mut stream = subscribe(h, [id], channels.clone()).await;
    let expected = match h.provider().capabilities().data_kind {
        DataKind::Simulated => SourceType::SimulatedLive,
        DataKind::Real => SourceType::RealLive,
    };
    let mut seen = HashSet::new();
    while seen != channels {
        h.move_market(id).await;
        let event = timeout(LIMIT, stream.next()).await;
        let origin = match event.expect("the stream sends nothing").unwrap() {
            MarketEvent::Quote(quote) => {
                seen.insert(Channel::Quote);
                quote.origin().clone()
            }
            MarketEvent::Depth(depth) => {
                seen.insert(Channel::Depth);
                depth.origin().clone()
            }
            MarketEvent::Status(_) => continue,
        };
        assert_eq!(origin.source_type(), expected);
        assert_eq!(origin.delay_seconds(), features(h).delay_seconds);
    }
}

pub async fn dropping_a_stream_ends_its_subscription_only(h: &impl LiveHarness) {
    let [id, _] = h.instruments();
    let channels = channels(&features(h));
    let dropped = subscribe(h, [id], channels.clone()).await;
    let mut kept = subscribe(h, [id], channels).await;
    assert_eq!(h.active_subscriptions().await, 2);
    drop(dropped);
    let ended = async {
        while h.active_subscriptions().await != 1 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let ended = timeout(LIMIT, ended).await;
    ended.expect("the dropped subscription is still served");
    h.move_market(id).await;
    assert!(next(&mut kept).await.is_some());
}

pub async fn a_lost_feed_ends_the_stream(h: &impl LiveHarness) {
    let [id, _] = h.instruments();
    let mut stream = subscribe(h, [id], channels(&features(h))).await;
    h.lose_feed().await;
    while next(&mut stream).await.is_some() {}
}

pub async fn snapshots_match_the_capabilities(h: &impl LiveHarness) {
    let [id, _] = h.instruments();
    h.move_market(id).await;
    let snapshot = h.provider().snapshot(id).await;
    let features = features(h);
    if !features.snapshots {
        assert_eq!(snapshot.unwrap_err().kind, ProviderErrorKind::Unsupported);
        return;
    }
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.quote.is_some(), features.quotes.is_some());
    assert_eq!(snapshot.depth.is_some(), features.depth.is_some());
    assert!(snapshot.quote.is_none_or(|q| q.instrument_id() == id));
    assert!(snapshot.depth.is_none_or(|d| d.instrument_id() == id));
}

pub async fn an_unknown_instrument_is_not_found(h: &impl LiveHarness) {
    let id = h.unknown_instrument();
    let request = SubscriptionRequest {
        instruments: HashSet::from([h.instruments()[0], id]),
        channels: channels(&features(h)),
    };
    let subscribed = h.provider().subscribe(request).await;
    assert_eq!(subscribed.err().unwrap().kind, ProviderErrorKind::NotFound);
    if features(h).snapshots {
        let error = h.provider().snapshot(id).await.unwrap_err();
        assert_eq!(error.kind, ProviderErrorKind::NotFound);
    }
}
