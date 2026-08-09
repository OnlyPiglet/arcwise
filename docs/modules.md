# Arcwise 模块定义

状态：Draft v1.10（组件分工与交付门禁已确认）
日期：2026-08-09
上位架构：[architecture.md](architecture.md)
已确认组件分工：`CO1-CO48`
已确认交付门禁：`QA1-QA6`

本文集中定义 Arcwise 当前规划中的全部软件模块。`docs/architecture.md` 仍是产品方向、架构边界和协议语义的单一事实源；本文是它的模块级展开，用于代码落地、接口评审、任务拆分和依赖检查。若两者冲突，以 `docs/architecture.md` 为准，并应在同一变更中消除冲突。

当前公共仓库尚未建立 Rust workspace。以下标题定义具有约束力的逻辑所有权，不要求每个标题对应一个 crate，也不表示代码已经完成。代码即使暂时位于同一 crate，也必须保持输入、输出、失败和禁止职责的内部边界，不能等拆 crate 时才处理耦合。

首版物理结构只有四个 crate：

| Crate | 当前拥有 | 暂不拥有 |
| --- | --- | --- |
| `arcwise-contracts` | 公共 ID、command、event、typed error、schema generation | reducer、SQLite、provider 实现、UI |
| `arcwise-runtime` | Engine、Tools、Context、Store、Lifecycle、Validation 六个内部 module | Voice、Team、Thread Context、通用插件系统 |
| `arcwise-providers` | 第一个 LLM provider adapter 和 wire conversion | Run policy、Context ownership、发布判断 |
| `arcwise-tui` | 输入、事件展示、错误和来源导航的最小交互 | Runtime 状态迁移和 provider 特例 |

其余职责先作为 `arcwise-runtime` 内部 module；达到 `architecture.md` 3.6 的拆分条件后才抽取。未满足独立发布、安全边界、实际依赖问题或至少两个真实调用方之一时，禁止依据本文预建空 crate、空 trait、空 binary 或只转发的 facade。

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

### 1.1 第一组所有权结论

`CO1-CO6` 固定公共主链的职责顺序。一次写命令的调用流是：

```text
contracts
  -> runtime domain decision
  -> events atomic admission/commit/replay
  -> storage physical transaction/blob
  -> sdk public facade
  -> runtime helper transport or TUI

public schemas
  -> generated Desktop types
  -> native Desktop presentation/helper supervision
```

- `contracts` 定义跨边界语言，不能依赖任何上层组件；
- `runtime` 判断领域命令在当前状态下是否合法，并只产生 typed event proposal/result；
- `events` 校验 command admission、顺序和事件批，负责原子提交、幂等结果、replay 和 checkpoint，不替 Runtime 制定产品规则；
- `storage` 执行明确的事务、锁、migration、blob 和 projection primitive，不解释领域内容；
- `sdk` 是进程内与 helper 两条路径共同的公开入口，helper 只增加 transport/peer/handshake 边界；
- TUI/Desktop 只拥有交互、只读 client projection 和明确分离的本地 presentation state。

调用方不能越级：Runtime 不直接拼 SQLite 语句绕过 `events`，`events` 不直接调用 provider 或决定 Artifact 是否发布，SDK/helper 不提供绕过 policy/provenance 的捷径，客户端不打开 Runtime 数据库。

### 1.2 第二组所有权结论

`CO7-CO12` 固定底层原语、能力解析、声明编译和外部执行的边界：

- `kernel` 只提供可注入时间、ID、序列、生命周期和取消等确定性原语，不包含产品策略；
- `policy` 只返回带理由的 `allow`、`deny` 或 `ask` 决定，不执行模型、Tool、Sandbox 或其他副作用；
- `capabilities` 是 package manifest、registry、安装、版本锁定、信任、更新和撤销的唯一逻辑 owner；
- `experts` 与 `skills` 只消费已经锁定的 package graph，检查并编译各自的声明，不拥有 package resolver 或 Agent Loop；
- `llm` 只适配 provider、规范化流式结果、用量和错误；模型选择、重试上限和 provider 切换必须在调用前由已解析策略固定；
- `tools` 检查调用并规范化 Observation，`sandbox` 拥有隔离执行生命周期；涉及文件或产物时两者只能产生 Artifact candidate，不能发布 Artifact，也不能在隔离失败时回退宿主执行。

这些名称仍是逻辑组件。Phase 0 继续只有本文开头列出的四个真实 crate；确认职责不等于提前创建 `arcwise-capabilities`、`arcwise-policy` 或其他空包。

### 1.3 第三组所有权结论

`CO13-CO18` 固定执行、上下文、会话、来源、产物和诊断的边界：

- `runtime` 是唯一 Agent Loop 总控，拥有 Run/Turn 状态、排队、调度、停止和终止；异步 worker 只返回 typed result，不能直接改领域状态；
- `context` 只为单次模型调用组装不可变 Model Context，并保留压缩/卸载后的原始 lineage；它不拥有持久 Thread Context；
- `session` 拥有 Session/Thread 投影、持久 Thread Context、分支和恢复规则；它不运行 Agent Loop，摘要也不是可写事实；
- `provenance` 拥有 Source/Evidence/Trace/lineage、范围映射和严格 publication validation，只返回通过或拒绝，不推进 Artifact 生命周期；
- `artifacts` 拥有 candidate 导入、封存、revision、`role/status/audience` 和发布状态迁移；只有收到同一不可变 revision 的有效 Provenance approval 才能发布；
- `observability` 拥有诊断链、结构化日志、metrics 和诊断导出，只记录和查询，不能改变执行结果，也不能替代 Event Ledger 或 Provenance。

Model Context、Thread Context、Artifact Store、Provenance projection 和 diagnostic store 是五个不同边界。任何实现不得为了方便把它们合并成一个可写的 `memory`、`context`、`trace` 或 `workspace` 对象。

### 1.4 第四组所有权结论

`CO19-CO24` 固定团队、语音、生命周期扩展和公共接入链路：

- `teams` 拥有成员图、handoff、team memory 和 synthesis eligibility；成员仍是独立 Run，并复用唯一 Agent Loop；
- `voice` 拥有 Voice Session、final transcript、milestone brief、TTS、barge-in 和 audio provenance；Desktop/native adapter 只负责设备 I/O、权限和播放反馈；
- `interceptors` 的 Observer 只读；Mutator 只能从 Run Snapshot 已授权的固定阶段、固定顺序提交 proposal，接受前必须重新校验；
- `events` 仍是 durable event 顺序、游标、ACK 和 replay 的唯一 owner；`sdk` 只把 command、query 和 event subscription 作为统一 public API 暴露；
- Runtime Helper 只在用户私有本地连接上处理 peer check、handshake、frame、请求关联和进程生命周期，并原样转发 SDK contract；
- Rust `arcwise-contracts` 是公共领域类型唯一来源；JSON Schema 和 Swift/TypeScript/C# bindings 是生成消费者，WIT 只拥有隔离扩展 ABI，不能建立另一套领域模型。

因此一次状态变更推送只有一条可靠路径：领域 owner 产生 proposal，Events 原子提交并分配位置，SDK 暴露订阅/ACK/replay，Helper 可选地转发，客户端验证后更新只读投影。任一层都不能补造、跳过或重新解释事件。

### 1.5 第五组所有权结论

`CO25-CO30` 固定 TUI 与私有 Desktop 内部组件的职责：

- `arcwise-tui` 只拥有终端布局、输入、命令/工作区浏览和来源导航，所有领域状态与可执行动作来自 SDK；
- macOS App 只拥有原生 scene/view、导航、Inspector、权限交互和 Helper 监管，只消费生成 Swift types；
- `desktop-domain` 只拥有窗口选择、面板、只读 client projection、同步状态和本地 presentation state，不复制公共状态机；
- 草稿恢复默认关闭；启用后客户端只加密保存最新未发送草稿，发送成功、明确丢弃或收到 Session 删除回执时清除；
- `native-audio` 只拥有 AVFoundation 设备 I/O、权限、真实 sample level 和播放确认，不拥有任何 Voice 语义；
- 私有 `licensing-client` 只控制商业能力获取资格，`update-client` 只处理签名 Desktop/runtime bundle 更新；两者都不能改变公共 Runtime、Provenance 或能力合同。

客户端投影和草稿都不是离线业务数据库。断线或投影不连续时客户端可以保留明确标记的只读旧视图和继续编辑本地草稿，但必须停止 mutation，完成 replay/hash 校验并重新获得 control lease 后才能提交。

### 1.6 第六组所有权结论

`CO31-CO36` 固定隔离执行、公共策略资源、商业源码和发布物的边界：

- `sandboxd` 是独立隔离执行 supervisor，只落实已验证 execution request、资源限制、网络 broker、清理和 Artifact candidate 捕获；
- `apple-container-bridge` 只把已经验证的 VM operation 翻译给固定版本 Apple Containerization，并返回原始平台结果；
- `base-agent-policy.md` 是公开、版本化、带 hash 且不可被低层 package 覆盖的 Runtime 资源，每个 Run 固定其精确版本；
- `sandbox/images.lock` 只保存允许使用的 exact image digest、构建来源和兼容信息，tag 或客户端配置不能替代 digest；
- `arcwise-commercial-capabilities` 独立拥有私有能力源码、evals、catalog 和签名发布，只依赖公共 package/extension contracts；
- public release pipeline 拥有签名发布清单、checksum、SBOM 和兼容矩阵；Desktop `vendor/runtime` 只能固定并验证原样公共发布物，私有 CI 不能 patch。

