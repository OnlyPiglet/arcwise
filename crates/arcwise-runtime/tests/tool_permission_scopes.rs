use std::sync::Arc;

use arcwise_contracts::{
    CallRef, ExternalEffectState, PermissionAccess, PermissionRisk, PermissionScopeKind,
    PermissionTarget, PermissionTargetSource, RunId, Sha256Digest, ToolDescriptor, ToolEffectClass,
    ToolFailure, ToolOutcomeQueryFailure, ToolOutcomeQueryOutput, ToolOutcomeQueryRequest,
    ToolOutcomeQuerySupport, ToolOutput, ToolPermissionRequirement, ToolRequest, TurnId,
};
use arcwise_providers::CancellationToken;
use arcwise_runtime::{
    DefaultToolPermissionPolicy, ScriptedTool, ToolDispatchError, ToolExecutor,
    ToolPermissionPolicy, ToolPermissionRequest, ToolRegistry, ToolRegistryError,
};
use serde_json::json;

#[derive(Debug)]
struct ScopedTool;

impl ToolExecutor for ScopedTool {
    fn descriptor(&self) -> ToolDescriptor {
        ToolDescriptor {
            name: "scoped.inspect".to_owned(),
            argument_schema: json!({
                "type": "object",
                "required": ["paths", "endpoint"],
                "properties": {
                    "paths": {"type": "array", "items": {"type": "string"}},
                    "endpoint": {}
                },
                "additionalProperties": false
            }),
            effect_class: ToolEffectClass::ReadOnly,
            outcome_query_support: ToolOutcomeQuerySupport::Unsupported,
            permission_requirements: vec![
                requirement(
                    PermissionScopeKind::File,
                    PermissionAccess::Read,
                    PermissionTargetSource::Argument {
                        json_pointer: "/paths".to_owned(),
                    },
                    "inspect_inputs",
                ),
                requirement(
                    PermissionScopeKind::Network,
                    PermissionAccess::Connect,
                    PermissionTargetSource::Argument {
                        json_pointer: "/endpoint".to_owned(),
                    },
                    "fetch_metadata",
                ),
                requirement(
                    PermissionScopeKind::ThreadContext,
                    PermissionAccess::Read,
                    PermissionTargetSource::Literal {
                        value: "project.preferences".to_owned(),
                    },
                    "read_preferences",
                ),
                requirement(
                    PermissionScopeKind::Sandbox,
                    PermissionAccess::Execute,
                    PermissionTargetSource::Literal {
                        value: "strong".to_owned(),
                    },
                    "inspect_in_isolation",
                ),
            ],
        }
    }

