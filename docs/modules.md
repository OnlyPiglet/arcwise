# Arcwise 模块定义

状态：Draft v1.0  
日期：2026-07-28  
上位架构：[architecture.md](architecture.md)

本文集中定义 Arcwise 当前规划中的全部软件模块。`docs/architecture.md` 仍是产品方向、架构边界和协议语义的单一事实源；本文是它的模块级展开，用于代码落地、接口评审、任务拆分和依赖检查。若两者冲突，以 `docs/architecture.md` 为准，并应在同一变更中消除冲突。

当前公共仓库尚未建立 Rust workspace。以下标题定义逻辑所有权，不要求每个标题对应一个 crate，也不表示代码已经完成。

首版物理结构只有四个 crate：

| Crate | 当前拥有 | 暂不拥有 |
| --- | --- | --- |
| `arcwise-contracts` | 公共 ID、command、event、typed error、schema generation | reducer、SQLite、provider 实现、UI |
| `arcwise-runtime` | Engine、Tools、Context、Store、Lifecycle、Validation 六个内部 module | Voice、Team、Thread Context、通用插件系统 |
| `arcwise-providers` | 第一个 LLM provider adapter 和 wire conversion | Run policy、Context ownership、发布判断 |
| `arcwise-tui` | 输入、事件展示、错误和来源导航的最小交互 | Runtime 状态迁移和 provider 特例 |

其余职责先作为 `arcwise-runtime` 内部 module；达到 `architecture.md` 3.6 的拆分条件后才抽取。禁止依据本文预建空 crate。

## 1. 模块划分规则

每个模块只拥有一种主要变化原因：协议类型、领域状态机、外部适配、持久化或展示。任何模块不得同时拥有 Canonical Event Ledger、Model Context、Thread Context、Execution Workspace 和 Artifact Store 中两个以上状态域的写权限。

模块定义使用以下字段：

- **定位**：模块存在的原因和唯一主要职责。
- **拥有**：由该模块定义并负责演进的类型、状态机或资源。
- **输入**：模块接受的命令、配置或引用。
- **输出**：模块返回的 typed result、事件或不可变引用。
- **依赖**：允许直接引用的模块；未列出的依赖需先做架构评审。
- **持久化**：模块能写入的存储边界。
- **失败**：必须显式暴露的错误类别。
- **禁止**：即使实现方便也不能放入该模块的职责。

公共 Rust crate 使用 `arcwise-*` 包名。文中简写如 `contracts` 仅用于叙述，不代表另一个包。

## 2. 仓库级模块

### 2.1 `arcwise` 公共仓库

**定位**：Arcwise 唯一公共执行核心，包含 Runtime、TUI、扩展契约、Session、Provenance、Voice、Sandbox supervisor 和公开 SDK。

**拥有**：公开领域模型、状态机、wire/storage schema、协议兼容性、公共能力包格式和 conformance fixtures。

**发布物**：

- `arcwise` TUI；
- `arcwise-runtime` helper；
- `arcwise-sandboxd` supervisor；
- Rust SDK 与各公共 crate；
- JSON Schema、WIT、可选 TypeScript bindings；
- Apple Containerization 窄桥、sandbox image lock、SBOM 和兼容矩阵。

**禁止**：Desktop 源码、license/update 逻辑、私有 registry credential、商业 Expert/Team 源码，以及仅为某个私有客户端存在的 Runtime 分支。

### 2.2 `arcwise-desktop` 私有仓库

**定位**：官方原生桌面客户端及其商业系统集成。当前只实现 macOS 26+ / Apple Silicon，Windows 目录仅预留。

**拥有**：原生窗口与交互、音频设备 I/O、Keychain/Credential Manager、签名更新、授权展示和客户端诊断导出。

**输入**：已发布公共 Runtime 二进制、生成协议类型、公共 schema、签名商业 package metadata。

**禁止**：复制 Agent Loop、Tool/Skill/LLM/Voice Session 语义，修改来源事实，绕过 publication gate，或保存商业能力源码。

### 2.3 `arcwise-commercial-capabilities` 私有仓库

**定位**：商业 Expert、ExpertTeam、Skill、Tool、知识配置和私有评测资产的开发与签名发布。

**拥有**：私有 manifest source、成员指令、私有依赖、评测数据、registry catalog 和 package 构建流水线。

**依赖**：只能依赖公共 Expert/Team/Tool/Skill/WIT contracts。

**禁止**：依赖 Desktop view、license UI 或未发布 Runtime internals；不得建立另一套团队编排器或来源模型。

## 3. 公共可执行程序

### 3.1 `bins/arcwise`

**定位**：Arcwise OSS 的唯一开源最终用户客户端，即 Ratatui TUI executable。

**拥有**：进程启动参数、终端生命周期、命令分派、键盘输入入口和顶层 TUI composition。

**输入**：用户输入、项目路径、公开配置，以及 `arcwise-sdk` 产生的投影和事件流。

**输出**：向 SDK 提交 typed command；向终端渲染 Message、Run、Artifact、Source、Trace、Voice 和错误状态。

**依赖**：`arcwise-tui`、`arcwise-sdk`、`arcwise-contracts`、`arcwise-observability`。

**失败**：终端初始化/恢复失败、配置解析失败、SDK 启动失败、事件序列错误。退出前必须尽力恢复终端状态，但不得把 Runtime 失败显示成空回答。