这些组件都不能凭“已经在受信进程或私有仓库中”绕过公共合同。隔离执行、能力包和 Desktop bundle 最终仍受相同 Runtime、Policy、Provenance、Artifact 和协议校验约束。

### 1.7 第七组所有权结论

`CO37-CO42` 固定凭据、设置、搜索、通知、诊断导出和 E2E 门禁的边界：

- `credentials` 只在一次已授权调用内把 opaque handle 解析为短生命周期 secret，secret 不进入环境、Ledger、Trace、日志或普通 client protocol；
- `settings` 拥有 versioned Profile/Workspace settings 和确定性 Run resolution，Runtime 把最终结果/hash 固定进 Run Snapshot；
- `search` 只从已提交事实维护可重建、带水位和完整状态的授权索引，不参与 publication、Evidence 或 Model Context 决策；
- `notifications` 只从 committed events 幂等派生 outbox intent，delivery adapter 只投递和报告，不能改变任何领域状态；
- Diagnostics Export 继续属于公共 `observability`，拥有不可变 preview plan、脱敏、bundle/manifest 和校验；客户端只选择、调用和保存；
- E2E Harness 只走公开产品入口与只读检查器，拥有场景、覆盖映射、故障注入、机器可读证据和发布门禁，不能改内部状态或自动接受 golden。

这些逻辑 owner 初期仍可位于现有 crate/test 目录内部。只有满足拆分条件时才建立独立 crate 或 binary；不得为它们创建空 service。

### 1.8 第八组所有权结论

`CO43-CO48` 固定数据生命周期、来源封存、导出和恢复的边界：

- `key-store` 只负责正文加密密钥的生成、包装、解包和销毁；Session/Policy 决定谁在什么条件下可以使用或销毁密钥，数据库只保存无法直接解密正文的 opaque reference；
- `session` 决定永久删除是否合法并生成包含全部 Arcwise 管理目标的删除计划；Storage、Search、Artifacts 和客户端草稿等 owner 分别执行并确认，Events 最终只保留不含正文的最小删除回执；
- `storage` 负责数据库迁移、迁移前加密备份、完整性检查和失败回滚；领域组件提供版本化 event/payload 解码与 projection 重建规则，迁移未完成或校验失败时整个 store 禁止写入；
- `provenance` 的 Source Capture 边界负责复制、hash、封存并建立不可变 Source revision；文件、网页、API 和 Tool adapter 只返回采集结果，不能自行创建可信 Source 事实；
- Provenance Export 同样属于 `provenance`，负责固定导出范围、生成可读报告和可验证 manifest，并提供独立验证；客户端只选择对象与保存位置；
- 不建立 recovery database。`events` 从 Canonical Event Ledger replay，`session` 管 checkpoint 与 Thread 恢复资格，`runtime` 给中断的旧 Run 写入唯一真实终态，并在用户继续时创建带 lineage 的 continuation Run；外部副作用结果不明时只能记录 `outcome_unknown`，不得猜测。

这些操作都必须能在崩溃后幂等继续，并通过 ledger event、typed receipt 和结构化诊断说明当前完成到哪一步。任何缓存、备份、索引或恢复辅助数据都不能成为第二事实源。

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

**拥有**：原生窗口与交互、音频设备 I/O、Keychain/Credential Manager、签名更新、授权展示，以及公共诊断 preview/execute/disclose contract 的原生交互和本地文件保存。诊断选择、脱敏、计划 hash 和 bundle 生成仍由公共 Runtime 拥有。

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

**拥有**：用户私有 Unix domain socket（未来 Windows named pipe）endpoint、peer credential/store generation 校验、handshake、NDJSON frame codec、连接内请求关联、协议版本协商、进程退出语义和独立 binary audio channel 的建立。它只转发 SDK 提供的 event subscribe/ACK/replay 方法；durable cursor、顺序和重放语义仍属于 Events。stdout/stderr 只用于受控生命周期诊断，不承载领域响应。

**输入**：通过已校验本地连接收到的版本化 RPC request、取消信号、交互恢复输入、audio channel negotiation。

**输出**：RPC response、ordered Runtime event、typed protocol error、helper health/exit status。

**依赖**：`arcwise-sdk`、`arcwise-contracts`、`arcwise-observability`；业务执行全部委托 SDK。

**持久化**：无领域持久化，也不保存另一份 event cursor 真相；只能写 endpoint discovery metadata 和 transport 诊断。Session/Event 数据由 SDK 后面的公共模块持有，它不能直接读写 SQLite 来回答 RPC。

**失败**：owner/lock 冲突、peer credential、握手不兼容、frame/schema 无效、commit position/scope sequence/ACK 冲突、客户端断开、SDK fatal error。协议错误必须包含 request/resource ID、command ID、client cursor 和兼容性信息。

**禁止**：TCP/localhost listener、第二 store writer、私自缓存或改写领域事件、跳过 SDK gate、Expert routing、权限决策、Tool 执行、Artifact 校验、license 检查和 Desktop 特例。

### 3.3 `bins/arcwise-sandboxd`

**定位**：隔离执行 supervisor 和 Artifact candidate capture 的独立进程边界。

**拥有**：sandbox provider 生命周期、已验证 profile 的物理实施、资源审计、网络 broker、workspace 清理、输出枚举、hash 和 candidate capture。它不重新作权限、Tool 或 Artifact 领域决定。

**输入**：已由 Runtime 授权并完成 schema 校验的 execution request、`SandboxProfile`、只读 Source/Artifact mounts、精确 image digest。

**输出**：`SandboxExecutionRecord`、stdout/stderr 引用、violation event proposal、`ArtifactCandidateId` 或 typed failure。

**依赖**：`arcwise-contracts`、`arcwise-sandbox`、`arcwise-storage` 的受限 blob/candidate primitives、`arcwise-observability`；macOS strong-vm provider 经 `apple-container-bridge` 调用系统能力。不得依赖 `arcwise-policy`、`arcwise-artifacts` 或 Runtime reducer internals。

**持久化**：只管理短生命周期 Execution Workspace，并通过调用方提供的受限 candidate handle 保存枚举内容/hash；不写 Event Ledger、Artifact metadata/revision 或任意其他领域状态。

**失败**：profile 无法完整实施、bridge/helper 崩溃、资源超限、越权网络/文件访问、恶意 symlink、输出枚举/hash/candidate capture 失败。任何 required sandbox 失败都不得转到宿主执行。

**禁止**：重新判定权限或 Tool 参数、判断 candidate 是 intermediate 还是 deliverable、封存或发布 Artifact、扩大权限、接受未固定 image、直接读取任意宿主路径，或把 Sandbox 失败改为宿主执行。

## 4. 基础契约与内核

### 4.1 `arcwise-contracts`

**定位**：所有公开 wire、storage 和跨 crate 领域类型的 canonical Rust source。

**拥有**：强类型 ID、版本号、时间戳、hash、resource refs、command/event DTO、公开 error enum、状态 enum、client synchronization/action availability、schema annotations 和兼容性声明。所有 public wire/storage schema 的 Rust 类型只能在这里定义。

**输入**：无业务输入；接受由 schema generation tests 验证的 Rust 类型定义。

**输出**：Serde wire types、Schemars JSON Schema snapshot、供 WIT/Swift/TypeScript/C# 生成器使用的 canonical schema。

**依赖**：仅稳定的序列化、schema、UUID、时间和 hash 基础库；不能依赖任何上层 Arcwise crate。

**持久化**：运行时不执行 I/O。schema generation 由构建/测试工具从本 crate 类型确定性产生 snapshot 到 `protocol/schemas/`，不能让类型本身读取文件、环境或数据库。

**失败**：未知 enum variant、格式错误 ID、非 canonical 时间/hash、版本不兼容和 schema generation drift。

**禁止**：provider adapter、数据库、文件/网络 I/O、UI、策略决定、默认容错或带副作用逻辑。Swift/TypeScript/C# 类型不得成为替代定义源，其他 crate 不得另建同义 public DTO。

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

**定位**：领域决定之后的 command admission、append-only Canonical Event Ledger，以及所有领域视图的确定性 fold/checkpoint 基础。

**拥有**：event envelope、跨 scope `commit_position`、scope sequence/hash chain、command idempotency admission、append transaction、durable subscribe/ACK/replay、fold driver/registry、checkpoint metadata 和 projection rebuild。具体领域 reducer/迁移规则由相应领域 owner 定义并注册。

**输入**：Runtime/领域 owner 已判定可执行、并携带 command ID/idempotency key、typed scope、相关 resource IDs、expected sequence/revision 的 validated command 与完整 domain event proposal batch。

**输出**：committed command result、全局 commit positions、projection update、checkpoint reference、ACK/replay result、idempotency/sequence/revision conflict。

**依赖**：`arcwise-contracts`、`arcwise-kernel`、`arcwise-storage`、`arcwise-observability`。不得反向依赖 `arcwise-runtime`；首版同 crate 时由内部接口和 dependency tests 保持该方向。

**持久化**：唯一可追加 Event Ledger；checkpoint 只是可删除重建的派生数据，不是第二事实源。

**失败**：command idempotency conflict、追加事务失败、commit position/sequence gap 或 duplicate、ACK/cursor 无效、checksum 不符、checkpoint 与 ledger 不一致、projection fold 失败。失败时不得推进内存投影或返回 command accepted。

