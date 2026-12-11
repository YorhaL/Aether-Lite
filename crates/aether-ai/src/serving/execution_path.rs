use async_trait::async_trait;

#[derive(Debug)]
pub enum AiServingExecutionOutcome<Response, Exhaustion> {
    Responded(Response),
    Deferred(Response),
    Exhausted(Exhaustion),
    NoPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiPlanFallbackReason {
    RemoteDecisionMiss,
    SchedulerDecisionUnsupported,
}

#[async_trait]
pub trait AiSyncExecutionPathPort: Send + Sync {
    type Response: Send;
    type Exhaustion: Send;
    type Error: Send;

    fn scheduler_decision_supported(&self) -> bool;

    /// Executes the request against locally scheduled same-format providers.
    async fn execute_sync_local(
        &self,
    ) -> Result<AiServingExecutionOutcome<Self::Response, Self::Exhaustion>, Self::Error>;

    async fn execute_sync_plan_fallback(
        &self,
        reason: AiPlanFallbackReason,
    ) -> Result<AiServingExecutionOutcome<Self::Response, Self::Exhaustion>, Self::Error>;
}

#[async_trait]
pub trait AiStreamExecutionPathPort: Send + Sync {
    type Response: Send;
    type Exhaustion: Send;
    type Error: Send;

    fn scheduler_decision_supported(&self) -> bool;

    /// Executes the request against locally scheduled same-format providers.
    async fn execute_stream_local(
        &self,
    ) -> Result<AiServingExecutionOutcome<Self::Response, Self::Exhaustion>, Self::Error>;

    async fn execute_stream_plan_fallback(
        &self,
        reason: AiPlanFallbackReason,
    ) -> Result<AiServingExecutionOutcome<Self::Response, Self::Exhaustion>, Self::Error>;
}

pub async fn run_ai_sync_execution_path<Port>(
    port: &Port,
) -> Result<AiServingExecutionOutcome<Port::Response, Port::Exhaustion>, Port::Error>
where
    Port: AiSyncExecutionPathPort,
{
    let mut exhausted = None;
    let mut deferred = None;

    if port.scheduler_decision_supported() {
        let outcome = port.execute_sync_local().await?;
        if let Some(response) = absorb_outcome(outcome, &mut deferred, &mut exhausted) {
            return Ok(response);
        }
    }

    finish_sync_path(port, deferred, exhausted).await
}

pub async fn run_ai_stream_execution_path<Port>(
    port: &Port,
) -> Result<AiServingExecutionOutcome<Port::Response, Port::Exhaustion>, Port::Error>
where
    Port: AiStreamExecutionPathPort,
{
    let mut exhausted = None;
    let mut deferred = None;

    if port.scheduler_decision_supported() {
        let outcome = port.execute_stream_local().await?;
        if let Some(response) = absorb_outcome(outcome, &mut deferred, &mut exhausted) {
            return Ok(response);
        }
    }

    finish_stream_path(port, deferred, exhausted).await
}

async fn finish_sync_path<Port>(
    port: &Port,
    deferred: Option<Port::Response>,
    exhausted: Option<Port::Exhaustion>,
) -> Result<AiServingExecutionOutcome<Port::Response, Port::Exhaustion>, Port::Error>
where
    Port: AiSyncExecutionPathPort,
{
    if let Some(response) = deferred {
        return Ok(AiServingExecutionOutcome::Deferred(response));
    }
    if let Some(outcome) = exhausted {
        return Ok(AiServingExecutionOutcome::Exhausted(outcome));
    }
    let reason = fallback_reason(port.scheduler_decision_supported());
    port.execute_sync_plan_fallback(reason).await
}

async fn finish_stream_path<Port>(
    port: &Port,
    deferred: Option<Port::Response>,
    exhausted: Option<Port::Exhaustion>,
) -> Result<AiServingExecutionOutcome<Port::Response, Port::Exhaustion>, Port::Error>
where
    Port: AiStreamExecutionPathPort,
{
    if let Some(response) = deferred {
        return Ok(AiServingExecutionOutcome::Deferred(response));
    }
    if let Some(outcome) = exhausted {
        return Ok(AiServingExecutionOutcome::Exhausted(outcome));
    }
    let reason = fallback_reason(port.scheduler_decision_supported());
    port.execute_stream_plan_fallback(reason).await
}

fn fallback_reason(scheduler_supported: bool) -> AiPlanFallbackReason {
    if scheduler_supported {
        AiPlanFallbackReason::RemoteDecisionMiss
    } else {
        AiPlanFallbackReason::SchedulerDecisionUnsupported
    }
}

fn absorb_outcome<Response, Exhaustion>(
    outcome: AiServingExecutionOutcome<Response, Exhaustion>,
    deferred: &mut Option<Response>,
    exhausted: &mut Option<Exhaustion>,
) -> Option<AiServingExecutionOutcome<Response, Exhaustion>> {
    match outcome {
        AiServingExecutionOutcome::Responded(response) => {
            Some(AiServingExecutionOutcome::Responded(response))
        }
        AiServingExecutionOutcome::Deferred(response) => {
            *deferred = Some(response);
            None
        }
        AiServingExecutionOutcome::Exhausted(outcome) => {
            *exhausted = Some(outcome);
            None
        }
        AiServingExecutionOutcome::NoPath => None,
    }
}