**禁止**：直接访问 Runtime 数据库、执行 Tool、解析 Expert、重建来源规则或自行发布 Artifact。

### 3.2 `bins/arcwise-runtime`

**定位**：供 Desktop 和外部客户端使用的薄 NDJSON-RPC Runtime host。

**拥有**：stdio transport、handshake、frame codec、请求关联、协议版本协商、durable event subscribe/ACK/replay、进程退出语义和可选继承式 binary audio channel 的建立。

**输入**：版本化 RPC request、取消信号、交互恢复输入、audio channel negotiation。

**输出**：RPC response、ordered Runtime event、typed protocol error、helper health/exit status。

**依赖**：`arcwise-sdk`、`arcwise-contracts`、`arcwise-observability`；业务执行全部委托 SDK。

**持久化**：无领域持久化，只能写 transport 诊断；Session 数据由 SDK 内的公共模块持有。

**失败**：握手不兼容、frame/schema 无效、commit position/Thread sequence/ACK 冲突、客户端断开、SDK fatal error。协议错误必须包含 request/resource ID、command ID、client cursor 和兼容性信息。

**禁止**：Expert routing、权限决策、Tool 执行、Artifact 校验、license 检查和 Desktop 特例。

### 3.3 `bins/arcwise-sandboxd`

**定位**：隔离执行 supervisor 和 Artifact candidate importer 的独立进程边界。

**拥有**：sandbox provider 生命周期、profile 执行、资源审计、网络 broker、workspace 清理、输出枚举和导入前检查。

**输入**：已由 Runtime 授权并完成 schema 校验的 execution request、`SandboxProfile`、只读 Source/Artifact mounts、精确 image digest。

**输出**：`SandboxExecutionRecord`、stdout/stderr 引用、violation event、`ArtifactCandidateId` 或 typed failure。

**依赖**：`arcwise-contracts`、`arcwise-sandbox`、`arcwise-artifacts`、`arcwise-policy`、`arcwise-storage`、`arcwise-observability`；macOS strong-vm provider 经 `apple-container-bridge` 调用系统能力。

**失败**：profile 无法完整实施、bridge/helper 崩溃、资源超限、越权网络/文件访问、恶意 symlink、输出导入/hash 失败。任何 required sandbox 失败都不得转到宿主执行。

**禁止**：判断 candidate 是 intermediate 还是 deliverable、替 Runtime 发布 Artifact、扩大权限、接受未固定 image 或直接读取任意宿主路径。

## 4. 基础契约与内核

### 4.1 `arcwise-contracts`

**定位**：所有公开 wire、storage 和跨 crate 领域类型的 canonical Rust source。

**拥有**：强类型 ID、版本号、时间戳、hash、resource refs、command/event DTO、公开 error enum、状态 enum、schema annotations 和兼容性声明。

**输入**：无业务输入；接受由 schema generation tests 验证的 Rust 类型定义。

**输出**：Serde wire types、Schemars JSON Schema snapshot、供 WIT/Swift/TypeScript/C# 生成器使用的 canonical schema。

**依赖**：仅稳定的序列化、schema、UUID、时间和 hash 基础库；不能依赖任何上层 Arcwise crate。

**持久化**：不执行 I/O。生成的 schema snapshot 存放于 `protocol/schemas/`。

**失败**：未知 enum variant、格式错误 ID、非 canonical 时间/hash、版本不兼容和 schema generation drift。

**禁止**：provider adapter、数据库、UI、策略决定、默认容错或带副作用逻辑。Swift/TypeScript/C# 类型不得成为替代定义源。

### 4.2 `arcwise-kernel`

**定位**：不含产品策略的确定性运行原语。

**拥有**：可注入 clock、ID generator、sequence allocator、生命周期原语、typed command/result envelope、reducer 基础接口和 cancellation primitives。

**输入**：明确 clock/ID source、上一状态和 typed command。

**输出**：新状态、domain event proposal 或 typed invariant failure。

**依赖**：`arcwise-contracts`。

**持久化**：无；只提供确定性计算和边界接口。

**失败**：时钟倒退、重复 ID、非法序列、生命周期非法迁移。

**禁止**：产品权限、LLM/Tool 选择、数据库 schema、网络或 UI 逻辑。

## 5. 事实账本与存储

### 5.1 `arcwise-events`

**定位**：append-only Canonical Event Ledger，以及所有领域视图的确定性 fold/checkpoint 基础。

**拥有**：event envelope、跨 Thread `commit_position`、Thread sequence/hash chain、command idempotency admission、append transaction、durable subscribe/ACK/replay、fold registry、checkpoint metadata 和 projection rebuild。

**输入**：带 command ID/idempotency key、`thread_id`、`run_id`、`turn_id`、expected sequence/revision 的 validated command 和 domain event batch。

**输出**：committed command result、全局 commit positions、projection update、checkpoint reference、ACK/replay result、idempotency/sequence/revision conflict。

**依赖**：`arcwise-contracts`、`arcwise-kernel`、`arcwise-storage`、`arcwise-observability`。

**持久化**：唯一可追加 Event Ledger；checkpoint 只是可删除重建的派生数据，不是第二事实源。

**失败**：command idempotency conflict、追加事务失败、commit position/sequence gap 或 duplicate、ACK/cursor 无效、checksum 不符、checkpoint 与 ledger 不一致、projection fold 失败。失败时不得推进内存投影或返回 command accepted。

