use application::ports::IdGenerator;
use uuid::Uuid;

/// Makes UUIDv7 values (OQ-064). They sort by the time at which this process made them.
#[derive(Debug, Clone, Copy, Default)]
pub struct UuidV7Generator;

impl IdGenerator for UuidV7Generator {
    #[expect(
        clippy::disallowed_methods,
        reason = "this adapter is the only source of new IDs"
    )]
    fn new_id(&self) -> Uuid {
        Uuid::now_v7()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::thread;

    use super::*;

    #[test]
    fn ids_are_version_7_and_ascending() {
        let ids: Vec<_> = (0..10_000).map(|_| UuidV7Generator.new_id()).collect();
        assert!(ids.iter().all(|id| id.get_version_num() == 7));
        assert!(ids.is_sorted_by(|a, b| a < b));
    }

    #[test]
    fn threads_never_make_the_same_id() {
        let make = || (0..5_000).map(|_| UuidV7Generator.new_id());
        let threads: Vec<_> = (0..8)
            .map(|_| thread::spawn(move || make().collect::<Vec<_>>()))
            .collect();
        let ids = threads.into_iter().flat_map(|t| t.join().unwrap());
        assert_eq!(ids.collect::<HashSet<_>>().len(), 40_000);
    }
}
