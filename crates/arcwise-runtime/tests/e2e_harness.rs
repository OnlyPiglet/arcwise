use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

use arcwise_contracts::{RequestId, Sha256Digest};
use junit_report::{Duration as JunitDuration, ReportBuilder, TestCase, TestSuiteBuilder};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

mod support;

const SCENARIO_ENV: &str = "ARCWISE_E2E_SCENARIO";
const EVIDENCE_DIR_ENV: &str = "ARCWISE_E2E_EVIDENCE_DIR";
const ALLOW_INCOMPLETE_ENV: &str = "ARCWISE_E2E_ALLOW_INCOMPLETE";

#[test]
fn evidence_completeness_requires_every_profile_artifact() {
    let required = BTreeSet::from([
        "junit".to_owned(),
        "ledger-summary".to_owned(),
        "trace".to_owned(),
    ]);
    let observed = BTreeSet::from(["junit".to_owned(), "ledger-summary".to_owned()]);

    assert_eq!(missing_evidence(&required, &observed), vec!["trace"]);
}

#[test]
fn relative_evidence_directory_is_anchored_to_the_repository() {
    let repository = Path::new("/workspace/arcwise");
    assert_eq!(
        resolve_evidence_root(repository, Some(OsString::from("docs/evidence"))),
        repository.join("docs/evidence")
    );
    assert_eq!(
        resolve_evidence_root(repository, Some(OsString::from("/retained/evidence"))),
        PathBuf::from("/retained/evidence")
    );
}