**禁止**：改写/删除历史事件、直接执行 Tool、把投影作为可写真相，或因坏事件跳过重放。

### 5.2 `arcwise-storage`

**定位**：SQLite、content-addressed blob 和 migration 的纯存储适配层。

**拥有**：事务抽象、连接管理、schema migration、blob put/get、atomic rename、integrity check 和 retention primitives。

**输入**：上层提供的已编码 record、digest、事务边界和查询规格。

**输出**：持久化结果、原始 record/blob、storage metrics 或 typed storage failure。

**依赖**：`arcwise-contracts`、`arcwise-observability`；不得依赖 Runtime/Session/Artifact 的策略实现。

**持久化**：`events.sqlite`、`projections.sqlite`、`context.sqlite`、`artifacts.sqlite`、`blobs/sha256` 等物理介质；逻辑所有权仍属于调用模块。

**失败**：I/O、SQLite transaction、migration、corruption、digest mismatch、disk full、permission denied。不得用空记录或旧 cache 掩盖失败。

**禁止**：决定 Artifact 是否发布、Context 冲突策略、Event 合法性或 retention 业务规则。

## 6. 模型、工具与能力资源

### 6.1 `arcwise-llm`

**定位**：LLM provider gateway、model catalog 和标准化 streaming adapter。

**拥有**：provider trait、model capability descriptor、request mapping、stream decoder、usage accounting、retry attempt records 和 provider error normalization。

**输入**：完整 `ModelCallRequest`、已解析 model ref、参数、credential handle、取消信号和 retry policy。

**输出**：`model_call_id`、`start -> delta* -> end` 事件、tool call proposal、usage、provider metadata 或 typed model failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-observability`；credential 只能通过 opaque broker handle 获取。

**持久化**：自身不拥有事实存储；每次 attempt 由调用者写入 Event Ledger。受控 raw response 仅能以 hash 或加密 blob ref 留存。

**失败**：认证、rate limit、timeout、transport、provider protocol、stream truncation、unsupported capability、usage parse。重试必须由显式 policy 触发并留下每次 attempt。

**禁止**：Expert routing、来源校验、静默换模型/provider、把 model output 当 Evidence，或保存 credential 明文。

### 6.2 `arcwise-tools`

**定位**：Tool registry、输入校验、授权预检、执行调度和 Observation 标准化。

**拥有**：Tool descriptor/trait、schema registry、ToolCall/ToolOutcome、execution target selection request 和 Observation construction rules。

**输入**：已锁定 Tool ref、结构化 arguments、Run Snapshot、policy decision、sandbox/trusted-host authorization。

**输出**：`Result<ToolResult<TDetails>, ToolFailure>`、Observation、Source/Evidence refs、usage 和 tool lifecycle events。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-sandbox`、`arcwise-artifacts`、`arcwise-observability`。

**持久化**：不直接写数据库；通过 Runtime/Event Ledger 提交事件，输出文件通过 Artifact importer 处理。

**失败**：未知 Tool/version、argument schema、permission、sandbox、timeout、cancel、provider、output schema、Observation hash。失败分支不能携带貌似成功的 content。

**禁止**：绕过 Sandbox、执行未在 Snapshot 中的 Tool、静默使用旧缓存、生成最终回答或直接发布 Artifact。

### 6.3 `arcwise-skills`

**定位**：Skill package discovery、解析、验证、版本锁定和 prompt segment 编译。

**拥有**：`SkillResource`、manifest parser、content hash、dependency/allowed-tool validation、instruction compiler 和 source metadata。

**输入**：package ref、manifest/files、semver constraint、ResolvedPolicy 和 Expert dependency request。

