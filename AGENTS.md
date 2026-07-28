# Arcwise Engineering Rules

## Product Direction

Arcwise is a provenance-first expert-work framework. The name combines trace-graph arcs with expert judgment; the product promise is "Expert work, evidence attached." It has two product surfaces:

- Arcwise OSS exposes the public runtime, extension contracts, provenance/session infrastructure, SDK, and the only open-source end-user client: the TUI.
- Arcwise Desktop is proprietary. The current client is a native macOS 26+ SwiftUI application for Apple Silicon. A native Windows client is planned later.
- Arcwise Commercial Capabilities is a separate proprietary repository and registry for selected Experts, ExpertTeams, Skills, Tools, and evaluation assets.

Both products consume the same public runtime contracts. Proprietary clients must not fork core Agent Loop, Tool, Skill, LLM, Voice Session, Session/Thread Context, or Provenance semantics.

Real-time voice semantics are public Runtime contracts. `arcwise-voice` owns Voice Session, STT/TTS, milestone briefs, barge-in, and audio provenance. Proprietary Desktop code owns only native microphone/speaker I/O, permissions, and presentation; it must not generate untracked spoken summaries.

Arcwise is independently designed. `pi` and AgentScope are comparative references only; neither is a runtime dependency, compatibility target, or architectural blueprint.

The public execution core is a Rust 2024 workspace. The Agent Loop, Voice Session, TUI, runtime helper, contracts, persistence, provenance, artifacts, policy, and sandbox supervisor are implemented once in Rust. The native macOS UI remains SwiftUI. A narrow public Swift bridge may call Apple Containerization because its official embedding API is Swift-only; it must not contain domain decisions.

The architecture source of truth is `docs/architecture.md`. Update it in the same change whenever edition boundaries, module ownership, protocols, persistence semantics, technology choices, or product direction change.

## Engineering Rules

1. Fail fast. Do not add fallback logic that swallows errors or hides invalid state.
2. Fix causes, not symptoms. Do not add narrow patches that leave the underlying invariant broken.
3. Make failures observable. Critical paths must emit structured logs and trace events with `thread_id`, `run_id`, `turn_id`, and relevant resource IDs.
4. Design for debugging and traceability. Inputs, outputs, state transitions, tool calls, model calls, process boundaries, and provenance validation must be reconstructable.
5. Keep living documentation. `docs/architecture.md` is the single source of truth and must evolve with the code.
6. Do not break mainline. Create a `codex/` branch before large refactors or experimental implementation work.
7. Treat E2E automation as a delivery gate. Every activated feature must map to required automated scenarios for success, failure, cancellation, recovery, replay, and observability where applicable. A feature is not verified until its required scenarios pass and retain machine-readable evidence; follow `docs/e2e-testing.md`.

## Rust Core Rules

- Pin the Rust toolchain in `rust-toolchain.toml`, commit `Cargo.lock`, and treat dependency or MSRV changes as reviewed architecture changes.
- `arcwise-contracts` Rust types generate canonical public schemas. Generated Swift, TypeScript, and C# bindings are consumers, never alternate domain models.
- Keep Runtime state transitions single-owner and event-driven. Async workers return typed results and never mutate shared domain state behind the reducer.
- Treat the append-only Canonical Event Ledger as the source of truth. Messages, Run state, Team state, Trace, and UI views are deterministic projections; do not create writable shadow truth.
- Persist domain-relevant user actions and input acquisition provenance. Typed, pasted, voice-transcribed, quoted, and file/Source/Artifact-referenced contributions must remain distinguishable by range and linked to immutable targets; clients submit intents and never write ledger facts directly.
- Persist one typed termination record for every Run. Normal completion, user-requested stop, model/tool/policy/provenance failure, budget/deadline exhaustion, runtime abort, and dependency loss must remain distinguishable and retain their initiating actor, error/call references, checkpoint, timing, and external side-effect status. A stopped Run must not implicitly close its Thread/Session or Voice Session.
- Keep Model Context, persistent Thread Context, Sandbox Workspace, and Artifact Store as separate domains. Context compression/offload must preserve lineage to original events and evidence.
- Lifecycle Observers are read-only. Mutators must be snapshot-authorized, deterministically ordered, traced, and followed by schema, permission, provenance, and publication revalidation.
- Keep high-volume audio frames on the versioned binary audio transport; persist segment hashes, final transcripts, Spoken Briefs, TTS records, alignments, and playback acknowledgements in the Event Ledger.
- Forbid `unsafe` by default. Isolate required FFI/system code in audited boundary crates with documented invariants and tests.
- Do not use `unwrap` or `expect` for user, provider, protocol, package, storage, or sandbox input. Return typed errors with trace identifiers.
- Do not load third-party Rust dynamic libraries into the Runtime. Use versioned WIT/WASI components or explicit out-of-process protocols.
- Treat the Runtime Base Agent Policy as a versioned public resource. Record its hash in every Run and enforce its rules in Rust validators; prompts are not a security boundary.