#[test]
#[ignore = "runs coverage-ledger targets as child cargo processes; invoke explicitly"]
fn aggregate_scenario_evidence() -> Result<(), String> {
    let repository = repository_root()?;
    let workspace_source_hash = support::workspace_source_hash(&repository)?;
    let scenario_id = required_environment(SCENARIO_ENV)?;
    let output_root = evidence_root(&repository);
    let evidence_run_id = RequestId::generate();
    let target_evidence_dir = output_root
        .join("targets")
        .join(&scenario_id)
        .join(evidence_run_id.as_str());
    let aggregate_dir = output_root.join("aggregate");
    fs::create_dir_all(&target_evidence_dir).map_err(io_error)?;
    fs::create_dir_all(&aggregate_dir).map_err(io_error)?;

    let ledger_path = repository.join("docs/e2e-coverage.json");
    let ledger_bytes = fs::read(&ledger_path).map_err(io_error)?;
    let ledger: CoverageLedger = serde_json::from_slice(&ledger_bytes)
        .map_err(|error| format!("coverage ledger is invalid: {error}"))?;
    let scenario = ledger
        .scenarios
        .iter()
        .find(|scenario| scenario.id == scenario_id)
        .ok_or_else(|| format!("scenario {scenario_id} is absent from the coverage ledger"))?;
    if scenario.activation != Activation::Required {
        return Err(format!("scenario {scenario_id} is not activated"));
    }
    if scenario.test_targets.is_empty() {
        return Err(format!("scenario {scenario_id} has no test targets"));
    }
    let execution_profile = ledger
        .execution_profiles
        .get(&scenario.execution_profile)
        .ok_or_else(|| {
            format!(
                "scenario {scenario_id} references missing execution profile {}",
                scenario.execution_profile
            )
        })?;
    let required_evidence = ledger
        .evidence_profiles
        .get(&execution_profile.evidence_profile)
        .ok_or_else(|| {
            format!(
                "execution profile {} references missing evidence profile {}",
                scenario.execution_profile, execution_profile.evidence_profile
            )
        })?
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>();

    let cargo = required_environment_os("CARGO")?;
    let mut target_results = Vec::new();
    let mut observed_evidence = BTreeSet::new();
    let mut local_evidence = Vec::new();
    let mut all_targets_passed = true;
    for target in &scenario.test_targets {
        if target.test_target == "e2e_harness" {
            return Err("aggregate harness cannot invoke itself".to_owned());
        }
        let source_path = repository
            .join("crates")
            .join(&target.package)
            .join("tests")
            .join(format!("{}.rs", target.test_target));
        let source = fs::read(&source_path).map_err(io_error)?;
        let source_hash = Sha256Digest::hash_bytes(&source).to_string();
        let started = Instant::now();
        let mut output = Command::new(&cargo)
            .current_dir(&repository)
            .env(EVIDENCE_DIR_ENV, &target_evidence_dir)
            .args([
                "test",
                "-p",
                target.package.as_str(),
                "--test",
                target.test_target.as_str(),
                target.test_function.as_str(),
                "--",
                "--exact",
                "--nocapture",
            ])
            .output()
            .map_err(|error| format!("could not run target {}: {error}", target.identity()))?;
        let duration_ms = u64::try_from(started.elapsed().as_millis())
            .map_err(|_| format!("target {} duration overflowed", target.identity()))?;
        let stdout_hash = Sha256Digest::hash_bytes(&output.stdout).to_string();
        let stderr_hash = Sha256Digest::hash_bytes(&output.stderr).to_string();
        let passed = output.status.success();
        all_targets_passed &= passed;
        let exit_code = output.status.code();
        output.stdout.zeroize();
        output.stderr.zeroize();
        target_results.push(TargetEvidence {
            package: target.package.clone(),
            test_target: target.test_target.clone(),
            test_function: target.test_function.clone(),
            source_path: repository_relative(&repository, &source_path)?,
            source_hash,
            status: if passed { "passing" } else { "failed" },
            exit_code,
            duration_ms,
            stdout_hash,
            stderr_hash,
        });
    }

    for entry in fs::read_dir(&target_evidence_dir).map_err(io_error)? {
        let path = entry.map_err(io_error)?.path();
        if path.extension().and_then(|value| value.to_str()) != Some("json") {
            continue;
        }
        let bytes = fs::read(&path).map_err(io_error)?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("target evidence {} is invalid: {error}", path.display()))?;
        if value.get("scenarioId").and_then(serde_json::Value::as_str) != Some(scenario_id.as_str())
        {
            continue;
        }
        if value
            .get("ledgerEventCount")
            .and_then(serde_json::Value::as_u64)
            .is_some()
        {
            observed_evidence.insert("ledger-summary".to_owned());
        }
        if value
            .get("terminalTranscriptHash")
            .and_then(serde_json::Value::as_str)
            .is_some()
        {
            observed_evidence.insert("client-capture".to_owned());
        }
        if value
            .get("traceEventCount")
            .and_then(serde_json::Value::as_u64)
            .is_some()
        {
            observed_evidence.insert("trace".to_owned());
        }
        if value
            .get("structuredLogRecordCount")
            .and_then(serde_json::Value::as_u64)
            .is_some()
        {
            observed_evidence.insert("structured-log".to_owned());
        }
        local_evidence.push(FileEvidence {
            path: evidence_path(&repository, &path),
            sha256: Sha256Digest::hash_bytes(&bytes).to_string(),
        });
    }

    let junit_path = aggregate_dir.join(format!("junit-{scenario_id}.xml"));
    write_junit(&junit_path, &scenario_id, &target_results)?;
    let junit_bytes = fs::read(&junit_path).map_err(io_error)?;
    observed_evidence.insert("junit".to_owned());
    let junit = FileEvidence {
        path: evidence_path(&repository, &junit_path),
        sha256: Sha256Digest::hash_bytes(&junit_bytes).to_string(),
    };
    let missing_evidence = missing_evidence(&required_evidence, &observed_evidence);
    let status = if !all_targets_passed {
        "failed"
    } else if missing_evidence.is_empty() {
        "passing"
    } else {
        "incomplete"
    };
    let bundle = AggregateEvidence {
        schema_version: 1,
        scenario_id: &scenario_id,
        status,
        execution_profile: &scenario.execution_profile,
        coverage_ledger_hash: Sha256Digest::hash_bytes(&ledger_bytes).to_string(),
        workspace_source_hash,
        required_evidence: required_evidence.into_iter().collect(),
        observed_evidence: observed_evidence.into_iter().collect(),
        missing_evidence,
        targets: target_results,
        target_evidence: local_evidence,
        junit,
    };
    let aggregate_path = aggregate_dir.join(format!("{scenario_id}.json"));
    let json = serde_json::to_vec_pretty(&bundle)
        .map_err(|error| format!("aggregate evidence serialization failed: {error}"))?;
    fs::write(&aggregate_path, json).map_err(io_error)?;

    if !all_targets_passed {
        return Err(format!(
            "scenario {scenario_id} has a failed target; evidence={}",
            aggregate_path.display()
        ));
    }
    if bundle.status != "passing" && !allow_incomplete() {
        return Err(format!(
            "scenario {scenario_id} evidence is incomplete: missing {}; evidence={}",
            bundle.missing_evidence.join(", "),
            aggregate_path.display()
        ));
    }
    println!(
        "scenario {scenario_id} aggregate evidence status={status} path={}",
        aggregate_path.display()
    );
    Ok(())
}