**输出**：锁定版本的 `ResolvedSkill`、canonical prompt segment、Source/Trace metadata 或 typed resolution failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-storage`、`arcwise-observability`。

**持久化**：可缓存内容寻址 package，但精确 hash 必须进入 `RunSnapshot.resource_lock`。

**失败**：缺包、版本冲突、hash/signature、manifest/schema、工具越权、Base Policy 冲突。

**禁止**：执行副作用、动态扩大能力、覆盖 Base Agent Policy 或在 Run 中漂移版本。

### 6.4 `arcwise-experts`

**定位**：单 Expert manifest、registry、意图路由和依赖解析。

**拥有**：Expert schema、routing rules、model/tool/skill/output/voice/budget declarations、resolution algorithm 和 package provenance。

**输入**：用户入口意图或显式 Expert ref、registry snapshot、project/user policy、可用 provider catalog。

**输出**：`ExpertExecutionSnapshot`、resolution trace、缺失/冲突报告。

**依赖**：`arcwise-contracts`、`arcwise-llm` 的 catalog types、`arcwise-tools`/`skills` 的 descriptors、`arcwise-policy`、`arcwise-storage`。

**持久化**：registry/package cache；Run 使用精确版本/hash 的不可变快照。

**失败**：路由歧义、依赖无解、签名/兼容性、模型能力不足、权限或输出契约冲突。

**禁止**：拥有 Agent Loop、直接调用模型/Tool、在 Run 中更换依赖或加入 Desktop license 分支。

### 6.5 `arcwise-teams`

**定位**：ExpertTeam manifest、成员图、handoff、team memory、协调与 synthesis 规则。

**拥有**：Team schema、`team_run_id`/`member_run_id` 关系、allowed handoff graph、typed inbox、append-only team memory、completion/failure policy 和 synthesizer eligibility。

**输入**：已解析 Team manifest、成员 snapshots、成员 events/artifacts、预算、handoff command。

**输出**：成员调度 command、handoff event、team memory entry、completion decision、synthesis input set 或 typed team failure。

**依赖**：`arcwise-contracts`、`arcwise-experts`、`arcwise-events`、`arcwise-policy`、`arcwise-provenance`、`arcwise-observability`。

**持久化**：成员状态、handoff 和 memory 全部作为 Event Ledger 事件；成员 workspace 不共享。

**失败**：非法拓扑/接收者、成员失败、预算耗尽、memory revision/schema、缺失 required member、非法 synthesizer、来源 coverage 不足。

**禁止**：模型临时发明成员、递归建队、隐式共享 mutable workspace/context、静默跳过失败成员，或让普通成员产出 Team deliverable。

## 7. 执行、上下文与扩展

### 7.1 `arcwise-runtime`

**定位**：唯一 Agent Loop 和 Run/Turn orchestration owner。

**拥有**：Run/Turn 状态机、`RunSnapshot` 创建与冻结、command queue、single-owner reducer、模型/工具循环、暂停/恢复协调、Artifact intent 流程和 milestone eligibility 触发。

**输入**：用户 final input、版本化 UserActionIntent 与 InputContribution、resolved entrypoint、Session/Context refs、client command、worker typed result、PendingInteraction result。

**输出**：domain event batch、model/tool/team/voice command、Artifact candidate/intents、Run projection、唯一的 typed RunTermination 和 typed Runtime failure。

**依赖**：全部公共领域 crate，但只能通过它们的公开接口；`arcwise-runtime` binary 和 UI 反向依赖它。

**持久化**：不直接维护旁路数据库；所有状态迁移先提交 `arcwise-events`，再更新确定性投影。发送用户消息时，行为、输入片段来源、Source/引用解析、Message 和 Turn 关联必须作为同一原子事件批提交。

**失败**：非法状态迁移、snapshot resolution、worker result 关联、event commit、policy/provenance/publication、checkpoint resume、budget/timeout/cancel。失败必须进入 ledger 并终止受影响操作；terminal event 必须区分正常完成、用户停止、LLM/Tool/Policy/Provenance/预算/Runtime/依赖失败并引用原始 error/call。

**禁止**：UI、license/update、provider 特例、共享可变状态的后台 worker、未记录的重试和绕过 ledger 的状态变更；也禁止在输入来源校验失败时把粘贴、文件/消息引用或语音输入降级标记为普通键入。

### 7.2 `arcwise-context`

**定位**：为每一次 model call 构建有界 Model Context，并在压缩/offload 后保持原始 lineage。

**拥有**：prompt segment model、assembly order、token budget、selection、compaction summary、offload reference、prompt assembly hash 和 lineage map。

**输入**：Base Agent Policy、ResolvedPolicy、Expert/Skill instructions、明确授权的 Thread Context revisions、当前 Message/Event/Source/Evidence refs 和 model limits。

**输出**：canonical `ModelCallInput`、segment-to-origin mapping、assembly hash、compression/offload events 或 budget failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-provenance`、`arcwise-session` 的只读 snapshots、`arcwise-observability`。

**持久化**：压缩/卸载结果作为派生 origin 和事件/blob ref；不拥有 Thread Context。

**失败**：上下文超限且无法合规压缩、缺失 origin、未授权 ctx、assembly hash mismatch、provider system instruction 不兼容。

**禁止**：写 Thread Context、把摘要变成新事实源、静默删除历史、读取 Sandbox Workspace 或把 ctx 当 Evidence。

### 7.3 `arcwise-interceptors`

**定位**：受约束的 lifecycle extensibility。

**拥有**：hook point schema、只读 Observer API、snapshot-authorized Mutator API、deterministic ordering、mutation diff 和 revalidation contract。

**输入**：immutable lifecycle view；Mutator 额外接收 Snapshot 内明确授权范围。

**输出**：Observer telemetry 或 typed mutation proposal、before/after hash、trace event。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-provenance`、`arcwise-observability`。

**持久化**：Observer 不写领域状态；每个 accepted/rejected mutation 由 Runtime 写入 ledger。

**失败**：未授权 mutation、顺序冲突、schema/permission/provenance/publication 重校验失败、interceptor crash/timeout。

**禁止**：Observer 改状态、Mutator 扩大 Snapshot、静默换模型/结果、绕过任何验证 gate。

## 8. Sandbox 与 Artifact

### 8.1 `arcwise-sandbox`

**定位**：隔离执行的公共 contract 和 provider-neutral lifecycle。

**拥有**：`SandboxProvider`、`SandboxProfile`、lease、readonly mount、network policy、resource limits、execution record、workspace/capture semantics。

**输入**：已授权 profile、固定 image digest、Tool command、只读输入 mounts 和 output root。

**输出**：execution event/record、captured output candidate refs、violation 或 typed provider failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-observability`；provider 实现可在 `sandboxd` 边界调用平台桥。

**持久化**：Execution Workspace 是短生命周期可变域；仅审计记录进入 ledger，候选内容交给 Artifact importer。