    fn execute(
        &self,
        _request: &ToolRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutput, ToolFailure> {
        Err(ToolFailure {
            stable_code: "NOT_USED".to_owned(),
            safe_summary: "scope tests do not execute the Tool".to_owned(),
            external_effect_state: ExternalEffectState::NotDispatched,
            retryable: false,
        })
    }

    fn query_outcome(
        &self,
        _request: &ToolOutcomeQueryRequest,
        _cancellation: &CancellationToken,
    ) -> Result<ToolOutcomeQueryOutput, ToolOutcomeQueryFailure> {
        Err(ToolOutcomeQueryFailure {
            stable_code: "NOT_USED".to_owned(),
            safe_summary: "scope tests do not query Tool outcomes".to_owned(),
            retryable: false,
        })
    }
}

#[test]
fn registry_resolves_exact_resource_targets_from_validated_arguments() {
    let mut registry = ToolRegistry::new();
    assert!(registry.register(Arc::new(ScopedTool)).is_ok());
    let arguments = json!({
        "paths": ["src/lib.rs", "Cargo.toml"],
        "endpoint": "https://example.test/api"
    });

    let (descriptor, scope) = registry
        .resolve_permission_scope("scoped.inspect", &arguments)
        .into_valid();

    assert_eq!(descriptor.name, "scoped.inspect");
    assert_eq!(scope.tool_name, "scoped.inspect");
    assert_eq!(scope.effect_class, ToolEffectClass::ReadOnly);
    assert_eq!(
        scope.argument_hash,
        Sha256Digest::hash_bytes(&serde_json::to_vec(&arguments).into_valid())
    );
    assert_eq!(
        scope.targets,
        vec![
            target(
                PermissionScopeKind::Tool,
                PermissionAccess::Invoke,
                "scoped.inspect",
                "invoke_tool",
            ),
            target(
                PermissionScopeKind::File,
                PermissionAccess::Read,
                "src/lib.rs",
                "inspect_inputs",
            ),
            target(
                PermissionScopeKind::File,
                PermissionAccess::Read,
                "Cargo.toml",
                "inspect_inputs",
            ),
            target(
                PermissionScopeKind::Network,
                PermissionAccess::Connect,
                "https://example.test/api",
                "fetch_metadata",
            ),
            target(
                PermissionScopeKind::ThreadContext,
                PermissionAccess::Read,
                "project.preferences",
                "read_preferences",
            ),
            target(
                PermissionScopeKind::Sandbox,
                PermissionAccess::Execute,
                "strong",
                "inspect_in_isolation",
            ),
        ]
    );

    let request = ToolPermissionRequest {
        run_id: RunId::generate(),
        turn_id: TurnId::generate(),
        call_ref: CallRef::generate(),
        descriptor,
        permission_scope: scope,
    };
    assert_eq!(
        DefaultToolPermissionPolicy.decide(&request),
        Ok(arcwise_contracts::PermissionDecision::Ask)
    );
}

#[test]
fn default_policy_allows_a_read_only_tool_without_additional_resource_targets() {
    let mut registry = ToolRegistry::new();
    assert!(
        registry
            .register(Arc::new(ScriptedTool::new(
                "read.simple",
                json!({"type": "object", "additionalProperties": false}),
                ToolEffectClass::ReadOnly,
                Vec::new(),
            )))
            .is_ok()
    );
    let (descriptor, permission_scope) = registry
        .resolve_permission_scope("read.simple", &json!({}))
        .into_valid();
    let request = ToolPermissionRequest {
        run_id: RunId::generate(),
        turn_id: TurnId::generate(),
        call_ref: CallRef::generate(),
        descriptor,
        permission_scope,
    };

    assert_eq!(
        DefaultToolPermissionPolicy.decide(&request),
        Ok(arcwise_contracts::PermissionDecision::Allow)
    );
}

#[test]
fn registry_rejects_duplicate_permission_declarations_even_when_purpose_differs() {
    let first = requirement(
        PermissionScopeKind::File,
        PermissionAccess::Read,
        PermissionTargetSource::Argument {
            json_pointer: "/path".to_owned(),
        },
        "first_purpose",
    );
    let mut duplicate = first.clone();
    duplicate.purpose = "second_purpose".to_owned();
    let tool = ScriptedTool::new(
        "read.duplicate_scope",
        json!({
            "type": "object",
            "properties": {"path": {"type": "string"}},
            "required": ["path"],
            "additionalProperties": false
        }),
        ToolEffectClass::ReadOnly,
        Vec::new(),
    )
    .with_permission_requirements(vec![first, duplicate]);
    let mut registry = ToolRegistry::new();

    assert_eq!(
        registry.register(Arc::new(tool)),
        Err(ToolRegistryError::InvalidPermissionRequirement)
    );
}

#[test]
fn registry_rejects_duplicate_targets_resolved_from_different_arguments() {
    let tool = ScriptedTool::new(
        "read.duplicate_target",
        json!({
            "type": "object",
            "properties": {
                "primary": {"type": "string"},
                "secondary": {"type": "string"}
            },
            "required": ["primary", "secondary"],
            "additionalProperties": false
        }),
        ToolEffectClass::ReadOnly,
        Vec::new(),
    )
    .with_permission_requirements(vec![
        requirement(
            PermissionScopeKind::File,
            PermissionAccess::Read,
            PermissionTargetSource::Argument {
                json_pointer: "/primary".to_owned(),
            },
            "inspect_primary",
        ),
        requirement(
            PermissionScopeKind::File,
            PermissionAccess::Read,
            PermissionTargetSource::Argument {
                json_pointer: "/secondary".to_owned(),
            },
            "inspect_secondary",
        ),
    ]);
    let mut registry = ToolRegistry::new();
    assert!(registry.register(Arc::new(tool)).is_ok());

    assert_eq!(
        registry.resolve_permission_scope(
            "read.duplicate_target",
            &json!({"primary": "src/lib.rs", "secondary": "src/lib.rs"}),
        ),
        Err(ToolDispatchError::PermissionTargetInvalid)
    );
}

#[test]
fn registry_rejects_empty_or_non_string_permission_targets() {
    let mut registry = ToolRegistry::new();
    assert!(registry.register(Arc::new(ScopedTool)).is_ok());

    for arguments in [
        json!({"paths": [""], "endpoint": "https://example.test"}),
        json!({"paths": ["src/lib.rs"], "endpoint": {"host": "example.test"}}),
    ] {
        assert_eq!(
            registry.resolve_permission_scope("scoped.inspect", &arguments),
            Err(ToolDispatchError::PermissionTargetInvalid)
        );
    }
}

fn requirement(
    kind: PermissionScopeKind,
    access: PermissionAccess,
    target: PermissionTargetSource,
    purpose: &str,
) -> ToolPermissionRequirement {
    ToolPermissionRequirement {
        kind,
        access,
        target,
        purpose: purpose.to_owned(),
        risk: PermissionRisk::Standard,
    }
}

fn target(
    kind: PermissionScopeKind,
    access: PermissionAccess,
    value: &str,
    purpose: &str,
) -> PermissionTarget {
    PermissionTarget {
        kind,
        access,
        value: value.to_owned(),
        purpose: purpose.to_owned(),
        risk: PermissionRisk::Standard,
    }
}

trait IntoValid<T> {
    fn into_valid(self) -> T;
}

impl<T, E: std::fmt::Display> IntoValid<T> for Result<T, E> {
    fn into_valid(self) -> T {
        match self {
            Ok(value) => value,
            Err(error) => abort_with(&error.to_string()),
        }
    }
}

fn abort_with(message: &str) -> ! {
    eprintln!("{message}");
    std::process::abort();
}