**禁止**：自行决定 Run/Artifact/权限/Provenance 迁移是否符合产品规则、改写/删除历史事件、直接执行 Tool、把投影作为可写真相，或因坏事件跳过重放。它可以拒绝 envelope、sequence、hash、idempotency 和 transaction 不变量，但不能补造另一项领域决定。

### 5.2 `arcwise-storage`

**定位**：SQLite、content-addressed blob、migration，以及经 benchmark 启用的可选 DuckDB 分析投影适配层。

**拥有**：事务抽象、连接管理、schema migration、迁移前加密备份、完整性检查、失败回滚、blob put/get、atomic rename、retention primitives，以及可重建分析投影的 commit-position watermark 和 rebuild primitives。领域 schema 的含义、版本化 event/payload 解码器和 projection 重建规则仍由各领域组件拥有。

**输入**：上层提供的已编码 record/blob、digest、物理事务计划、锁/迁移请求、目标版本、领域解码/重建注册表和查询规格；输入必须已经说明目标 store、原子边界和资源限制。

**输出**：持久化结果、原始 record/blob、projection watermark、迁移/备份/完整性/回滚 receipt、storage metrics 或 typed storage failure。

**依赖**：`arcwise-contracts`、`arcwise-observability`；不得依赖 Runtime/Session/Artifact 的策略实现。

**持久化**：单一 canonical SQLite store 保存 Ledger、command/idempotency、payload refs 和需要原子一致的 metadata/projection；具体文件名是实现细节，不能按领域拆成无法共同提交的独立 SQLite 真相。加密 content-addressed payload 使用独立 blob 目录；逻辑所有权仍属于调用模块。后续可选 `analytics.duckdb` 只保存从 Ledger 重建的 lineage/observability 分析投影，不进入 Session 导出或权威备份。

**失败**：I/O、SQLite transaction、migration、backup、integrity check、rollback、corruption、digest mismatch、disk full、permission denied，以及可选分析投影的 schema/checksum/watermark mismatch、lag、replay 或 rebuild failure。迁移开始后到新版本完整性检查通过前 store 必须保持不可写；失败时回滚并保持显式 blocked，不能带着部分迁移结果启动写操作，也不得用空记录或旧 cache 掩盖失败。

**禁止**：解析 event payload 后决定 Run/Artifact/Context/权限/Provenance 语义，决定 Artifact 是否发布、Context 冲突策略、Event 合法性、删除范围或 retention 业务规则；禁止业务路径双写 SQLite/DuckDB、让 DuckDB 成为唯一事实、让客户端直接打开数据库文件、在迁移失败后继续写，或用滞后分析投影参与 publication validation。`arcwise-storage` 返回 typed 物理结果，不把 I/O failure 转成空记录、默认值或领域成功。

### 5.3 `arcwise-key-store`

**定位**：为 Message、Source、Context、Artifact、Voice 等受保护正文提供平台安全存储边界，不处理 provider/Tool credential。

**拥有**：正文加密密钥生成、每 payload data key 的包装/解包、Session deletion/search/client-state key 的安全保存与销毁、opaque key reference、平台 secure-store adapter contract 和密钥材料 zeroization boundary。

**输入**：Session/Policy 已授权的 typed key operation、principal/Session/payload/purpose refs，以及 macOS Keychain、未来 Windows Credential Manager 或其他受支持平台 adapter。

**输出**：只在目标加解密操作内短暂可见的 key material、opaque key reference、销毁 receipt，或 typed unavailable/locked/denied/corrupt/destroy failure。数据库和普通协议只接收 opaque reference 与非敏感 receipt。

**依赖**：`arcwise-contracts`、`arcwise-observability` 和平台 secure-store adapter；不得依赖 Session/Policy 的决策实现、Storage schema、Desktop UI 或 `arcwise-credentials`。

**持久化**：密钥材料只存在于平台安全存储和受控内存边界。Ledger、SQLite、blob、Arcwise 管理的 migration/rollback backup、日志和诊断只保存 opaque reference、purpose、非敏感状态和销毁回执。

**失败**：secure store locked/unavailable、生成失败、reference unknown/stale、scope/purpose mismatch、unwrap/integrity、销毁或 zeroization failure；不得生成临时替代 key、从 backup 恢复已销毁 key 或把不可解密内容返回成空正文。

**禁止**：决定主体是否有权读/删 Session、决定永久删除范围、保存 provider/Tool credential、把 key material 返回客户端/写入环境或数据库，或将一个 Session 的 key 用于另一个 owner scope。

## 6. 模型、工具与能力资源

### 6.1 `arcwise-capabilities`

**定位**：所有 Expert、ExpertTeam、Skill、Tool 和 provider package 共用的唯一 package/registry 解析与生命周期 owner。

**拥有**：通用 package manifest/envelope、registry snapshot、安装与更新计划、content-addressed package index、publisher trust、撤销水位、确定性依赖解析、`ResolvedPackageGraph` 和 `RunSnapshot.resource_lock` 的 package 部分。

**输入**：明确的 root package refs 与版本范围、registry metadata snapshot、本地 package inventory、trust store、revocation watermark、Runtime/平台兼容信息、ResolvedPolicy，以及需要时由私有客户端提供的最小商业授权证明。

**输出**：经过 hash、签名、信任、撤销、兼容性、权限和依赖检查的 exact package graph、锁文件、不可变 package content refs、安装/更新 proposal，或带完整依赖路径的 typed failure。Expert、Skill、Tool 等类型专属声明仍交给各自组件编译。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-storage`、`arcwise-observability`。不得依赖 Expert/Skill/Tool 编译器或 Runtime Agent Loop。

**持久化**：自身不直接写数据库；它把安装、信任、撤销和 lock 结果作为 typed proposal 返回给 Workspace/Runtime 领域 owner，再由 owner 通过 Events 原子提交，Storage 只落实 record/blob 事务。package bytes 进入 content-addressed blob；active/queued/finalized Run 的 lock 不可被更新或撤销记录原地改写。

**失败**：缺包、版本/依赖冲突、循环、同版本异内容、manifest/path/schema、hash/signature、publisher trust、registry metadata、rollback/freeze、撤销、兼容性、权限扩大、安装事务和商业授权证明失败。

**禁止**：解释 Expert/Skill 的业务声明、执行 Agent Loop/Tool、登录市场或处理支付、把安装确认当永久信任、静默选择较近版本、在 Run 中重新解析依赖，或让更新改变既有 Run Snapshot。

### 6.2 `arcwise-llm`

**定位**：LLM provider gateway、model catalog 和标准化 streaming adapter。

**拥有**：provider trait、model capability descriptor、request mapping、stream decoder、usage normalization 和 provider error normalization。

**输入**：完整 `ModelCallRequest`、已经固定的 exact model/provider ref、参数、credential handle、取消信号，以及由 Runtime 按已解析 policy 生成的本次 attempt 计划。

**输出**：`model_call_id`、`start -> delta* -> end` 事件、tool call proposal、usage、provider metadata 或 typed model failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-observability`；credential 只能通过 opaque broker handle 获取。

**持久化**：自身不拥有事实存储；每次 attempt、usage 和 provider operation ID 由 Runtime 通过 Events 写入 Event Ledger。受控 raw response 仅能以 hash 或加密 blob ref 留存。

**失败**：认证、rate limit、timeout、transport、provider protocol、stream truncation、unsupported capability、usage parse。是否再次调用由 Runtime 按已解析 policy 决定，Gateway 不能私下重试。

**禁止**：Expert routing、选择模型、制定重试规则、在计划外重试、静默换模型/provider、来源校验、把 model output 当 Evidence，或保存 credential 明文。

### 6.3 `arcwise-tools`

**定位**：已解析 Tool 的调用校验、授权预检、执行请求编排和 Observation 标准化。

**拥有**：Tool descriptor/trait、resolved Tool catalog、argument/result schema、ToolCall/ToolOutcome、execution request 和 Observation construction rules。通用 package registry、版本解析和信任状态属于 `arcwise-capabilities`。

**输入**：已锁定 Tool ref、结构化 arguments、Run Snapshot、policy decision、sandbox/trusted-host authorization。