**失败**：provider unavailable、profile incomplete、image mismatch、mount/network/resource violation、process/channel、cleanup failure。

**禁止**：required sandbox 回退 host、把 workspace 文件当 Artifact、决定 Artifact role/status、默认继承宿主 credential/path。

### 8.2 `arcwise-artifacts`

**定位**：从 candidate 导入到不可变 Artifact、revision、publication/supersession 和 retention 的生命周期 owner。

**拥有**：`ArtifactCandidate`、content hash/sealing、`role`、`status`、`audience` 三轴状态机、revision graph、manifest、retention and garbage-collection eligibility。

**输入**：candidate bytes/path、declared media/schema、origin/evidence refs、artifact intent、publication validator decision。

**输出**：sealed Artifact ref、lifecycle event、revision link、published deliverable 或 typed rejection。

**依赖**：`arcwise-contracts`、`arcwise-storage`、`arcwise-provenance`、`arcwise-policy`、`arcwise-observability`。

**持久化**：content-addressed immutable blobs、artifact metadata/revisions；published Artifact 不可原地修改。

**失败**：import/hash/schema、非法 role/status transition、未验证 intermediate、audience/permission、lineage/publication failure。

**禁止**：`isFinal`、以文件名表达状态、修改已发布内容、绕过 provenance、把 sandbox file/stream delta 直接视为 Artifact。

## 9. Provenance、策略与会话

### 9.1 `arcwise-provenance`

**定位**：Origin/Evidence、Trace DAG、范围标注和 publication gate。

**拥有**：SourceRecord、EvidenceFragment、TraceNode/Edge、TextRange/StructuredPath/TemporalRange annotation、coverage index、lineage compiler 和 strict validator。

**输入**：Event Ledger、Source/Evidence、model/tool/STT/TTS calls、Context revisions、Artifact graph、output claims/ranges。

**输出**：validated Trace projection、range map、coverage report、publication approval 或带精确缺口的 rejection。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-storage`、`arcwise-policy`、`arcwise-observability`。

**持久化**：可重建 Trace/coverage projection 和 Source metadata；原始事实仍来自 ledger/immutable blobs。

**失败**：未知/未授权 ID、DAG cycle、range 越界/重叠规则冲突、缺失 origin、事实无 Evidence、hash mismatch、coverage 不完整。

**禁止**：将 model call/Thread Context 自动当外部 Evidence、自动猜测来源、以相似度制造边、在严格校验失败后降级发布。

### 9.2 `arcwise-policy`

**定位**：公共 Runtime Base Agent Policy、principal/capability 权限和执行授权 gate。

**拥有**：policy AST、allow/deny/ask decision、capability/resource scopes、project trust、Base Policy version/hash、conflict validator 和 PendingInteraction authorization rule。

**输入**：principal、Run Snapshot、requested resource/action、Tool arguments、sandbox profile、Source/context namespace、runtime policy resources。

**输出**：typed allow/deny/ask decision、理由代码、required interaction、policy trace。

**依赖**：`arcwise-contracts`、`arcwise-observability`；策略资源正文来自版本化公共文件。

**持久化**：policy snapshot/hash 和 decision event 进入 ledger；secret 不进入日志。

**失败**：policy 缺失/hash 不符、冲突、未知 principal/resource/action、无法表达 provider system instruction、authorization stale。

**禁止**：默认 allow、静默降级、license entitlement、让 approval 绕过 argument/sandbox/provenance 校验，或允许 package 覆盖 Base Policy。

### 9.3 `arcwise-session`

**定位**：Session/Thread 投影、持久 Thread Context、branch 和 crash recovery。

**拥有**：Session tree、linear Thread event membership、Thread metadata、确定性 `SessionSummaryProjection`、摘要 snapshot watermark、append-only Context revision、namespace ACL、copy-on-write branch、optimistic revision 和 recovery checkpoint binding。

**输入**：committed ledger events、Context read/write command、expected revision、branch/fork command、authorized namespace scope。

**输出**：Session/Thread projection、带 `as_of_commit_position`/version/state hash 的摘要快照、exact Context revision snapshot/ref、branch mapping、conflict/recovery result。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-storage`、`arcwise-policy`、`arcwise-observability`。

**持久化**：Thread Context revisions 和可重建 Session projections；Context write 必须对应 append-only event。

**失败**：revision conflict、namespace unauthorized、schema invalid、branch ancestry、summary projection lag/failure/version mismatch、checkpoint/event mismatch、storage corruption。

**禁止**：原地覆盖 ctx、丢失 branch lineage、把 ctx 当 Model Context 或 Sandbox Workspace、把 Context entry 自动当 Evidence。

## 10. Voice

### 10.1 `arcwise-voice`

**定位**：公共 Voice Session、VAD/STT/TTS、milestone brief、barge-in 和 audio provenance 语义。

**拥有**：VoiceSession state machine、framed binary audio sequencing、STT partial/final、Transcript revision、milestone eligibility/coalescing、SpokenBrief validation、TTS/alignment/playback acknowledgement 和 barge-in policy。

**输入**：已协商 audio frames/capabilities、resolved STT/TTS/voice refs、Run milestone events、validated spoken text、playback/interrupt acknowledgement。

