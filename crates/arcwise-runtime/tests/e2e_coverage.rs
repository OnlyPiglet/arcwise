use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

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

#[test]
fn coverage_ledger_matches_normative_docs_and_executable_evidence() -> Result<(), String> {
    let repository = repository_root();
    let feature_document = read(&repository.join("docs/feature-checklist.md"))?;
    let scenario_document = read(&repository.join("docs/e2e-testing.md"))?;
    let ledger_text = read(&repository.join("docs/e2e-coverage.json"))?;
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
    }
    Ok(())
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
