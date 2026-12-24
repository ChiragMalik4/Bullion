//! The catalogue itself is checked by its own type; see `InstrumentCatalogue::new`.

use domain::InstrumentType;

use super::InstrumentHarness;
use crate::Capability;

pub async fn the_catalogue_matches_the_capabilities(h: &impl InstrumentHarness) {
    let provider = h.provider();
    let Capability::Available(features) = provider.capabilities().features else {
        panic!("the provider is unavailable");
    };
    let catalogue = provider.fetch_catalogue().await.unwrap().into_data();
    assert!(!catalogue.listings.is_empty() || !catalogue.indices.is_empty());
    for listing in &catalogue.listings {
        assert!(features.exchanges.contains(&listing.exchange));
    }
    let types = &features.instrument_types;
    assert!(catalogue.listings.is_empty() || types.contains(&InstrumentType::Equity));
    assert!(catalogue.indices.is_empty() || types.contains(&InstrumentType::Index));
}

/// The sync compares two catalogues to find out what has changed.
pub async fn fetching_again_gives_the_same_records(h: &impl InstrumentHarness) {
    let provider = h.provider();
    let first = provider.fetch_catalogue().await.unwrap().into_data();
    let second = provider.fetch_catalogue().await.unwrap().into_data();
    assert_eq!(first.companies, second.companies);
    assert_eq!(first.securities, second.securities);
    assert_eq!(first.listings, second.listings);
    assert_eq!(first.indices, second.indices);
}