**输出**：final transcript Source、Voice/Transcript/Brief/TTS events、audio Artifact refs、TemporalRange alignment、stop-playback command 或 typed voice failure。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-llm`（仅 brief model gateway）、`arcwise-policy`、`arcwise-provenance`、`arcwise-artifacts`、`arcwise-observability`。

**持久化**：高频 raw frames 不进 Event Ledger；segment hash、final transcript、Brief、TTS record、alignment 和 playback acknowledgement 进入 ledger/blob store，遵守 retention contract。

**失败**：permission/device 由 adapter 上报；核心处理 channel/sequence/buffer/STT/Brief validation/TTS/alignment/playback ack/duplex negotiation failure。不得掉帧后继续伪装完整。

**禁止**：让 STT partial 触发 Turn、逐 token 朗读、制造 word timestamp、把 barge-in 当 Tool cancel、选择 Snapshot 外 provider/voice、后台监听或控制私有 UI。

## 11. 可观测性与公共 API

### 11.1 `arcwise-observability`

**定位**：一级公共运行时诊断能力：跨进程统一操作记录、结构化日志、metrics、distributed trace、查询和诊断导出适配。

**拥有**：`DiagnosticContext` 传播、`OperationDiagnostic` lifecycle/schema validation、redaction、append-only diagnostic store、按 resource/call/Run/trace 的诊断树查询、span/event helpers、trace exporter interface、health counters 和 diagnostic bundle manifest。

**输入**：模块操作生命周期及 `thread_id`、`run_id`、`turn_id`、resource/tool/model/member/sandbox/voice IDs、Ledger/Trace refs、typed error 和受控 payload ref。

**输出**：结构化 log/span/metric、可关联 diagnostic reference、按操作树展开的只读查询结果；不可改变业务返回值。

**依赖**：`arcwise-contracts`，以及 tracing/metrics exporter 库。

**持久化**：append-only diagnostic stream 按 retention/redaction policy 写本地诊断；正文和 secret 默认只记录 hash/ref。payload 清除后仍保留关系、时间、stable code、hash、redaction state 和清除记录；这不是 Event Ledger 的第二事实源。

**失败**：exporter 不可用、写盘失败、redaction/schema/context failure 或关联缺失都返回 typed failure 并留下本地 health record；不得静默丢弃。关键审计链无法建立时由调用模块按 policy 决定 fail closed；普通 telemetry exporter 失败不得篡改领域结果，但必须可见。

**禁止**：记录 credential、无限制 Source body、private chain-of-thought，依赖隐式 async/FFI context，或通过诊断副作用驱动状态机、重试或权限决策。

### 11.2 `arcwise-sdk`

**定位**：公共 Rust embedding API，是 TUI 与 helper 访问同一 Runtime 的稳定入口。

**拥有**：Runtime builder/config、带 command ID/idempotency key 的 typed command handle、durable event subscription/ACK/replay、Session Summary snapshot-watermark query、lifecycle/shutdown 和 test harness entrypoints。

**输入**：公共配置、storage/provider adapters、client commands 和 subscriptions。

**输出**：typed handles/streams/query results 和显式 initialization/runtime/shutdown errors。

**依赖**：`arcwise-runtime` 及必要公共 contracts；不暴露未稳定内部 reducer/storage 类型。

**持久化**：委托相应领域模块。

**失败**：配置不完整、adapter 不兼容、runtime start/stop、command idempotency、subscriber commit position/ACK/sequence、summary watermark 和 query failure。

**禁止**：Desktop 私有 convenience 分支、绕过 policy/provenance 的“快速 API”，或让 embedding caller 直接变更领域状态。

### 11.3 `arcwise-tui`

**定位**：可复用的 Ratatui 交互组件和终端视图状态。

**拥有**：layout、component state、command palette、composer、message/artifact renderer、`[S1]` 标记、trace/source navigator、voice status 和 accessibility-friendly terminal behavior。

**输入**：SDK projections/events、用户键盘/粘贴/resize 输入。

**输出**：包含 action kind、目标 revision/range/hash 和输入采集方式的版本化 UI intent/command，以及 terminal frames。

**依赖**：`arcwise-contracts`、`arcwise-sdk` 的 public view API。

**持久化**：仅用户 UI preference；领域状态不持久化在 TUI。

**失败**：render/terminal capability、invalid projection sequence、command validation。必须显式显示 Runtime/Tool/Provider/Provenance 错误。

**禁止**：执行或修正 Runtime 行为、隐藏失败、自己推断 Evidence、把 provisional stream 显示为 published deliverable，或直接写 UserAction/InputContribution 事件。客户端不得把未知采集方式猜成 `Typed`。

## 12. 公共协议与平台边界

### 12.1 `protocol/schemas`

**定位**：由 `arcwise-contracts` 生成并提交的版本化 JSON Schema 快照。

**拥有**：RPC、Event、Session export、Artifact/Trace 和 package manifest 的机器可读兼容基线。

**输入/输出**：生成器从 Rust canonical types 读取；clients/codegen/conformance 只读使用。

**失败**：未预期 snapshot diff、breaking change 未升 major、生成不确定。

**禁止**：手工修改 schema 后不改 Rust source，或将 generated client type 反向定义成事实源。

### 12.2 `protocol/wit`

**定位**：WASI Component Model 下第三方 Tool/LLM/STT/TTS 扩展的版本化 ABI。

**拥有**：组件 imports/exports、resource handles、错误 union、streaming/cancellation contract 和 capability boundary。

**输入/输出**：组件仅通过声明接口收发结构化值或受控 stream/resource handle。

**失败**：component validation、ABI/version、resource limit、trap、schema/capability mismatch。

**禁止**：不稳定 Rust dylib ABI、直接共享 Runtime memory、未声明宿主能力或绕过 policy/sandbox。

### 12.3 `protocol/generated/typescript`

**定位**：外部客户端可选 TypeScript bindings。

**拥有**：无领域语义，只拥有可重生成的 codec/types/client stubs。

**输入**：versioned JSON Schema/WIT。

**输出**：生成代码和 compile fixtures。

**禁止**：手写另一套 Runtime、状态机默认值或与 Rust 不一致的容错解析。

### 12.4 `protocol/conformance`

**定位**：验证进程内 SDK、helper、平台客户端和扩展实现语义一致的规范 fixture。

**拥有**：handshake、event ordering、cancel、pause/resume、artifact hash、provenance、audio、failure 和 version compatibility fixtures。

**输入**：被测实现及固定请求/PCM/source/package 数据。

**输出**：确定性 expected events/artifacts/errors 和差异报告。

**失败**：任一顺序、hash、错误码、状态或 coverage 不一致即测试失败，不更新 golden 掩盖回归。

### 12.5 `platform/apple-container-bridge`

**定位**：Apple Containerization 官方 Swift-only embedding API 到 Rust `sandboxd` 的最窄公共桥。

**拥有**：Swift FFI/IPC 边界、已解析 VM operation 的参数翻译、原始 lifecycle/event 回传和系统错误映射。

**输入**：`sandboxd` 已验证的 VM create/start/exec/stop request。

**输出**：原始平台 handle/event/result；由 Rust 解释成领域记录。

**依赖**：固定版本 Apple Containerization；Rust boundary crate 是唯一调用方。

**失败**：API/version/entitlement、VM lifecycle、channel/serialization 和 system error，必须保留 cause chain。

**禁止**：决定权限、网络策略、Artifact role/status、来源、重试、宿主回退或任何 Agent 领域逻辑。

## 13. 公共资源目录

### 13.1 `sandbox/images.lock`

固定 OCI image digest、guest kernel/rootfs、构建来源和兼容性。Runtime 只接受 lock 中被 Snapshot 解析的 digest；tag 不能替代 digest。

### 13.2 `policies/base-agent-policy.md`

Runtime Base Agent Policy 的公开正文。构建时版本化和 hash，每个 Run 写入 Snapshot 与 model input refs。缺失、hash 不符或 provider 无法表达 system-level instruction 时，模型调用前失败。

### 13.3 `experts/`

内置开放 Expert packages。每个包包含 manifest、instructions、dependency lock、schema、测试和内容 hash；不得包含私有 credential 或 Runtime patch。

### 13.4 `teams/`

内置开放 ExpertTeam packages。只描述成员、拓扑、handoff、memory、completion 和预算，执行语义来自 `arcwise-teams`。

### 13.5 `docs/`

架构、ADR、协议与扩展开发文档。模块、协议、持久化、技术选择或产品方向改变时，必须同步更新 `architecture.md` 和受影响文档。

## 14. Desktop 私有模块

### 14.1 `apps/macos/Arcwise`

**定位**：macOS 26+ 原生 SwiftUI 客户端。

**拥有**：`WindowGroup`、`Settings`、`NavigationSplitView`、toolbar/commands/search/inspector、Conversation/Composer/Run progress、权限 sheet、Artifact/Trace/Source views 和 Voice UI。

**输入**：生成 Swift protocol types、签名 helper events、NativeAudioController state、licensing/update client state。

**输出**：公共 RPC command、原生 UI intent、用户授权/取消/恢复结果。

**失败**：helper lifecycle/protocol、权限、bookmark、audio device 和 presentation mapping 错误必须显示具体原因与关联 ID。

**禁止**：Agent Loop、来源编译、Artifact 发布判断、未记录 spoken summary、opaque 自绘 glass 或替代系统错误语义。

### 14.2 `packages/desktop-domain`

**定位**：只属于 Desktop 的导航、窗口和 presentation model。

**拥有**：selection、panel/inspector state、window routing、view preferences 和 generated protocol projection adapter。

**禁止**：复制公共 Run/Artifact/Trace 状态机或建立 writable shadow truth。

### 14.3 `packages/native-audio`

**定位**：AVFoundation 麦克风采集、扬声器播放、权限、设备变化和实际 sample level adapter。

**输入/输出**：PCM frames、framed socketpair、play/stop command、device/permission/level/playback acknowledgement。

**失败**：permission denied/lost、device removed、format/channel mismatch、buffer/backpressure、playback failure，全部显式上传 Runtime/显示 UI。

**禁止**：VAD/STT/TTS、milestone/Brief 生成、后台监听、假 waveform、把 speaker echo 当用户语音。

### 14.4 `packages/licensing-client`

**定位**：Desktop entitlement 获取、验证和商业 capability 购买/安装授权。

**边界**：只控制私有 UI/service/package availability；不得影响公共 Runtime correctness、Tool result 或 provenance gate。

### 14.5 `packages/update-client`

**定位**：签名 update manifest、下载、校验、安装、失败回滚和用户可见状态。

**禁止**：修改 bundled public Runtime、跳过签名或在失败后谎报已更新。

### 14.6 `generated/swift` 与 `generated/csharp`

从公共 schema 生成的协议消费者。Swift 当前使用，C# 等 Windows 阶段启用。生成目录不得包含手写领域规则；生成差异必须由公共 schema 变化解释。

### 14.7 `vendor/runtime`

保存经过 checksum/signature/SBOM 校验的公共 helper、sandboxd、Apple bridge、image locks 和 schema bundle。私有 CI 不得 patch 二进制；升级必须按公共 release compatibility matrix 进行。

### 14.8 Desktop tests

- `protocol-conformance`：验证 RPC/事件/错误兼容。
- `provenance-parity`：验证 TUI/Desktop 查询同一 Artifact 得到相同来源结果。
- `desktop-license-boundary`：证明 license failure 不改变公共 Runtime 结果。

## 15. 商业能力模块

### 15.1 `experts/`、`teams/`、`skills/`、`tools/`

分别保存私有能力源码，格式和运行接口与公共包完全相同。私有 Tool 若可执行，必须使用 versioned WIT/WASI 或显式 out-of-process protocol，并继续经过公共 Policy、Sandbox、Trace 和 Artifact gate。

### 15.2 `evals/`

私有 regression/quality/provenance 数据集。只用于 CI，不进入用户交付包；测试必须覆盖输出契约、证据完整性、预算、失败策略和团队 handoff。

### 15.3 `registry/catalog`

商业 package metadata、版本、compatibility range、publisher、content hash、撤销状态和下载 reference。旧版本 metadata/hash 必须保留，不能用新内容覆盖历史版本。

### 15.4 `registry/signing`

只保存签名流程和 CI secret reference，不保存 private key。发布物包含 manifest、dependency lock、content hash 和 publisher signature。

### 15.5 Commercial tests

- `package-conformance`：公共 manifest/WIT/runtime compatibility。
- `provenance-completeness`：Artifact 全范围 origin 与事实 Evidence coverage。
- `team-handoff`：成员隔离、typed handoff、memory、failure policy 和 synthesis lineage。

## 16. 核心调用链

### 16.1 文本 Turn

```text
TUI/Desktop
  -> SDK/helper protocol
  -> session 接收 final user input
  -> runtime 创建不可变 RunSnapshot
  -> context 装配 Model Context
  -> llm 产生 model events/tool proposal
  -> tools + policy 执行预检
  -> sandboxd/sandbox 执行并捕获 candidate
  -> artifacts 导入并封存 intermediate
  -> provenance 编译 origin/evidence/trace
  -> runtime 合成 deliverable intent
  -> provenance publication validator
  -> artifacts 发布 immutable deliverable
  -> events 提交事实并驱动客户端投影