**输出**：交给 Sandbox 的 typed execution request，或 `Result<ToolResult<TDetails>, ToolFailure>`、Observation、Source/Evidence refs、usage、Artifact candidate refs 和 tool lifecycle event proposals。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-sandbox`、`arcwise-artifacts`、`arcwise-observability`。

**持久化**：不直接写数据库；通过 Runtime/Event Ledger 提交事件，输出文件通过 Artifact importer 处理。

**失败**：未知 Tool/version、argument schema、permission、sandbox、timeout、cancel、provider、output schema、Observation hash。失败分支不能携带貌似成功的 content。

**禁止**：在 Tools 组件内运行要求隔离的代码、绕过 Sandbox、执行未在 Snapshot 中的 Tool、静默使用旧缓存、生成最终回答、把输出文件直接当 Artifact，或直接发布 Artifact。

### 6.4 `arcwise-skills`

**定位**：已经锁定的 Skill package 声明解析、验证和 prompt segment 编译。

**拥有**：`SkillResource` schema、Skill 声明 parser、dependency/allowed-tool semantic validation、instruction compiler 和 source metadata。通用 manifest、content hash、registry、信任、更新、撤销和版本锁定属于 `arcwise-capabilities`。

**输入**：`arcwise-capabilities` 返回的 exact package/content refs、已锁定 dependency graph、ResolvedPolicy 和 Expert dependency request。

**输出**：锁定版本的 `ResolvedSkill`、canonical prompt segment、Source/Trace metadata 或 typed resolution failure。

**依赖**：`arcwise-contracts`、`arcwise-capabilities`、`arcwise-policy`、`arcwise-observability`。

**持久化**：无独立 package cache；编译结果及其 exact input refs/hash 由 Run Snapshot 或调用者持久化。

**失败**：Skill 声明/schema、依赖种类、工具越权、instruction 编译和 Base Policy 冲突。通用 package/hash/signature/version failure 由 `arcwise-capabilities` 返回。

**禁止**：发现或安装 package、重新解析版本、执行副作用、拥有 Agent Loop、动态扩大能力、覆盖 Base Agent Policy 或在 Run 中漂移版本。

### 6.5 `arcwise-experts`

**定位**：已经锁定的单 Expert 声明编译，以及候选 Expert 的确定性意图匹配。

**拥有**：Expert schema、routing rules、model/tool/skill/output/voice/budget declaration compiler、意图匹配规则和 Expert 专属校验。通用 registry、package provenance、版本/依赖解析、信任、更新和撤销属于 `arcwise-capabilities`。

**输入**：用户入口意图或显式 Expert ref、`arcwise-capabilities` 返回的 exact package graph、已编译 Skill/Tool descriptors、project/user policy 和可用 provider catalog。

**输出**：`ExpertExecutionSnapshot`、resolution trace、缺失/冲突报告。

**依赖**：`arcwise-contracts`、`arcwise-capabilities`、`arcwise-llm` 的 catalog types、`arcwise-tools`/`skills` 的 descriptors、`arcwise-policy`、`arcwise-observability`。

**持久化**：无独立 registry/package cache；resolution trace 和最终 `ExpertExecutionSnapshot` 由 Runtime 通过 Events 持久化。

**失败**：Expert 声明/schema、路由歧义、已锁定依赖的种类或声明不兼容、模型能力不足、权限或输出契约冲突。package dependency/signature/trust/compatibility failure 由 `arcwise-capabilities` 返回。

**禁止**：发现或安装 package、重新解析版本、拥有 Agent Loop、直接调用模型/Tool、在 Run 中更换依赖或加入 Desktop license 分支。

### 6.6 `arcwise-teams`

**定位**：已锁定 ExpertTeam 声明、成员图、handoff、team memory、协调与 synthesis 规则。

**拥有**：Team 专属 schema/compiler、`team_run_id`/`member_run_id` 关系、allowed handoff graph、typed inbox、append-only team memory、completion/failure policy 和 synthesizer eligibility。通用 package 解析仍属于 `arcwise-capabilities`。

**输入**：已锁定 Team package graph、已编译成员 snapshots、成员 events/artifacts、预算、handoff command。

**输出**：交给 Runtime 的成员 Run 调度 command、handoff/team-memory event proposals、completion decision、synthesis input set 或 typed team failure。

**依赖**：`arcwise-contracts`、`arcwise-capabilities`、`arcwise-experts`、`arcwise-events`、`arcwise-policy`、`arcwise-provenance`、`arcwise-observability`。

**持久化**：自身不直接写数据库；成员状态、handoff 和 memory 由 Runtime 通过 Events 提交。每个成员拥有独立 event stream、Model Context 和 sandbox lease，成员 workspace 不共享。

**失败**：非法拓扑/接收者、成员失败、预算耗尽、memory revision/schema、缺失 required member、非法 synthesizer、来源 coverage 不足。

**禁止**：执行成员的模型/Tool loop、建立第二套 Runtime、模型临时发明成员、递归建队、隐式共享 mutable workspace/context、静默跳过失败成员，或让普通成员产出 Team deliverable。

## 7. 执行、上下文与扩展

### 7.1 `arcwise-runtime`

**定位**：唯一 Agent Loop 和 Run/Turn orchestration owner。

**拥有**：领域 command dispatch、Run/Turn 状态机、`RunSnapshot` 创建与冻结、command queue、single-owner reducer、模型/工具循环、暂停/恢复协调、Artifact intent 流程和 milestone eligibility 触发。启动恢复时，它根据 Events replay 与 Session recovery decision 给中断的旧 Run 生成唯一真实 `RunTermination`；用户选择继续时创建新的 lineage-linked continuation Run。它决定 Run/Turn 迁移是否合法并协调其他领域 owner，但只输出 typed event proposal/worker command，不自行声称已经持久提交。

**输入**：用户 final input、版本化 UserActionIntent 与 InputContribution、resolved entrypoint、Session/Context refs、client command、worker typed result、PendingInteraction result。

**输出**：交给 `arcwise-events` admission/commit 的完整 domain event proposal batch、model/tool/team/voice command、Artifact candidate/intents、Run projection proposal、唯一的 typed RunTermination 和 typed Runtime failure。

**依赖**：全部公共领域 crate，但只能通过它们的公开接口；`arcwise-runtime` binary 和 UI 反向依赖它。

**持久化**：不直接打开数据库或维护旁路状态；所有状态迁移必须经 `arcwise-events` 完成 admission/原子提交后，才能更新确定性投影和向调用方返回 accepted。发送用户消息时，行为、输入片段来源、Source/引用解析、Message 和 Turn 关联必须作为同一原子事件批提交。

**失败**：非法状态迁移、snapshot resolution、worker result 关联、event commit、policy/provenance/publication、checkpoint resume、budget/timeout/cancel。失败必须进入 ledger 并终止受影响操作；terminal event 必须区分正常完成、用户停止、LLM/Tool/Policy/Provenance/预算/Runtime/依赖失败并引用原始 error/call。

**禁止**：UI、license/update、provider 特例、SQL/文件布局、recovery database、共享可变状态的后台 worker、未记录的重试、替 Provenance 给出 publication approval、替 Artifacts 推进生命周期，以及绕过 `arcwise-events` 的状态变更；也禁止把旧 Run 改回 running、猜测未知外部副作用结果，或在输入来源校验失败时把粘贴、文件/消息引用或语音输入降级标记为普通键入。

### 7.2 `arcwise-context`

**定位**：为每一次 model call 构建有界 Model Context，并在压缩/offload 后保持原始 lineage。

**拥有**：prompt segment model、assembly order、token budget、selection、compaction summary、offload reference、prompt assembly hash 和 lineage map。

**输入**：Base Agent Policy、ResolvedPolicy、Expert/Skill instructions、明确授权的 Thread Context revisions、当前 Message/Event/Source/Evidence refs 和 model limits。

**输出**：canonical `ModelCallInput`、segment-to-origin mapping、assembly hash、compression/offload event proposals 或 budget failure。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-provenance`、`arcwise-session` 的只读 snapshots、`arcwise-observability`。

**持久化**：压缩/卸载结果作为派生 origin 和事件/blob ref；不拥有 Thread Context。

**失败**：上下文超限且无法合规压缩、缺失 origin、未授权 ctx、assembly hash mismatch、provider system instruction 不兼容。

**禁止**：写 Thread Context、把摘要变成新事实源、静默删除历史、读取 Sandbox Workspace 或把 ctx 当 Evidence。

### 7.3 `arcwise-interceptors`

**定位**：受约束的 lifecycle extensibility。

**拥有**：hook point schema、只读 Observer API、snapshot-authorized Mutator API、deterministic ordering、mutation diff 和 revalidation contract。

**输入**：immutable lifecycle view；Mutator 额外接收 Snapshot 内明确授权范围。

**输出**：Observer telemetry，或 typed mutation proposal、before/after hash 和 trace event proposal。只有 Runtime 可以接受 proposal 并推进状态。

**依赖**：`arcwise-contracts`、`arcwise-policy`、`arcwise-provenance`、`arcwise-observability`。

**持久化**：Observer 与 Mutator 都不直接写领域状态；每个 accepted/rejected mutation 由 Runtime 通过 Events 写入 ledger。

**失败**：未授权 mutation、顺序冲突、schema/permission/provenance/publication 重校验失败、interceptor crash/timeout。

**禁止**：Observer 持有 reducer command sender 或改变控制流，Mutator 直接改状态、扩大 Snapshot、静默换模型/结果，或任何 interceptor 绕过 schema、permission、provenance 和 publication 重校验。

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

**定位**：从 candidate 导入到不可变 Artifact、revision、publication/supersession 和 retention 的唯一生命周期 owner。

**拥有**：`ArtifactCandidate`、content hash/sealing、`role`、`status`、`audience` 三轴状态机、revision graph、manifest、retention and garbage-collection eligibility。

**输入**：candidate bytes/path、declared media/schema、origin/evidence refs、artifact intent，以及绑定同一 sealed revision/hash 和 validation snapshot 的 Provenance publication decision。

**输出**：sealed Artifact ref、lifecycle event proposal、revision link、published deliverable 或 typed rejection。

**依赖**：`arcwise-contracts`、`arcwise-storage`、`arcwise-provenance`、`arcwise-policy`、`arcwise-observability`。

**持久化**：content-addressed immutable blobs 通过 Storage primitive 保存；artifact metadata/revision/lifecycle 作为 Event Ledger 事实提交。published Artifact 不可原地修改，模块不得直接打开数据库绕过 Events。

**失败**：import/hash/schema、非法 role/status transition、未验证 intermediate、audience/permission、lineage/publication failure。

**禁止**：`isFinal`、以文件名表达状态、修改已发布内容、自行伪造或放宽 Provenance approval、把 sandbox file/stream delta 直接视为 Artifact，或让 Provenance/Runtime/客户端代替本组件推进 Artifact 状态。

