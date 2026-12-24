use application::ports::{
    ExecutionContext, ExecutionError, ExecutionOutcome, ExecutionProvider, OrderIntent,
};
use application::{Capability, ExecutionCapabilities, UnavailableReason};
use async_trait::async_trait;
use domain::{DomainError, ProviderCode};

/// `EXECUTION_PROVIDER=paper`. A stub until Phase 7.
#[derive(Debug)]
pub struct PaperExecutionAdapter {
    provider: ProviderCode,
}

impl PaperExecutionAdapter {
    pub fn new() -> Result<Self, DomainError> {
        let provider = ProviderCode::new("paper")?;
        Ok(Self { provider })
    }
}

#[async_trait]
impl ExecutionProvider for PaperExecutionAdapter {
    fn capabilities(&self) -> ExecutionCapabilities {
        ExecutionCapabilities {
            features: Capability::Unavailable(UnavailableReason::NotImplemented),
        }
    }

    /// Certainly not executed, so the caller need not treat the outcome as unknown.
    async fn execute(
        &self,
        _: OrderIntent,
        _: ExecutionContext,
    ) -> Result<ExecutionOutcome, ExecutionError> {
        let error = super::not_implemented(&self.provider);
        Err(ExecutionError::NotExecuted(error))
    }
}