```

每个箭头都必须携带关联 ID；任何一步失败都产生 typed failure，并阻止依赖该结果的后续状态迁移。

### 16.2 Team Run

```text
experts/teams resolve
  -> runtime freezes team/member snapshots
  -> teams schedules independent member runs
  -> member events + intermediate artifacts
  -> typed handoff / append-only team memory
  -> required-member completion check
  -> designated synthesizer
  -> provenance coverage across adopted member artifacts
  -> deliverable publication gate
```

### 16.3 Voice Session

```text
native/public audio adapter
  -> binary audio channel
  -> voice VAD/STT
  -> final transcript sealed as Source
  -> normal text Turn
  -> eligible completed milestone
  -> validated SpokenBrief text
  -> TTS + real alignment
  -> playback + acknowledgement
  -> TemporalRange provenance query
```

## 17. 依赖与所有权总则

允许的总体方向：

```text
contracts
  -> kernel/storage/observability
  -> events/policy/llm/tools/skills/sandbox/artifacts/provenance/session/voice
  -> experts/teams/context/interceptors
  -> runtime
  -> sdk
  -> TUI binary or runtime helper

public schemas/releases
  -> generated Desktop types/vendor runtime
  -> native Desktop clients

public package contracts
  -> public or commercial capability packages
  -> public package loader/runtime
