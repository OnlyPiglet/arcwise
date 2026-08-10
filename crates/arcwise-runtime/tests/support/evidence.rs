#![allow(
    dead_code,
    reason = "each integration-test binary uses only its scenario-specific evidence writer"
)]

use std::{fs, path::Path};

use arcwise_contracts::{
    CommitPosition, DiagnosticHealthQuery, DiagnosticHealthRecord, DiagnosticLogExport,
    DiagnosticQuery, DomainEventKind, EventEnvelope, EventId, RunId, Sha256Digest, TurnId,
};
use arcwise_runtime::{DiagnosticStore, build_run_trace};
use serde::Serialize;

const SCENARIO_ENV: &str = "ARCWISE_E2E_SCENARIO";
const EVIDENCE_DIR_ENV: &str = "ARCWISE_E2E_EVIDENCE_DIR";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationEvidenceRecord {
    pub check_id: String,
    pub stable_code: String,
    pub before_event_count: u64,
    pub after_event_count: u64,
}

pub fn write_runtime_domain_evidence(
    supported_scenarios: &[&str],
    events: &[EventEnvelope],
    diagnostics: &DiagnosticStore,
    run_ids: &[RunId],
) -> Result<(), String> {
    let Some(scenario_id) = std::env::var(SCENARIO_ENV).ok() else {
        return Ok(());
    };
    if !supported_scenarios.contains(&scenario_id.as_str()) {
        return Ok(());
    }
    let directory = std::env::var_os(EVIDENCE_DIR_ENV)
        .map(std::path::PathBuf::from)
        .ok_or_else(|| format!("{EVIDENCE_DIR_ENV} is required for {scenario_id}"))?;
    fs::create_dir_all(&directory).map_err(io_error)?;

    let ledger_events = events
        .iter()
        .map(|event| LedgerEventEvidence {
            event_id: &event.event_id,
            commit_position: event.commit_position,
            scope_sequence: event.scope_sequence,
            run_id: event.run_id.as_ref(),
            turn_id: event.turn_id.as_ref(),
            kind: event.event.kind(),
            event_hash: &event.event_hash,
        })
        .collect::<Vec<_>>();
    let ledger = RuntimeLedgerEvidence {
        scenario_id: &scenario_id,
        ledger_event_count: ledger_events.len(),
        empty_reason: ledger_events
            .is_empty()
            .then_some("no_domain_event_committed"),
        events: ledger_events,
    };

    let traces = run_ids
        .iter()
        .map(|run_id| {
            build_run_trace(events, run_id)
                .map_err(|error| format!("could not build trace for {run_id}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    for trace in &traces {
        trace
            .validate_hash()
            .map_err(|error| format!("generated trace is invalid: {error}"))?;
    }
    let trace = RuntimeTraceEvidence {
        scenario_id: &scenario_id,
        trace_event_count: traces.iter().map(|trace| trace.events.len()).sum(),
        absence_reason: traces.is_empty().then_some("no_committed_run_exists"),
        runs: traces,
    };

    let log = diagnostics
        .export_log(&DiagnosticQuery::default())
        .map_err(|error| format!("could not export structured diagnostics: {error}"))?;
    log.validate_hash()
        .map_err(|error| format!("generated diagnostic log is invalid: {error}"))?;
    let structured_log = RuntimeDiagnosticEvidence {
        scenario_id: &scenario_id,
        structured_log_record_count: log.records.len(),
        log,
    };

    write_json(&directory.join(format!("{scenario_id}.json")), &ledger)?;
    write_json(&directory.join(format!("trace-{scenario_id}.json")), &trace)?;
    write_json(
        &directory.join(format!("structured-log-{scenario_id}.json")),
        &structured_log,
    )
}

pub fn write_non_run_validation_evidence(
    supported_scenarios: &[&str],
    events: &[EventEnvelope],
    records: &[ValidationEvidenceRecord],
) -> Result<(), String> {
    let Some(scenario_id) = std::env::var(SCENARIO_ENV).ok() else {
        return Ok(());
    };
    if !supported_scenarios.contains(&scenario_id.as_str()) {
        return Ok(());
    }
    if records.is_empty() {
        return Err(format!("{scenario_id} has no validation records"));
    }
    let directory = std::env::var_os(EVIDENCE_DIR_ENV)
        .map(std::path::PathBuf::from)
        .ok_or_else(|| format!("{EVIDENCE_DIR_ENV} is required for {scenario_id}"))?;
    fs::create_dir_all(&directory).map_err(io_error)?;
    let ledger_events = events
        .iter()
        .map(|event| LedgerEventEvidence {
            event_id: &event.event_id,
            commit_position: event.commit_position,
            scope_sequence: event.scope_sequence,
            run_id: event.run_id.as_ref(),
            turn_id: event.turn_id.as_ref(),
            kind: event.event.kind(),
            event_hash: &event.event_hash,
        })
        .collect::<Vec<_>>();
    let ledger = ValidationLedgerEvidence {
        scenario_id: &scenario_id,
        ledger_event_count: ledger_events.len(),
        validation_record_count: records.len(),
        events: ledger_events,
    };
    let trace = NonRunTraceEvidence {
        scenario_id: &scenario_id,
        trace_event_count: 0,
        absence_reason: "scenario_exercises_a_non_run_boundary",
    };
    let structured_log = ValidationLogEvidence {
        scenario_id: &scenario_id,
        structured_log_record_count: records.len(),
        records,
    };
    write_json(&directory.join(format!("{scenario_id}.json")), &ledger)?;
    write_json(&directory.join(format!("trace-{scenario_id}.json")), &trace)?;
    write_json(
        &directory.join(format!("structured-log-{scenario_id}.json")),
        &structured_log,
    )
}

pub fn write_diagnostic_health_evidence(
    supported_scenarios: &[&str],
    diagnostics: &DiagnosticStore,
) -> Result<(), String> {
    let Some(scenario_id) = std::env::var(SCENARIO_ENV).ok() else {
        return Ok(());
    };
    if !supported_scenarios.contains(&scenario_id.as_str()) {
        return Ok(());
    }
    let directory = std::env::var_os(EVIDENCE_DIR_ENV)
        .map(std::path::PathBuf::from)
        .ok_or_else(|| format!("{EVIDENCE_DIR_ENV} is required for {scenario_id}"))?;
    fs::create_dir_all(&directory).map_err(io_error)?;
    let records = diagnostics
        .query_health(&DiagnosticHealthQuery::default())
        .map_err(|error| format!("could not export diagnostic health records: {error}"))?;
    if records.is_empty() {
        return Err(format!("{scenario_id} has no diagnostic health records"));
    }
    let evidence = DiagnosticHealthEvidence {
        scenario_id: &scenario_id,
        structured_log_record_count: records.len(),
        records,
    };
    write_json(
        &directory.join(format!("structured-health-{scenario_id}.json")),
        &evidence,
    )
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeLedgerEvidence<'a> {
    scenario_id: &'a str,
    ledger_event_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    empty_reason: Option<&'static str>,
    events: Vec<LedgerEventEvidence<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LedgerEventEvidence<'a> {
    event_id: &'a EventId,
    commit_position: CommitPosition,
    scope_sequence: u64,
    run_id: Option<&'a RunId>,
    turn_id: Option<&'a TurnId>,
    kind: DomainEventKind,
    event_hash: &'a Sha256Digest,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeTraceEvidence<'a> {
    scenario_id: &'a str,
    trace_event_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    absence_reason: Option<&'static str>,
    runs: Vec<arcwise_contracts::RunTraceSummary>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeDiagnosticEvidence<'a> {
    scenario_id: &'a str,
    structured_log_record_count: usize,
    log: DiagnosticLogExport,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidationLedgerEvidence<'a> {
    scenario_id: &'a str,
    ledger_event_count: usize,
    validation_record_count: usize,
    events: Vec<LedgerEventEvidence<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NonRunTraceEvidence<'a> {
    scenario_id: &'a str,
    trace_event_count: usize,
    absence_reason: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ValidationLogEvidence<'a> {
    scenario_id: &'a str,
    structured_log_record_count: usize,
    records: &'a [ValidationEvidenceRecord],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiagnosticHealthEvidence<'a> {
    scenario_id: &'a str,
    structured_log_record_count: usize,
    records: Vec<DiagnosticHealthRecord>,
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| format!("evidence serialization failed: {error}"))?;
    fs::write(path, bytes).map_err(io_error)
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}