## 9. Provenance、策略与会话

### 9.1 `arcwise-provenance`

**定位**：可信 Source 捕获、Origin/Evidence、Trace DAG、Canonical Data Lineage Graph、范围标注、publication gate 和 Provenance Export。

**拥有**：Source Capture、SourceRecord/immutable revision、EvidenceFragment、TraceNode/Edge、LineageNode/DerivationEdge、TextRange/StructuredPath/MediaRegion/TemporalRange mapping、root closure、上游/下游/路径/explain 查询契约、coverage index、lineage compiler、strict validator、Provenance Export plan/report/manifest/package 和独立验证器。

**输入**：文件/网页/API/UserInput/Tool adapter 返回的原始采集结果、Event Ledger、Source/Evidence、model/tool/STT/TTS calls、Context revisions、Artifact graph、output claims/ranges，以及用户选择的导出对象、权限与保存目标引用。

**输出**：完成复制、hash 和封存的 immutable Source revision，validated Trace/lineage projection、确定性 ancestors/descendants/paths/explain result、range map、coverage report，绑定 exact Artifact revision/hash 与 validation snapshot 的 publication approval，固定范围的可读报告和可验证 manifest/package、独立验证结果，或带精确缺口的 rejection。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-storage`、`arcwise-policy`、`arcwise-observability`。

**持久化**：可重建 Trace/lineage/coverage projection 和 Source metadata；原始 node/edge/domain facts 仍来自 ledger/immutable blobs。默认 SQLite projection；跨 Run 批量分析只有在 benchmark 和架构评审通过后才可使用 DuckDB projection。

**失败**：采集读取/复制/封存、内容在采集期间变化、未知/未授权 ID、DAG cycle、指向未来的 parent、非法 root、root closure 不完整、range 越界/重叠规则冲突、缺失 origin、事实无 Evidence、hash mismatch、coverage 不完整、projection lag/truncation、导出范围/权限/脱敏、manifest closure/digest/signature 或 package verification failure。

**禁止**：将 model call/Thread Context 自动当外部 Evidence、自动猜测来源、以相似度制造边、让文件/网页/API/Tool adapter、模型、客户端或分析 projection 创建 canonical Source/lineage、让客户端自行拼 report/manifest、推进 Artifact role/status/audience 或 publication 状态，或在严格校验失败后降级通过。

### 9.2 `arcwise-policy`

**定位**：公共 Runtime Base Agent Policy、principal/capability 权限和执行授权 gate。

**拥有**：policy AST、allow/deny/ask decision、capability/resource scopes、project trust、Base Policy version/hash、conflict validator 和 PendingInteraction authorization rule。

**输入**：principal、Run Snapshot、requested resource/action、Tool arguments、sandbox profile、Source/context namespace、runtime policy resources。

**输出**：typed allow/deny/ask decision、理由代码、required interaction、policy trace。

**依赖**：`arcwise-contracts`、`arcwise-observability`；策略资源正文来自版本化公共文件。

**持久化**：policy snapshot/hash 和 decision event 进入 ledger；secret 不进入日志。

**失败**：policy 缺失/hash 不符、冲突、未知 principal/resource/action、无法表达 provider system instruction、authorization stale。

**禁止**：执行模型、Tool、Sandbox 或其他副作用，默认 allow、静默降级、处理 license entitlement、让 approval 绕过 argument/sandbox/provenance 校验，或允许 package 覆盖 Base Policy。

### 9.3 `arcwise-session`

**定位**：Session/Thread 投影、持久 Thread Context、branch、永久删除协调和 crash recovery。

**拥有**：Session tree、linear Thread event membership、Thread metadata、确定性 `SessionSummaryProjection`、摘要 snapshot watermark、append-only Context revision、namespace ACL、copy-on-write branch、optimistic revision、recovery checkpoint binding，以及永久删除的资格判断、完整目标计划、进度与组件回执聚合。

**输入**：committed ledger events、Context read/write command、expected revision、branch/fork command、authorized namespace scope。

**输出**：Session/Thread projection、带 `as_of_commit_position`/version/state hash 的摘要快照、exact Context revision snapshot/ref、branch mapping、checkpoint/recovery decision、永久删除计划/进度/完成或失败 proposal，以及 conflict result。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-storage`、`arcwise-policy`、`arcwise-observability`。

**持久化**：Thread Context revisions、删除请求/计划 hash/组件 receipt 和最小完成或失败回执作为 append-only events 保存；Session/Thread/summary/recovery views 是可从 Ledger 重建的 projections，不是独立可写事实。不存在独立 recovery database。

**失败**：revision conflict、namespace unauthorized、schema invalid、branch ancestry、summary projection lag/failure/version mismatch、checkpoint/event mismatch、删除资格/计划/组件 receipt/清理失败、storage corruption。

**禁止**：运行 Agent Loop、控制 Run/Turn 状态、执行物理存储/索引/Artifact/草稿清理、直接销毁 key、改写 Ledger 历史、建立 recovery database、原地覆盖 ctx、直接写 summary projection、丢失 branch lineage、把 ctx 当 Model Context 或 Sandbox Workspace、把 Context entry 自动当 Evidence。

### 9.4 `arcwise-settings`

**定位**：Profile/Workspace 共享设置的版本化状态，以及每个 Run 的确定性设置解析 owner。

**拥有**：setting key/schema registry、Profile/Workspace revision、precedence/conflict rules、expected-revision validation、`ResolvedRunSettings`、input watermark 和 settings hash。公共类型仍由 `arcwise-contracts` 定义。

**输入**：typed put/delete command、expected revision、Profile/Workspace snapshots、Run/queued-plan overrides、Policy 和解析水位。

**输出**：setting mutation event proposal，或带每个值来源/revision、冲突和 canonical hash 的 resolved settings。最终激活由 Runtime 在同一 transaction 固定进 Run Snapshot。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-policy`、`arcwise-storage`、`arcwise-observability`。

**持久化**：自身不直接写数据库；Profile/Workspace changes 作为 append-only events 提交，projection 可重建。单次 Run override 只属于 plan/snapshot，不回写共享设置。

**失败**：未知 key、schema/value、revision conflict、scope/permission、precedence conflict、watermark/hash mismatch 或包含 secret 正文时明确失败。

**禁止**：让客户端自行合并并提交“最终设置”、把单次 Run 值写回 Profile/Workspace、在 active Run 中热改 snapshot、保存 credential 明文，或用默认值掩盖冲突。

### 9.5 `arcwise-search`

**定位**：从 committed events 构建可删除重建、权限感知的本地搜索 projection。

**拥有**：versioned tokenizer、Session-keyed fingerprints、projector、indexed watermark、readiness/complete/state hash、稳定排序、候选复核和 authorized snippet contract。

**输入**：committed Ledger events、精确 payload revisions、index policy、Session search key handle、principal 和 query scope。

**输出**：带 `as_of_commit_position`、`indexed_through_commit_position`、readiness、`complete`、projection version/state hash 的授权搜索结果，或 typed projection/query failure。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-storage`、`arcwise-policy`、`arcwise-session`、`arcwise-observability`。

**持久化**：SQLite 中的可重建 search projection；受保护正文只存 keyed fingerprint，不保存明文词项或可逆字典。删除、撤权或关闭索引触发可观察 cleaning。

**失败**：lagging/rebuilding/cleaning/failed、tokenizer/projection version、state hash、key unavailable、权限复核、payload revision 或存储失败必须返回 `complete: false`，不能显示为无结果。

**禁止**：成为 Event Ledger、Evidence 或 Source 真相，参与 publication validation、替 Model Context 选材、返回未经当前权限复核的 snippet，或让索引绕过 Session deletion key。

### 9.6 `arcwise-notifications`

**定位**：从 committed domain events 派生最小化通知 intent，并协调不可信 delivery adapter。

**拥有**：notification policy projection、outbox intent、稳定 deduplication ID、privacy/template contract、delivery attempt/checkpoint 和 adapter protocol。

**输入**：committed event、当时有效的 resolved notification policy、recipient/channel scope 和 adapter delivery report。

