use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use arcwise_contracts::Sha256Digest;
use serde::Deserialize;

mod support;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CoverageLedger {
    schema_version: u64,
    source_documents: Vec<String>,
    activated_phases: BTreeSet<String>,
    evidence_profiles: BTreeMap<String, Vec<String>>,
    execution_profiles: BTreeMap<String, ExecutionProfile>,
    scenarios: Vec<ScenarioCoverage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecutionProfile {
    surfaces: Vec<String>,
    platforms: Vec<String>,
    gate_tiers: Vec<String>,
    evidence_profile: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ScenarioCoverage {
    id: String,
    phase: String,
    activation: Activation,
    implementation_status: ImplementationStatus,
    requirements: Vec<String>,
    execution_profile: String,
    test_targets: Vec<TestTarget>,
    evidence_bundle: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Activation {
    Required,
    Planned,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ImplementationStatus {
    Planned,
    Incomplete,
    Passing,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TestTarget {
    package: String,
    test_target: String,
    test_function: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AggregateEvidence {
    schema_version: u64,
    scenario_id: String,
    status: EvidenceStatus,
    execution_profile: String,
    coverage_ledger_hash: Sha256Digest,
    workspace_source_hash: Sha256Digest,
    required_evidence: Vec<String>,
    observed_evidence: Vec<String>,
    missing_evidence: Vec<String>,
    targets: Vec<TargetEvidence>,
    target_evidence: Vec<FileEvidence>,
    junit: FileEvidence,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum EvidenceStatus {
    Passing,
    Incomplete,
    Failed,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TargetEvidence {
    package: String,
    test_target: String,
    test_function: String,
    source_path: String,
    source_hash: Sha256Digest,
    status: EvidenceStatus,
    exit_code: Option<i32>,
    duration_ms: u64,
    stdout_hash: Sha256Digest,
    stderr_hash: Sha256Digest,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileEvidence {
    path: String,
    sha256: Sha256Digest,
}

#[test]
fn coverage_ledger_matches_normative_docs_and_executable_evidence() -> Result<(), String> {
    let repository = repository_root();
    let feature_document = read(&repository.join("docs/feature-checklist.md"))?;
    let scenario_document = read(&repository.join("docs/e2e-testing.md"))?;
    let ledger_text = read(&repository.join("docs/e2e-coverage.json"))?;
    let coverage_ledger_hash = Sha256Digest::hash_bytes(ledger_text.as_bytes());
    let workspace_source_hash = support::workspace_source_hash(&repository)?;
    let ledger: CoverageLedger = serde_json::from_str(&ledger_text)
        .map_err(|error| format!("invalid docs/e2e-coverage.json: {error}"))?;

    ensure(
        ledger.schema_version == 1,
        "unsupported coverage schema version",
    )?;
    validate_source_documents(&repository, &ledger.source_documents)?;
    validate_profiles(&ledger)?;

    let features = parse_features(&feature_document)?;
    let normative_scenarios = parse_normative_scenarios(&scenario_document)?;
    let mut covered_scenarios = BTreeMap::new();
    let mut feature_to_scenarios: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();

    for scenario in &ledger.scenarios {
        if covered_scenarios
            .insert(scenario.id.as_str(), scenario)
            .is_some()
        {
            return Err(format!("duplicate coverage scenario {}", scenario.id));
        }
        validate_scenario(
            &repository,
            &ledger,
            &features,
            &normative_scenarios,
            scenario,
            &coverage_ledger_hash,
            &workspace_source_hash,
        )?;
        for requirement in &scenario.requirements {
            feature_to_scenarios
                .entry(requirement.as_str())
                .or_default()
                .insert(scenario.id.as_str());
        }
    }

    for scenario_id in normative_scenarios.keys() {
        ensure(
            covered_scenarios.contains_key(scenario_id.as_str()),
            format!("normative scenario {scenario_id} is missing from the coverage ledger"),
        )?;
    }
    ensure(
        covered_scenarios.len() == normative_scenarios.len(),
        "coverage ledger contains a scenario absent from docs/e2e-testing.md",
    )?;

    validate_reverse_mappings(
        &features,
        &normative_scenarios,
        &covered_scenarios,
        &feature_to_scenarios,
    )?;

    let required = ledger
        .scenarios
        .iter()
        .filter(|scenario| scenario.activation == Activation::Required)
        .count();
    let passing = ledger
        .scenarios
        .iter()
        .filter(|scenario| scenario.implementation_status == ImplementationStatus::Passing)
        .count();
    println!(
        "coverage audit: {} features, {} scenarios, {} required, {} passing",
        features.len(),
        ledger.scenarios.len(),
        required,
        passing
    );

    Ok(())
}

fn validate_source_documents(repository: &Path, documents: &[String]) -> Result<(), String> {
    let expected = BTreeSet::from([
        "docs/e2e-testing.md".to_owned(),
        "docs/feature-checklist.md".to_owned(),
    ]);
    let actual = documents.iter().cloned().collect::<BTreeSet<_>>();
    ensure(actual == expected, "coverage source document set changed")?;
    for document in documents {
        ensure(
            repository.join(document).is_file(),
            format!("coverage source document does not exist: {document}"),
        )?;
    }
    Ok(())
}

fn validate_profiles(ledger: &CoverageLedger) -> Result<(), String> {
    ensure(
        !ledger.activated_phases.is_empty(),
        "coverage ledger must activate at least one phase",
    )?;
    for (name, evidence) in &ledger.evidence_profiles {
        ensure(
            !evidence.is_empty(),
            format!("evidence profile {name} has no required artifacts"),
        )?;
    }
    for (name, profile) in &ledger.execution_profiles {
        ensure(
            !profile.surfaces.is_empty(),
            format!("execution profile {name} has no surface"),
        )?;
        ensure(
            !profile.platforms.is_empty(),
            format!("execution profile {name} has no platform"),
        )?;
        ensure(
            !profile.gate_tiers.is_empty(),
            format!("execution profile {name} has no gate tier"),
        )?;
        ensure(
            ledger
                .evidence_profiles
                .contains_key(&profile.evidence_profile),
            format!(
                "execution profile {name} references unknown evidence profile {}",
                profile.evidence_profile
            ),
        )?;
    }
    Ok(())
}

fn validate_scenario(
    repository: &Path,
    ledger: &CoverageLedger,
    features: &BTreeMap<String, bool>,
    normative_scenarios: &BTreeMap<String, Vec<String>>,
    scenario: &ScenarioCoverage,
    coverage_ledger_hash: &Sha256Digest,
    workspace_source_hash: &Sha256Digest,
) -> Result<(), String> {
    let normative_requirements = normative_scenarios
        .get(&scenario.id)
        .ok_or_else(|| format!("unknown scenario {} in coverage ledger", scenario.id))?;
    ensure(
        &scenario.requirements == normative_requirements,
        format!(
            "{} requirement mapping differs from docs/e2e-testing.md",
            scenario.id
        ),
    )?;
    ensure(
        !scenario.requirements.is_empty(),
        format!("{} has no feature requirements", scenario.id),
    )?;
    for requirement in &scenario.requirements {
        ensure(
            features.contains_key(requirement),
            format!("{} references unknown feature {requirement}", scenario.id),
        )?;
    }
    ensure(
        ledger
            .execution_profiles
            .contains_key(&scenario.execution_profile),
        format!(
            "{} references unknown execution profile {}",
            scenario.id, scenario.execution_profile
        ),
    )?;

    let phase_is_active = ledger.activated_phases.contains(&scenario.phase);
    ensure(
        phase_is_active == (scenario.activation == Activation::Required),
        format!(
            "{} activation disagrees with activated phase {}",
            scenario.id, scenario.phase
        ),
    )?;
    match (scenario.activation, scenario.implementation_status) {
        (Activation::Required, ImplementationStatus::Planned) => {
            return Err(format!(
                "required scenario {} cannot remain planned",
                scenario.id
            ));
        }
        (Activation::Planned, ImplementationStatus::Planned) => {
            ensure(
                scenario.test_targets.is_empty() && scenario.evidence_bundle.is_none(),
                format!(
                    "planned scenario {} must not have placeholder tests or evidence",
                    scenario.id
                ),
            )?;
        }
        (Activation::Planned, _) => {
            return Err(format!(
                "scenario {} cannot claim implementation before its phase is activated",
                scenario.id
            ));
        }
        (Activation::Required, _) => {}
    }

    for target in &scenario.test_targets {
        validate_test_target(repository, &scenario.id, target)?;
    }
    if scenario.implementation_status == ImplementationStatus::Passing {
        ensure(
            !scenario.test_targets.is_empty(),
            format!("passing scenario {} has no executable test", scenario.id),
        )?;
        let evidence = scenario
            .evidence_bundle
            .as_ref()
            .ok_or_else(|| format!("passing scenario {} has no evidence bundle", scenario.id))?;
        ensure(
            repository.join(evidence).is_file(),
            format!(
                "passing scenario {} evidence bundle does not exist: {evidence}",
                scenario.id
            ),
        )?;
        validate_aggregate_evidence(
            repository,
            ledger,
            scenario,
            evidence,
            coverage_ledger_hash,
            workspace_source_hash,
        )?;
    }
    Ok(())
}

fn validate_aggregate_evidence(
    repository: &Path,
    ledger: &CoverageLedger,
    scenario: &ScenarioCoverage,
    evidence_path: &str,
    coverage_ledger_hash: &Sha256Digest,
    workspace_source_hash: &Sha256Digest,
) -> Result<(), String> {
    let evidence_text = read(&repository.join(evidence_path))?;
    let evidence: AggregateEvidence = serde_json::from_str(&evidence_text)
        .map_err(|error| format!("invalid evidence bundle {evidence_path}: {error}"))?;
    ensure(
        evidence.schema_version == 1,
        format!("{} evidence schema is unsupported", scenario.id),
    )?;
    ensure(
        evidence.scenario_id == scenario.id,
        format!("{} evidence scenario ID does not match", scenario.id),
    )?;
    ensure(
        evidence.status == EvidenceStatus::Passing,
        format!("{} evidence does not have passing status", scenario.id),
    )?;
    ensure(
        evidence.execution_profile == scenario.execution_profile,
        format!("{} evidence execution profile does not match", scenario.id),
    )?;
    ensure(
        &evidence.coverage_ledger_hash == coverage_ledger_hash,
        format!(
            "{} evidence was generated from a different coverage ledger",
            scenario.id
        ),
    )?;
    ensure(
        &evidence.workspace_source_hash == workspace_source_hash,
        format!(
            "{} evidence was generated from different workspace sources",
            scenario.id
        ),
    )?;
    let profile = ledger
        .execution_profiles
        .get(&scenario.execution_profile)
        .ok_or_else(|| format!("{} execution profile is missing", scenario.id))?;
    let required = ledger
        .evidence_profiles
        .get(&profile.evidence_profile)
        .ok_or_else(|| format!("{} evidence profile is missing", scenario.id))?
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let claimed_required = evidence
        .required_evidence
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let observed = evidence
        .observed_evidence
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    ensure(
        required == claimed_required,
        format!(
            "{} evidence requirement set does not match its profile",
            scenario.id
        ),
    )?;
    ensure(
        required.is_subset(&observed) && evidence.missing_evidence.is_empty(),
        format!(
            "{} evidence is missing required artifact kinds",
            scenario.id
        ),
    )?;
    ensure(
        evidence.targets.len() == scenario.test_targets.len(),
        format!("{} evidence target count does not match", scenario.id),
    )?;
    for (target, result) in scenario.test_targets.iter().zip(&evidence.targets) {
        ensure(
            target.package == result.package
                && target.test_target == result.test_target
                && target.test_function == result.test_function,
            format!(
                "{} evidence target order or identity does not match",
                scenario.id
            ),
        )?;
        ensure(
            result.status == EvidenceStatus::Passing && result.exit_code == Some(0),
            format!("{} evidence contains a failed target", scenario.id),
        )?;
        ensure(
            result.duration_ms > 0,
            format!("{} evidence target duration is invalid", scenario.id),
        )?;
        let expected_source = format!("crates/{}/tests/{}.rs", target.package, target.test_target);
        ensure(
            result.source_path == expected_source,
            format!("{} evidence source path does not match", scenario.id),
        )?;
        let source = fs::read(repository.join(&result.source_path)).map_err(|error| {
            format!(
                "could not read evidence source {}: {error}",
                result.source_path
            )
        })?;
        ensure(
            Sha256Digest::hash_bytes(&source) == result.source_hash,
            format!("{} evidence source hash is stale", scenario.id),
        )?;
        ensure(
            !result.stdout_hash.as_str().is_empty() && !result.stderr_hash.as_str().is_empty(),
            format!("{} evidence target output hashes are missing", scenario.id),
        )?;
    }
    ensure(
        !evidence.target_evidence.is_empty(),
        format!("{} has no retained target evidence", scenario.id),
    )?;
    for file in evidence
        .target_evidence
        .iter()
        .chain(std::iter::once(&evidence.junit))
    {
        validate_evidence_file(repository, &scenario.id, file)?;
    }
    Ok(())
}

fn validate_evidence_file(
    repository: &Path,
    scenario_id: &str,
    file: &FileEvidence,
) -> Result<(), String> {
    let path = repository.join(&file.path);
    let bytes = fs::read(&path).map_err(|error| {
        format!(
            "{scenario_id} evidence file {} is missing: {error}",
            file.path
        )
    })?;
    ensure(
        Sha256Digest::hash_bytes(&bytes) == file.sha256,
        format!("{scenario_id} evidence file hash is stale: {}", file.path),
    )
}

fn validate_test_target(
    repository: &Path,
    scenario_id: &str,
    target: &TestTarget,
) -> Result<(), String> {
    ensure(
        !target.package.is_empty()
            && !target.test_target.is_empty()
            && !target.test_function.is_empty(),
        format!("{scenario_id} contains an incomplete test target"),
    )?;
    let path = repository
        .join("crates")
        .join(&target.package)
        .join("tests")
        .join(format!("{}.rs", target.test_target));
    let source = read(&path).map_err(|error| {
        format!(
            "{scenario_id} references missing test target {}: {error}",
            path.display()
        )
    })?;
    ensure(
        source.contains(&format!("fn {}(", target.test_function)),
        format!(
            "{scenario_id} references missing test function {} in {}",
            target.test_function,
            path.display()
        ),
    )
}

fn validate_reverse_mappings(
    features: &BTreeMap<String, bool>,
    normative_scenarios: &BTreeMap<String, Vec<String>>,
    covered_scenarios: &BTreeMap<&str, &ScenarioCoverage>,
    feature_to_scenarios: &BTreeMap<&str, BTreeSet<&str>>,
) -> Result<(), String> {
    let normative_features = normative_scenarios
        .values()
        .flatten()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    for feature in normative_features {
        ensure(
            feature_to_scenarios.contains_key(feature),
            format!("feature {feature} has no reverse scenario mapping"),
        )?;
    }

    for (feature, verified) in features {
        if !verified {
            continue;
        }
        let scenarios = feature_to_scenarios
            .get(feature.as_str())
            .ok_or_else(|| format!("verified feature {feature} has no required scenario"))?;
        for scenario_id in scenarios {
            let scenario = covered_scenarios.get(scenario_id).ok_or_else(|| {
                format!("verified feature {feature} maps to unknown scenario {scenario_id}")
            })?;
            ensure(
                scenario.activation == Activation::Required
                    && scenario.implementation_status == ImplementationStatus::Passing,
                format!("verified feature {feature} maps to non-passing scenario {scenario_id}"),
            )?;
        }
    }
    Ok(())
}

fn parse_features(document: &str) -> Result<BTreeMap<String, bool>, String> {
    let mut features = BTreeMap::new();
    for line in document.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("- [") {
            continue;
        }
        let tokens = code_tokens(trimmed);
        let Some(feature) = tokens.first() else {
            continue;
        };
        if !is_feature_id(feature) {
            continue;
        }
        let verified = trimmed.starts_with("- [x]") || trimmed.starts_with("- [X]");
        if features.insert(feature.clone(), verified).is_some() {
            return Err(format!("duplicate feature ID {feature}"));
        }
    }
    ensure(!features.is_empty(), "no feature IDs parsed")?;
    Ok(features)
}

fn parse_normative_scenarios(document: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut scenarios = BTreeMap::new();
    for line in document.lines() {
        if !line.trim_start().starts_with("| `E2E-") {
            continue;
        }
        let columns = line.split('|').collect::<Vec<_>>();
        ensure(
            columns.len() >= 4,
            format!("invalid normative scenario row: {line}"),
        )?;
        let scenario_tokens = code_tokens(columns[1]);
        let requirements = code_tokens(columns[2]);
        ensure(
            scenario_tokens.len() == 1 && !requirements.is_empty(),
            format!("invalid normative scenario mapping: {line}"),
        )?;
        let scenario_id = scenario_tokens[0].clone();
        if scenarios
            .insert(scenario_id.clone(), requirements)
            .is_some()
        {
            return Err(format!("duplicate normative scenario ID {scenario_id}"));
        }
    }
    ensure(!scenarios.is_empty(), "no normative E2E scenarios parsed")?;
    Ok(scenarios)
}

fn code_tokens(value: &str) -> Vec<String> {
    value
        .split('`')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, token)| token.to_owned())
        .collect()
}

fn is_feature_id(value: &str) -> bool {
    let Some((prefix, suffix)) = value.split_once('-') else {
        return false;
    };
    prefix
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_uppercase())
        && prefix
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        && suffix.len() >= 3
        && suffix
            .chars()
            .take(3)
            .all(|character| character.is_ascii_digit())
        && suffix
            .chars()
            .skip(3)
            .all(|character| character.is_ascii_uppercase())
}

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn ensure(condition: bool, message: impl Into<String>) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.into())
    }
}
