use time::OffsetDateTime;

use crate::{OrderEventId, OrderId, OrderStatus, RejectionCode};

/// The record of one state change, to be stored together with it.
///
/// Only [`Order`](crate::Order) creates events, one for each successful change.
///
/// Neither `id` nor `created_at` proves the order in which events happened, because
/// the system clock can step backwards. The chain of [`from`](Self::from) and
/// [`to`](Self::to) does.
#[must_use = "the event must be stored together with the order"]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OrderEvent {
    id: OrderEventId,
    order_id: OrderId,
    kind: OrderEventKind,
    created_at: OffsetDateTime,
}

/// What happened to the order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrderEventKind {
    Received,
    Rejected { code: RejectionCode },
    Filled,
}

impl OrderEvent {
    pub(super) const fn new(
        id: OrderEventId,
        order_id: OrderId,
        kind: OrderEventKind,
        created_at: OffsetDateTime,
    ) -> Self {
        Self {
            id,
            order_id,
            kind,
            created_at,
        }
    }

    pub const fn id(&self) -> OrderEventId {
        self.id
    }

    pub const fn order_id(&self) -> OrderId {
        self.order_id
    }

    pub const fn kind(&self) -> OrderEventKind {
        self.kind
    }

    pub const fn created_at(&self) -> OffsetDateTime {
        self.created_at
    }

    /// The status before the change; `None` when the order was created.
    pub const fn from(&self) -> Option<OrderStatus> {
        match self.kind {
            OrderEventKind::Received => None,
            OrderEventKind::Rejected { .. } | OrderEventKind::Filled => Some(OrderStatus::Received),
        }
    }

    /// The status after the change.
    pub const fn to(&self) -> OrderStatus {
        match self.kind {
            OrderEventKind::Received => OrderStatus::Received,
            OrderEventKind::Rejected { .. } => OrderStatus::Rejected,
            OrderEventKind::Filled => OrderStatus::Filled,
        }
    }

    pub const fn rejection_code(&self) -> Option<RejectionCode> {
        match self.kind {
            OrderEventKind::Rejected { code } => Some(code),
            OrderEventKind::Received | OrderEventKind::Filled => None,
        }
    }
}