## Edition Boundaries

- Keep open-source and proprietary source in separate repositories. Never commit proprietary desktop implementation into the public repository.
- Keep core capabilities in public packages. License checks, desktop updates, and proprietary UI services stay outside the public runtime.
- The canonical Runtime Protocol and persisted provenance/session formats are public and versioned.
- Desktop clients consume released public runtime artifacts and generated protocol types; they do not import unpublished runtime internals.
- Private Experts, Tools, or Skills may exist, but they use the same public extension contracts as community packages.
- `ExpertTeam` orchestration semantics stay public. Private team manifests, member instructions, private dependencies, and evals live in the private capability repository, never in the Desktop UI repository.
- Every team member run, handoff, shared-memory write, and synthesis step must be represented in the public Trace/Provenance model.
- Every Thread has versioned persistent context. Context writes are append-only events, branch with copy-on-write isolation, use optimistic revision checks, and remain exportable through the public Session format.
- Thread Context is an origin when used, not external evidence by itself. Reads that influence a model call or output must reference the exact context revision in Trace.
- Sandbox and Artifact lifecycle are public Runtime semantics. Isolation failures must fail closed; a required sandbox never falls back to host execution.
- Do not use `isFinal`. Artifacts separately record `role` (`intermediate` or `deliverable`), lifecycle `status`, and `audience`. Only a validated `deliverable` may become `published`.
- Expert, Skill, Tool, LLM, and private Team packages cannot override the Runtime Base Agent Policy or its Rust enforcement gates.
- Capability Groups may only activate subsets already resolved in the immutable Run Snapshot. Installing or authorizing a new capability requires a new snapshot.
- Permission and external-execution pauses are persisted `PendingInteraction` records. Resume only from a validated checkpoint; approval never bypasses argument, sandbox, or provenance validation.
- Team members have independent Run state, event streams, Model Context, and sandbox leases. Sharing occurs only through typed handoffs, authorized team memory, or immutable Source/Artifact references.
- Voice may activate only pre-resolved STT/TTS/voice resources in the Run Snapshot. A spoken update is generated only for an eligible completed milestone, validated before playback, and never treated as external evidence by itself.
- Do not degrade TUI correctness, provenance coverage, or error visibility to manufacture commercial differentiation.
- Do not claim that an open-source license prevents third parties from building alternative GUI clients. Protect the official Desktop product through private source, signed distribution, services, and trademark policy.

## macOS UI Rules

