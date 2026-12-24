use uuid::Uuid;

/// The only source of new IDs.
pub trait IdGenerator: Send + Sync {
    /// A new UUIDv7. Its beginning reveals the time, so it must never serve as a
    /// secret, a token or a code.
    fn new_id(&self) -> Uuid;
}
