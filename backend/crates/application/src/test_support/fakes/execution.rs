use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use domain::{Fill, OrderType, ProductType, RejectionCode, Side};

use super::mode::{Mode, Switch};
use crate::ports::{
    ExecutionContext, ExecutionError, ExecutionOutcome, ExecutionProvider, OrderIntent,
    ProviderErrorKind,
};
use crate::{ExecutionCapabilities, ExecutionFeatures, ExecutionModel};

/// What happens to one order instead of a normal fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlannedExecution {
    Reject(RejectionCode),
    /// Definitely not executed.
    NotExecuted(ProviderErrorKind),
    /// The answer is lost. Whether the order was executed is visible only in
    /// [`FakeExecutionProvider::executions`], never to the caller.
    AnswerLost {
        executed: bool,
    },
}

/// Fills a buy at the best ask and a sale at the best bid of the quote it receives, unless
/// something else is planned. This choice of price is the fake's own; the rule for paper
/// trading is still open (OQ-022).
#[derive(Debug)]
pub struct FakeExecutionProvider {
    switch: Switch,
    planned: Mutex<VecDeque<PlannedExecution>>,
    executions: Mutex<Vec<Fill>>,
}

impl Default for FakeExecutionProvider {
    fn default() -> Self {
        Self {
            switch: Switch::working("fake-execution"),
            planned: Mutex::default(),
            executions: Mutex::default(),
        }
    }
}

impl FakeExecutionProvider {
    pub fn set_mode(&self, mode: Mode) {
        self.switch.set(mode);
    }

    /// Adds a plan for one order. Plans are used in the order they were added.
    pub fn plan(&self, plan: PlannedExecution) {
        let mut planned = self.planned.lock().unwrap_or_else(PoisonError::into_inner);
        planned.push_back(plan);
    }

    /// What was really executed.
    pub fn executions(&self) -> Vec<Fill> {
        let executions = self.executions.lock();
        executions.unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn fill(&self, intent: OrderIntent, context: &ExecutionContext) -> Option<Fill> {
        let prices = context.quote.prices();
        let quoted = match intent.side() {
            Side::Buy => prices.best_ask,
            Side::Sell => prices.best_bid,
        }?;
        let fill = Fill::new(quoted.price, intent.quantity(), context.at).ok()?;
        let executions = self.executions.lock();
        executions
            .unwrap_or_else(PoisonError::into_inner)
            .push(fill);
        Some(fill)
    }
}

#[async_trait]
impl ExecutionProvider for FakeExecutionProvider {
    fn capabilities(&self) -> ExecutionCapabilities {
        let features = self.switch.capability(|| ExecutionFeatures {
            order_types: vec![OrderType::Market],
            product_types: vec![ProductType::Delivery],
            partial_fills: false,
            model: ExecutionModel::Synchronous,
        });
        ExecutionCapabilities { features }
    }

    async fn execute(
        &self,
        intent: OrderIntent,
        context: ExecutionContext,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        self.switch.check().map_err(ExecutionError::NotExecuted)?;
        let plan = {
            let mut planned = self.planned.lock().unwrap_or_else(PoisonError::into_inner);
            planned.pop_front()
        };
        match plan {
            None => Ok(match self.fill(intent, &context) {
                Some(fill) => ExecutionOutcome::Filled(fill),
                None => ExecutionOutcome::Rejected(RejectionCode::QuoteUnavailable),
            }),
            Some(PlannedExecution::Reject(code)) => Ok(ExecutionOutcome::Rejected(code)),
            Some(PlannedExecution::NotExecuted(kind)) => {
                Err(ExecutionError::NotExecuted(self.switch.error(kind)))
            }
            Some(PlannedExecution::AnswerLost { executed }) => {
                if executed {
                    self.fill(intent, &context);
                }
                let error = self.switch.error(ProviderErrorKind::Timeout);
                Err(ExecutionError::OutcomeUnknown(error))
            }
        }
    }
}