fn write_junit(
    path: &Path,
    scenario_id: &str,
    targets: &[TargetEvidence<'_>],
) -> Result<(), String> {
    let mut suite = TestSuiteBuilder::new(scenario_id);
    for target in targets {
        let name = target.identity();
        let mut case = if target.status == "passing" {
            TestCase::success(&name, JunitDuration::ZERO)
        } else {
            TestCase::failure(
                &name,
                JunitDuration::ZERO,
                "target_failure",
                "target process exited unsuccessfully; inspect hashes and retained CI logs",
            )
        };
        case.set_filepath(&target.source_path);
        case.set_system_out(&format!(
            "source_sha256={} stdout_sha256={} stderr_sha256={}",
            target.source_hash, target.stdout_hash, target.stderr_hash
        ));
        suite.add_testcase(case);
    }
    let report = ReportBuilder::new().add_testsuite(suite.build()).build();
    let mut output = File::create(path).map_err(io_error)?;
    report
        .write_xml(&mut output)
        .map_err(|error| format!("could not write aggregate JUnit: {error}"))
}

fn missing_evidence(required: &BTreeSet<String>, observed: &BTreeSet<String>) -> Vec<String> {
    required.difference(observed).cloned().collect()
}

fn evidence_root(repository: &Path) -> PathBuf {
    resolve_evidence_root(repository, std::env::var_os(EVIDENCE_DIR_ENV))
}

fn resolve_evidence_root(repository: &Path, configured: Option<OsString>) -> PathBuf {
    configured.map_or_else(
        || repository.join("target/e2e-evidence"),
        |value| {
            let path = PathBuf::from(value);
            if path.is_absolute() {
                path
            } else {
                repository.join(path)
            }
        },
    )
}

fn repository_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(io_error)
}

fn repository_relative(repository: &Path, path: &Path) -> Result<String, String> {
    path.strip_prefix(repository)
        .map(|relative| relative.to_string_lossy().into_owned())
        .map_err(|_| format!("path {} is outside the repository", path.display()))
}

fn evidence_path(repository: &Path, path: &Path) -> String {
    path.strip_prefix(repository).map_or_else(
        |_| path.to_string_lossy().into_owned(),
        |relative| relative.to_string_lossy().into_owned(),
    )
}

fn required_environment(name: &str) -> Result<String, String> {
    required_environment_os(name)?
        .into_string()
        .map_err(|_| format!("{name} is not valid UTF-8"))
}

fn required_environment_os(name: &str) -> Result<OsString, String> {
    std::env::var_os(name).ok_or_else(|| format!("{name} is required"))
}

fn allow_incomplete() -> bool {
    std::env::var_os(ALLOW_INCOMPLETE_ENV).as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn io_error(error: std::io::Error) -> String {
    error.to_string()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoverageLedger {
    evidence_profiles: BTreeMap<String, Vec<String>>,
    execution_profiles: BTreeMap<String, ExecutionProfile>,
    scenarios: Vec<ScenarioCoverage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionProfile {
    evidence_profile: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScenarioCoverage {
    id: String,
    activation: Activation,
    execution_profile: String,
    test_targets: Vec<TestTarget>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Activation {
    Required,
    Planned,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestTarget {
    package: String,
    test_target: String,
    test_function: String,
}

impl TestTarget {
    fn identity(&self) -> String {
        format!(
            "{}/{}/{}",
            self.package, self.test_target, self.test_function
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AggregateEvidence<'a> {
    schema_version: u64,
    scenario_id: &'a str,
    status: &'a str,
    execution_profile: &'a str,
    coverage_ledger_hash: String,
    workspace_source_hash: Sha256Digest,
    required_evidence: Vec<String>,
    observed_evidence: Vec<String>,
    missing_evidence: Vec<String>,
    targets: Vec<TargetEvidence<'a>>,
    target_evidence: Vec<FileEvidence>,
    junit: FileEvidence,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetEvidence<'a> {
    package: String,
    test_target: String,
    test_function: String,
    source_path: String,
    source_hash: String,
    status: &'a str,
    exit_code: Option<i32>,
    duration_ms: u64,
    stdout_hash: String,
    stderr_hash: String,
}

impl TargetEvidence<'_> {
    fn identity(&self) -> String {
        format!(
            "{}/{}/{}",
            self.package, self.test_target, self.test_function
        )
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileEvidence {
    path: String,
    sha256: String,
}