**输出**：幂等 notification intent/event proposal、accepted/failed/outcome-unknown delivery checkpoint 和关联 diagnostic refs。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-policy`、`arcwise-observability`。

**持久化**：intent 与 outbox checkpoint 持久、可重建且按 source event/policy/channel/recipient 去重；adapter 本身不保存任务真相。

**失败**：policy/template、privacy redaction、adapter unavailable/rejected/timeout、duplicate conflict 和 unknown outcome 显式可见；不支持幂等的平台不能声称 exactly-once。

**禁止**：接受外部“创建通知”命令、由未提交或 transient event 触发、在锁屏内容泄露正文/Source/Tool/private capability/secret，或让投递结果推进 Run、Team、Artifact、Voice 或 Session 状态。

## 10. Voice

### 10.1 `arcwise-voice`

**定位**：公共 Voice Session、VAD/STT/TTS、milestone brief、barge-in 和 audio provenance 语义。

**拥有**：VoiceSession state machine、framed binary audio sequencing、STT partial/final、Transcript revision、milestone eligibility/coalescing、SpokenBrief validation、TTS/alignment/playback acknowledgement 和 barge-in policy。

**输入**：已协商 audio frames/capabilities、resolved STT/TTS/voice refs、Run milestone events、validated spoken text、playback/interrupt acknowledgement。

**输出**：final transcript Source proposal、Voice/Transcript/Brief/TTS event proposals、audio Artifact candidate refs、TemporalRange alignment、stop-playback command 或 typed voice failure。

**依赖**：`arcwise-contracts`、`arcwise-events`、`arcwise-llm`（仅 brief model gateway）、`arcwise-policy`、`arcwise-provenance`、`arcwise-artifacts`、`arcwise-observability`。

**持久化**：自身不直接写数据库；高频 raw frames 不进 Event Ledger，segment hash、final transcript、Brief、TTS record、alignment 和 playback acknowledgement 由 Runtime 通过 Events/blob primitive 保存并遵守 retention contract。

**失败**：permission/device 由 adapter 上报；核心处理 channel/sequence/buffer/STT/Brief validation/TTS/alignment/playback ack/duplex negotiation failure。不得掉帧后继续伪装完整。

**禁止**：让 STT partial 触发 Turn、逐 token 朗读、生成未记录或未验证的 spoken summary、制造 word timestamp、把 barge-in 当 Tool cancel、选择 Snapshot 外 provider/voice、直接控制麦克风/扬声器、后台监听或控制私有 UI。

## 11. 可观测性与公共 API

### 11.1 `arcwise-observability`

**定位**：一级公共运行时诊断能力：跨进程统一操作记录、结构化日志、metrics、distributed trace、查询和诊断导出适配。

**拥有**：`DiagnosticContext` 传播、`OperationDiagnostic` lifecycle/schema validation、redaction、append-only diagnostic store、按 resource/call/Run/trace 的诊断树查询、span/event helpers、trace exporter interface、health counters，以及 Diagnostics Export 的 immutable preview plan、plan hash、bundle/manifest/receipt 和本地校验。

**输入**：模块操作生命周期及 `thread_id`、`run_id`、`turn_id`、resource/tool/model/member/sandbox/voice IDs、Ledger/Trace refs、typed error 和受控 payload ref。

**输出**：结构化 log/span/metric、可关联 diagnostic reference、按操作树展开的只读查询结果，以及绑定选择、Ledger/diagnostic 水位、权限快照和脱敏策略的 export plan 或本地 diagnostic bundle/receipt；不可改变业务返回值。

**依赖**：`arcwise-contracts`，以及 tracing/metrics exporter 库。

**持久化**：append-only diagnostic stream 按 retention/redaction policy 写本地诊断；正文和 secret 默认只记录 hash/ref。payload 清除后仍保留关系、时间、stable code、hash、redaction state 和清除记录；这不是 Event Ledger 的第二事实源。

**失败**：exporter 不可用、写盘失败、redaction/schema/context failure、关联缺失、export plan stale/expired/hash mismatch、required category 缺失或 manifest 不一致都返回 typed failure 并留下本地 health record；不得静默丢弃或生成不完整 bundle。关键审计链无法建立时由调用模块按 policy 决定 fail closed；普通 telemetry exporter 失败不得篡改领域结果，但必须可见。

**禁止**：记录 credential、无限制 Source body、private chain-of-thought，依赖隐式 async/FFI context，通过诊断副作用驱动状态机、重试或权限决策，把 diagnostic stream 当 Event Ledger，把 diagnostic correlation 当 Provenance evidence/lineage，执行时扩大 preview 选择范围，或把本地 bundle 自动上传/交给 license、update、telemetry 服务。

### 11.2 `arcwise-sdk`

**定位**：公共 Rust embedding API，是 TUI 进程内路径与 Runtime helper host 访问同一 Runtime 的唯一稳定入口。

**拥有**：Runtime builder/config、带 command ID/idempotency key 的 typed command handle、Events durable subscribe/ACK/replay 的 public facade、只读 projection/query、Session Summary snapshot-watermark query、lifecycle/shutdown 和 test harness entrypoints。事件顺序、cursor 和重放规则仍由 Events 拥有；进程内调用与 helper transport 必须返回相同 contract/result/event/error。

**输入**：公共配置、storage/provider adapters、client commands 和 subscriptions。

**输出**：typed handles/streams/query results 和显式 initialization/runtime/shutdown errors。

**依赖**：`arcwise-runtime` 及必要公共 contracts；不暴露未稳定内部 reducer/storage 类型，也不要求 embedding caller 理解 SQLite、worker 或 provider 内部对象。

**持久化**：无独立状态或 cursor store；全部委托 Events 和相应领域模块。

**失败**：配置不完整、adapter 不兼容、runtime start/stop、command idempotency、subscriber commit position/ACK/sequence、summary watermark 和 query failure。

**禁止**：重新排序、补造或过滤 committed events，建立 SDK shadow state，加入 Desktop 私有 convenience 分支，让 transport 特例渗入领域 API，提供绕过 policy/provenance/events admission 的“快速 API”，或让 embedding caller 直接变更领域状态。

### 11.3 `arcwise-tui`

**定位**：可复用的 Ratatui 交互组件和终端视图状态。

**拥有**：layout、component/presentation state、只读 client projection checkpoint、当前 Session 与 Workspace 浏览、command palette/search、composer、显式启用后的加密 client-local 当前草稿、message/artifact renderer、`[S1]` 标记、block/range trace/source navigator、voice status 和 accessibility-friendly terminal behavior。

**输入**：SDK projections/events、用户键盘/粘贴/resize 输入。

**输出**：包含 action kind、目标 revision/range/hash 和输入采集方式的版本化 UI intent/command，以及 terminal frames。

**依赖**：`arcwise-contracts`、`arcwise-sdk` 的 public view API。

**持久化**：仅 UI preference、可丢弃 client projection checkpoint 和显式启用后的加密最新草稿。草稿恢复默认关闭；领域状态不持久化在 TUI，草稿不进入 Ledger/search/diagnostics/model/provenance，发送成功、明确丢弃或收到 Session 删除回执后必须清除。

**失败**：render/terminal capability、invalid projection sequence、command validation。必须显式显示 Runtime/Tool/Provider/Provenance 错误。

**禁止**：直接打开 Runtime 数据库、离线排队 mutation、执行或修正 Runtime 行为、隐藏失败、自己推断 action availability/Evidence、把 provisional stream 显示为 published deliverable，或直接写 UserAction/InputContribution 事件。客户端不得把未知采集方式猜成 `Typed`，也不得用本地缓存/草稿补造已提交事实。

### 11.4 `arcwise-credentials`

**定位**：把已授权 opaque credential handle 解析为单次 provider/Tool 调用可用 secret 的最小 broker。

**拥有**：provider/Tool credential 的 opaque handle、call/resource/scope binding、single-use/expiry enforcement、受控 secret delivery channel 和 credential zeroization boundary。正文加密密钥及其 secure-store adapter contract 属于 `arcwise-key-store`。

**输入**：已通过 Runtime/Policy 校验的 credential request、exact call/resource/principal refs 和平台 credential-store adapter。

**输出**：只对目标调用短暂可见的 secret material，或 typed denied/unavailable/expired/store/transport failure。调用模块只能使用，不能持久化或转发。

**依赖**：`arcwise-contracts`、`arcwise-observability` 和平台 credential-store adapter；不依赖 provider 业务实现、Session database、`arcwise-key-store` 或 Desktop UI。

**持久化**：Arcwise 只保存 opaque reference 与不含 secret 的使用审计；secret 正文只存在于平台安全存储和单次受控调用内。

**失败**：未知/stale handle、scope/principal/call mismatch、拒绝、secure-store locked/unavailable、pipe/transport 和 zeroization failure；不得降级匿名调用或查找环境变量。

**禁止**：把 secret 写入 helper 环境、command/event、Ledger、Trace、日志、诊断包、crash report、Model/Thread Context、Artifact、Source，或通过普通 client RPC 返回。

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

WIT 只定义扩展进程与宿主之间可以如何交换受控值、流和资源句柄。公共 ID、command、event、error、Run/Tool/Voice/Artifact/Provenance 语义仍以 `arcwise-contracts` 为准；WIT 不能另设同义状态机、默认值或更宽松错误行为。

### 12.3 `protocol/generated/typescript`

**定位**：外部客户端可选 TypeScript bindings。

**拥有**：无领域语义，只拥有可重生成的 codec/types/client stubs。

**输入**：领域 codec/types 来自 versioned JSON Schema；扩展 client stubs 来自 versioned WIT。

**输出**：生成代码和 compile fixtures。

**禁止**：手写另一套 Runtime、状态机默认值或与 Rust 不一致的容错解析。

### 12.4 `protocol/conformance`

**定位**：验证进程内 SDK、helper、平台客户端和扩展实现语义一致的规范 fixture。

**拥有**：handshake、durable subscribe/ACK/replay、transient stream、event ordering、cancel、pause/resume、artifact hash、provenance、audio、failure 和 version compatibility fixtures。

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

Bridge 不读取 Run Snapshot、Policy、Tool manifest 或 Artifact metadata。`sandboxd` 必须在调用前把这些内容解析成最小、明确的 VM operation；Bridge 只验证自身协议形状与平台 handle 生命周期，不能根据平台能力放宽上游要求。

### 12.6 E2E Harness

**定位**：从公共产品入口证明已激活功能真实可交付的黑盒测试与发布门禁 owner；这是测试基础设施，不是产品 Runtime 服务。

**拥有**：稳定 scenario registry、feature-to-scenario coverage ledger、deterministic fake providers/clock/IDs、真实边界 fault injection、跨客户端 oracle、machine-readable report、结构化 evidence bundle 和 CI tier/release gate。

**输入**：feature checklist、公开 commands/protocol、固定 fixtures、目标平台与版本矩阵。

**输出**：JUnit-compatible result、场景/功能双向覆盖报告、Ledger/Trace/Artifact/客户端断言摘要、失败诊断 Artifact 和 release gate decision。

**依赖**：只依赖公开 SDK/protocol/client surfaces、只读 Ledger/Trace/Artifact inspectors 和测试专用注入 contract；不得依赖 reducer 私有 API 或直接数据库写入。

**持久化**：CI/test artifact store 保存机器可读报告和经过脱敏的证据；它们不是产品 Event Ledger 或用户 Session 数据。

**失败**：任何 required 场景、覆盖映射、证据生成、平台/版本矩阵或安全脱敏失败都使相应门禁失败；重跑只用于诊断，不能把首次失败改写成成功。

**禁止**：创建永远通过的 placeholder、用 sleep 猜竞态、篡改内部状态制造前置条件、自动接受新 golden、因实现变化删除断言，或把 secret/完整 Source/private eval 写入 CI artifact。

## 13. 公共资源目录

### 13.1 `sandbox/images.lock`

**定位**：Sandbox 可以使用的镜像、guest kernel/rootfs 和构建来源的公开不可变锁定资源。

**拥有**：exact OCI image digest、guest kernel/rootfs digest、构建来源、架构、最低 provider/runtime version 和兼容性 metadata。

**输入/输出**：由受审查的可重现构建流程更新；Capability Resolver 和 Sandbox 只读 exact entry，并把采用的 digest 固定进 Run Snapshot/ExecutionRecord。

**失败**：未知 digest、tag-only ref、架构/版本不兼容、内容或构建来源校验失败必须在创建 lease 前硬失败。

**禁止**：用 tag、客户端设置、package 自带镜像或运行时下载替代 exact digest，或在 lock 中表达网络/文件权限和 Artifact 规则。

### 13.2 `policies/base-agent-policy.md`

**定位**：所有 Agent Run 必须使用的公开最高优先级行为合同；它不是安全校验实现本身。

**拥有**：版本化政策正文、资源版本和 canonical content hash。`arcwise-policy` 拥有解析、冲突判断和 Rust enforcement gate。

**输入/输出**：构建时生成 exact resource ref/hash；每个 Run 写入 Snapshot、Model Context refs 与 Trace。

**失败**：缺失、hash 不符、解析冲突或 provider 无法表达 system-level instruction 时，在模型调用前失败。

**禁止**：被 Expert/Team/Skill/Tool/provider 或私有 package 覆盖、由客户端临时替换，或被当成权限、Sandbox、Provenance 和 publication validator 的替代品。

### 13.3 `experts/`

内置开放 Expert packages。每个包包含 manifest、instructions、dependency lock、schema、测试和内容 hash；不得包含私有 credential 或 Runtime patch。

### 13.4 `teams/`

内置开放 ExpertTeam packages。只描述成员、拓扑、handoff、memory、completion 和预算，执行语义来自 `arcwise-teams`。

### 13.5 `docs/`

架构、ADR、协议与扩展开发文档。模块、协议、持久化、技术选择或产品方向改变时，必须同步更新 `architecture.md` 和受影响文档。

### 13.6 Public release pipeline

**定位**：把已经通过 required gates 的公共源码构建成可验证、可兼容消费的正式发布物；这是 CI/release 逻辑 owner，不要求新增占位 crate 或源码目录。

**拥有**：release manifest、artifact versions、checksums/signatures、SBOM、protocol/schema/audio/image bundles、compatibility matrix 和发布顺序。

**输入**：固定 toolchain/lockfile、通过测试的 TUI、Runtime SDK/helper、sandboxd、Apple bridge、schemas/WIT、image lock 和 conformance evidence。

**输出**：不可变 public release refs 及其 verification metadata。

**失败**：测试门禁、不可重现构建、checksum/signature、SBOM、schema drift、兼容矩阵或 release ordering failure 阻止发布。

**禁止**：发布未测试的私有依赖、把 Desktop/license 逻辑放进公共 bundle、允许消费者 patch 后沿用原签名/版本，或为路线图组件预建空产物。

## 14. Desktop 私有模块

### 14.1 `apps/macos/Arcwise`

**定位**：macOS 26+ 原生 SwiftUI 客户端。

**拥有**：`WindowGroup`、`Settings`、`NavigationSplitView`、toolbar/commands/search/inspector、Conversation/Composer/Run progress、权限 sheet、Artifact/Trace/Source views、Voice UI，以及唯一 Runtime owner 的发现、签名/hash/version 校验、helper supervisor 和 bounded restart presentation。View 只消费 generated Swift protocol types 和 `desktop-domain` presentation model。

**输入**：生成 Swift protocol types、签名 helper events、NativeAudioController state、licensing/update client state。

**输出**：公共 RPC command、原生 UI intent、用户授权/取消/恢复结果。

**失败**：helper owner/validation/lifecycle/protocol、client projection replay/hash、control lease、权限、bookmark、audio device 和 presentation mapping 错误必须显示具体原因与关联 ID。断线时立即禁写并停止 capture/playback；重连校验前不能恢复写入或自动继续 Run。

**禁止**：导入未发布 Runtime internals、手写替代公共 DTO、直接打开 Runtime 数据库、启动第二 writer、Agent Loop、来源编译、Artifact 发布判断、未记录 spoken summary、opaque 自绘 glass 或替代系统错误语义。

### 14.2 `packages/desktop-domain`

**定位**：只属于 Desktop 的导航、窗口和 presentation model。

**拥有**：selection、panel/inspector state、window routing、view preferences、只读 client projection checkpoint、`current/stale/replaying/invalid/incompatible` 同步状态、control-lease presentation 和 generated protocol projection adapter。显式启用草稿恢复后，它拥有由 Keychain 包装 key 加密的 client-local 最新草稿 store；恢复默认关闭且只保留最新未发送草稿，不保存逐键历史。

**持久化**：窗口/presentation metadata、可丢弃 projection checkpoint 和加密最新草稿；不保存领域状态。Session deletion receipt、Runtime 确认发送成功、用户明确丢弃或 client-state retention 到期会幂等清理对应草稿。

**禁止**：复制公共 Run/Artifact/Trace 状态机、自己推断领域动作/权限、把 projection checkpoint 当当前事实、建立 writable shadow truth、跨客户端自动同步草稿，或把本地草稿/缓存提交为已发生事实。

### 14.3 `packages/native-audio`

**定位**：AVFoundation 麦克风采集、扬声器播放、权限、设备变化、真实 sample level 和 playback acknowledgement adapter。

**输入/输出**：PCM frames、framed socketpair、play/stop command、device/permission/level/playback acknowledgement。

**失败**：permission denied/lost、device removed、format/channel mismatch、buffer/backpressure、playback failure，全部显式上传 Runtime/显示 UI。

**禁止**：VAD/STT/TTS、milestone/Brief 生成、barge-in 任务决策、audio provenance、后台监听、假 waveform、把 speaker echo 当用户语音，或在 Runtime stop/disconnect/permission loss 后继续采集。

### 14.4 `packages/licensing-client`

**定位**：Desktop entitlement 获取、验证和商业 capability 购买/安装授权。

**拥有**：商业账户会话、购买/续期 UI service calls、private registry credential、平台安全存储和最小签名 authorization proof 获取。完整 proof、token 和 credential 不进入公共 Runtime。

**输出**：商业 package availability、用户可见 entitlement state，以及交给 Capability Resolver 的最小签名 proof。

**失败**：登录、支付/服务、签名、过期、离线期限、registry credential 和安全存储失败必须明确显示，不能伪装为公共能力或空结果。

**禁止**：解释或执行 capability、修改 Run Snapshot 之外的 active Run、改变公共 Runtime correctness、Tool result、Evidence/Provenance gate，或用 edition flag 降低校验。

### 14.5 `packages/update-client`

**定位**：Desktop 应用及其随附已发布 public Runtime bundle 的签名更新工作流。

**拥有**：update manifest 获取、版本选择展示、下载、签名/checksum/SBOM 校验、原子安装、失败回滚和用户可见状态。Capability package 更新仍属于公共 `arcwise-capabilities`。

**失败**：manifest、网络、签名、hash、兼容性、磁盘、安装、重启和回滚失败都必须保留旧可用版本并明确显示。

**禁止**：patch 或重编译 bundled public Runtime、改变公共协议/领域语义、处理 capability package 版本解析、跳过签名，或在失败后谎报已更新。

### 14.6 `generated/swift` 与 `generated/csharp`

从 `arcwise-contracts` 生成的公共 schema 创建的协议消费者。Swift 当前使用，C# 等 Windows 阶段启用。生成目录不得包含手写领域规则；生成差异必须由 Rust canonical types 和公共 schema 变化解释，不能反向成为领域定义源。

### 14.7 `vendor/runtime`

保存由 exact public release ref 固定、并经过 checksum/signature/SBOM 校验的公共 helper、sandboxd、Apple bridge、image locks 和 schema bundle。私有 CI 不得 patch、重编译、替换单个二进制后沿用原版本，或混用不同 release 的组件；升级必须按公共 compatibility matrix 原子更新完整兼容集合。

### 14.8 Desktop tests

- `protocol-conformance`：验证 RPC/事件/错误兼容。
- `provenance-parity`：验证 TUI/Desktop 查询同一 Artifact 得到相同来源结果。
- `client-state-parity`：验证 projection 水位/hash、action availability、错误、control lease、草稿边界和辅助功能语义。
- `helper-supervision`：验证单 owner、签名/hash/version、断线停音频、有界重启、replay 后解锁和不自动继续 Run。
- `desktop-license-boundary`：证明 license failure 不改变公共 Runtime 结果。

## 15. 商业能力模块

### 15.1 `experts/`、`teams/`、`skills/`、`tools/`

分别保存私有能力源码，格式和运行接口与公共包完全相同。该源码不进入 Desktop 或公共 Runtime 仓库；私有 Tool 若可执行，必须使用 versioned WIT/WASI 或显式 out-of-process protocol，并继续经过公共 Policy、Sandbox、Trace 和 Artifact gate。

### 15.2 `evals/`

私有 regression/quality/provenance 数据集。只用于 CI，不进入用户交付包；测试必须覆盖输出契约、证据完整性、预算、失败策略和团队 handoff。

### 15.3 `registry/catalog`

商业 package metadata、版本、compatibility range、publisher、content hash、撤销状态和下载 reference。它只发布符合公共 package schema 的 catalog；旧版本 metadata/hash 必须保留，不能用新内容覆盖历史版本。

### 15.4 `registry/signing`

只保存签名流程和 CI secret reference，不保存 private key。发布物包含 public-schema manifest、dependency lock、content hash 和 publisher signature；签名不能赋予绕过 Runtime Policy、Sandbox 或 Provenance 的权限。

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
  -> kernel/storage/key-store/observability
  -> events/policy/settings/search/notifications/credentials/capabilities/llm/tools/sandbox/artifacts/provenance/session/voice
  -> skills/experts/teams/context/interceptors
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

这里的箭头表示“下游可以依赖上游”：`runtime` 可以依赖 `events` 和 `storage` 的公开接口，`events`/`storage` 不能反向依赖 `runtime`。运行时的一次写命令则沿相反的调用方向从 client/SDK 进入 Runtime，由 Runtime 产生领域 proposal，再调用 events admission，最后由 events 使用 storage transaction 落盘。

禁止的反向关系：

- 公共仓库依赖 Desktop 或 Commercial Capabilities；
- contracts 依赖 provider、storage、Runtime 或 UI；
- runtime 直接依赖 SQLite/file layout 或绕过 events admission 提交状态；
- events 反向依赖 runtime、provider 或产品 UI，并替领域 owner 制定迁移规则；
- storage 进行领域决策；
- sdk/helper 增加仅 Desktop 可用的领域 command 或跳过 Runtime gate；
- UI 直接写 Event Ledger、Thread Context、Artifact 或 Trace；
- provider/worker 在 reducer 外修改共享领域状态；
- Artifact Store、Thread Context、Model Context 或 Sandbox Workspace 相互替代；
- generated bindings 反向成为 canonical domain model。

## 18. 实施验收清单

创建任一模块时至少满足：

- `Cargo.toml`/target 路径与本文名称一致，依赖方向通过自动检查；
- Phase 0 workspace 只创建确认的四个 crate；逻辑模块先以内部 module 和受测边界存在，未满足拆分条件时不得出现空 crate/binary/facade；
- public types 位于 `arcwise-contracts` 并生成 deterministic schema snapshot；
- `arcwise-contracts` 的 dependency test 证明不依赖 Arcwise 上层 crate、I/O、数据库或 UI；generated Swift/TypeScript/C# 只能由 schema 重建；
- 所有外部输入返回 typed error，不使用 `unwrap`/`expect` 处理正常失败；
- Runtime reducer 只产生完整 event proposal，`events` 在同一 admission/append transaction 提交 command result 与 Ledger；fault injection 证明两者之间没有半提交或直接 SQL 旁路；
- storage contract tests 只验证 transaction/blob/lock/migration/projection primitives，并用故障注入证明迁移前加密备份、完整性校验、失败回滚和 blocked writes；依赖检查阻止其引用 Runtime/Artifact/Session 产品策略；key-store tests 证明权限决定来自 Session/Policy、数据库/backup 只有 opaque refs、密钥销毁不可由旧 backup 撤销且任何失败不生成替代 key；
- capability resolver conformance tests 证明所有能力种类共用同一套 manifest、hash、版本锁定、trust、update 和 revocation 规则；Expert/Skill dependency graph 中不存在各自的 registry/resolver 实现；
- LLM Gateway tests 证明 provider adapter 不选择模型、不在 resolved attempt plan 外重试或切换 provider；Tool/Sandbox tests 证明隔离执行、Artifact candidate 和 publication 边界分离，required sandbox 失败时不触碰宿主执行路径；
- Runtime concurrency tests 证明迟到、重复、旧 generation 和错误 snapshot 的 worker result 不能改 Run/Turn 状态；Model Context tests 证明装配器只读 exact Thread Context revision，压缩摘要不会回写成 Session 事实；
- Artifact/Provenance tests 证明 approval 绑定 exact sealed revision/hash、Provenance 不推进 Artifact 状态、Artifacts 不能绕过 approval，且 correction 总是新建 revision；Source Capture tests 证明 adapter 只能返回原始采集结果，只有 Provenance 可在复制/hash/封存成功后建立 immutable revision；Provenance Export tests 证明范围固定、report/manifest 一致并可由独立验证器发现 digest/closure/signature 错误；observability fault tests 证明诊断存储或 exporter 故障不会伪造领域成功、Ledger event 或 Evidence；
- Team tests 证明成员 Run/event stream/Model Context/sandbox lease 独立且只通过 typed handoff、team memory 或不可变引用共享；Voice tests 证明 native adapter 不包含 STT/TTS/Brief/barge-in 决策，所有 audible Agent 内容都引用已验证 spoken text；
- Interceptor tests 证明 Observer 无 command sender、Mutator 只能提交 snapshot-authorized proposal，固定顺序可重放且接受前完成全部重校验；
- SDK/helper/protocol conformance tests 证明 Events 是 cursor/order/replay 唯一 owner，进程内与 helper 路径返回相同事件和错误，生成 bindings 可从 Rust schema 重建且不能加入手写领域默认值；
- TUI/Desktop client tests 证明 Workspace 浏览、命令搜索、Inspector 和操作可用性只消费 SDK/public projections；stale/replaying/invalid/incompatible 时禁止 mutation，恢复后不重复提交命令；
- draft tests 证明默认不落盘、启用后只保存加密最新草稿，并在发送成功、丢弃、Session 删除或 retention 到期时清除；native-audio tests 证明 stop/disconnect/permission loss 全部停止采集且 adapter 不包含 Voice 决策；
- licensing/update boundary tests 证明 entitlement/update failure 不改变公共 Runtime 结果、Provenance 或已安装 capability 解析，失败更新保留旧签名版本且不能 patch public Runtime；
- sandboxd/Apple bridge tests 证明输入必须是已验证 exact image/profile operation，资源、网络、symlink、bridge crash 和 cleanup failure 均硬失败，调用图中不存在 Policy/Artifacts/reducer 依赖或宿主 fallback；
- Base Policy/image lock tests 证明 exact hash/digest 固定进 Run/ExecutionRecord，package/client 不能覆盖且 tag-only image 被拒绝；
- commercial repository dependency tests 只允许公共 released contracts，禁止 Desktop/Runtime internals；release reproducibility tests 校验 manifest、checksum、signature、SBOM、compatibility matrix，并证明 Desktop vendor bundle 与 exact public release 逐字节一致；
- credential tests 证明 handle 绑定 principal/call/resource、single-use/expiry 和失败零 fallback，进程环境、Ledger、Trace、日志、诊断包与 client RPC 均找不到 secret；settings tests 证明 revision/precedence/hash 可重放且 client 计算不能替代 Runtime resolution；
- search tests 证明 watermark/readiness/complete/权限复核/删除清理正确，lag/failure 不显示成无结果且索引不参与 publication；notification tests 证明只从 committed events 幂等派生，delivery accepted/failed/unknown 都不改变领域 projection；
- diagnostic export tests 证明 preview/execute 绑定 exact plan、水位、权限与脱敏策略，本地 bundle 不自动联网；E2E harness self-tests 证明 coverage 双向闭合、required failure 阻止发布、重跑不覆写失败且 golden 不能自动接受；
- 关键路径日志含 `thread_id`、`run_id`、`turn_id` 和相关 resource IDs；
- 日志不包含 secret、无限制 Source body 或 private chain-of-thought；
- worker/provider failure、取消、超时和 crash recovery 有测试；recovery tests 证明不存在第二 recovery store、旧 Run 只有一个真实终态、continuation 使用新 Run/Snapshot，且 `outcome_unknown` 不会被猜测或自动续跑；
- permanent deletion tests 证明 Session 计划覆盖 key、payload、search、Artifact/cache/checkpoint 和已启用草稿，所有 owner receipt 齐全后才完成，Ledger 只留下最小删除回执且旧备份不能恢复已销毁 key；
- TUI 进程内 SDK 与 helper 路径通过相同 conformance fixture；
- helper 使用用户私有本地 endpoint，peer/handshake 校验后只转发 SDK contract；stdout/stderr、TCP listener 和 direct database query 不得承载领域协议；
- TUI/Desktop client-state tests 证明投影/草稿与领域事实分离，客户端依赖图中不存在 Runtime storage adapter；
- 来源、Artifact、Thread Context、Voice 和 Team 模块包含非法迁移与重放确定性测试；
- 模块边界变化同步更新 `docs/architecture.md` 与本文。
