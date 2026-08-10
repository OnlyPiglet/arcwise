use arcwise_contracts::{EventEnvelope, EventScope, RunId, RunTraceSummary, TraceEventRecord};
use thiserror::Error;

pub fn build_run_trace(
    events: &[EventEnvelope],
    run_id: &RunId,
) -> Result<RunTraceSummary, RunTraceError> {
    let run_events = events
        .iter()
        .filter(|event| event.run_id.as_ref() == Some(run_id))
        .collect::<Vec<_>>();
    let first = run_events
        .first()
        .ok_or_else(|| RunTraceError::RunMissing(run_id.clone()))?;
    let thread_id = match &first.scope {
        EventScope::Thread(thread_id) => thread_id.clone(),
        EventScope::Profile(_) | EventScope::Workspace(_) | EventScope::Session(_) => {
            return Err(RunTraceError::RunOutsideThread(run_id.clone()));
        }
    };
    let turn_id = first
        .turn_id
        .clone()
        .ok_or_else(|| RunTraceError::TurnMissing(run_id.clone()))?;
    let mut records = Vec::with_capacity(run_events.len());
    for event in run_events {
        if event.scope != EventScope::Thread(thread_id.clone()) {
            return Err(RunTraceError::ScopeChanged(run_id.clone()));
        }
        if event.turn_id.as_ref() != Some(&turn_id) {
            return Err(RunTraceError::TurnChanged(run_id.clone()));
        }
        records.push(TraceEventRecord {
            event_id: event.event_id.clone(),
            commit_position: event.commit_position,
            scope_sequence: event.scope_sequence,
            causation_command_id: event.causation_command_id.clone(),
            run_id: run_id.clone(),
            turn_id: turn_id.clone(),
            payload_refs: event.payload_refs.clone(),
            kind: event.event.kind(),
            occurred_at: event.occurred_at,
            previous_hash: event.previous_hash.clone(),
            event_hash: event.event_hash.clone(),
        });
    }
    let as_of_commit_position = records
        .last()
        .map(|record| record.commit_position)
        .ok_or_else(|| RunTraceError::RunMissing(run_id.clone()))?;
    RunTraceSummary::new(
        thread_id,
        run_id.clone(),
        turn_id,
        as_of_commit_position,
        records,
    )
    .map_err(|error| RunTraceError::Serialization(error.to_string()))
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RunTraceError {
    #[error("run {0} is absent from the event stream")]
    RunMissing(RunId),
    #[error("run {0} is outside Thread scope")]
    RunOutsideThread(RunId),
    #[error("run {0} has no Turn")]
    TurnMissing(RunId),
    #[error("run {0} changes scope within its event stream")]
    ScopeChanged(RunId),
    #[error("run {0} changes Turn within its event stream")]
    TurnChanged(RunId),
    #[error("run trace serialization failed: {0}")]
    Serialization(String),
}
