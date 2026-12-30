use uuid::Uuid;

/// Defines a separate type for each kind of ID, so that one cannot be passed where
/// another is expected.
macro_rules! typed_ids {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(Uuid);

        impl $name {
            /// Wraps an existing UUID. New ones come from the `IdGenerator` port.
            pub const fn from_uuid(id: Uuid) -> Self {
                Self(id)
            }

            pub const fn as_uuid(self) -> Uuid {
                self.0
            }

            /// Reads the form in which IDs are shown, in whatever case, and no other form of
            /// a UUID.
            pub fn parse(text: &str) -> Option<Self> {
                const SHOWN: usize = uuid::fmt::Hyphenated::LENGTH;
                let id = (text.len() == SHOWN).then(|| Uuid::try_parse(text).ok())?;
                id.map(Self)
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }
    )+};
}

typed_ids! {
    /// A person who can sign in. Not the same as their virtual account.
    ///
    /// IDs of different kinds cannot be mixed up:
    ///
    /// ```compile_fail,E0308
    /// # use domain::{AccountId, UserId};
    /// fn lock(_account: AccountId) {}
    /// lock(UserId::from_uuid(uuid::Uuid::nil()));
    /// ```
    UserId,
    /// One login on one device.
    SessionId,
    /// One access token.
    TokenId,
    /// One stored refresh token. Not a secret, unlike the token.
    RefreshTokenId,
    WatchlistId,
    /// One code that was sent by email. Not a secret, unlike the code.
    EmailCodeId,
    /// One wrong attempt to enter such a code.
    WrongCodeId,
    /// One entry of the audit log.
    AuditEntryId,
    /// A user's virtual account.
    AccountId,
    /// One run of paper trading within an account.
    PortfolioId,
    /// A business that issues securities.
    CompanyId,
    /// One share class of a company; what a user holds.
    SecurityId,
    /// One exchange listing, or an index; what a user trades or views.
    InstrumentId,
    OrderId,
    /// One entry in an order's history.
    OrderEventId,
    /// The idempotency key of an order. The client creates it, once per intended
    /// order, and repeats it on every retry; it never comes from `IdGenerator`.
    ClientOrderId,
    TradeId,
    LedgerEntryId,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_and_displays_the_uuid() {
        let uuid = Uuid::from_u128(0x0193_f2a4_0000_7000_8000_0000_0000_0001);
        let id = OrderId::from_uuid(uuid);
        assert_eq!(id.as_uuid(), uuid);
        assert_eq!(id.to_string(), "0193f2a4-0000-7000-8000-000000000001");
    }

    #[test]
    fn only_the_shown_form_is_read() {
        let shown = "0193f2a4-0000-7000-8000-00000000000a";
        let id = OrderId::parse(shown).unwrap();
        assert_eq!(id.to_string(), shown);
        assert_eq!(OrderId::parse(&shown.to_uppercase()), Some(id));
        let simple = shown.replace('-', "");
        let braced = format!("{{{shown}}}");
        for wrong in [
            "",
            "x",
            &simple,
            &braced,
            &shown[1..],
            &shown.replace('a', "g"),
        ] {
            assert_eq!(OrderId::parse(wrong), None, "{wrong}");
        }
    }
}