```

禁止的反向关系：

- 公共仓库依赖 Desktop 或 Commercial Capabilities；
- contracts 依赖 provider、storage、Runtime 或 UI；
- storage 进行领域决策；
- UI 直接写 Event Ledger、Thread Context、Artifact 或 Trace；
- provider/worker 在 reducer 外修改共享领域状态；
- Artifact Store、Thread Context、Model Context 或 Sandbox Workspace 相互替代；
- generated bindings 反向成为 canonical domain model。

## 18. 实施验收清单

创建任一模块时至少满足：

- `Cargo.toml`/target 路径与本文名称一致，依赖方向通过自动检查；
- public types 位于 `arcwise-contracts` 并生成 deterministic schema snapshot；
- 所有外部输入返回 typed error，不使用 `unwrap`/`expect` 处理正常失败；
- 状态迁移由单 owner reducer 提交 Event Ledger；
- 关键路径日志含 `thread_id`、`run_id`、`turn_id` 和相关 resource IDs；
- 日志不包含 secret、无限制 Source body 或 private chain-of-thought；
- worker/provider failure、取消、超时和 crash recovery 有测试；
- TUI 进程内 SDK 与 helper 路径通过相同 conformance fixture；
- 来源、Artifact、Thread Context、Voice 和 Team 模块包含非法迁移与重放确定性测试；
- 模块边界变化同步更新 `docs/architecture.md` 与本文。