- The current desktop target is `arm64` Apple Silicon with macOS 26+.
- Use Source Han Sans SC (SIL OFL 1.1) for all product-owned Desktop text and exports, including navigation and control labels; use Source Han Mono only for code and aligned technical values, following `assets/brand/README.md`. macOS-owned text keeps the system font and TUI output uses the terminal font. Do not redistribute Apple system fonts, fetch fonts from runtime CDNs, or add font binaries without their upstream copyright and license notices.
- Apply the interface type roles in `assets/brand/README.md` consistently across navigation, section labels, project and task rows, controls, metadata, disabled states, reading surfaces, and code. Long list text must truncate accessibly instead of shrinking, clipping, or overflowing.
- Use the canonical light mineral palette from `assets/brand/README.md`: mineral white for product-owned content canvases, published ink for text/final artifacts, trace green for lineage, source blue for evidence, sage for secondary relationships, and expert coral for expert synthesis or decisions requiring attention.
- Consume the semantic color roles in `assets/brand/README.md` from one shared Desktop theme definition. Feature views must not add raw RGB values or local aliases. Use the darker semantic text variants for small colored text; accent variants are for icons, paths, and larger marks only.
- Apply brand colors semantically and sparingly. Keep large surfaces neutral; do not create a teal-, blue-, or coral-dominated interface, decorative gradients, or a separate dark brand identity.
- System error, warning, success, focus, selection, and accessibility behavior remains authoritative. Brand colors must not override platform semantics or reduce contrast.
- Use native SwiftUI scenes and controls first: `WindowGroup`, `Settings`, `NavigationSplitView`, toolbar, commands, `searchable`, and inspector.
- Let macOS provide Liquid Glass for sidebar, toolbar, sheets, and inspector. Do not paint opaque backgrounds, custom blur layers, or fake glass behind system surfaces.
- Use custom `glassEffect` only for product-specific interactive surfaces. Nearby glass elements share one `GlassEffectContainer`; tint communicates meaning.
- Keep the trace-text AppKit bridge narrow. SwiftUI owns artifact and selection state; `NSTextView`/TextKit owns text layout and native selection only.
- Support pointer, keyboard, menus, window resizing, Reduce Transparency, Increase Contrast, and VoiceOver from the first usable UI.
- Do not introduce Electron, Catalyst, Flutter, or a shared cross-platform UI abstraction for the macOS client.
- Use AVFoundation for native capture/playback. Keep microphone activity continuously visible, stop capture on every stop/disconnect/permission-loss path, and do not implement background listening or a wake word in v1.
- Negotiate duplex and echo-control capabilities before enabling automatic barge-in. Fail or explicitly use the resolved half-duplex policy when requirements are unmet; never treat TTS speaker echo as user speech.
- Use familiar microphone, play, pause, and stop icons with tooltips. Do not use decorative voice orbs or fake waveforms; any level visualization must reflect actual samples and respect Reduce Motion.

## Provenance Invariants

- Every published text range, structured node, and selectable media region has complete origin coverage.
- Every externally verifiable factual claim has evidence or an explicit `unsupported` status.
- A model call is an origin, never external evidence by itself.
- Source IDs, evidence IDs, and trace edges are validated before publication. Unknown or unauthorized references are hard errors.
- Compaction, summarization, client switching, and export must preserve lineage to original events and sources.
- Stream deltas are provisional. A complete Message must be reconstructable from a valid `start -> delta* -> end` event fold.
- STT partials are transient and cannot trigger a Turn. Final transcripts preserve UserAudio/STT lineage; corrections create HumanEdit revisions.
- Every audible Agent segment references validated spoken text. Audio temporal ranges map through real provider alignment or a conservative whole-segment mapping; never fabricate word timestamps.
- Do not request, store, export, or expose private model chain-of-thought. Persist concise user-visible rationale and trace-linked events instead.
- Published artifacts are immutable. Corrections create a new revision linked to the previous artifact.
- Sandbox files and streamed drafts are not Artifacts. Imported content becomes addressable only after hashing and sealing; deliverables retain lineage to every adopted intermediate Artifact.

## Error Handling

- Tool execution throws or returns an explicit typed failure; it must not return plausible success content after failure.
- Strict provenance validation failure prevents publication.
- Protocol parse, schema, sequence, helper lifecycle, and compatibility failures are explicit errors.
- Audio permission, device, channel, sequence, buffer, STT, Brief validation, TTS, alignment, and playback acknowledgement failures are explicit; do not silently switch providers or continue with dropped frames.
- Logs must not contain secrets or unrestricted source bodies. Store references and hashes where possible.
- Do not report a problem as fixed when evidence is insufficient. Add diagnostics and state what remains unknown.
