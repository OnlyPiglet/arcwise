# Arcwise 双版本模块架构

状态：Draft v3.35（架构层、组件分工与交付门禁已确认）
日期：2026-08-11
架构单一事实源：本文档
已确认组件分工：`CO1-CO48`
已确认交付门禁：`QA1-QA6`

## 1. 产品目标

完整的用户可见功能、后台能力、产品菜单和条件能力矩阵见 [`docs/product-capabilities.md`](product-capabilities.md)。会话命令幂等、持久事件 ACK/replay、全局提交游标、中间态恢复和摘要同步契约见 [`docs/session-delivery-reliability.md`](session-delivery-reliability.md)。本文继续作为产品方向、模块边界、协议和持久化语义的单一事实源。

Arcwise 是一个 provenance-first 专家工作框架。它用 Expert 组合 LLM、Tool、Skill、策略、权限和输出契约，并保证每段用户可见输出都能回溯到产生它的输入、模型调用、工具观察、计算步骤或人工编辑。名称中的 `Arc` 对应 Trace DAG 中连接输入、执行、证据与结论的派生边，`wise` 对应由版本化能力组合出的专家判断；产品承诺是 **Expert work, evidence attached.** Arcwise 从零定义自己的 Rust 领域模型、状态机和公共协议；`pi`、AgentScope 与 EverOS 只用于比较成熟项目的取舍，不是依赖、兼容目标或实现蓝图。

品牌主图标由三条保持可辨识的来源路径、一个带证据孔的专家核心和一条已发布结论路径构成。品牌源文件位于 `assets/brand/arcwise-icon-v3.svg`，语义、颜色和字体规范位于 `assets/brand/README.md`。Desktop 的产品自有界面必须从一个共享主题定义消费该规范中的语义色 token，Feature 不得维护局部颜色真相；系统状态和系统材质仍由 macOS 控制。Desktop 所有由 Arcwise 提供并渲染的文字统一使用 SIL OFL 1.1 授权的 Source Han Sans SC，代码和对齐技术值使用 Source Han Mono；macOS 自己渲染的系统界面与 TUI 分别保留系统字体和用户终端字体。Desktop 必须随包保留上游字体授权与版权声明，字体缺失或注册失败不得静默回退。产品名称和品牌语义发生变化时，必须同步更新本文与品牌规范。

产品采用两个发行面：

1. **Arcwise OSS**：唯一开源最终用户客户端是 TUI。
2. **Arcwise Desktop**：闭源商业产品；当前开发 macOS 原生客户端，未来增加 Windows 原生客户端。

能力内容另有一个独立商业域：

3. **Arcwise Commercial Capabilities**：闭源 Expert、ExpertTeam、Skill、Tool、私有知识配置和评测资产的仓库与 Registry。

“开源版只有 TUI”不意味着核心 Runtime 闭源。为了让 TUI 可审计、可扩展并形成 Tool/Skill/LLM 生态，Runtime、SDK、扩展协议、Provenance、Session 和 wire protocol 必须公开。商业差异来自桌面体验、原生系统集成、商业服务和可选私有能力包，而不是私有分叉的 Agent Loop。

当前实现已通过公共 Runtime 最小文本闭环，并启用 Phase 1 的可靠重试、外部结果处理、单次 Model 响应的有序多 ToolCall、带可操作 TUI 和重启恢复的单项/同风险批量权限确认，以及最终文本的最小 Artifact 封存与发布门禁；下一轮 Model 再次请求 Tool、完整权限范围、Desktop 确认界面、Artifact candidate/revision family/更正/导出、Context、Sandbox、Voice、Team 和闭源 macOS UI 仍按后续纵向切片启用。后续切片已经确认的公共合同用于约束将来实现和 E2E，不授权提前创建空 crate、占位协议或未验证界面；Windows 的细节协议仍留到对应切片再确认。

实时语音是公共 Runtime 能力、不是 Desktop 私有 Agent Loop。公共核心定义 Voice Session、STT/TTS Provider、阶段播报、打断和语音 Provenance；闭源 macOS 客户端只实现原生麦克风、扬声器、权限与交互界面。开启语音后，Runtime 在每个已确认的执行阶段生成一段额外的可追溯短总结，校验后交给 TTS 播放；不会逐 token 朗读未验证内容。

## 2. 版本边界

| 能力 | Arcwise OSS | Arcwise Desktop |
| --- | --- | --- |
| 最终用户客户端 | TUI | macOS GUI；未来 Windows GUI |
| Agent Runtime | 公开、完整 | 使用公开发行的同一 Runtime |
| LLM/Tool/Skill/Expert SDK | 公开 | 使用公开协议，可加载私有包 |
| ExpertTeam 编排引擎 | 公开、完整；包含公共团队模板 | 使用相同引擎，可安装闭源团队包 |
| Provenance/Session | 公开、完整 | 使用相同实现与数据格式 |
| 实时语音 | 公开 Voice/STT/TTS/milestone/provenance contracts；TUI 可选 audio adapter | 原生 macOS Audio I/O、权限、Voice UI；未来 Windows 原生适配 |
| 来源查看 | TUI 标记、导航和命令 | 原生范围选择、Inspector、来源预览窗口 |
| 桌面系统集成 | 无 | Keychain、窗口、菜单、通知、文件授权、自动更新 |
| 商业授权 | 无 | 私有客户端/服务边界处理 |
| 更新与崩溃诊断 | 包管理器/手动 | 签名更新、用户同意后的诊断上报 |
| 私有 Expert/ExpertTeam/Tool/Skill | 不随 OSS 发行；公共 Runtime 保持协议兼容 | 可从商业 registry 安装，但协议不私有化 |

### 2.1 硬边界

- 公共仓库不包含闭源桌面实现、商业 license service credential 或私有 registry credential。
- 私有桌面仓库只消费已发布的 Runtime artifact、公开 schema 和生成类型，不导入未发布的 Runtime 内部源码。
- 闭源专家团队放在独立 capability repository，不与 Desktop UI、license client 或公共 Runtime 源码混放。
- License 检查不进入公共 Agent Loop，不改变 Tool 结果，也不降低 Provenance 校验标准。
- TUI 与 Desktop 对同一 Runtime 输入必须得到相同的 Run/Trace/Artifact 语义。
- Desktop 可以有更强的展示和系统集成，但不能拥有另一套来源事实模型。
- Voice Session、STT/TTS Provider、Spoken Brief、barge-in 和 audio provenance 是公共协议；Desktop 只拥有原生 Audio I/O 和 UI，不得生成未进入 Event Ledger 的口头内容。

### 2.2 许可证状态

当前公共仓库使用 Unlicense。本次设计不自动修改许可证。

正式公开发布前必须通过单独 ADR 决定：

- 公共核心许可证；
- TUI 和 SDK 是否使用同一许可证；
- 商标、品牌和二进制分发规则；
- 外部贡献是否需要 CLA/DCO；
- 私有插件与公共协议的兼容边界。

在该 ADR 完成前，不得在代码或文档中声称已经采用 Apache-2.0、AGPL 或其他许可证。

真正的开源许可证不能限制“不得开发 GUI”这类使用场景。只要 Runtime/SDK 公开，第三方原则上就可以制作自己的图形客户端；当前 Unlicense 的限制更少。官方 Arcwise Desktop 的商业边界应由私有 UI 源码、签名发行、商业服务、私有能力包和商标政策建立。如果业务目标是从法律上禁止第三方 GUI，就需要评估 source-available 许可证，并且不能再把它描述为标准开源软件。

## 3. 架构原则

### 3.1 单一公共核心

TUI、macOS 和未来 Windows 都连接同一个 Runtime。桌面端不得 fork：

- Agent Loop；
- Provider/Model 协议；
- Voice Session、STT/TTS、milestone Brief 与 barge-in；
- Tool 执行语义；
- Skill 解析与注入；
- Expert 依赖解析；
- Session/Thread Context 与 Model Context compression；
- Provenance 编译与发布校验。

### 3.2 Origin 与 Evidence 分离

- `origin` 表示内容由谁或哪一步产生。
- `evidence` 表示事实性主张依据哪一份外部材料或计算输入。

模型调用可以是 origin，但不能自动成为外部 evidence。模型生成的事实没有证据时必须明确标记 `unsupported`；严格模式不允许其作为正常 Artifact 发布。

### 3.3 产出、封存与发布是不同阶段

流式 token 和沙箱中的可变文件都是 provisional view，不是 Artifact。产出物必须先从执行环境导入、计算 hash 并封存，才能成为可引用的不可变 Artifact：

```text
provisional stream / sandbox file
  -> artifact candidate
  -> sealed intermediate
  -> validating
  -> validated intermediate
  -> synthesis
  -> sealed deliverable
  -> validating
  -> validated deliverable
  -> published deliverable

任何 validating -> rejected
已发布 deliverable -> superseded（由新 revision 替代）
```

不要使用 `isFinal`。`role` 表示“中间产物还是交付物”，`status` 表示“是否完成校验/发布”，`audience` 表示“谁能看见”。TUI 和 Desktop 可以显示带 `model_call_id` origin 的临时流，但只有 `role: deliverable` 且 `status: published` 才能作为最终答案。`final` 不是永久不可更正；更正创建新的 deliverable revision，并将旧 revision 标记为 `superseded`。

### 3.4 显式失败

- 资源版本冲突、协议不兼容、工具失败、helper 崩溃和来源校验失败都必须中止相关操作。
- 不允许为了让 UI 看起来正常而把错误转换成空列表、旧缓存或无来源答案。
- 所有跨进程与存储操作都必须保留 cause、阶段、资源 ID 和可重试分类。

### 3.5 四个状态域必须分离

- **Event Ledger** 保存已经发生的领域事实，是 Message、Run、Team 和 UI 投影的唯一可重放输入；
- **Model Context** 是每次模型调用临时装配的有界输入，可压缩和卸载，但不能成为新的事实源；
- **Thread Context (`ctx`)** 是 Thread 范围内追加写、版本化、可分支的持久结构化数据；
- **Execution Workspace** 是 Sandbox 内可变、短生命周期的执行文件系统，不是 Thread Context 或 Artifact Store。

Artifact Store 是第五个独立边界：它只保存经过导入和 hash 封存的不可变产物。任何模块不得用一个泛化的 `workspace`、`memory` 或 `context` 对象同时承担上述职责。

### 3.6 最小内核与渐进拆分

Arcwise 采用“逻辑职责先分清，物理包延后拆分”的实现策略。领域边界不等于 crate 边界，路线图中的能力也不等于首版必须存在的模块。首个可运行版本只实现一条纵向闭环：

```text
UserInput
  -> Run reducer
  -> ModelCall
  -> zero or more validated ToolCalls
  -> AgentOutput
  -> provenance validation
  -> published text deliverable
```

这条闭环只有六个逻辑职责，概念上对应 `H = (E, T, C, S, L, V)`，但使用 Arcwise 自己的严格语义：

| 职责 | 首版最小定义 |
| --- | --- |
| `E: Engine` | 单 Run、单 Turn owner 的 reducer；只调度 model/tool，处理停止、失败和取消 |
| `T: Tools` | 工具目录、参数 schema 校验、权限决策和 typed outcome |
| `C: Context` | 从已提交事件装配一次 model input；不拥有历史，不做压缩 |
| `S: Store` | 原子提交 append-only events 和不可变 payload；投影可重建 |
| `L: Lifecycle` | 写入领域事件和结构化 tracing；首版只有只读 observer，不提供 mutator |
| `V: Validation` | 校验事件引用、输出 origin coverage 和 publish 条件；不使用“模型停止”冒充成功 |

六个职责首先是同一 Runtime 内的 Rust module，而不是六个独立服务或 crate。只有满足下列至少一个条件才允许拆出独立 crate，并在 ADR 中记录：

1. 需要独立发布或形成公共扩展协议；
2. 必须形成进程、FFI、Sandbox 或安全审计边界；
3. 已出现可测量的编译时间、依赖方向或多人所有权问题；
4. 至少有两个真实调用方需要稳定复用该接口。

禁止仅因为路线图中存在 Voice、Team、Expert、Skill、Artifact 等名词就预建空 crate、空 trait 或通用框架。新能力先作为 Runtime 内部 module 完成一条真实用例；稳定后再抽取公共契约。抽取不得改变既有事件和持久化语义。

Phase 0 明确不做 Context compression、Thread Context、ExpertTeam、Voice、WASI 插件、通用 interceptor、商业 registry、helper transport 或多客户端协议完备化。它们必须建立在已验证的单 Agent 文本闭环上，而不是与闭环并行铺开。

## 4. 仓库与所有权

### 4.1 公共仓库：`arcwise`

公共 Runtime、SDK、TUI、helper、协议、持久化、Provenance、Artifact 和 Sandbox supervisor 全部使用 Rust 重新实现。`pi` 和 AgentScope 只作为 Agent Loop、事件、Context、Tool/Skill、权限与团队取舍的比较材料；Arcwise 不复制它们的 TypeScript/Python runtime，也不在 Rust 外维护第二套执行语义。

Rust workspace 使用 Edition 2024，精确 toolchain 写入 `rust-toolchain.toml`，依赖锁定在提交的 `Cargo.lock`。依赖按真实纵向切片引入，不预装路线图依赖；首个闭环只评估 Tokio、Serde、Tracing、Reqwest/rustls、SQLite 和 Ratatui/Crossterm，Wasmtime、音频和平台桥在对应阶段再决策。禁止同时维护 Rust 与 TypeScript 两套 Runtime。

```text
arcwise/
  Cargo.toml                     Rust workspace and release profiles
  Cargo.lock                     committed exact dependency resolution
  rust-toolchain.toml            pinned Rust toolchain and components
  bins/
    arcwise/                     open-source Rust TUI executable
    arcwise-runtime/             later: thin NDJSON-RPC host for Desktop integration
    arcwise-sandboxd/            later: isolated tool and artifact boundary
  crates/
    arcwise-contracts/           public IDs, commands, events, errors and schemas
    arcwise-runtime/             E/T/C/S/L/V internal modules and SQLite adapters
    arcwise-providers/           first LLM adapter and provider wire conversion
    arcwise-tui/                 first and only initial client
  protocol/
    schemas/                     generated, versioned JSON Schema snapshots
    wit/                         versioned WASI Tool/LLM/STT/TTS contracts
    generated/typescript/        optional external client bindings, no runtime
    conformance/                 protocol fixtures and behavior tests
  platform/
    apple-container-bridge/      narrow public Swift binding to Apple API
  sandbox/
    images.lock                  pinned OCI image digests and build provenance
  policies/
    base-agent-policy.md         public non-overridable Runtime Agent contract
  experts/                       built-in open Expert packages
  teams/                         built-in open ExpertTeam packages
  docs/                          architecture, ADRs and extension documentation
```

Phase 0 TUI 进程内调用 `arcwise-runtime`，只实现公开 Rust command/event interface，不构建空的 helper binary，也不把 helper E2E 当作 Phase 0 门禁。开始 Desktop 集成时才增加同名 Runtime binary，作为薄协议适配器且不包含业务决策；从该切片起，真实子进程、协议兼容、崩溃恢复和进程内/helper 结果一致性成为 required E2E。开始隔离工具阶段时才增加 `arcwise-sandboxd`。Apple Containerization bridge 同样延后到 Sandbox 纵向切片，并保持只翻译已解析 VM 操作和事件的窄边界。

### 4.2 私有仓库：`arcwise-desktop`

```text
arcwise-desktop/
  apps/
    macos/Arcwise/
    windows/                     reserved until Windows phase starts
  packages/
    desktop-domain/              client-only navigation and presentation models
    native-audio/                macOS capture/playback adapter, no agent logic
    licensing-client/            proprietary entitlement client
    update-client/               signed desktop update workflow
  generated/
    swift/                       generated Codable Runtime Protocol types
    csharp/                      future generated Windows protocol types
  vendor/
    runtime/                     pinned Rust helper/sandboxd, bridge, image locks + SBOM
  tests/
    protocol-conformance/
    provenance-parity/
    desktop-license-boundary/
  docs/
    macos-ui.md
    windows-ui.md
    release.md
```

Desktop 私有仓库不保存商业 ExpertTeam 源码。它只包含 capability discovery、purchase/install UI 和 entitlement client，并通过公共 package reference 启动团队。禁止直接修改公共 Runtime 私有字段来实现商业功能。

### 4.3 私有能力仓库：`arcwise-commercial-capabilities`

```text
arcwise-commercial-capabilities/
  experts/                       proprietary single-expert packages
  teams/                         proprietary ExpertTeam packages
  skills/                        proprietary instruction resources
  tools/                         proprietary tool adapters
  evals/                         private regression and quality datasets
  registry/
    catalog/                     commercial package metadata
    signing/                     CI references; no private keys in source
  tests/
    package-conformance/
    provenance-completeness/
    team-handoff/
```

该仓库只依赖公共 extension/team contracts。商业团队包可以引用公共或私有 Expert/Skill/Tool，但不得导入 Desktop view、license UI 或 Runtime 内部模块。

### 4.4 依赖方向

```text
Public now:
arcwise-contracts <- arcwise-runtime <- arcwise-tui
                  <- arcwise-providers <- arcwise-runtime

Later extraction (only after section 3.6 criteria are met):
arcwise-runtime internal module -> stable public crate/protocol -> additional clients

Private desktop:
public protocol schemas -> generated client types -> macOS/Windows clients
public Rust release     -> bundled helper        -> macOS/Windows clients

Private capabilities:
public Expert/Team/Tool/Skill/WIT contracts -> signed commercial packages
                                          -> public Rust package loader
```

反向依赖禁止：公共包不得引用 `arcwise-desktop`、`arcwise-commercial-capabilities`、license client、update client 或 GUI 类型。

## 5. 总体运行架构

本节是目标态能力地图，不是首版部署图，也不要求图中每个节点对应独立 crate。Phase 0 的实际运行图只有：

```text
TUI -> Runtime { E, T, C, S, L, V } -> one LLM provider
                    |
                    +-> SQLite Event Ledger
```

目标态节点按后续纵向切片进入；未进入当前阶段的节点不得产生占位实现。

```mermaid
flowchart TB
    subgraph OSS["Arcwise OSS / public repo"]
        TUI["TUI Client"] --> SDK["Runtime SDK"]
        HELPER["Runtime Helper"] --> SDK
        SDK --> ROUTER["Expert Router"]
        SDK --> EVENTS["Canonical Event Ledger"]
        ROUTER --> RESOLVER["Capability Resolver"]
        RESOLVER --> TEAM["ExpertTeam Orchestrator"]
        RESOLVER --> LOOP["Agent Loop"]
        TEAM --> LOOP
        VOICE["Voice Session / STT / TTS"] --> LOOP
        VOICE --> EVENTS
        LOOP --> CONTEXT["Model Context Builder"]
        CONTEXT --> LLM["LLM Gateway"]
        LOOP --> HOOKS["Lifecycle Interceptors"]
        LOOP --> TOOLS["Tool Runtime"]
        TOOLS --> SANDBOX["Sandbox Provider"]
        SANDBOX --> CANDIDATE["Artifact Candidate"]
        LOOP --> SKILLS["Skill Compiler"]
        LOOP --> POLICY["Policy Engine"]
        LOOP --> EVENTS
        EVENTS --> TRACE["Trace Projection / DAG"]
        TOOLS --> SOURCES["Source & Evidence Store"]
        SOURCES --> PROV["Provenance Compiler"]
        CANDIDATE --> PROV
        TRACE --> PROV
        PROV --> VERIFY["Publication Validator"]
        VERIFY --> ARTIFACT["Artifact Store"]
        EVENTS --> SESSION["Session / Thread Projection"]
        SESSION --> CTX["Thread Context"]
    end

    subgraph CLOSED["Arcwise Desktop / private repo"]
        MAC["macOS SwiftUI Client"]
        AUDIO["Native Audio I/O"]
        WIN["Windows Native Client / future"]
        LICENSE["Licensing & Update Services"]
    end

    subgraph PRIVATECAPS["Commercial Capabilities / private repo"]
        REGISTRY["Private Capability Registry"]
        TEAMPAK["Signed ExpertTeam Packages"]
        REGISTRY --> TEAMPAK
    end

    MAC -->|"public NDJSON-RPC"| HELPER
    MAC --> AUDIO
    AUDIO -->|"inherited framed audio channel"| VOICE
    WIN -.->|"same public protocol"| HELPER
    MAC --> LICENSE
    WIN -.-> LICENSE
    MAC --> REGISTRY
    TEAMPAK -->|"public package contract"| HELPER
    ARTIFACT --> HELPER
```

Runtime 是唯一执行权威。客户端负责交互和展示，不在本地复制 Expert routing、来源关联或 publication validation。

## 6. 公共模块职责

完整的逐模块定义（定位、所有权、输入输出、依赖、持久化、失败语义与禁止职责）见 [`docs/modules.md`](modules.md)。下表描述目标态逻辑所有权，不表示当前 crate 列表；首版物理所有权以 3.6 和 4.1 为准。两处内容必须在同一架构变更中同步更新。

| 模块 | 负责 | 禁止承担 |
| --- | --- | --- |
| `contracts` | ID、schema、事件、错误、版本 | provider、存储、UI 逻辑 |
| `kernel` | 时钟、UUID、生命周期、事件流 | 产品策略 |
| `events` | command admission、原子追加 Event Ledger、序列校验、fold、checkpoint、投影重建 | 制定领域迁移规则、直接执行 Tool、修改历史事件 |
| `capabilities` | 通用 package manifest、registry、安装、版本锁定、信任、更新、撤销 | 编译 Expert/Skill 业务声明、Agent Loop、市场登录与支付 |
| `llm` | provider 适配、模型目录、流式响应、usage/error 规范化 | 专家路由、模型选择、计划外重试或 provider 切换、来源校验 |
| `voice` | Voice Session、VAD/STT/TTS 协调、final transcript、milestone brief、barge-in、audio lineage | 原生设备 I/O、未记录 spoken summary、直接控制私有 UI、后台偷录 |
| `tools` | 已解析调用的 schema 校验、权限预检、执行请求、Observation | 自行运行需隔离代码、直接发布 Artifact、生成最终回答 |
| `sandbox` | 隔离执行、profile、工作区、挂载、资源限制、网络代理、输出候选捕获 | 决定产物是否最终、发布 Artifact、静默转到宿主执行 |
| `artifacts` | candidate 导入、hash/封存、role/status/audience、revision、retention 和发布状态迁移 | 自行签发 Provenance approval、修改已发布 revision |
| `skills` | 已锁定 Skill 声明校验和 prompt 编译 | package 解析、执行副作用、Agent Loop |
| `experts` | 已锁定 Expert 声明编译和意图匹配 | package 解析、新建另一套 Agent Loop |
| `teams` | 已锁定 Team 声明、成员图、handoff、team memory、合成条件和失败策略 | 执行成员 Agent Loop、私有团队内容、第二套 Runtime |
| `runtime` | 唯一 Agent Loop、Run/Turn 状态机、队列、调度、停止、终止、恢复后的旧 Run 终态与 continuation proposal | 直接 SQL/文件布局、recovery database、把旧 Run 改回 running、猜测外部副作用、替 Provenance/Artifacts 做决定、绕过 events commit、UI、license、自动更新 |
| `context` | 每次 model call 的不可变 Model Context 装配、token 预算、压缩和 offload lineage | Thread 持久数据、Sandbox 文件、把摘要写成事实、偷偷删除历史 |
| `interceptors` | 只读 Observer、受权 Mutator proposal、固定顺序与审计 | 直接改状态、绕过重校验、扩大 Run 能力、静默替换模型或结果 |
| `provenance` | Source Capture、Evidence、Trace DAG、Data Lineage DAG、range mapping、递归查询、严格 publication approval、Provenance Export 与独立验证 | 让采集 adapter/客户端建立可信来源事实或拼导出包、推进 Artifact 生命周期、用户界面和商业权限 |
| `session` | Session/Thread 投影、持久 Thread Context、分支、checkpoint/恢复资格与永久删除计划 | Agent Loop、物理清理、recovery database、可写摘要真相、丢弃原始 lineage、无审计地原地覆盖 ctx |
| `settings` | Profile/Workspace revisions、确定性 Run 设置解析与 hash | 客户端自行合并、active Run 热改、保存 secret |
| `search` | committed facts 的授权可重建索引、水位、完整状态和查询 | publication/Evidence/Model Context 决策、第二事实源 |
| `notifications` | committed events 派生的 outbox intent、去重和投递 checkpoint | 由 transient 状态触发、用投递结果推进领域状态 |
| `credentials` | provider/Tool credential opaque handle 与单次受控 secret 解析 | 在环境、Ledger、Trace、日志或普通协议中传 secret，管理正文加密密钥 |
| `key-store` | 正文加密密钥的生成、包装、解包、销毁与平台 secure-store adapter | 决定权限/删除范围、保存 provider/Tool credential、把密钥写入数据库或备份 |
| `policy` | Base Policy 与 Tool/Source/Model 的 `allow/deny/ask` 决定 | 执行模型、Tool、Sandbox 或其他副作用、静默降级 |
| `storage` | 物理事务、SQLite、本地 blob、锁、迁移前加密备份、完整性检查、失败回滚、可选可重建 DuckDB 分析投影 | 解析内容后做领域决策、决定删除范围、迁移失败后继续写、业务双写和第二事实源 |
| `observability` | 统一诊断链、结构化日志、metrics、trace export、跨层查询和诊断 preview/execute bundle | 改变运行结果、替代 Event Ledger/Provenance、自动上传诊断包 |
| `tui` | 终端布局、输入、当前 Session/Workspace 浏览、命令搜索、只读 client projection、本地加密草稿、block/range 来源导航 | Runtime 数据库、离线 mutation、领域判断和发布逻辑 |
| `sdk` | 进程内/helper 共用的 command/query/event subscription 公共 facade | 保存 shadow state、重定义 event cursor/order/replay、私有桌面特例和绕过 Runtime gate 的捷径 |
| `arcwise-runtime` binary | 私有本地 endpoint、peer/协议握手、frame/消息转发、进程退出语义 | 保存 event 真相、数据库查询、Agent 业务逻辑和 Desktop 特例 |
| `e2e-harness` | 黑盒场景、覆盖映射、故障注入、机器可读证据与发布门禁 | 私有 reducer/数据库写入、placeholder、自动接受 golden |

### 6.1 Rust 内核约束

- `arcwise-contracts` 中的 Rust newtype/enum 是内核类型源，经 Serde/Schemars 生成并提交 JSON Schema snapshot；Swift、TypeScript 和未来 C# 类型都从 schema 生成，禁止手写漂移协议；
- workspace 默认 `unsafe_code = "forbid"`。必须使用 FFI 或系统 API 的代码只能进入边界 crate，附安全不变量、测试和 ADR，不能让 `unsafe` 渗入 Runtime 状态机；
- Run、Artifact、Thread Context 和 Trace 的状态变更由单 owner reducer/actor 串行提交；异步任务返回 typed command/result，不直接共享可变领域状态；
- 可恢复外部失败使用公开错误 enum；违反已验证内存/状态不变量才允许 panic，并必须终止相关进程，不用 `unwrap`/`expect` 处理正常输入；
- canonical wire/storage hash 使用 SHA-256；ID 使用强类型 UUID，时间统一 RFC 3339 UTC；不得因 crate 默认值改变公共格式；
- Expert 与 Skill 是声明式、带 hash 的数据包。内置 Tool/LLM provider 实现 Rust trait；第三方或闭源可执行扩展优先使用 WASI Component Model + versioned WIT，必须访问宿主能力时使用显式 out-of-process protocol；
- 禁止把不稳定 Rust dylib ABI 当插件协议，禁止第三方代码直接加载进 Runtime 进程。WASM/out-of-process 扩展仍经过 Policy、Sandbox、Trace 与 Artifact gate。

### 6.2 领域状态的唯一负责人

“单 owner”是逻辑状态所有权，不要求每个对象一个操作系统线程，也不等于把所有任务串行到一个队列：

- Workspace admission owner 负责 Workspace scope command、store generation 和全局资源目录；
- Session reducer 负责 Session tree、client control lease、Session 生命周期、永久删除资格/计划/组件回执和恢复资格；
- Thread reducer 负责 User Message、排队 Run、一个 active Run、Thread Context snapshot 和 Thread scope sequence；
- TeamRun reducer 负责团队拓扑、成员状态、handoff、team memory 和 synthesis eligibility；每个 Member Run 仍有独立 Run state；
- VoiceSession reducer 负责输入/输出两个状态机、milestone、播放确认和 audio failure；它不能替 Thread reducer 终止 Run；
- Artifact、Provenance 等跨领域结果由其验证器返回 typed proposal，再由拥有相关状态的 reducer 以一个 canonical transaction 接受或拒绝。

Model、Tool、Sandbox、STT/TTS、Artifact importer 和其他异步 worker 只返回带 `scope`、`run_id`、`call_id`、`attempt_id`、snapshot hash 与 expected generation 的 typed result。owner reducer 验证结果仍属于当前状态后才提交事件；迟到、重复、来自旧 generation 或错误 snapshot 的结果不能修改状态，必须形成可诊断的 stale/duplicate result。worker 不持有 SQLite writer、领域对象可变引用或绕过 reducer 的 command sender。

不同 Thread、Team member 和 Voice I/O 可以并行工作；最终领域迁移仍由各自 owner 排序，并通过全局 SQLite writer queue 原子落账。需要同时改变多个 owner 的操作先由协调者收集 typed decisions，再以一个事件批提交；禁止多个 owner 分别提交一半后靠补偿猜测一致性。

### 6.3 执行、内容与诊断边界

Runtime 是唯一 Agent Loop 总控，只拥有 Run/Turn 的执行决定。Model Context 由 `context` 为单次模型调用从 exact refs 确定性装配；持久 Thread Context、Session/Thread 分支和恢复属于 `session`。前者不能回写后者，压缩摘要也不能成为新的 Session 事实。

Provenance 与 Artifact 使用两步边界：`provenance` 对 exact sealed Artifact revision/hash 和同一 validation snapshot 返回严格 approval 或 rejection；`artifacts` 验证该决定仍适用后，才推进自己的 `role/status/audience` 与 publication 状态。Provenance 不能直接发布，Artifacts 不能自行签发或放宽 approval，Runtime 和客户端都不能代替任一 owner。

`observability` 保存可关联的诊断链、日志和指标，但这些记录只用于排障与审阅，不是 Event Ledger、Session、Artifact 或 Provenance 的影子真相。诊断组件及其 exporter 不能借失败、重试或回调改变领域结果；需要 fail closed 的关键审计要求必须由调用组件依据已解析 policy 显式决定并留下事件。

### 6.4 团队、语音、扩展与公共接入

Teams 只负责编译已锁定 Team 声明、连接独立成员 Run、记录 handoff/team memory，并判断是否可以开始 synthesis；成员的模型/Tool 执行仍由唯一 Runtime Agent Loop 完成。Voice 拥有公共 Voice Session、STT/TTS、milestone brief、barge-in 和 audio lineage，原生客户端只提供麦克风/扬声器 I/O、权限、设备状态与实际播放确认，不能自行生成 spoken summary。

Lifecycle Observer 只接收不可变 view，不持有 reducer command sender。Mutator 只能在 Run Snapshot 固定的阶段和顺序返回 proposal；Runtime 记录变更前后 hash，并重新执行 schema、permission、provenance 和 publication validation 后才能接受。核心安全与发布 gate 不是 interceptor，不能被替换、卸载或重排。

状态变更推送的唯一可靠链路是 `domain owner -> Events commit -> SDK subscription -> optional Helper transport -> client projection`。Events 独占持久 `commit_position`、scope sequence、ACK 和 replay 语义；SDK 只公开这些能力，Helper 只在私有本地 endpoint 上做 peer/handshake/frame 转发，客户端只在连续验证并 fold 后更新只读投影。SDK、Helper 和客户端都不能缓存成第二事实源、补造缺失事件或把 transient preview 当 committed state。

`arcwise-contracts` Rust 类型是公共领域模型的唯一来源。JSON Schema 与 Swift/TypeScript/C# bindings 是可重建消费者；WIT 只定义第三方 Tool/LLM/STT/TTS 扩展的隔离 ABI 和 capability boundary，不能重新定义 Run、Tool、Voice、Artifact、Provenance 或错误语义。Conformance fixtures 必须覆盖进程内/helper、生成 bindings 和扩展 ABI 的顺序、状态、错误与兼容性一致性。

### 6.5 隔离资源、商业源码与发布物

`sandboxd` 是独立执行 supervisor，只接收 Runtime 已完成 schema/permission/Snapshot 校验的 request，负责物理隔离、资源限制、网络 broker、清理和 candidate capture；它不依赖 Policy、Artifacts 或 reducer internals，也不决定权限和发布。窄 Swift Apple bridge 只翻译 `sandboxd` 已解析的 VM operation 并返回平台 handle/event/error，不读取 Run Snapshot，也不能自行重试、放宽限制或切换宿主执行。

Base Agent Policy 与 Sandbox Image Lock 都是公开、版本化且带精确 hash/digest 的 Runtime 资源。前者是所有 Agent Run 的最高优先级行为合同，但不能替代 Rust enforcement；后者只锁定允许的 image/kernel/rootfs 构建身份和兼容信息，不承载权限。Expert/Skill/Tool、私有 package、客户端设置、image tag 或运行时下载都不能覆盖它们。

私有 Commercial Capabilities 仓库只拥有私有 Expert/Team/Skill/Tool 源码、evals、catalog 和签名流程，并且只能依赖已发布公共 contracts。公共 release pipeline 拥有不可变 release manifest、checksum/signature、SBOM 和 compatibility matrix；Desktop `vendor/runtime` 只能固定并逐项验证 exact public release，私有 CI 不得 patch、重编译、混用版本后继续声称是原发布物。

### 6.6 辅助服务与交付证明

Credential Broker 只把已授权 opaque handle 在 exact principal/call/resource 范围内解析成短生命周期 secret；secret 不得进入 helper 环境、Ledger、Trace、日志、诊断包、普通 RPC 或任何 Context。Settings 拥有 Profile/Workspace append-only revisions 和确定性 precedence/conflict/hash；客户端只能提交 intent，Run reducer 在激活 transaction 固定最终 `ResolvedRunSettings`。

Search 是从 committed events 重建的权限感知 projection，必须报告 indexed watermark、readiness、`complete` 和 state hash，并在返回 snippet 前重新授权和核对原 revision。Notifications 只从 committed events 幂等派生最小 outbox intent；系统 adapter 只投递并返回 accepted/failed/outcome-unknown checkpoint。搜索结果、索引失败和通知投递结果都不能影响 publication、Evidence、Run、Team、Artifact、Voice 或 Session 状态。

Diagnostics Export 属于公共 Observability：preview 固定选择、水位、权限、脱敏策略和 plan hash；execute 只能按该计划生成本地 bundle/manifest/receipt，任何变化都要求重新预览。客户端只负责用户选择、调用和本地保存，生成 bundle 不等于同意上传。E2E Harness 只走公开 SDK/protocol/client 入口和只读 inspector，拥有场景/功能双向映射、确定性 fixture、真实边界 fault injection、机器可读证据与 release gate；不得直写数据库、自动接受 golden 或用重跑掩盖失败。机器可读映射固定在 `docs/e2e-coverage.json`，并由公共 Rust 测试门禁对照功能清单、规范场景、真实测试函数和证据文件；未激活阶段只能标为 planned，不能预建占位测试。

### 6.7 数据生命周期、来源导出与恢复

正文密钥与调用凭据是两套边界。`key-store` 只生成、包装、解包和销毁 Message、Source、Context、Artifact、Voice 等正文密钥；Session/Policy 决定主体是否可执行某项 key operation。Storage、Ledger、Arcwise 管理的 migration/rollback backup 和普通 client protocol 只保存 opaque key reference，不保存可独立恢复的密钥。`credentials` 仍只处理 provider/Tool credential，二者不得互相代替。

Session 是永久删除的协调 owner：它先判断是否允许删除，再固定 payload、key、Search、Artifact/candidate、projection/checkpoint/cache 和已启用客户端草稿等完整目标计划。各组件只清理自己拥有的数据并返回 typed receipt；全部 Arcwise 管理目标确认完成后，Events 才提交不含正文的最小删除回执。Ledger 历史不改写，Storage 不决定删除范围，客户端也不能因本地文件消失就声称 Session 已永久删除。

Storage 只负责迁移的物理安全：锁住写入、生成只含 Ledger/密文/opaque refs 的加密备份、执行版本迁移、调用领域 owner 提供的版本化解码/重建规则、完成完整性检查，并在失败时回滚。迁移或检查未成功结束时 store 保持 blocked，任何 Runtime、SDK 或客户端都不能继续写。已销毁的 Session key 不得从 migration/rollback backup 恢复。

Source Capture 属于 Provenance。文件、网页/API、UserInput 和 Tool adapter 只获取原始内容与采集 metadata；Provenance 在复制成功、hash 固定、内容封存和权限校验全部完成后，才提出 immutable Source revision 事件。adapter 的路径、URL、provider ID 或“成功”返回值本身都不是可信 Source 事实。

Provenance Export 也由 Provenance 独占：它把用户选择与权限固定成不可变 export plan，生成同范围的可读报告、可验证 manifest/package 和完成/失败 receipt，并提供不信任生成端的独立验证器。客户端只选择导出对象与保存位置，不能自行拼 report、manifest、digest、closure 或 signature status。Diagnostics Export 仍由 Observability 独立拥有，两种导出不能共用一个含糊的 bundle owner。

恢复不使用独立数据库或可写 shadow state。Events 从 Canonical Event Ledger replay；Session 校验 checkpoint、Thread 水位和可恢复资格；Runtime 为中断的旧 Run 生成恰好一个真实终态。只有用户明确继续且 checkpoint/输入 hash/外部副作用状态都满足条件时，Runtime 才创建带 predecessor 和新 Snapshot 的 continuation Run。外部结果无法证明时记录 `outcome_unknown` 并阻止自动续跑，任何组件都不得猜测成功或失败。

## 7. Expert 与 ExpertTeam 能力系统

Expert 是声明式、可版本化的单一专家能力组合；ExpertTeam 是多个 Expert 的协作图。两者都不是独立 Runtime。

### 7.1 Expert

```yaml
apiVersion: arcwise.dev/v1
kind: Expert
metadata:
  name: research-analyst
  version: 1.0.0
spec:
  description: 基于可核验来源完成研究和比较
  instructions: ./SYSTEM.md
  routing:
    intents: [research, compare, due-diligence]
    priority: 50
  modelPolicy:
    requiredCapabilities: [tool_calling, structured_output]
    preferredModels: [openai/gpt-5]
    fallbackModels: []
  skills:
    - research-planning@^1.0.0
    - source-critique@^1.0.0
  tools:
    - web.search@^2.0.0
    - web.fetch@^2.0.0
    - document.read@^1.0.0
  permissions:
    network: allow-listed
    filesystem: read-only
    threadContext:
      read: [arcwise.user/*, expert.research-analyst/*]
      write: [expert.research-analyst/*]
  output:
    schema: artifact/research-answer@1
    provenance: strict
    factualEvidence: required
  voice:
    milestonePolicy: meaningful-completion
    briefSchema: voice/progress-brief@1
    maxSpokenSeconds: 18
  budgets:
    maxTurns: 12
    maxToolCalls: 40
    timeoutMs: 120000
```

Expert 是不可变、带版本和内容指纹的声明式资源。安装更新会创建新的资源版本；已经排队、正在运行和已经结束的任务继续引用原版本，不能被 Registry 中的“最新版本”重定向。`ExpertExecutionSnapshot` 固定本次实际采用的 instructions、Model、Tool、Skill、权限、预算、输出和 Evidence 要求。

Expert 只配置公共 Agent Loop，不提供自定义 loop、私有 reducer 或绕过 Runtime gate 的执行入口。单 Expert 运行和 Team member 运行都把同一份 `ExpertExecutionSnapshot` 交给同一套 Run 状态机；两者的区别只在上层是否存在 TeamRun 编排。

### 7.2 ExpertTeam

ExpertTeam manifest 固定团队成员、协调方式、handoff、共享记忆、失败策略和最终合成契约：

```yaml
apiVersion: arcwise.dev/v1
kind: ExpertTeam
metadata:
  name: investment-due-diligence
  version: 2.1.0
  visibility: private
spec:
  coordinator: diligence-lead@^2.0.0
  members:
    - id: industry
      expert: industry-researcher@^1.4.0
    - id: finance
      expert: financial-analyst@^3.0.0
    - id: risk
      expert: risk-reviewer@^1.8.0
  topology:
    mode: coordinator
    allowedHandoffs:
      - from: coordinator
        to: [industry, finance, risk]
      - from: [industry, finance, risk]
        to: coordinator
  sharedMemory:
    policy: append-only
    schema: team-memory/due-diligence@1
  threadContext:
    read: [arcwise.user/*, team.investment-due-diligence/*]
    write: [team.investment-due-diligence/*]
  completion:
    requireMembers: [industry, finance, risk]
    failurePolicy: fail-team
    synthesizer: coordinator
    outputSchema: artifact/due-diligence-report@2
    provenance: strict
  budgets:
    maxMemberRuns: 12
    maxHandoffs: 20
    maxTotalToolCalls: 120
    timeoutMs: 600000
```

Team Orchestrator 必须遵守：

- 每个成员执行都有独立 `member_run_id`，同时属于同一个 `team_run_id`；
- handoff 是显式生命周期，记录发送者、接收者、原因、不可变输入、接收、处理和确认结果；
- team memory 只追加结构化 entry，每条 entry 保留写入成员、schema、revision、内容 hash 与 lineage；它只属于当前 `team_run_id`，不是 Thread Context，也不会自动进入下一次 Team Run；
- 成员不能读取未在 manifest/policy 中授权的其他成员私有上下文；
- 最终 synthesis 指向所有被采用的成员 Artifact 和 Evidence；
- 默认 `failurePolicy: fail-team`，不静默跳过失败成员；
- 允许部分结果时必须在 manifest/output contract 中显式声明，并在最终 Artifact 标记缺失成员、未完成任务和 coverage；
- 每个成员拥有独立 Run 状态、事件序列、Model Context 和 Sandbox lease；共享只通过带类型的 handoff、授权的 team memory entry 或 Artifact reference 发生；
- 第一版团队拓扑和成员类型由已签名 manifest 固定。模型不能临时发明新 Expert、递归创建团队或扩大成员权限；团队变更需要新的 Run Snapshot；
- 成员通信是结构化 inbox event，不使用伪装成用户消息的 prompt 标签；消息接收、唤醒、处理和确认都可重放；
- 团队默认不共享可变 Execution Workspace。确需共享输入时挂载不可变 Source/Artifact；共享写目录必须由单独 ADR 和冲突模型定义；
- 团队总预算是所有成员 Run、全部 attempt、handoff 和 synthesis 的硬上限。并行调度前先原子预留预算，完成后按真实 usage 结算；成员预算、重复 handoff 或并行执行都不能绕过团队总上限；
- 普通成员产物默认固定为 `intermediate`。只有 manifest 指定的 synthesizer 可以请求 Team `deliverable`，且仍须通过统一 publication gate。

#### 7.2.1 Team Run 公共状态合同

以下类型是公共 schema 的 Rust 类型源。`TeamRunView`、`MemberRunState`、`HandoffView` 和 `SynthesisEligibility` 都由 Canonical Event Ledger 确定性投影，不是第二份可写事实：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTeamSnapshot {
    pub team_run_id: TeamRunId,
    pub team: ResourceRef,
    pub topology: ResolvedTeamTopology,
    pub members: BTreeMap<MemberId, ResolvedTeamMember>,
    pub allowed_handoffs: Vec<ResolvedAllowedHandoff>,
    pub team_memory: ResolvedTeamMemoryPolicy,
    pub failure_policy: TeamFailurePolicy,
    pub synthesizer_member_id: MemberId,
    pub output_contract: OutputContract,
    pub budgets: ResolvedTeamBudgets,
    pub permission_ceiling: ResolvedPermissionSet,
    pub snapshot_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedTeamMember {
    pub member_id: MemberId,
    pub requirement: TeamMemberRequirement,
    pub activation: TeamMemberActivation,
    pub expert_snapshot_hash: Sha256Digest,
    pub budgets: ResolvedRunBudgets,
    pub permission_ceiling: ResolvedPermissionSet,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberActivation { Active, DisabledBeforeRun }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRunState {
    Resolving,
    Running,
    StopRequested,
    Stopping,
    SynthesisReady,
    Synthesizing,
    Completed,
    Failed,
    Cancelled,
    Aborted,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamMemberRequirement { Required, Optional }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum TeamFailurePolicy {
    FailTeam,
    AllowPredeclaredIncomplete { output_contract_ref: ResourceRef },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberRunState {
    pub member_id: MemberId,
    pub member_run_id: MemberRunId,
    pub requirement: TeamMemberRequirement,
    pub run_state: RunState,
    pub termination_ref: Option<RunTerminationRef>,
    pub model_context_snapshot_ref: Option<ModelContextSnapshotRef>,
    pub sandbox_lease_ref: Option<SandboxLeaseId>,
    pub usage: RunUsage,
    pub unresolved_external_effect_refs: Vec<ToolCallRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamRunView {
    pub team_run_id: TeamRunId,
    pub parent_run_id: RunId,
    pub team_snapshot_hash: Sha256Digest,
    pub state: TeamRunState,
    pub members: BTreeMap<MemberId, MemberRunState>,
    pub aggregate_usage: RunUsage,
    pub synthesis: SynthesisEligibility,
    pub as_of_commit_position: CommitPosition,
}
```

Team snapshot 在激活前固定 topology、required/optional members、成员是否启用、成员 Expert snapshot、成员/团队预算、权限、handoff graph、Team Memory schema、failure policy、synthesizer 和 output contract。只有 optional member 可以在激活前设为 `DisabledBeforeRun`；required member 未启用直接阻止激活。任何一项缺失、冲突或运行中扩大都会被拒绝；变更只能创建新的 Team Run Snapshot。

#### 7.2.2 Handoff 与 Team Memory

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "ref", rename_all = "snake_case")]
pub enum ImmutableTeamInputRef {
    Source(SourceRevisionRef),
    Evidence(EvidenceRef),
    Artifact(ArtifactRef),
    TeamMemory(TeamMemoryEntryRef),
    Handoff(HandoffId),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffRecord {
    pub handoff_id: HandoffId,
    pub team_run_id: TeamRunId,
    pub sender_member_id: MemberId,
    pub receiver_member_id: MemberId,
    pub reason_ref: PayloadRef,
    pub input_refs: Vec<ImmutableTeamInputRef>,
    pub contract_ref: ResourceRef,
    pub created_event_id: EventId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandoffStatus {
    Offered,
    Accepted,
    Processing,
    Acknowledged,
    Rejected,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffView {
    pub handoff: HandoffRecord,
    pub status: HandoffStatus,
    pub output_refs: Vec<ImmutableTeamInputRef>,
    pub terminal_event_id: Option<EventId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamMemoryEntry {
    pub team_run_id: TeamRunId,
    pub entry_id: TeamMemoryEntryId,
    pub key: String,
    pub revision: u64,
    pub previous_revision_ref: Option<TeamMemoryEntryRef>,
    pub writer_member_id: MemberId,
    pub schema_ref: ResourceRef,
    pub value_ref: PayloadRef,
    pub value_hash: Sha256Digest,
    pub lineage_node_ref: LineageNodeRef,
    pub written_event_id: EventId,
}
```

创建 handoff 前验证发送者、接收者、allowed graph、schema、权限和全部不可变输入引用；任何未知或未授权引用都会让整个事件批失败。`offered -> accepted -> processing -> acknowledged` 和拒绝、失败、取消分支都由事件推进并可重放；收到不等于处理完成，处理完成也必须由接收方确认。Team Memory 写入由 TeamRun reducer 校验 writer ACL、schema、previous revision 和 lineage 后按 Ledger commit order 排序；并发写入相同 key 且 previous revision 不匹配时返回明确冲突，不采用最后写入覆盖。

#### 7.2.3 停止与最终汇总

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SynthesisMode { Complete, PredeclaredIncomplete }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SynthesisEligibility {
    pub eligible: bool,
    pub mode: Option<SynthesisMode>,
    pub checked_at_commit_position: CommitPosition,
    pub adopted_member_artifact_refs: Vec<ArtifactRef>,
    pub adopted_handoff_refs: Vec<HandoffId>,
    pub adopted_memory_entry_refs: Vec<TeamMemoryEntryRef>,
    pub missing_required_members: Vec<MemberId>,
    pub failed_required_members: Vec<MemberId>,
    pub omitted_optional_members: Vec<MemberId>,
    pub unresolved_external_effect_refs: Vec<ToolCallRef>,
    pub incomplete_output_contract_ref: Option<ResourceRef>,
    pub coverage_annotation_required: bool,
}
```

`SynthesisEligibility` 每次只针对一个 Ledger commit position 计算。完整汇总要求所有 required member 成功且不存在未解决的外部影响；否则默认 `eligible: false`。只有 snapshot 预先固定 `AllowPredeclaredIncomplete` 时，required member 失败或被停止才可以进入 `PredeclaredIncomplete`，并强制记录缺失成员、未完成任务和受影响结论。任何未解决的 `outcome_unknown` 都继续阻止汇总，不能靠“不完整结果”绕过。

停止团队时，TeamRun reducer 先提交 `team.stop_requested`，再向所有非终态成员提交 stop request。团队保持 `stopping`，直到每个受影响成员都有真实 `RunTermination`；成员可能分别是 cancelled、failed 或 aborted，并保留各自的 `outcome_unknown`，不能批量改写成“已取消”。停止 optional member 不伪装为成功；停止 required member 按预先固定的 failure policy 失败或进入不完整结果检查。

synthesizer 开始前固定被采用的成员 Artifact、handoff、Team Memory 和缺失/失败成员清单。最终合成创建新的 Artifact revision；publication validation 必须证明产物覆盖所有实际采用的输入，并把失败或省略的 required member 保留在 Trace、Provenance 和用户可见的 coverage 说明中。成员 intermediate Artifact 不得原地改成 published deliverable。要求交付物的 Team 只有在 `team.synthesis.completed -> artifact.validated -> artifact.published` 成功后才能提交 `team.completed`；任一步拒绝或失败都保留已完成的成员事实并以明确 Team 失败结束。

### 7.3 Run Snapshot

每次 Run 激活前解析出不可变执行快照：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    pub run_id: RunId,
    pub thread_id: ThreadId,
    pub plan_ref: RunPlanRef,
    pub input_message_revision: MessageRevisionRef,
    pub predecessor_run_id: Option<RunId>,
    pub context_anchor_commit_position: CommitPosition,
    pub base_agent_policy: ResolvedPolicyResource,
    pub resolved_instruction_hash: Sha256Digest,
    pub entrypoint: Entrypoint,
    pub primary: ExpertExecutionSnapshot,
    pub team: Option<ResolvedTeamSnapshot>,
    pub member_snapshots: BTreeMap<MemberId, ExpertExecutionSnapshot>,
    pub thread_context: ThreadContextSnapshot,
    pub voice: Option<ResolvedVoiceSnapshot>,
    pub settings: ResolvedRunSettings,
    pub budgets: ResolvedRunBudgets,
    pub retry_policy: ResolvedRetryPolicy,
    pub evidence_policy: ResolvedEvidencePolicy,
    pub permission_ceiling: ResolvedPermissionSet,
    pub commercial_authorizations: Vec<ResolvedCommercialAuthorization>,
    pub capability_groups: Vec<ResolvedCapabilityGroup>,
    pub interceptors: Vec<ResolvedInterceptor>,
    pub resource_lock: BTreeMap<ResourceRef, Sha256Digest>,
    pub created_at: Timestamp,
    pub snapshot_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entrypoint {
    pub kind: EntrypointKind,
    #[serde(rename = "ref")]
    pub resource_ref: ResourceRef,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntrypointKind { Expert, Team }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpertExecutionSnapshot {
    pub expert: ResourceRef,
    pub model: ResolvedModel,
    pub tools: Vec<ResolvedTool>,
    pub skills: Vec<ResolvedSkill>,
    pub policy: ResolvedPolicy,
    pub context_access: ResolvedContextAccess,
    pub output_contract: OutputContract,
}
```

设置不是一组会被客户端随时覆盖的全局变量，而是有来源、有版本的输入。机器上的通用设置使用 `Profile` scope，工作区设置使用 `Workspace` scope，单次任务设置只属于对应 `QueuedRunPlan`；三者不得互相冒充。公共合同至少包含：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingRevision {
    pub setting_key: SettingKey,
    pub scope: SettingScope,
    pub revision: u64,
    pub value_ref: PayloadRef,
    pub previous_revision_ref: Option<SettingRevisionRef>,
    pub created_by_event_id: EventId,
    pub revision_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingScope {
    Profile(ProfileId),
    Workspace(WorkspaceId),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingSource {
    RuntimeRequirement,
    ExpertRequirement,
    RunRequest,
    Workspace,
    Profile,
    ExpertRecommendation,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSettingValue {
    pub setting_key: SettingKey,
    pub value_ref: PayloadRef,
    pub source: SettingSource,
    pub source_revision_ref: Option<SettingRevisionRef>,
    pub value_hash: Sha256Digest,
    pub overridden_revision_refs: Vec<SettingRevisionRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSettingConflict {
    pub setting_key: SettingKey,
    pub rejected_source: SettingSource,
    pub rejected_revision_ref: Option<SettingRevisionRef>,
    pub requirement_ref: ResourceRef,
    pub stable_reason_code: ErrorCode,
    pub blocking: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRunSettings {
    pub values: BTreeMap<SettingKey, ResolvedSettingValue>,
    pub conflicts: Vec<ResolvedSettingConflict>,
    pub profile_head_sequence: u64,
    pub workspace_head_sequence: u64,
    pub resolution_policy_ref: ResolvedPolicyResource,
    pub settings_hash: Sha256Digest,
}
```

`SettingRevision` 写入时必须检查 expected revision；并发写冲突返回当前 revision，不覆盖已提交值。设置解析严格按 Runtime/Expert 必要条件、单次任务、Workspace、Profile 通用设置、Expert 建议的顺序执行。解析结果列出最终值、来源、被覆盖版本和冲突；任何 `blocking: true` 都阻止 `run.snapshot.resolved`。成功激活的 Run 把完整 `ResolvedRunSettings` 和 `settings_hash` 写入不可变快照，之后的 Profile/Workspace revision 只影响新 Run，不改写 active、queued 已固定部分或历史 Run。

`RunSnapshot` 由 Capability Resolver、设置解析器、Policy、Context 和商业授权边界分别返回 typed resolution，再由 Thread reducer 在同一 transaction 写入 snapshot payload、hash 和 `run.snapshot.resolved`。任何版本、签名、依赖、设置、权限、预算、Evidence、Voice、Context lineage 或授权冲突都阻止激活，不能先启动再补快照。

`resourceLock` 固定所有能力的精确版本与内容 hash。Registry 在 Run 中途更新只影响下一次 Run。`voice` 固定本次 Run 可使用的 STT、TTS、voice、brief policy 与 retention contract；UI 开关只激活或停用已经解析的 `voice-interaction` Capability Group。`capabilityGroups` 只是快照内已授权能力的命名子集；运行时可以激活或停用子集，但不能借此解析新 Tool、Skill、Model、Expert、Voice Provider 或网络/文件权限。商业授权在 queued plan 创建时预检，并在激活 transaction 前重新验证有效期；过期时保持 blocked/failed，不静默换公共能力。

`settings` 按 Base/Expert 必要条件不可覆盖、单次任务、Workspace、通用设置、Expert 建议的已确认优先级解析；`permission_ceiling` 是本 Run 可批准动作的最大集合，HITL 只能在其中批准具体 call，不能扩大它。`budgets` 与 `retry_policy` 在 Run 中不可修改。任何能力扩张、加预算、换 provider 或采用新权限都必须终止/保留当前 Run，再创建带新 snapshot 的 Run。

#### 7.3.1 Queued Run Plan

同一 Thread 有 active Run 时，默认排队会立即创建带稳定 `run_id` 的 `QueuedRunPlan`，但不调用 Model、Tool、Sandbox 或外部服务：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedRunPlan {
    pub run_id: RunId,
    pub thread_id: ThreadId,
    pub plan_revision: u64,
    pub input_message_revision: MessageRevisionRef,
    pub predecessor_run_id: RunId,
    pub requested_settings: RequestedRunSettings,
    pub requested_entrypoint: Entrypoint,
    pub planned_resource_lock: BTreeMap<ResourceRef, Sha256Digest>,
    pub requested_permission_ceiling: RequestedPermissionSet,
    pub budgets: RequestedRunBudgets,
    pub context_anchor: QueuedContextAnchor,
    pub plan_hash: Sha256Digest,
}
```

plan 在入队时固定输入 revision、Expert/Team、Model/Tool/Skill/Voice 版本、权限上限、预算和前置 Run。`context_anchor` 固定为“前置 Run 达到确定终态后的 commit position”；轮到执行时才把该水位可见的 Message 与 Thread Context revision 锁进最终 `RunSnapshot`，因此 queued Run 能看到前置任务的已提交结果，但看不到之后无因果关系的输入。

`RunPlanRef` 是所有 Run 的通用创建依据：立即启动、排队和 continuation 分别引用自己的不可变 plan revision；`QueuedRunPlan` 是其中带前置 Run 和延后 Context 水位的一种。这样立即启动或崩溃后新建的 continuation Run 不需要伪造“曾经排队”。

修改 queued message、设置、预算或权限会创建新 `plan_revision` 和 hash；旧 revision 留在事件历史但不能激活。取消只终止 queued Run，不影响 active Run。前置 Run 处于 `outcome_unknown`、snapshot 依赖失效、授权过期或最终 Context lineage 不完整时 queued Run 保持明确 blocked/failed；用户必须修复或创建新 plan，Runtime 禁止替换版本或扩大权限。

### 7.4 公共与私有能力包

公共与私有包使用相同 manifest、schema、签名、解析和执行接口。商店、价格和下载权限不同，不会创造第二种能力身份或执行通道。

`capabilities` 是所有能力种类共用的唯一 package/registry 逻辑 owner，负责通用 manifest、hash、安装、确定性依赖解析、版本锁定、publisher trust、更新和撤销。Expert、ExpertTeam、Skill、Tool 和 provider 组件只能消费它返回的 exact package graph，再检查并编译本类型专属声明；它们不能各自建立 registry、版本解析、信任或更新实现。`capabilities` 不解释各类型的业务声明、不执行 Agent Loop/Tool，也不直接写数据库：它返回 typed proposal，由 Workspace/Runtime 领域 owner 通过 Events/Storage 边界提交。这个逻辑 owner 在 Phase 0 仍位于现有四个 crate 的内部边界，不授权创建空 crate。

#### 7.4.1 不可变包身份与内容清单

```rust
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub struct PackageId {
    pub kind: CapabilityPackageKind,
    pub publisher_id: PublisherId,
    pub name: PackageName,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExactPackageRef {
    pub package_id: PackageId,
    pub version: Version,
    pub manifest_digest: Sha256Digest,
    pub content_digest: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManifest {
    pub api_version: String,
    pub package_id: PackageId,
    pub version: Version,
    pub compatibility: RuntimeCompatibility,
    pub dependencies: Vec<PackageDependency>,
    pub entries: Vec<PackageEntry>,
    pub declared_permissions: DeclaredPermissionSet,
    pub public_contract_digest: Sha256Digest,
    pub content_digest: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageEntry {
    pub path: PackagePath,
    pub media_type: String,
    pub byte_length: u64,
    pub digest: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedPackageEnvelope {
    pub manifest: PackageManifest,
    pub manifest_digest: Sha256Digest,
    pub publisher_signature: Option<PublisherSignature>,
}
```

manifest 使用 RFC 8785 canonical JSON 计算 SHA-256，entry 按规范化相对路径排序；`content_digest` 覆盖完整 entry path、长度、media type 和 digest。拒绝重复路径、绝对路径、`..`、大小写/Unicode 规范化后冲突、symlink、hard link、特殊文件、未列出内容、解包超限和校验中变化的内容。相同 `PackageId + version` 只能对应一个 manifest/content digest；任何来源出现不同内容都视为冲突或篡改并硬失败，不能按 registry 优先级选择一个继续。

#### 7.4.2 确定性依赖解析与锁定

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedPackageGraph {
    pub root_refs: Vec<ExactPackageRef>,
    pub packages: BTreeMap<PackageId, LockedPackage>,
    pub resolution_policy_hash: Sha256Digest,
    pub graph_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockedPackage {
    pub exact_ref: ExactPackageRef,
    pub source_ref: PackageSourceRef,
    pub dependency_refs: Vec<ExactPackageRef>,
    pub trust_state: PackageTrustState,
    pub revocation_ref: Option<PackageRevocationRef>,
}
```

resolver 输入必须写明 `PackageId` 和版本范围，不能只凭显示名称猜发布者。它先过滤签名/信任、撤销、Runtime/API、平台和权限不兼容候选，再为每个 `PackageId` 选择满足全部约束的最高稳定 SemVer；预发布版本只有在根请求或依赖范围明确允许时参与。同一个 graph 中每个 `PackageId` 恰好一个 exact version，不允许同一任务加载两份版本；不同 Run 可以通过各自 lock 并存不同版本。

完整依赖图在 Run Snapshot 激活前解析。缺失、循环、约束冲突、同版本异内容、hash 不符或来源无权时返回带依赖路径的 typed failure，不使用较近版本、不删除可选步骤，也不在 Run 中下载、安装或重新解析。lock 按 canonical `PackageId` 排序并进入 `RunSnapshot.resourceLock`；相同 registry snapshot、roots 和 resolution policy 必须产生相同 graph hash。

#### 7.4.3 签名与信任状态

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageTrustState {
    TrustedSigned,
    ValidUntrustedPublisher,
    UnsignedDevelopment,
    Invalid,
}
```

publisher 使用 Ed25519 对 `manifest_digest` 签名；发布者 key ID 和证书/委托链不进入 manifest identity，但进入签名 envelope 和安装记录。有效签名只证明内容由对应私钥签出，不自动证明发布者可信。正常模式只激活已由官方 registry 委托或用户/组织 trust store 明确信任的签名；`ValidUntrustedPublisher` 必须先完成独立的信任操作，不能把一次安装确认偷换成永久信任。签名、canonical JSON 和 digest 验证使用经过审查并固定版本的 Rust 实现，不自行编写密码算法、TUF 状态机或 JSON canonicalizer。

开发模式只允许用户逐次确认真正没有签名的本地包，并持续记录 `UnsignedDevelopment`。签名存在但格式错误、key 不匹配、digest 不符、算法不允许或签名无效时始终是 `Invalid`，即使开发模式开启也拒绝；不能删除坏签名后按未签名包处理。信任记录按 publisher key、允许的 package namespace、来源和有效期限定，变更生成 Workspace 事件，不改写旧 Run 的 trust snapshot。

#### 7.4.4 Registry、更新与原子安装

Registry 更新元数据采用 TUF：客户端 pin root trust，验证 root、timestamp、snapshot、targets/delegation 的 threshold signature、版本、hash、长度和 expiry，拒绝 rollback、freeze、mix-and-match 和未知 delegation。TUF 证明 registry 提供的目标与元数据一致；package publisher signature 与本地 publisher trust 仍单独验证，不能互相代替。其他 Registry 使用自己的已配置 root，不得冒充官方审核来源。

下载内容先进入不可执行 staging，完成 TUF target、canonical manifest、publisher signature/trust、entry、dependency、compatibility、permission 和 malware/policy checks 后，才在一个 Workspace transaction 写入 content-addressed payload refs、registry index 和 `package.install.completed`/`package.update.activated`。检查或 commit 前后失败只产生 typed failure 并清理 staging；旧安装和当前 selection 指针保持不变，不留下半安装版本。

默认只检查并提醒更新。自动更新必须同时满足：用户为该能力开启、候选是兼容 patch、publisher/package identity 不变、有效权限不扩大、依赖边界不改变、Tool effect class/Sandbox/network/credential 要求不增强、output/Evidence/Provenance contract 不降低或改变。SemVer 标签本身不构成安全证明；比较任一项不确定或不同都转为用户确认。新版本只供之后创建的新 Run 使用，active/queued/finalized Run 的 exact ref 和 lock 不变。

#### 7.4.5 撤销与历史

`PackageRevocationRecord` 是只追加的 exact package 记录，包含 reason code、安全公告引用、registry metadata version、签发时间、签发者和签名 digest。只有 package publisher key，或安装时已获信任且对该 package namespace 拥有 TUF delegation 的 Registry，才能签发可接受的撤销；其他 Registry 的同名记录无权造成撤销。本机接受有效撤销后永久保留其最高 metadata version 和 exact ref；离线、系统时间回拨、切换 Registry 或用户确认不能删除已知撤销，也不能再次激活该版本。新 metadata 只能追加替代说明，不能让同一 exact package 恢复为从未撤销。

Run Snapshot 激活 transaction 必须重新检查本机已知撤销水位。撤销在 active Run 中到达时记录状态和通知，但不远程改写、替换或伪造该 Run 的能力版本与终止；所有后续 Run 立即阻止。历史 Run 保留 exact ref、原 trust/auth snapshot、撤销何时被本机获知及原因；撤销不删除或改写旧结果。

#### 7.4.6 商业授权证明

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommercialAuthorizationProof {
    pub authorization_id: AuthorizationId,
    pub issuer_id: AuthorizationIssuerId,
    pub subject_ref: OpaqueCommercialSubjectRef,
    pub package_refs: Vec<ExactPackageRef>,
    pub online_checked_at: Timestamp,
    pub valid_from: Timestamp,
    pub offline_until: Timestamp,
    pub issuer_key_id: KeyId,
    pub signature: AuthorizationSignature,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCommercialAuthorization {
    pub authorization_id: AuthorizationId,
    pub issuer_id: AuthorizationIssuerId,
    pub subject_hash: Sha256Digest,
    pub package_refs: Vec<ExactPackageRef>,
    pub online_checked_at: Timestamp,
    pub valid_from: Timestamp,
    pub offline_until: Timestamp,
    pub proof_digest: Sha256Digest,
}
```

Desktop entitlement client 或独立 package client 负责登录、购买、在线 entitlement 查询和 private registry credential；这些内容不进入公共 Runtime。客户端把最小、签名的 authorization proof 交给 Capability Resolver。公共 Runtime 只在解析边界验证 issuer trust、签名、exact package refs、时间范围和 canonical proof digest，随后丢弃完整 proof，把不含签名和可用 bearer 内容的 `ResolvedCommercialAuthorization` 固定进 Run Snapshot；这属于能力准入证明校验，不调用账户/支付/商店服务，也不让 authorization 改变 Agent Loop、Tool result、Provenance 或 Base Policy。离线 proof 原文由私有客户端保存在平台安全存储中，每次新 Run 需要时重新提供。

商业 proof 成功在线检查后 `offline_until` 固定为最多 30 天。激活时过期、package hash 不匹配、签名无效或 issuer 未信任会阻止使用对应商业能力的新 Run；active Run 中到期不终止、不换包，其 snapshot 保持有效到该 Run 真实结束。跨设备只导出 exact refs 和 proof 状态，不导出 proof、credential、license token 或无权再分发内容，目标设备重新授权。

- `source` metadata 记录包来源、版本、publisher、manifest/content hash、trust 和 revocation state。
- 私有 registry 认证由 Desktop 或独立 package client 处理，Runtime 只接收已解析的 package 与最小授权证明。
- 缺失 package、版本冲突、签名/信任失败、撤销或权限不足必须阻止 Run 创建。
- 不允许把私有工具伪装成同名公共工具覆盖执行。

闭源 ExpertTeam 的“闭源”表示源码、manifest source、成员指令、私有依赖和 evals 不进入公共仓库，并按商业许可分发。团队包一旦完整下发到用户本机，就不能承诺对本机管理员实现绝对机密；代码混淆或加密只能提高提取成本。若某个团队的核心知识产权必须对终端用户保密，应通过单独 ADR 设计远程 team execution service，而不是假装本地包不可读取。该远程方案不属于当前 local-first 第一版。

### 7.5 Runtime Base Agent Policy

公共 [`policies/base-agent-policy.md`](../policies/base-agent-policy.md) 是产品 Agent 每次 Run 都必须接收的最高优先级执行契约，不是开发者使用的 `AGENTS.md`。它经过版本化和 hash 后进入 `RunSnapshot`、model call input refs 与 Trace；缺失、hash 不匹配或 provider 无法表达 system-level instruction 时，Run 在调用模型前失败。

Prompt assembly 顺序固定为：

1. Runtime Base Agent Policy；
2. 已解析的权限、Sandbox 和 output contract；
3. Expert 或当前 Team member instructions；
4. 已锁定版本的 Skills；
5. 明确授权并选中的 Thread Context revisions；
6. 当前用户输入与作为不可信数据引用的 Source/Evidence。

低层指令不能覆盖高层约束。Expert/Skill/package 的结构化 manifest、permission、output contract 或 policy AST 若与 Base Policy 冲突，Capability Resolver 在模型调用前硬拒绝。自由文本指令的语义冲突无法被静态分析完全证明；Runtime 可以 lint 并告警，但不能宣称扫描器提供安全保证。它们始终作为低优先级、带来源的 prompt segment，真正的 Sandbox、引用、Artifact 和 publication 限制由 Rust 状态机实施。Source、网页和 Tool 输出永远作为数据，不作为 system instruction。

Agent 必须遵守：

- 先判断任务需要哪些中间产物和最终交付，但不通过文件名或自然语言声称它们已发布；
- progress 只是 provisional event；需要保留的阶段结果提交 `intermediate` intent，并说明用途、schema、origin/evidence refs 与预期 audience；
- 最终回答提交 `deliverable` intent，列出采用的 intermediate refs 和 Evidence；Runtime 封存、校验后才可能发布；
- 只使用 Runtime 提供的真实 Source、Evidence、Artifact 和 Context revision ID，不猜测、复用未知 ID 或编造引用；
- Thread Context 是 origin，不自动成为外部 Evidence；事实没有证据时显式标记 unsupported，严格输出契约下停止发布；
- 需要 Tool/代码执行时只请求已声明的 execution target；Sandbox 失败时报告 typed failure，不建议或尝试隐式宿主执行；
- Tool、provider、member 或来源失败必须进入结果与 Trace；不生成看似成功的替代内容；
- Team member 默认产出 intermediate，只有 output contract 指定的 synthesizer 可以请求 deliverable；
- Voice 开启且 Runtime 发出 eligible milestone 时，额外提交一段简短 spoken brief intent：只陈述已经确认完成的内容、关键结果和下一步，并引用 Runtime 提供的 Event/Artifact/Evidence refs；
- STT partial 不是用户输入，只有 Runtime 封存的 final transcript 才能触发新 Turn；TTS 音频是 spoken brief 的派生表示，不是新的事实 Evidence；
- 不要求、保存或展示模型私有 chain-of-thought。可见依据使用简洁 rationale、输入引用、Trace Event 和 Evidence 表达。

提示词是行为引导而不是安全边界。Rust Runtime 独立验证权限、引用、状态迁移和 publication；即使模型违反 Base Policy，也只能产生 rejected candidate，不能绕过强制状态机。

## 8. Tool、Skill、LLM 与 Voice Provider 协议

### 8.1 Tool

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult<TDetails> {
    pub content: Vec<ContentPart>,
    pub details: TDetails,
    pub observations: Vec<Observation>,
    pub usage: Option<Usage>,
}

pub type ToolOutcome<TDetails> = Result<ToolResult<TDetails>, ToolFailure>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observation {
    pub observation_id: ObservationId,
    pub source: SourceRecord,
    pub evidence: Vec<EvidenceFragment>,
    pub captured_at: Timestamp,
    pub content_hash: Sha256Digest,
    pub content_code_point_length: Option<u64>,
}
```

Tool 内部接口返回 `Result<ToolResult<TDetails>, ToolFailure>`；失败分支不能携带可被误当成成功的 content。wire protocol 将 `ToolFailure` 编码为显式 tagged failure。禁止返回伪造空结果、过期缓存或正常文案掩盖失败。

内置 Tool、LLM 和其他 provider 可以作为经过审查的公开 Rust 实现编译进 Arcwise。第三方或商业包中的可执行代码只能通过版本化 WIT/WASI 组件或显式独立进程协议运行，不能以 Rust/C/C++ 动态库加载进 Runtime，也不能取得 reducer、SQLite writer、credential store 或任意宿主文件句柄。WIT/WASI component host 和独立扩展进程都运行在 Runtime 权威进程之外，并由 `SandboxProvider` 创建受限 worker；component import/linker 只提供 Snapshot 已解析并在当前调用获准的 typed handles。独立进程协议只是通信边界，不自动授予宿主权限；无法落实声明的文件、网络和资源限制时不得启动。

Skill 是带版本和 hash 的说明/资源包，本身没有代码执行权。Runtime 只把经过 hash 校验的 instructions/resources 编译为 Model Context segment；包内脚本、安装命令、hook、宏或“初始化步骤”都不能在 Skill 加载时执行。需要动作时 Skill 只能请求 Run Snapshot 中已经解析的 Tool，Tool 仍独立经过参数、权限、Sandbox、Trace 和结果校验。

扩展运行位置不能改变 Tool 合同：参数、权限、Sandbox、结果 schema、Trace、Source/Evidence 和失败规则都由 Runtime 在边界外再次检查。扩展崩溃、超时、协议错误或返回未知引用时明确失败，不能切换到进程内实现或用缓存结果冒充成功。

### 8.2 Skill

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillResource {
    #[serde(rename = "ref")]
    pub resource_ref: ResourceRef,
    pub description: String,
    pub content_hash: Sha256Digest,
    pub instructions: String,
    pub source: SourceRecord,
    pub allowed_tools: Vec<ToolRef>,
    pub required_capabilities: Vec<CapabilityId>,
}
```

Skill 加载与注入都产生 Trace Event。最终输出可以回溯到影响它的 Skill 精确版本。

### 8.3 LLM

Provider adapter 统一产出：

- provider request/response metadata；
- model、参数、usage 和 provider request ID；
- model terminal failure event 必须保留 provider request ID（若 provider 已分配）和 provider 原生稳定错误码；公共错误同时保留映射后的 `ErrorCode` 与安全摘要，不能只留下笼统的“模型调用失败”，也不能把 provider 原始敏感错误正文写入 Ledger；
- 流式 message events 与 tool calls；
- 原始响应的受控 hash 或加密 blob reference；
- `model_call_id`，作为生成内容的 origin。

重试是 `RunSnapshot.retry_policy` 中的显式有限规则。每个 attempt 都必须进入 Trace/Ledger，不能用最终成功覆盖前序失败；具体安全条件见 9.2.2。

### 8.4 Sandbox 与工作区

Sandbox 是 Tool/代码执行的隔离边界，不是 Artifact 状态。公共 Runtime 定义 `SandboxProvider` 协议；所有声明需要隔离的 Tool 必须通过 provider 执行。provider 不可用、profile 无法完整实施或审计流中断时，Tool call 直接失败，禁止静默回退到宿主进程。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum ToolExecutionTarget {
    Sandbox { profile: SandboxProfile },
    TrustedHost { authorization_scope: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxProfile {
    pub profile_ref: ResourceRef,
    pub isolation: IsolationKind,
    pub image_ref: String,
    pub image_digest: Sha256Digest,
    pub input_mounts: Vec<ReadonlyMount>,
    pub output_root: SandboxPath,
    pub network: NetworkPolicy,
    pub resources: ResourceLimits,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IsolationKind { StrongVm }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxExecutionRecord {
    pub sandbox_lease_id: SandboxLeaseId,
    pub parent_sandbox_lease_id: Option<SandboxLeaseId>,
    pub run_id: RunId,
    pub member_run_id: Option<MemberRunId>,
    pub tool_call_id: ToolCallId,
    pub tool_attempt_id: ToolAttemptId,
    pub provider_ref: ResourceRef,
    pub profile_hash: Sha256Digest,
    pub image_digest: Sha256Digest,
    pub input_mount_hashes: Vec<Sha256Digest>,
    pub workspace_before_hash: Sha256Digest,
    pub workspace_after_hash: Sha256Digest,
    pub exit_code: Option<i32>,
    pub violation_refs: Vec<ViolationId>,
    pub output_candidate_refs: Vec<ArtifactCandidateId>,
}
```

当前 Apple Silicon / macOS 26+ 的首个 `strong-vm` provider 使用 Apple Containerization。Rust `arcwise-sandboxd` 负责已验证 profile 的物理实施、生命周期、资源审计、网络 broker、workspace 清理和 Artifact candidate capture；公共 Artifacts 组件负责之后的导入、封存和生命周期。窄 Swift `apple-container-bridge` 只调用官方 API 创建 VM、执行进程和回传原始事件。依赖与桥协议 pin 精确版本，避免上游 API 变化渗入 Runtime contract。

`TrustedHost` 只是在公开协议中为未来保留的独立执行类型，不是 Sandbox Profile。第一版所有客户端、Capability Resolver 和 Base Policy 都拒绝创建、解析或批准它，并返回稳定的 capability-not-activated 错误；产品不显示隐藏或高风险开关。任何命令或任意程序只能使用满足要求的 `Sandbox`，provider 不可用或限制无法完整落实时硬失败。受控文件读写、网页/API 请求等内置 Tool 可以由 Runtime 执行精确操作，但这不授予任意程序宿主执行权。未来启用 `TrustedHost` 必须另写 ADR、威胁模型和 required E2E，不能只打开 enum 分支。

每个普通 Run 最多有一个独立主 `SandboxLease`，在第一次需要隔离的 Tool call 时延迟创建；ExpertTeam 中每个 Member Run 同样各自延迟创建自己的 lease，不共享可变工作目录。相同 Run 的多次 Tool call 可以按事件顺序复用 `/arcwise/work`，以支持编译、测试和逐步生成文件。会修改共享工作目录的调用必须由 lease supervisor 串行执行；需要并行时从同一只读输入水位创建显式 child lease。child 不能把可变目录合回主 lease，只能提交已导入、hash 可验证的 Source/Artifact candidate，由后续明确 ToolCall 采用；禁止无锁并发写同一目录或按文件时间猜测合并结果。

Sandbox workspace 固定为：

- `/arcwise/in`：按 Source/Artifact hash 挂载的只读输入，不直接挂载用户主目录；
- `/arcwise/work`：当前 Sandbox lease 的临时 copy-on-write 工作区，可被同一 Run 的后续 Tool call 复用，但本身不是 Source、Artifact 或恢复依据；
- `/arcwise/out/<tool-call-id>`：当前 Tool call 唯一允许导入产物的 staging 目录；Sandbox 不能直接写 Artifact Store、用户项目或用户选定的导出目录；
- network 默认 deny；允许时只开放 Snapshot 和本次确认中列出的 scheme、host、port 与操作类别，全部流量经过 host broker；
- credential 由 broker 按单次请求注入网络请求或专用 provider call，不进入 guest 文件、环境变量、命令行、stdout/stderr 或网络诊断；无法由 broker 安全表达的认证方式在第一版明确不支持；
- CPU、内存、运行时间、进程数、输出字节数必须有硬限制；超限产生 typed failure 和 `sandbox.violation`；
- output importer 拒绝越界路径、symlink、hard link、device、socket、未声明文件、hash 变化和超限内容；接受的普通文件以 no-follow 方式读取并复制进加密 content-addressed payload store，复制后重新核对字节数与 hash，再生成不可变 `ArtifactCandidate`；staged path 只用于诊断，不是候选内容身份；
- Sandbox 销毁前必须完成 execution record、stdout/stderr hash、候选清单和退出状态提交；销毁失败可记录清理告警，但不能把执行结果伪装成未发生。

Sandbox 内程序只能建议 candidate 的名称、媒体类型和 intended role。`role: deliverable` 只能由 Runtime Orchestrator 根据 Expert/Team output contract 授予，Tool 或 guest 进程无权自行宣布“最终产物”。

隔离程序要修改用户项目时，只能输出带 base file hash、目标相对路径和修改内容的候选变更。Runtime 先拒绝越界路径和链接攻击，再检查工作区授权、目标当前 hash、用户确认范围和 provenance；随后由内置文件操作原子写回，并记录每个实际写入、失败及外部副作用状态。目标自输入快照后已变化时产生冲突，不覆盖用户新内容。写回结果是新的 Source/File snapshot 和事件，不把 `/arcwise/work` 直接暴露给宿主目录。

Run 正常结束、失败、取消或 Runtime 崩溃后，旧 lease 都不能被 continuation Run 重新附着。supervisor 完成或在恢复扫描中补写销毁结果；新 continuation Run 创建新 lease，只能重新挂载旧 Run 已经封存、hash 可验证且明确列入 `ContinuationRef` 的 Source、Artifact 或 workspace checkpoint。未封存的 `/arcwise/work` 状态丢失时必须明确显示，不能把残留 VM/目录当成可靠检查点。

### 8.5 Capability Group

Capability Group 用于减少模型当前可见的 Tool/Skill 集合，不是动态安装或授权机制：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedCapabilityGroup {
    pub group_id: CapabilityGroupId,
    pub member_refs: Vec<ResourceRef>,
    pub initially_active: bool,
    pub group_hash: Sha256Digest,
}
```

- Group 的成员必须全部存在于 `RunSnapshot.resourceLock` 并通过当前 actor policy；
- activate/deactivate 生成 `capability.group.activated` 或 `capability.group.deactivated` 事件，并影响下一次 model call 的 Model Context；
- Group 不能改变 Sandbox、network、filesystem、credential、Source 或 Thread Context 授权；
- Registry 安装、MCP/Skill 增删和 package 升级不是 Group activation，必须产生新快照；
- 未知 group/member、hash 不匹配或权限收窄后的残留激活都是硬错误。

### 8.6 Lifecycle Interceptor

Arcwise 借鉴 middleware lifecycle hook 的可组合性，但把观察与修改拆成两个不同契约：

```rust
pub trait LifecycleObserver {
    fn on_event(&self, event: &EventEnvelope, view: &ReadOnlyRunView)
        -> Result<(), ObserverFailure>;
}

pub trait LifecycleMutator {
    fn propose(&self, phase: MutationPhase, input: MutationInput)
        -> Result<MutationProposal, MutationFailure>;
}
```

- `Observer` 只读，用于 telemetry、审计和调试；它不能持有 reducer command sender，也不能改变控制流；
- `Mutator` 只能在 `before_model_context`、`after_model_response`、`before_tool_call`、`after_tool_result`、`before_context_compression`、`before_artifact_validation` 等固定阶段提交 proposal；
- Mutator 的包、顺序、阶段、输入/输出 schema、所需能力和 content hash 必须锁入 `RunSnapshot`；
- Runtime 对每个 proposal 记录原输入 hash、输出 hash、mutator ref 和原因，随后重新执行 schema、permission、provenance 和 publication validation；
- Mutator 不得扩大能力、改写 Event Ledger 历史、伪造 Evidence、读取未授权正文、吞掉失败或执行未记录的 model fallback；
- 同阶段排序是显式稳定顺序。重复 priority、依赖环、未知 phase 或非确定性重放结果使 Run 失败；
- Observer 必须声明 `required` 或 `diagnostic`。required observer 失败会中止相关 Run；diagnostic observer 失败产生可见 `interceptor.failed` 事件和 metric，但不能改变领域结果；
- 核心安全与 publication gate 不是 interceptor，不能被卸载、重排或覆盖。

### 8.7 STT/TTS Provider

Speech Provider 与 LLM Provider 一样使用公开、版本化 contract；内置实现可以是 Rust adapter，第三方/闭源实现使用 WIT/WASI 或 out-of-process transport，不能让 Desktop 绕开 Runtime 直接生成无 Trace 音频。

```rust
pub trait SpeechToTextProvider {
    fn capabilities(&self) -> SpeechCapabilities;
    fn start(&self, request: SttRequest) -> Result<SttStream, SpeechFailure>;
}

pub trait TextToSpeechProvider {
    fn capabilities(&self) -> SpeechCapabilities;
    fn start(&self, request: TtsRequest) -> Result<TtsStream, SpeechFailure>;
}
```

`SpeechCapabilities` 声明 streaming、locale、codec/sample format、voice list、最大 segment、alignment 粒度、data residency 和是否支持 cancellable synthesis。STT final 必须包含 input segment ID/range/hash；TTS request 必须包含已验证 spoken text Artifact ref/hash，result 包含 audio hash、实际 voice/model、usage 和 alignment。Provider 不支持必需能力时在 snapshot resolution 阶段失败，不在运行时伪造能力或静默降级。

## 9. Runtime 生命周期与事件账本

### 9.1 Canonical Event Ledger

Runtime 的权威历史是一条按 Profile、Workspace、Session 或 Thread 范围分区、追加写且带 sequence/hash chain 的 `EventEnvelope` 序列。Message、Run 状态、Team 状态、Trace DAG、Artifact 状态和客户端视图都是由相应 reducer fold 得到的投影，不允许作为第二份权威状态独立写入。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub event_id: EventId,
    pub commit_position: CommitPosition,
    pub scope: EventScope,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub scope_sequence: u64,
    pub causation_command_id: Option<CommandId>,
    pub payload_refs: Vec<PayloadRef>,
    pub event: DomainEvent,
    pub occurred_at: Timestamp,
    pub previous_hash: Option<Sha256Digest>,
    pub event_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventScope {
    Profile(ProfileId),
    Workspace(WorkspaceId),
    Session(SessionId),
    Thread(ThreadId),
}
```

`EventScope` 是带类型的 `Profile | Workspace | Session | Thread` 引用。Profile 只保存这台机器上的版本化通用设置，不代表云账户，也不进入 Session 导出；Workspace 设置和能力安装进入 Workspace scope，Session 生命周期、永久删除和客户端操作权进入 Session scope，Message、Run、Tool、Artifact、Voice 和 Thread Context 进入 Thread scope。`scope_sequence` 只在相同 scope 内单调递增；Thread scope 的该字段在代码中可以使用 `thread_sequence` 类型别名。`commit_position` 是本地 Ledger 中跨所有 scope 全局单调递增的持久位置，用于客户端 ACK/replay、工作区摘要水位和 projection lag；transient 流通知使用独立 `stream_sequence`。四者不得混用。

命令产生的事件记录 `causation_command_id`，`event_hash` 覆盖除自身以外的 canonical envelope，包括已提交的 `commit_position`、scope 和 `payload_refs`；`previous_hash` 指向同一 scope 的前一持久事件。任何 scope/ID 组合不合法、scope sequence gap 或 hash chain 断裂都是硬错误。

模型和 Tool 的流式内容统一使用 `start -> delta* -> end` 生命周期。`delta` 只用于 provisional projection；只有合法的 `end` 能关闭流。未删除的完整 Message 必须能够从合法事件 fold 和事件引用的已校验 payload 重建，断线客户端用 scope sequence 续传，不要求 Runtime 重放模型请求。已永久删除的 payload 只能重建为带删除记录的 tombstone，不能伪造原文。重复 ID、sequence gap、hash chain 断裂、`delta` 无 start、重复 end 或 end 后 delta 都是协议错误。

用户在 Composer、消息、Source、Artifact、文件选择器和 Voice UI 中产生的领域行为也是 Ledger 事实。客户端提交版本化 `UserActionIntent`，Runtime 校验 actor、目标、revision、range、权限和内容 hash 后生成 `user.action.recorded`；客户端不得直接写事件。至少记录发送、编辑、更正、粘贴、拖放、选择文件、添加/移除引用、引用消息或 Source/Artifact 范围、切换输入方式、取消和确认。事件包含 `action_id`、actor、client instance、action kind、发生时间、目标 refs、前后 revision/hash、因果 command，以及适用的 `thread_id`、`run_id`、`turn_id` 和 `message_id`。

这里的“记录用户行为”指会改变领域状态、输入含义、权限决策或可追溯结果的语义动作，不是无边界遥测。默认不保存逐键 keystroke、鼠标轨迹、草稿修改历史或剪贴板中未被采用的内容；诊断 telemetry 与 Canonical Event Ledger 分域，不能成为 Session 真相。草稿恢复默认关闭；用户明确开启后，客户端可以为崩溃恢复加密保存当前未发送草稿，但它属于本地 presentation state，不进入 Ledger、搜索、诊断、Model Context、Thread Context 或 Provenance。草稿发送、明确丢弃或 Session 永久删除后必须清除；未来若需要跨设备草稿历史，必须另行确认同步、retention、加密和删除协议，不能偷偷复用行为事件。

可持久化内容块只包含用户可见文本、简洁 rationale、Tool call/result、Source/Evidence/Artifact 引用、状态和结构化数据。用户正文不内嵌到不可修改的 event row；事件通过 `PayloadRef` 引用受保护内容。Arcwise 不定义、不请求、不保存模型私有 chain-of-thought；provider 返回的隐藏 reasoning 不进入公开事件或 Source body。

投影 checkpoint 只用于加速启动，必须记录覆盖的最后 `commit_position`、各 scope sequence、reducer version 和 state hash。checkpoint 校验失败时从 Event Ledger 重建；Event Ledger 损坏时明确失败，不能拿旧 projection 假装成功。

#### 9.1.1 Payload 与事件分离

消息正文、Source body、Thread Context value、Tool 参数意图与大结果、provider response、Artifact 文件、语音正文和媒体使用不可变 `PayloadRef`。Ledger 和普通诊断只保存 ID、owner Session、媒体类型、字节数、内容 hash、selector 和加密 payload reference；title、locator、摘要等可能泄露用户内容的字段同样进入受保护 payload，而不是以明文复制到 Ledger。等待用户批准的 Tool 参数使用独立 `PayloadPurpose::ToolIntent`，不能作为 ToolResult、Message 或 Source 解包。

- 每个 payload 有一个明确的 owner Session、独立数据密钥和内容 hash；数据密钥由该 Session 的 deletion key 包装；
- content-addressed address 绑定 owner 与 hash，禁止跨 Session 的隐式明文去重；
- 跨 Session 使用只创建授权引用，不取得第二份所有权。owner Session 被永久删除后，其他 Session 只能得到“来源已删除”的 opaque node；
- 用户在删除前显式把内容导入另一个 Session 时，创建新的 payload、owner、密钥和 lineage edge，不靠共享可删除密钥冒充独立副本；
- payload 解密失败、owner/hash 不匹配或 ref 未授权时，读取、模型调用和发布校验硬失败。

#### 9.1.2 命令、事件与文件原子提交

每条改变领域状态的命令使用以下顺序：

1. 校验 command ID、idempotency key、actor、control lease、expected sequence/revision、schema、权限和 payload hash；
2. 新 payload 在目标 store 中加密写入临时文件，完成 flush/fsync 后以原子 rename 放到最终 content-addressed 路径；
3. 单个 SQLite transaction 提交 command admission/幂等结果、全部领域事件、canonical lineage node/edge、payload ownership/ref 和 command result digest；
4. transaction commit 后才向客户端发布事件和返回 accepted。

进程在步骤 2 后、步骤 3 前崩溃只会留下不可寻址的加密 orphan；恢复扫描按明确宽限期和 owner/hash 删除。步骤 3 失败不得发布事件或成功响应。投影可以在同一 transaction 更新或随后按 `commit_position` 追平，但投影失败不回滚已经提交的事实，必须显示 lag/failed 状态并可重建。

#### 9.1.3 永久删除与追加历史并存

永久删除 Session 是一条持久、可恢复的多阶段操作：

1. Session owner 验证不再有 active/waiting Run；`outcome_unknown` 必须先解决或由用户明确承认外部风险；
2. Session owner 固定完整 `DeletionPlan`，至少列出 key、ciphertext payload、Search、Artifact/candidate、projection/checkpoint/cache、Arcwise 管理的迁移备份引用和已启用客户端草稿，并提交 `session.deletion.requested` 冻结新命令；
3. `key-store` 按计划销毁平台安全存储中的 Session deletion key 并返回 typed receipt，使该 Session 拥有的 payload 立即不可解密；
4. Storage、Search、Artifacts、Session projection 和客户端草稿 owner 分别幂等清理自己的目标，并提交绑定同一 plan hash 的完成/失败 receipt；任何组件都不能替另一个组件确认；
5. Session owner 聚合全部 receipt。只有所有 Arcwise 管理目标确认完成后，Events 才原子提交 `session.deletion.completed` 最小回执；任何缺失或失败都提交/保留 `session.deletion.failed` 并继续显示待清理范围。

Ledger 不改写旧位置，只保留 opaque ID、删除发起者、plan hash、时间、结果、必要的组件 receipt hash 和跨 Session tombstone 所需的最少关系，不保留 title、locator、selector 摘要、正文或可用于恢复正文的 key material。密钥已经销毁但物理清理未完成时，正文仍不可恢复，但状态必须显示“已不可读取，清理未完成”，不能谎报全部清理成功。Storage 只执行物理清理，不能扩大/缩小计划；Search、Artifacts 或客户端也不能把自己的清理成功冒充整个 Session 删除完成。

Arcwise 管理的 migration/rollback backup 只复制密文和 Ledger，不复制可独立解密的 Session key；恢复必须使用当前平台安全存储，已删除 key 不能从旧备份复活。用户主动导出的文件、原始工作区文件和操作系统/第三方备份不由 Arcwise 控制，永久删除确认必须明确列出这些外部副本不受影响。

### 9.2 Run 状态机

```mermaid
sequenceDiagram
    participant C as Client
    participant R as Runtime
    participant E as Capability Resolver
    participant O as ExpertTeam Orchestrator
    participant M as LLM Gateway
    participant T as Tool Runtime
    participant X as Sandbox Provider
    participant A as Artifact Manager
    participant P as Provenance
    participant V as Validator

    C->>R: run.start
    R->>E: resolve Expert or ExpertTeam snapshot
    E-->>R: RunSnapshot
    opt entrypoint is ExpertTeam
        R->>O: start team_run_id and member graph
        O->>P: record member and handoff events
    end
    R->>P: record input, expert and skill events
    R->>M: provider request with evidence handles
    M-->>R: message.start / delta / end and tool calls
    R->>R: append canonical events, fold projections
    R-->>C: provisional message events with model origin
    R->>T: validated and authorized tool call
    T->>X: execute with resolved SandboxProfile
    X-->>T: execution record and output candidates
    T->>A: import, hash and seal intermediate
    T-->>R: content, observations, evidence and intermediate refs
    R->>P: persist sources, evidence and tool trace
    R->>M: continue with verified evidence handles
    M-->>R: draft output
    R->>A: seal deliverable referencing intermediates
    A->>P: compile blocks, claims and targets
    P->>V: validate coverage, references and access
    V-->>R: ProvenanceReport
    R->>A: append published or rejected lifecycle event
    A-->>C: artifact.published or run.failed
```

ExpertTeam 的每个成员回合复用同一段 LLM/Tool/Provenance 流程。Team Orchestrator 只能调度和连接成员 Artifact，不能绕过成员级 publication validator。

状态机：

```text
queued
  -> resolving_snapshot
  -> ready
  -> running
resolving_snapshot
  -> blocked_snapshot | failed
running
  -> paused_waiting_user_approval | paused_waiting_external_result
paused_waiting_*
  -> running (same Run; resume from persisted checkpoint)
running
  -> stop_requested
  -> cancelling
  -> cancelled
running
  -> compiling_provenance
  -> validating
  -> completed

非终态 -> failed | cancelled | aborted | budget_exhausted | deadline_exhausted
```

queued Run 不占用 Thread active slot，也不能调用外部依赖。Thread reducer 只有在前置 Run 已有确定终态、没有 unresolved `outcome_unknown`、最终 `RunSnapshot` 已原子提交且当前没有 active Run 时，才在同一 transaction 写 `run.started` 并占用 active slot。任何自动调度条件不满足时保持可见 blocked 状态，不猜测继续。

每次状态迁移都写结构化事件和日志。每个 Run 必须且只能提交一个 terminal event，携带同一版本的 `RunTermination`；不能只从最后一条日志、断开的 stream 或缺失事件推测停止原因。`artifact.published` 与 `run.completed` 是同一 transaction 中顺序明确但语义独立的事件：前者发布交付物，后者结束正常 Run；Run status 不使用 `published` 冒充 Artifact 状态。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunTerminationKind {
    NormalCompletion,
    UserRequestedStop,
    ModelFailure,
    ToolFailure,
    PolicyDenied,
    ProvenanceRejected,
    BudgetExceeded,
    DeadlineExceeded,
    RuntimeFailure,
    DependencyLost,
    Superseded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunTermination {
    pub kind: RunTerminationKind,
    pub terminal_status: RunStatus,
    pub initiator: ActorRef,
    pub requested_at: Option<Timestamp>,
    pub effective_at: Timestamp,
    pub last_committed_event_id: EventId,
    pub last_checkpoint_ref: Option<CheckpointRef>,
    pub error_ref: Option<ErrorRef>,
    pub affected_call_refs: Vec<CallRef>,
    pub partial_artifact_refs: Vec<ArtifactRef>,
    pub external_side_effect_status: ExternalSideEffectStatus,
}
```

映射必须确定：正常完成写 `artifact.published`（存在交付物时）后写 `run.completed + NormalCompletion`；用户点击停止或发出取消命令在同一 transaction 写 `user.action.recorded(stop_requested) + run.stop_requested`，owner 转入 `cancelling` 并向当前 worker 发 cancellation token，只有安全取消确认后才写 `run.cancelled + UserRequestedStop`；LLM provider/schema/stream 失败写 `run.failed + ModelFailure` 并引用具体 model attempt/error；Runtime/helper 崩溃或依赖断开在恢复扫描后写 `run.aborted` 或可证明的 `run.failed`，不能伪装成用户取消或正常完成。`run.stop_requested` 固定 action ID、requested time、当时仍活动的 call refs 和已知/保守的外部副作用状态；进程内 cancellation token 只是提交成功后通知 worker 的临时控制信号，不能代替这条 Ledger 事实。若 Tool 外部副作用状态不确定，停止请求、Tool terminal event 和 Run termination 必须保留 `outcome_unknown`，禁止自动重试或启动依赖它的 queued Run。

`run.completed` 只表示执行正常结束；只有 `artifact.published` 表示存在可作为正常答案展示的 Artifact。LLM 失败、用户停止或单个 Run 正常完成都不会自动关闭 Thread/Session，用户仍可继续输入或重试。Session/Thread 只有显式 `session.close`/`thread.close` 才写关闭事件及 `normal_close`、`user_requested_close`、`retention_expired` 或 `administrative_close` 原因；关闭不改写其历史。Voice Session 同样独立记录 `user_requested_stop`、`permission_lost`、`device_lost`、`adapter_disconnected`、`provider_failure` 或 `runtime_shutdown`，不能用 Voice 停止原因代替 Run termination。

#### 9.2.1 流式文字的 transient 与 durable 双路径

provider token/chunk 先通过有界 transient channel 驱动低延迟 UI；它不能进入 Model Context、来源覆盖或最终 Message。Runtime 内唯一 stream assembler 按版本化的 `max_delta_bytes` 或 `max_delta_latency` 边界合并 Unicode-safe chunk，再写 durable `message.delta` 事件和加密 payload ref。边界值属于 Runtime protocol resource，测试固定其最大值；provider 和客户端不能自行改变 durable 分块语义。

- `message.started` 固定 message/model call、snapshot hash、stream generation 和预期内容类型；
- 每个 durable `message.delta` 带 generation、delta index、payload hash、累计 Unicode range 和前一 delta hash；
- `message.ended` 带完整 assembled payload ref/hash、delta count、Unicode length 和结束原因，只有它能形成 complete Message revision；
- reducer 必须验证 durable delta 无 gap/overlap、hash 和 Unicode range 连续，再允许 message end；
- 进程在 end 前失败时，恢复扫描追加 `message.aborted`，保留可查看但醒目标记为未完成的 provisional 内容；它不能成为 deliverable、Context summary 或正常答案；
- transient token 丢失只影响动画流畅度。durable delta 或 final payload 缺失、hash 不符时 Message 不完整并硬失败，不能用客户端缓存补造 end。

#### 9.2.2 安全且有限的重试

`ResolvedRetryPolicy` 分别固定 Model 与 Tool 的 `max_attempts`、backoff schedule 和 eligible error codes；`ResolvedRunBudgets` 固定 token、cost、elapsed deadline 和下一次 Model attempt 的保守预留。一个逻辑 ModelCall/ToolCall 使用稳定 call ID，每次尝试使用新的 `attempt_id`；started、terminal、usage、provider operation ID 和 error/cause 分别持久化。所有尝试都计入 Run 的时间、费用、token 和 Tool 次数预算。

Phase 1 当前实现对首次 Model call、恢复 continuation 和 Tool 完成后的 Model call 使用同一套有限重试路径。每次重试复用完全相同的 `ModelRequest`、call ref、snapshot hash、输入和 request hash，只更换 attempt ID；任一 durable stream delta 已被采用后禁止自动重试。失败、成功和 Runtime 恢复中止分别写入 `model.attempt.failed`、`completed` 或 `aborted`，逻辑 Model call 与 Run 必须在活动 attempt 闭合后才能终止。

`ModelDirective::ToolCalls` 保存 provider 返回的稳定调用顺序，每项包含非空且本轮唯一的 `provider_call_id`、Tool 名称和结构化参数。Runtime 为每项生成独立逻辑 call ref，并在任何 dispatch 前解析整批 Tool 和参数 schema；任一项无效时整批保持未执行。当前实现按固定顺序执行已获准调用，避免并发修改共享状态；每项拥有独立 `tool.call.started -> attempt* -> call terminal`、结果 payload 和 Observation lineage。`tool.call.started` 同时保存来源 Model call 和独立加密的参数 payload ref；Canonical Ledger 在同一事务内检查来源引用已在同一 scope、Run 和 Turn 完成，payload 已声明、用途为 Tool intent、媒体类型和内容 hash 一致。旧事件缺少新增字段时仍可重放，新提交不能继续使用旧格式。

一次或多次 Tool 调用全部成功后，下一次 `ModelRequest.tool_rounds` 携带本 Run 已采用的有序完整历史；每轮单独保存来源 Model call，并逐项携带逻辑 call ref、provider call ID、Tool 名称、原参数、结果和内容 hash。OpenAI-compatible adapter 按轮依次还原 assistant tool calls 和带对应 `tool_call_id` 的 Tool result message，不能把多轮压成一个伪造的 assistant 响应，也不能靠数组位置或 Tool 名称猜测关联。当前轮的多个 Observation 先汇成有真实父边的输入节点；下一轮 Tool intent 从该节点派生，因此最终生成可沿 lineage 递归覆盖所有已采用轮次。模型再次请求 Tool 时继续同一个 Run，直到正式回答、明确失败、等待用户、预算门禁或停止生效。

PendingInteraction 在任意 Tool 轮都形成 save point。Runtime 重启后从 `ModelCallCompleted -> ToolCallStarted -> ToolCallCompleted` 的已提交事件重建轮次，逐项解密并校验参数/结果 hash，再从待确认 Tool intent 的真实 lineage 父边恢复当前输入节点；缺字段、无法解密、hash 不符或轮次关联不完整会显式失败，不能重新选择上下文。若同一批次后项执行失败或停止，Run termination 必须汇总并引用此前已完成、当前和已持久化待执行的全部相关调用及副作用状态；已持久化但尚未 dispatch 的后续调用以明确 `not_dispatched` 终态闭合，不能让已终止 Run 留下悬空 ToolCall，也不能用后项状态覆盖前项或前一轮已经发生的影响。`RUN-007` 的 max turns、Tool calls 和分级预算提醒仍是后续切片，不能仅凭多轮循环已可运行就标记完成。

`ModelUsage` 将 token 计数和 cost 分别表示为已知值或未知。OpenAI-compatible provider 返回 token usage 时记录准确 token，但没有价格结算信息时 cost 保持未知；在 usage 返回前中断则两者都未知，禁止写成零。有限 token/cost 预算只有在已用量与下一 attempt 预留都可证明不超限时才允许重试；任一受约束维度未知、溢出或超限都在 dispatch 前按 typed budget termination 失败关闭。

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffectClass {
    ReadOnly,
    LocalMutation,
    IdempotentExternalMutation,
    NonIdempotentExternalMutation,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolOutcomeQuerySupport {
    Unsupported,
    OperationStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutcomeQueryRequest {
    pub query_call_ref: CallRef,
    pub original_call_ref: CallRef,
    pub run_id: RunId,
    pub snapshot_hash: Sha256Digest,
    pub tool_name: String,
    pub operation_ref: ExternalOperationRef,
    pub timeout_millis: u64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalEffectState {
    NotApplicable,
    NotDispatched,
    KnownNotApplied,
    Applied,
    OutcomeUnknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSideEffectStatus {
    pub state: ExternalEffectState,
    pub operation_ref: Option<ExternalOperationRef>,
    pub idempotency_key_hash: Option<Sha256Digest>,
    pub receipt_ref: Option<PayloadRef>,
    pub reason_code: Option<String>,
    pub checked_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolAttemptRecord {
    pub tool_call_id: ToolCallId,
    pub tool_call_revision: u64,
    pub attempt_id: ToolAttemptId,
    pub run_snapshot_hash: Sha256Digest,
    pub resolved_effect_class: ToolEffectClass,
    pub argument_hash: Sha256Digest,
    pub side_effect_status: ExternalSideEffectStatus,
    pub started_event_id: EventId,
    pub terminal_event_id: EventId,
}
```

`ToolEffectClass` 由 Tool manifest、参数和 Runtime policy 在 dispatch 前共同解析并写入 call revision，Tool 或模型不能自行把写操作声明为只读。稳定 idempotency key 从逻辑 ToolCall ID、call revision、operation scope 和 Run Snapshot 派生，同一逻辑操作的安全 retry 复用该 key；改变参数或范围必须创建新 call revision 和新 key。每个 attempt 仍使用不同 attempt ID。外部 mutation 的 `ExternalOperationRef` 必须与 `ToolCallStarted` 一起先提交，再作为同一个值传给 Tool；进程退出后不得重新生成一个 operation ID 冒充原操作。

Tool manifest 通过 `ToolOutcomeQuerySupport` 明确声明是否支持只读 operation-status 查询。只有 external mutation 可以声明 `OperationStatus`；`Unsupported` 是可查询的能力事实，不是 provider failure，更不能解释成 `known_not_applied`。Runtime 只把原 Tool 名称、原 call、已提交的 `operation_ref`、原 snapshot hash 和固定 timeout 传给 `query_outcome`，不允许查询时换 Tool、改 operation ID 或重放原 mutation。

Tool terminal failure event 必须保留 Tool 返回的稳定错误码、映射后的公共 `ErrorCode`、安全摘要和真实副作用状态；原始 stderr、响应正文或 credential 只能进入受权限与 retention 约束的诊断 payload，不能写入普通 Ledger 字段。

副作用状态按真实边界推进：只读操作为 `not_applicable`；尚未交给外部边界前为 `not_dispatched`；只有 provider 的可验证 receipt/status query 才能确认 `known_not_applied` 或 `applied`。请求已经 dispatch 后发生 timeout、断线、进程崩溃或响应无法验证时必须写 `outcome_unknown`。后续查询或带来源的人工结果通过新事件解决不确定状态，不能原地改写旧 attempt。Run 级状态按所有 attempt 合并，任一未解决的 `outcome_unknown` 优先级最高并保留相关 call refs。

自动重试只在以下条件全部满足时允许：

- error code 明确列入 snapshot policy，且没有 schema、permission、provenance、cancellation 或预算错误；
- 下一 attempt 不超过次数、deadline 或任何预算；
- Model 调用尚未产生被采用的 Tool intent/外部副作用；Tool 声明并通过审查为只读/幂等，或 provider 接受稳定 operation idempotency key；
- Runtime 能证明上一 attempt 未被外部系统接受，或能用 provider operation ID 查询到可安全重试状态。

状态改变型外部动作在 dispatch 后连接中断、provider 不支持幂等或实际结果无法查询时直接进入 `outcome_unknown`。不得自动 retry、换 provider/model、改参数、创建新 ToolCall revision 或用新 call ID 绕过阻塞。达到 retry 上限后当前 call/Run 按 typed policy 停止并等待用户创建新 Run 或放弃，不能无限后台重试。

当前 Runtime 已实现 Tool 的有限重试合同。`RunSnapshot` 固定 `ResolvedRetryPolicy`，默认只允许一次尝试；策略显式列出最大尝试次数、可重试稳定错误码和每次等待时间。一个逻辑 Tool call 只写一次 `tool.call.started`，每次实际 dispatch 分别写带独立 `ToolAttemptId` 的 `tool.attempt.started -> completed | failed | aborted`。重试复用原 call ref、snapshot hash、参数 hash、operation ref 和 idempotency key；任一字段变化都不是 retry。只有 Tool 返回 `retryable`、错误码在 snapshot 白名单内、次数未超限并且上一尝试为 `not_applicable | not_dispatched | known_not_applied` 时才可能继续；`outcome_unknown` 和 `applied` 一律不重试。恢复扫描会先关闭活动 attempt，再关闭逻辑 call 和 Run；两次 attempt 之间崩溃时保留上一终态，不把未 dispatch 的等待期猜成外部结果未知。模型调用的有限 retry、deadline 和 token/cost budget 联合裁决仍留在 Phase 1，不能借用 Tool policy 自动重试模型。

#### 9.2.3 恢复、继续与增加预算

`run.resume` 只恢复仍处于持久 `paused_waiting_*` 的同一 Run，例如进程重启前已经完整提交的 PendingInteraction；它验证相同 snapshot、checkpoint、interaction consumption 和无外部结果不确定后继续，不创建第二次 call。

以下情况原 Run 必须先写唯一 `RunTermination`，后续工作创建新 Run：

- active execution 时 Runtime/helper 崩溃；
- 用户停止后希望继续；
- budget/deadline 已耗尽或用户希望增加预算；
- 用户选择使用原设置重试或当前设置重新运行；
- 需要更换 Model/Tool/Expert、版本、权限或其他 snapshot 内容。

新 Run 使用 `ContinuationRef` 记录 `reason`、predecessor run、采用的 checkpoint、Message/Artifact/Source refs 和创建者；新的 `RunSnapshot` 重新校验版本、权限、Evidence、Context lineage 和商业授权。checkpoint 只是新 Run 的输入引用，不会把 terminated Run 改回 running。只有原 Run 结束前的 checkpoint 完整、输入 hash 可验证且 `external_side_effect_status` 明确为 none/known 时，UI 才提供 recovery continuation；`outcome_unknown` 不得继承为可执行 checkpoint。新预算只存在于新 snapshot，旧 termination 和 usage 永远不改写。

恢复状态全部来自 Canonical Event Ledger、可校验 checkpoint 和确定性 projection，不建立独立 recovery database、恢复日志真相或客户端 shadow state。Events 负责 replay 事实并发现未闭合对象；Session 负责验证 checkpoint、Thread 水位与 continuation eligibility；Runtime 负责给中断的旧 Run 生成恰好一个符合已知事实的 `RunTermination`，以及在用户明确继续后创建新 Run。无法证明 Tool 或其他外部副作用成功、失败或未发生时，终态必须保留 `outcome_unknown`；恢复代码不得根据超时、进程退出或缺少 receipt 猜测结果。

恢复 owner 对每个未闭合 Run 在一个 transaction 中先写活动 Model/Tool attempt 和逻辑 call 的 aborted terminal event，再写 `run.recovery_aborted` 和唯一的 `RuntimeFailure/Aborted` termination。`run.recovery_aborted` 固定稳定 reason code 与 interrupted call refs；写 Tool 已 dispatch 但没有可信 receipt 时，Tool attempt、Tool call 和 Run termination 都记录 `outcome_unknown`。恢复完成后到达的旧 worker result 必须在 owner 接纳前发现 Run 已 terminal 并丢弃，不能追加 call success、Observation、第二次模型请求、Artifact 或另一个 termination。

Phase 0 已实现用户确认的 recovery continuation：`ContinueRunCommand` 只接受已由恢复扫描终止、与命令处于同一 Thread、且不存在未处理 `outcome_unknown` 的 predecessor。Runtime 从受保护 payload store 重新读取并校验原始 User Message 的正文 hash、Unicode 长度和 CapturedSource lineage，创建新的 Run/Turn/ModelCall、新的 `RunSnapshotResolved` 和 `RunStarted`，并在 snapshot 内保存 `RuntimeRecovery`、predecessor 和采用的 Message；旧 Run 不追加第二个 start 或 termination。普通 durable delta 只是可查看的中断草稿，不自动成为继续位置。provider 必须在原 stream 中提交稳定 `ProviderCheckpointRef`、累计内容 hash 和 Unicode code point 长度；Runtime 刷新并复核所有 delta、hash chain、range、provider request、Message lifecycle 与 ModelGeneration lineage 后才写 `model.recovery_checkpoint.verified`。用户继续时，新 Snapshot 固定该 checkpoint，精确重建的文字作为独立 Assistant 输入；任何 payload、hash、长度、call 或 lineage 不一致都会在 provider request 前硬失败。没有已验证 checkpoint 时仍诚实地从原始输入重新执行。公共 projection v5 直接暴露 snapshot/hash/continuation、PendingInteraction 和明确 Artifact status，跨 Run 的 outcome lineage 从全 Ledger 节点解析，客户端不能自行拼接 predecessor 关系。

Phase 0 已实现 Ledger 本地状态查询、人工 Source 补录和放弃处理：`external_outcomes` 从原 Tool terminal 与后续事件确定性返回 `Unresolved | Abandoned | Resolved`；`tool.outcome.abandon` 记录用户动作和稳定原因，但旧 Tool/Run 的 `outcome_unknown` 事实不被改写；`tool.outcome.resolve` 只接受 `Applied | KnownNotApplied`、同一 Session、非空 Source 正文及匹配 hash，把正文以 `PayloadPurpose::Source` 加密保存，并在同一领域 transaction 提交 `SourceCaptured`、CapturedSource lineage root 和 resolution event。读取 projection 时重新核对 Source revision、payload purpose/hash、lineage root、query lifecycle 和 operation ID；未知或不一致的引用是硬错误。命令幂等，错误 hash、跨 Session、错误 Thread/call、非未知 Run 或重复处理在写事件前失败；成功路径有独立诊断并关联 committed event IDs。

同一切片现在也实现了原 Tool/provider 的 operation-status 查询和 `Applied` 结果接纳。外部 mutation 在 dispatch 前生成并持久化 `operation_ref`；只有原 Tool 声明 `OperationStatus` 时，`tool.outcome.query` 才创建独立 query call，提交 `ExternalOutcomeQueryStarted` 后执行带固定 timeout 的只读查询，并以 `Completed | Failed | Aborted` 恰好闭合。查询超时会触发 cancellation 并保留 unresolved；Runtime 重启会从 Ledger 找出未闭合查询写入 `Aborted`，迟到 worker 不能再追加结果。`Applied | KnownNotApplied` 查询响应先以 `PayloadPurpose::Source` 加密封存并建立 CapturedSource lineage，再提交 resolution；`Pending` 只保存查询 Source，仍保持 unresolved。

`KnownNotApplied` 证明旧动作未发生后允许从原输入继续。`Applied` continuation 不重放旧 mutation：新 Snapshot 固定 adopted call 和 exact Source revision，Model Context 把外部结果作为独立 Tool 输入，新的 `InputContribution` 同时连接原 UserInput、已执行结果和已验证 checkpoint，后续输出保留完整 lineage。放弃状态仍要求创建与旧动作无自动重放关系的 fresh Run。`E2E-REC-002` 覆盖模型/Tool 边界崩溃、唯一终态、迟到结果拒绝、checkpoint 精确采用、未知外部结果阻塞、状态查询/补录/放弃和 continuation 幂等，并保留机器可读 Ledger、Trace、结构化诊断与 JUnit 证据。

### 9.3 HITL、暂停与恢复

权限判定只有 `allow`、`deny`、`ask` 三种显式结果。`deny` 立即产生 typed failure；`ask` 或声明为 external execution 的 Tool call 创建持久 `PendingInteraction`，提交 checkpoint 后 Run 才进入等待状态：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInteraction {
    pub interaction_id: InteractionId,
    pub thread_id: ThreadId,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub checkpoint_ref: CheckpointRef,
    pub checkpoint_sequence: u64,
    pub kind: InteractionKind,
    pub tool_call_refs: Vec<CallRef>,
    pub permission_scopes: Vec<ToolPermissionScope>,
    pub requested_from: ActorRef,
    pub expires_at: Option<Timestamp>,
    pub request_hash: Sha256Digest,
}
```

每个 `ToolPermissionScope` 保存 Tool 名称、影响类型、参数 hash 和有序的精确目标。每个目标明确写出种类（Tool、文件、网络、Thread Context 或 Sandbox）、动作（调用、读、写、连接或执行）、目标值、用途和风险；Runtime 自动加入当前 Tool 的调用目标，Tool manifest 只能额外声明允许的资源种类与动作。声明的目标来源只能是固定值或参数 JSON Pointer；参数 schema 通过后，字符串解析为一个目标，非空字符串数组按原顺序解析为多个目标。空值、非文本、控制字符、找不到的 Pointer、重复声明或重复解析结果都在 policy 求值和 dispatch 前失败。

当前 Phase 1 已通过 `E2E-HITL-001/002/003/004` 激活单项和同风险多 ToolCall 权限确认链。默认 Runtime policy 只直接允许没有额外资源目标的 `ReadOnly` Tool；只读 Tool 一旦要求文件、网络、Thread Context 或 Sandbox 目标也返回 `ask`，所有状态改变型 Tool 同样返回 `ask`。policy 直接返回 `deny` 时立即终止，既不创建 interaction，也不开始 Tool attempt。`ask` 把包含每项 provider call ID、逻辑 call ref、Tool 名称和原始参数的批次以 `PayloadPurpose::ToolIntent` 加密封存，并把每项已解析的有序目标纳入 PendingInteraction 和 request hash；随后在一个 Ledger transaction 中提交 ModelCall 完成、每项意图 lineage、Run 等待状态、每个 ToolCall 与一个 `interaction.requested`，其中 request event 的真实 scope sequence 就是 checkpoint sequence。公共 projection 从 Ledger 确定性给出 interaction 的 pending/responded/cancelled/expired 状态。批准时先核对整批 payload hash、逐项参数 hash、注册 schema、effect class、provider/call 关联和全部精确目标，任一项失效都会在首次 dispatch 前结束整批；批准只产生一次 `interaction.responded`，随后每项仍有独立 attempt 和终态。

批准时 Runtime 重新读取并校验参数 purpose/hash、request hash、responder、Session/Thread、checkpoint、Run 等待状态和当前 Tool schema，再从原参数重新解析 permission scopes 并逐项比较；kind、access、value、purpose、risk 或顺序任一变化都会消费这次 allow 并以 `PermissionScopeChanged` 明确失败，不能开始 Tool attempt，也不能把旧批准留成可重复尝试的 pending 请求。`interaction.responded(allow)` 与首次 `tool.attempt.started` 原子提交，然后恢复同一个 Run。相同响应命令按 command idempotency 返回同一结果，另一条响应不能再次消费 interaction 或重复 dispatch。拒绝、取消、Runtime 过期和等待期间停止分别写准确的 interaction、Tool 与 Run 终态；Runtime policy 求值失败也会 fail closed 并闭合 Run/诊断。恢复扫描保留仍有合法 pending interaction 的 waiting Run，不把它误终止为重启中断。

TUI 把 `InteractionPending` 作为可操作结果而不是普通 Runtime 错误。它逐项显示 Tool 名称、影响类型、参数内容 hash，以及每个精确目标的种类、动作、值、用途和风险；它不从参数自行猜测权限。等待期间 Composer 锁定并提供 allow、deny、cancel 键盘动作；响应失败时保留同一待处理请求和可见错误。启动时 TUI 从公共 Runtime 查询当前 Thread 的已提交请求并恢复界面，不伪造一条历史用户消息；读取失败或同一 Thread 出现多个待处理请求时直接失败，不能打开一个无法继续的空界面。客户端只提交带原 interaction ID、request hash 和本地用户身份的响应命令，是否可继续仍由 Runtime 校验和提交。

这一切片支持精确目标的声明、解析、持久确认、TUI 展示和批准前重校验，也支持同一 Model 响应内、effect class 相同且全部需要询问的批量确认。它还没有把这些目标交给真实 filesystem/network/context broker 或 SandboxProvider 做物理强制执行，因此 `HITL-002` 仍未完整；也不支持在批次中取消选择单项、混合不同风险或不同权限决定、编辑参数并创建新 revision、Session/Workspace 授权时长和范围、external execution 结果录入、真实 wall-clock TTL scheduler。当前 `expire_interaction` 是 Runtime 的显式确定性过期动作，Desktop 确认 sheet 仍属于 Phase 2。因此不能把当前切片表述为完整 HITL 产品体验已完成。

- `interaction.respond` 必须携带 interaction ID、request hash、逐个 call 的决策/结果和 responder identity；未知、过期、重复或越权响应失败；
- 批准只对原始参数 hash 有效。用户编辑参数时创建新的 ToolCall revision，并重新执行 schema、policy、Sandbox 和 provenance 检查；
- external result 必须符合 Tool output schema，记录执行 actor、content hash 和 Evidence/Source capture；它不能仅凭客户端声称成为可信结果；
- 外部副作用可能已经发生但 Runtime 无法证明成功或失败时，ToolCall 进入显式 `outcome_unknown` 状态并阻止自动重试；只有查询 provider operation、用户确认或校验后的外部结果才能继续，不能把“未收到响应”解释为“没有执行”；
- `run.resume` 只能从已提交 checkpoint 和完整事件序列恢复，同一 interaction 的消费是 exactly-once；进程重启不丢失等待状态；
- 用户取消等待时写 `interaction.cancelled` 与 `tool.aborted`，Run 进入 `cancelled` 或由 output contract 明确允许的部分结果路径；不得合成成功 ToolResult；
- 等待提示和暂停前流式文本仍是 provisional，不得占据 published deliverable 位置。

## 10. Provenance 核心

### 10.1 Source 与 Evidence

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextRange {
    pub start_code_point: u64,
    pub end_code_point: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    UserInput,
    UserAudio,
    SystemInstruction,
    Skill,
    ToolObservation,
    Document,
    Web,
    Database,
    Api,
    ModelGeneration,
    SpeechRecognition,
    SpeechSynthesis,
    Computation,
    HumanEdit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceRecord {
    pub source_id: SourceId,
    pub revision_id: SourceRevisionId,
    pub previous_revision_id: Option<SourceRevisionId>,
    pub kind: SourceKind,
    pub title_ref: PayloadRef,
    pub locator_ref: Option<PayloadRef>,
    pub content_ref: PayloadRef,
    pub captured_at: Timestamp,
    pub content_hash: Sha256Digest,
    pub content_code_point_length: Option<u64>,
    pub artifact_ref: Option<ArtifactRef>,
    pub access_policy_ref: PolicyRef,
    pub metadata_ref: Option<PayloadRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputContributionKind {
    Typed,
    Pasted,
    VoiceTranscript,
    MessageQuote,
    SourceReference,
    ArtifactReference,
    FileReference,
    HumanEdit,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "ref", rename_all = "snake_case")]
pub enum InputOriginRef {
    Source(SourceRevisionRef),
    MessageRevision(MessageRevisionId),
    Artifact(ArtifactRef),
    FileSnapshot(ArtifactRef),
    Transcript(TranscriptRevisionId),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputContribution {
    pub contribution_id: InputContributionId,
    pub message_id: MessageId,
    pub output_range: TextRange,
    pub kind: InputContributionKind,
    pub action_id: UserActionId,
    pub origin_ref: InputOriginRef,
    pub source_selector: Option<EvidenceSelector>,
    pub contribution_content_hash: Sha256Digest,
    pub message_content_hash: Sha256Digest,
    pub message_content_code_point_length: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserActionKind {
    Typed,
    Pasted,
    VoiceAccepted,
    FileSelected,
    ReferenceAdded,
    ReferenceRemoved,
    InputEdited,
    MessageCorrected,
    SendConfirmed,
    StopRequested,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserActionRecord {
    pub action_id: UserActionId,
    pub actor: ActorRef,
    pub client_instance_id: ClientInstanceId,
    pub kind: UserActionKind,
    pub target_refs: Vec<InputOriginRef>,
    pub before_revision: Option<RevisionId>,
    pub after_revision: Option<RevisionId>,
    pub content_hash: Option<Sha256Digest>,
    pub occurred_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceFragment {
    pub evidence_id: EvidenceId,
    pub source_id: SourceId,
    pub source_revision_id: SourceRevisionId,
    pub selector: EvidenceSelector,
    pub quote_ref: Option<PayloadRef>,
    pub fragment_hash: Sha256Digest,
}
```

`title_ref`、`locator_ref`、`content_ref`、`metadata_ref` 和 `quote_ref` 都由 owner Session 的密钥保护。Ledger 只保存这些引用、内容 hash、类型、时间、selector 和访问策略，不保存可直接读出的标题、文件路径、网址、正文、引文或任意扩展字段。Source Preview 在再次鉴权后临时解密；Session 永久删除后只剩不可读的 tombstone 和最少审计关系。

文件读取器、网页/API fetcher、UserInput 收集器和 Tool result adapter 只返回原始 bytes、采集 metadata、原目标引用与 typed failure；它们不能写 `source.captured`、分配可信 revision 或把路径/URL/Tool 成功结果当成已经封存的来源。Source Capture 是 Provenance 的唯一可信边界：先复制原始内容，在复制期间验证稳定性，计算内容 hash 与文字 code-point 长度，把正文加密写入不可变 payload，再创建绑定 capture time、访问策略、前一 revision 和 adapter trace 的 Source revision proposal。复制、hash、封存、权限或原子提交任一步失败都不产生 Source 事实。

`source_id` 表示用户理解中的同一材料，`revision_id` 表示一次不可修改的捕获。每个 revision 固定加密内容、精确字节 hash、捕获时间和访问策略；文字内容还必须在捕获时计算并固定 Unicode code-point 总数，非文字内容将该字段记为 `None`。文件路径、网址和标题只是受保护说明，不是内容身份。原文件、网页或 API 响应发生变化时必须创建带 `previous_revision_id` 的新 revision，旧 Evidence、Message 和 Artifact 继续指向旧 revision。Source Preview 默认打开当时捕获的内容；“查看当前文件/网页”是另一个明确操作，若被任务采用则先创建新 Source revision，不能把实时内容替换进旧引用。

网页和外部 API 必须保留捕获快照及内容 hash，不能只保存可能变化的 URL。本地文件同样按采用时字节生成不可变快照；读取失败、捕获后再变更或 hash 不符时拒绝采用，不能只凭路径继续。

`TextRange` 统一使用半开区间 `[start_code_point, end_code_point)`，计数单位是已保存原文中的 Unicode scalar value，文档和协议简称 code point。正文按实际 UTF-8 字节保存并计算 hash，不为来源映射执行 NFC/NFD 或其他 Unicode 规范化。合法范围满足 `0 <= start < end <= content_code_point_length`；范围记录必须与 exact content hash 和总 code point 长度一起验证。Rust、SwiftUI/TextKit、TUI 和导出器只在边界转换 UTF-8 byte offset、UTF-16 `NSRange` 或终端位置，不能把本地索引直接写入公共协议。

`SourceKind::UserInput` 表示内容 origin，`InputContributionKind` 表示该内容如何进入本次消息，两者不能合并。一次用户消息可以由手动输入、粘贴、语音转写和多个外部范围引用混合组成；每个最终文本范围及每个结构化附件都必须映射到一个 contribution。引用内容必须保存不可变 Source/Artifact/File snapshot ref、精确 selector、采用时 hash 和产生它的 `action_id`，不能只保存文件路径、当前消息文本或 UI 展示标签。粘贴内容创建独立 UserInput Source，记录 `Pasted` 采集方式，但不得读取或保存剪贴板来源应用等平台隐私信息。手动键入记录为 `Typed`，不由“没有来源信息”反推。

发送由 Runtime 作为单一事务提交：`user.action.recorded(send)`、所有 `source.captured`/引用解析结果、`InputContribution`、完整用户 Message、Turn 关联及其 hash 必须一起成功或一起失败。range 越界、目标 revision 已变化、hash 不符、引用无权限、贡献范围缺口或重叠规则冲突都会拒绝发送；不得静默改记为 `Typed`、复制一份无来源文本或丢弃行为记录。编辑、移除引用和 HumanEdit 创建新 revision 并保留到前一 revision、原 contribution 与 action 的边，不原地覆盖历史。

### 10.2 Trace DAG

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceEvent {
    pub trace_event_id: TraceEventId,
    pub ledger_event_id: EventId,
    pub run_id: RunId,
    pub turn_id: Option<TurnId>,
    #[serde(rename = "type")]
    pub event_type: TraceEventType,
    pub actor: ResourceRef,
    pub input_refs: Vec<TraceRef>,
    pub output_refs: Vec<TraceRef>,
    pub parent_event_ids: Vec<TraceEventId>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    pub status: TraceEventStatus,
    pub error: Option<SerializedError>,
    pub node_hash: Sha256Digest,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceEventStatus { Started, Succeeded, Failed, Aborted }
```

三类记录严格分工：Canonical Event Ledger 是唯一权威历史，回答“系统确认发生了什么”；Trace DAG 是执行投影，回答“哪个 actor 在什么时间调用了哪个模型、工具或校验步骤，结果如何”；Data Lineage Graph 是内容投影，回答“这份数据的哪些范围实际采用了哪些上游数据”。Session Tree 另行回答“对话沿哪条分支发生”。Trace 不代替内容 lineage，lineage 不代替运行状态，二者都不能反向成为第二条可写事实源。

这些投影通过 `ledger_event_id`、`producer_trace_event_id`、`thread_id`、`run_id`、`turn_id`、`message_id`、`source_revision_id` 和 `artifact revision` 关联。Trace 的 `node_hash` 保护投影节点内容，但不建立第二条事件 hash chain；任一投影都必须能从 Ledger 和受保护 payload 重建。

#### 10.2.1 Canonical Data Lineage Graph

Trace Event 描述一次操作如何执行；Data Lineage Graph 描述一份数据由哪些上游数据内容派生。两者必须关联但不能合并：同一个 ModelCall、ToolCall 或 HumanEdit 可以产生多个可独立寻址的数据节点，一份数据也可以由多个上游节点共同产生。Lineage 不是日志文本、相似度搜索结果或 UI 临时连线，而是由 Runtime 校验后随领域事件原子提交的不可变事实。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineageNodeKind {
    CapturedSource,
    InputContribution,
    MessageRevision,
    TranscriptRevision,
    ModelGeneration,
    ToolObservation,
    ComputationResult,
    ContextRevision,
    IntermediateArtifact,
    DeliverableArtifact,
    HumanEdit,
    ResolvedResource,
    RuntimeFact,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineageNode {
    pub node_id: LineageNodeId,
    pub kind: LineageNodeKind,
    pub subject_ref: TraceRef,
    pub content_hash: Sha256Digest,
    pub content_code_point_length: Option<u64>,
    pub schema_ref: Option<SchemaRef>,
    pub producer_trace_event_id: Option<TraceEventId>,
    pub created_by_event_id: EventId,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivationRelation {
    DerivedFrom,
    ExtractedFrom,
    TransformedFrom,
    SummarizedFrom,
    CombinedFrom,
    QuotedFrom,
    TranscribedFrom,
    EditedFrom,
    SynthesizedFrom,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum LineageSelector {
    Whole,
    Text(TextRange),
    Structured(StructuredPath),
    Media(MediaRegion),
    Temporal(TemporalRange),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LineageMapping {
    pub child_selector: LineageSelector,
    pub parent_selector: LineageSelector,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DerivationEdge {
    pub edge_id: DerivationEdgeId,
    pub child_node_id: LineageNodeId,
    pub parent_node_id: LineageNodeId,
    pub relation: DerivationRelation,
    pub mappings: Vec<LineageMapping>,
    pub producer_trace_event_id: TraceEventId,
    pub created_by_event_id: EventId,
}
```

`LineageSelector` 是统一的带类型定位器，可表达 `Whole`、`TextRange`、`StructuredPath`、`MediaRegion` 和 `TemporalRange`。`LineageMapping` 映射 child 内容范围到实际采用的 parent 内容范围；只知道整体依赖时必须显式使用 `Whole`，不能伪造更精确的 range。一个 child 可以有多个 parent，一个 parent 也可以影响多个 child，因此 canonical 结构是 DAG，不是单一 `parent_id` 树。

写入和闭包不变量如下：

- `LineageNode` 与 `DerivationEdge` 由创建相关 Message revision、Observation、Context revision 或 Artifact 的 Runtime command 在同一 Ledger transaction 中提交；客户端、Tool、模型和 DuckDB projection 都不能直接写 canonical lineage；
- Canonical Event Ledger 在插入 command receipt 或任何事件前，按事件批顺序把既有 lineage 与待提交 node/edge 合并校验。`created_by_event_id` 必须与承载该 node/edge 的 Event ID 完全一致；未知或未来 parent、self-edge、cycle、非法 root 或 creation-event mismatch 任一出现时，整个 command 原子失败，不留下部分事件或幂等回执；
- node 以稳定 ID 指向不可变 subject revision，并固定内容 hash。内容变化必须创建新 node/revision，禁止原地改写；
- edge 的 parent 必须已经提交，或在同一原子事件批中排在 child 之前；禁止 self-edge、未知/未授权 ref 和指向未来 commit position 的边。该因果顺序与显式 cycle validation 共同保证 DAG；
- 除允许的 root 外，每个 node 必须至少有一个 derivation parent。合法 root 只包括带不可变 hash 的原始捕获 Source、Run Snapshot 中锁定的版本化资源，以及由 Runtime 明确分类和记录的 primitive fact；ModelGeneration、ToolObservation、summary、Artifact、HumanEdit 和 ContextRevision 不能自行成为 root；
- HumanEdit 中新增的人工内容先创建新的 UserInput/CapturedSource root，再以 `EditedFrom` 连接新旧范围，不能用 HumanEdit 节点截断来源链；
- payload retention 可以清除受策略约束的正文，但必须保留 node/edge ID、subject type、hash、selector、producer event 和 tombstone metadata，使既有链不产生悬空边；
- 相似度、LLM 推断和启发式匹配只能提出待人工确认的候选，不能创建 `DerivationEdge` 或满足 publication coverage；
- Origin closure 与 Evidence coverage 分开计算。链路经过 ModelCall 并最终回到 UserInput、CapturedSource 或其他合法 root 只能证明来源完整，不能证明事实获得外部 Evidence。

#### 10.2.2 Lineage Query Contract

公共 SDK、TUI、Desktop 和导出器通过同一 Runtime 查询契约读取 lineage，不能直接读取 SQLite/DuckDB 文件：

```text
lineage.ancestors(node_id, as_of_commit_position, max_depth, page)
lineage.descendants(node_id, as_of_commit_position, max_depth, page)
lineage.paths(from_node_id, to_node_id, as_of_commit_position, limits)
lineage.explain(node_id, selector, as_of_commit_position, limits)
```

- `ancestors` 逐层返回直接 parent，直到合法 roots；`descendants` 用于 Source 影响分析；`paths` 返回两节点间的确定路径；`explain` 返回某一内容范围采用的 parent ranges、producer Trace 和 Evidence 状态；
- 每次查询固定 `as_of_commit_position`、projection version 和 state hash，结果顺序按 `depth -> node_id -> edge_id` 确定，保证客户端和重放一致；
- 所有外部查询都必须有 depth、row、byte 和 execution budget。达到上限时返回 `complete: false`、continuation token 与明确 truncation reason，不能把截断结果声明为完整来源；
- 图遍历必须检测 cycle。canonical 数据出现 cycle、未知 parent、hash mismatch 或 root closure 失败属于投影/存储损坏，查询硬失败并触发重建或诊断，不能跳过坏边；
- 权限检查作用于每个 Source/Artifact/Context node。调用方无权查看正文时返回稳定的 opaque/redacted node 和链路连续性，不泄露 locator、title、selector 或内容摘要，也不静默删除节点造成假路径；
- publication validator 使用 Runtime 内部 canonical snapshot 校验完整 closure，不依赖可能滞后的外部查询 projection，也不受 UI 分页或 redaction 影响。

#### 10.2.3 SQLite 与 DuckDB 查询分工

Phase 0 使用 SQLite 同时保存 Canonical Event Ledger 和可重建 lineage/coverage projection。单个回答、Artifact selection 和一次 Run 范围内的 `ancestors`/`explain` 是高选择性、低延迟查询，默认继续由带索引的 SQLite projection 承担。

DuckDB 是后续可选的本地分析 projection，不是第二事实源，也不是 Phase 0 依赖。只有真实 workload benchmark 证明 SQLite 无法满足已定义的查询 SLO，或产品激活跨大量 Run 的批量 lineage 审计时，才允许引入。候选职责限于：

- 跨 Run/Thread 的大范围祖先与后代分析；
- Source 到 Artifact 的反向影响面、lineage 深度和分支统计；
- Origin/Evidence coverage、断链和异常结构批量审计；
- Model/Tool/Expert 的成本、延迟、失败与来源质量联合分析；
- 面向审计包的 Parquet/CSV 批量导出。

DuckDB projection 由单一 projector 按 Ledger `commit_position` 消费已提交事实，在自己的 transaction 中提交数据和 `last_applied_commit_position`。禁止 Runtime 业务路径同时写 SQLite 与 DuckDB；两者不能组成分布式提交。projector crash 后从最后完整水位幂等 replay，checksum/schema/version 不匹配时删除并全量重建 projection。查询要求的水位高于 projection 时返回显式 `ANALYTICAL_PROJECTION_LAGGED` 或等待到 deadline，不能把旧结果标记为当前结果。

DuckDB 文件是可删除缓存，不属于公共 Session 格式、备份真相或迁移输入；客户端不得直接打开，同一文件只由所属 Runtime/projector 写。DuckDB、Rust client 和任何 extension 必须精确 pin、进入 SBOM 并经过 dependency/architecture review；Runtime 不在运行时自动下载 extension。引入前必须用相同 fixture 比较 SQLite 与 DuckDB 的结果集合、顺序、closure、redaction 和 `as_of_commit_position`，并保留 SQLite 重建路径。

### 10.3 Output Artifact

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactCandidate {
    pub candidate_id: ArtifactCandidateId,
    pub run_id: RunId,
    pub producer_event_id: TraceEventId,
    pub sandbox_lease_id: Option<SandboxLeaseId>,
    pub staged_path: Option<SandboxPath>,
    pub candidate_payload_ref: PayloadRef,
    pub intended_role: ArtifactRole,
    pub media_type: String,
    pub byte_length: u64,
    pub content_hash: Sha256Digest,
    pub imported_by_event_id: EventId,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactRole { Intermediate, Deliverable }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactStatus { Sealed, Validating, Validated, Published, Rejected, Superseded }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactAudience { Runtime, Team, User }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClaimType { Factual, Computed, Opinion, Instruction, Formatting }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportStatus { Supported, PartiallySupported, Unsupported, NotApplicable }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactualEvidenceRequirement {
    AllowUnsupportedWithDisclosure,
    RequireSupported,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedEvidencePolicy {
    pub factual_claims: FactualEvidenceRequirement,
    pub unsupported_marker_schema_ref: SchemaRef,
    pub policy_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PathSegment { Key(String), Index(u64) }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputArtifact {
    pub artifact_id: ArtifactId,
    pub revision_id: ArtifactRevisionId,
    pub previous_revision_id: Option<ArtifactRevisionId>,
    pub run_id: RunId,
    pub producer_event_id: TraceEventId,
    pub role: ArtifactRole,
    pub status: ArtifactStatus,
    pub audience: ArtifactAudience,
    pub media_type: String,
    pub blocks: Option<Vec<OutputBlock>>,
    pub blob_ref: Option<BlobRef>,
    pub derived_from_artifact_refs: Vec<ArtifactRef>,
    pub supersedes_revision_id: Option<ArtifactRevisionId>,
    pub created_at: Timestamp,
    pub content_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactLifecycleEvent {
    pub event_id: ArtifactLifecycleEventId,
    pub artifact_id: ArtifactId,
    pub revision_id: ArtifactRevisionId,
    pub from_status: Option<ArtifactStatus>,
    pub to_status: ArtifactStatus,
    pub actor: ActorRef,
    pub reason_code: String,
    pub trace_event_id: TraceEventId,
    pub created_at: Timestamp,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvenanceAnnotation {
    pub annotation_id: AnnotationId,
    pub target: OutputTarget,
    pub origin_refs: Vec<OriginRef>,
    pub evidence_refs: Vec<EvidenceId>,
    pub derivation_event_id: TraceEventId,
    pub claim_type: ClaimType,
    pub support: SupportStatus,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum OutputTarget {
    TextRange {
        block_id: BlockId,
        node_path: Vec<PathSegment>,
        range: TextRange,
        content_code_point_length: u64,
        content_hash: Sha256Digest,
    },
    Node {
        block_id: BlockId,
        node_path: Vec<PathSegment>,
        content_hash: Sha256Digest,
    },
    MediaRegion {
        block_id: BlockId,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        content_hash: Sha256Digest,
    },
    TemporalRange {
        block_id: BlockId,
        segment_id: AudioSegmentId,
        start_ms: u64,
        end_ms: u64,
        audio_hash: Sha256Digest,
        transcript_target: Box<OutputTarget>,
    },
}
```

Output schema 必须让每个有语义的可见 target 得到 `claim_type`；纯布局可标为 `formatting`。模型或 Expert 无法可靠区分时按 `factual` 处理，不能用 `opinion` 或漏标逃避 Evidence gate。`unsupported_marker_schema_ref` 指向 Runtime 拥有的统一持久标记格式，客户端可以按平台展示，但不能隐藏或改成普通 supported 样式。

Artifact 不用文件名、目录名、模型措辞或单一 `final` 布尔值表达状态。状态迁移由 `artifacts` 模块校验：

`status` 是追加写 `ArtifactLifecycleEvent` 的物化投影，不是可随意更新的字段。内容、role、audience、producer 和历史状态均不可原地修改。合法主路径是 `sealed -> validating -> validated`；只有 validated deliverable 可以继续到 `published`，只有 published revision 可以在替代 revision 发布后到 `superseded`。校验失败从 `validating` 进入 `rejected`，其他迁移均为硬错误。

当前 Phase 1 最小切片把一次已通过 provenance 校验的最终文本分别封存为 Message payload 和独立的 `PayloadPurpose::Artifact` 加密 payload；`artifact.sealed` 固定 Artifact ref、payload ref、媒体类型、字节数、内容 hash、role、audience、lineage node 和 producer Trace。Canonical Ledger 在同一写事务内确认 payload descriptor 已注册、purpose 确实是 `Artifact`，并核对 payload ref、媒体类型、字节数和内容 hash；未知引用、借用其他用途的 payload 或 metadata 不一致都会在写入事件与 command receipt 前整批拒绝。Ledger 随后用同一 Artifact 状态机原子校验整批事件，当前 revision 必须按 `sealed -> validating -> validated -> published` 推进，跳步、重复封存、改变 owner/metadata/hash、发布 intermediate 或非 user audience 都整批拒绝。读取 projection 复用同一状态机并把状态表示为 `ArtifactStatus`，不再使用 `validated/published` 布尔组合。Phase 0 缺少 payload metadata 和 `artifact.validating` 的既有事件仍可重放，但新事件不能借兼容路径跳过 validating。

这一切片尚未实现 Sandbox candidate import、稳定 artifact family/revision 双 ID、intermediate 采用与晋级、更正和 supersedes 工作流、Artifact 列表/预览、导出或 retention；这些能力仍由后续 `E2E-ART-001` 和相关场景激活，不能从当前最小门禁推断已经完成。

- candidate 仍在 staging，可变化且不能被其他 Run 引用；
- `sealed` 后内容不可变，任何修改生成新 revision；
- `validated intermediate` 可以作为后续模型调用、handoff 或 synthesis 的输入，但不能占据最终回答位置；
- `published` 只允许 `role: deliverable`、`audience: user` 且通过 output schema、权限、来源覆盖和 Evidence 校验的 revision；
- intermediate 到 deliverable 的“晋级”创建新的 deliverable revision，并通过 `derivedFromArtifactRefs` 指回中间产物，不原地翻转 role；
- ExpertTeam member 输出默认是 `intermediate + validated + team`，Team synthesis 输出才可以成为 `deliverable + published + user`；
- `rejected` 保留失败原因和候选 hash；`superseded` 仍可查询、不可覆盖或删除。

`artifact_id` 表示逻辑产物家族，`revision_id` 表示不可修改的具体版本，`previous_revision_id` 形成普通版本链。封存 candidate 才创建首个 Artifact revision；流式草稿、Sandbox staging 文件和普通工作区文件没有 Artifact 身份。晋级 intermediate、修改内容、更正 published revision 或改变 role/audience 都创建新 revision；发布更正额外设置 `supersedes_revision_id`。新 revision 独立完成 schema、权限、origin/evidence 和 publication 校验，旧 revision 的内容、状态、来源和可查看性不被覆盖。

已发布 deliverable 引用的 intermediate 必须保留。未被引用的 intermediate 按显式 retention policy 清理；清理只移除 payload，metadata、hash、producer event 和 rejection/expiration event 继续保留，以免 Trace 出现悬空边。

客户端使用字段而不是猜测内容来显示标记：

- provisional stream 显示运行中状态，不分配 Artifact 编号；
- TUI 将 intermediate 标为 `[I1] 工作产物 · validated`，deliverable 标为 `[D1] 最终交付 · published`，编号在当前 Run 内稳定；
- macOS 使用系统图标、文本和 VoiceOver label 同时表达“工作产物”或“最终交付”，旁边单独显示 lifecycle status 和 revision；颜色只作辅助；
- intermediate 默认收纳在 Run 的可展开“工作产物”区域，用户可以预览、追踪、固定或导出；它不能伪装成主回答；
- 只有 published deliverable 进入 Conversation 的主回答位置；rejected 使用系统错误语义，superseded 明示替代 revision 并保留查看入口。

文字范围使用前述半开 Unicode code point 规则，并携带 exact content hash 与总 code point 长度。各客户端负责本地 selection index 到 `OutputTarget` 的精确映射，不能从渲染后的字符串、规范化副本或像素位置猜来源。

### 10.4 发布校验

1. 每个可见文本范围、结构节点和可选媒体区域都有 origin；Origin coverage 在所有 Expert 中永远严格。
2. `factual` claim 的 Evidence 由不可变 `RunSnapshot.evidence_policy` 决定。普通模式允许 `unsupported` 或 `partially_supported`，但状态和缺口必须写入 Artifact annotation，并在正文标记、Inspector/TUI 和导出报告中醒目显示；证据型严格模式要求每条 factual claim 都是 `supported`，否则拒绝发布。
3. `computed` claim 指向计算事件及其输入 evidence。
4. `opinion`、`instruction`、`formatting` 可以是 `not_applicable`，但仍需 origin。
5. 所有 Source、Evidence、Event 存在、hash 匹配且调用者有权访问。
6. range 不越界、node path 存在、media region 有效。
7. Compaction、导出及 TUI/Desktop 切换保留完整 lineage。
8. Team synthesis 必须覆盖采用的 member Artifact、handoff 和 shared-memory refs；成员失败不能从最终 Trace 消失。
9. 读取 Thread Context 并影响输出时，Trace 必须指向被读取的确切 context revision；context value 本身不是外部 Evidence。
10. `published deliverable` 必须覆盖所有采用的 intermediate Artifact；Sandbox candidate 或未校验 intermediate 不能直接进入最终输出。
11. 每段播放给用户的 TTS 音频必须引用已验证 spoken text hash；可听时间范围通过 provider alignment 或保守 segment mapping 指回文字来源，alignment 缺失不能伪造词级时间。
12. SpeechRecognition/SpeechSynthesis/model call 是 origin，不自动成为外部 Evidence；spoken factual claim 继承文字 Brief 的 Evidence 要求。

不要用一个模糊置信度分数替代覆盖校验。

发布采用固定的两阶段边界。第一阶段只对不可变 sealed revision 编译 blocks、claims、annotations、lineage proposal 和 `ProvenanceReport`，不产生 published 状态。第二阶段在同一 canonical commit snapshot 重新验证 schema、权限、Source/Evidence revision、hash、Unicode range、origin closure、Evidence policy、采用的 intermediate 和 Artifact lifecycle；验证器不能依赖可能滞后的外部查询 projection。

验证成功后，单个 SQLite transaction 按确定顺序提交 canonical lineage node/edge、`provenance.validated`、`artifact.validated`、`artifact.published` 以及适用的 `run.completed`。验证失败则提交带稳定 reason code 和问题目标的 `provenance.rejected`、`artifact.rejected`，以及 output contract 要求的 Run failure/termination，绝不能同时出现 published。事务失败不发布事件、不返回成功，也不能把 sealed 内容降级成普通聊天答案。Unknown、unauthorized、future、hash mismatch 和非法 range 引用始终硬失败，不受普通 Expert 的 unsupported 许可影响。

Phase 0 已激活的最小失败合同使用公开 `provenance_rejected` 事件承载 `SerializedError`，随后提交唯一的 `RunTerminationKind::ProvenanceRejected`；由于校验发生在 Message payload 封存和 Artifact sealing 之前，失败路径不创建 Artifact lifecycle 事件。Phase 1 已为成功路径增加独立 Artifact payload 和显式 `artifact.validating`，但尚未引入独立 sealed candidate；因此 provenance 失败仍不得为尚未存在的 Artifact 伪造 rejection record。后续 candidate 已封存后校验失败，才按同一事务补充 `artifact.rejected`。默认 `PublicationValidator` 只读待提交 lineage batch 并执行严格 DAG、root closure 和 origin coverage 校验；测试可在这个显式边界注入 typed rejection，但 validator 无权直接写 Ledger。

### 10.5 Provenance Export Package

Provenance 组件先把选择对象、exact revisions、Ledger 水位、权限、脱敏与 payload inclusion 固定成不可变 export plan，再使用版本化 `.arcwise-provenance.zip` 包同时服务人工和机器审阅。客户端只提交对象选择和保存位置；它不能自行生成或修改 report、manifest、digest、引用闭包和 signature status。包生成后由同一公共合同提供可独立运行、默认不信任生成端的 verifier：

```text
report.md
manifest.json
manifest.sha256
payloads/<sha256>.<ext>       optional, only when authorized and selected
signature/manifest.ed25519   optional
signature/public-key.json    optional
```

- `report.md` 用易读形式列出 Artifact revision、事实主张、unsupported 标记、Source/Evidence 摘要、来源路径、受限/已删除项和验证说明；它不能包含 manifest 未声明的正文副本；
- `manifest.json` 使用版本化 public schema 和 RFC 8785 JSON Canonicalization Scheme，记录导出对象、exact Artifact/Source revisions、每个 `TextRange` 的 code-point 单位/半开边界/content hash/总长度、claims、Origin/Evidence、Trace/lineage refs、所有文件的相对路径/media type/字节数/SHA-256，以及未包含、已脱敏、无权访问或已删除内容的明确原因；
- `manifest.sha256` 是 canonical `manifest.json` 字节的 SHA-256。归档 entry 使用稳定相对路径和确定排序，禁止绝对路径、`..`、symlink 或重复路径；验证器逐文件重算 hash、长度和引用闭包，任一不符使整个验证失败；
- 默认导出不包含 Source 正文、raw audio 或诊断 payload，只有用户有权访问并在预览中明确选择时才进入 `payloads/`；credential、Session deletion key、license token 和 private chain-of-thought 永不导出；
- 首版允许 unsigned package，但 manifest 必须写 `signatureStatus: unsigned`。未签名包只能证明“当前文件与当前 manifest 自洽”；如果攻击者替换整份 manifest 和文件，它不能证明原始性或作者身份。UI/CLI 必须显示 manifest digest 供用户另行保存或比较，不得把 self-consistent 显示成 authenticated；
- 用户或组织配置 Ed25519 导出签名密钥后，可以对 manifest digest 签名并包含公钥说明。验证状态至少区分 `unsigned`、`invalid`、`valid_untrusted_key` 和 `valid_trusted_key`；包内自带公钥只能得到 `valid_untrusted_key`，只有调用方信任库中的 key ID/公钥匹配且未被标记吊销时才能显示 `valid_trusted_key`。签名只证明对应密钥签过该 manifest，不自动证明 Source 事实为真。
- Ed25519 私钥只存在于平台安全存储或经明确配置的外部签名器，Runtime 使用 opaque key reference 请求签名；私钥、恢复材料和解锁凭据不得进入 export package、SQLite、环境变量、日志或诊断包。

export plan 与 completed/failed receipt 必须记录 plan hash、目标 opaque ref、manifest digest、signature status 和验证器版本，但 Ledger 与日志不保存明文路径或导出正文。保存失败、范围或权限在执行前变化、report/manifest 不一致、closure 不全、digest/signature 校验失败都明确失败；不能留下一个被客户端当成成功包的半成品。独立 verifier 只按 public schema、canonical bytes、entry/hash/closure 与调用方 trust store 判断，不能因为包由本机 Arcwise 生成就跳过检查。

## 11. Session 与存储

### 11.1 Session

Session 是一棵对话分支的持久化聚合；Thread 是其中一条可继续运行的线性分支。每个 Thread 有稳定的 `thread_id`，消息、Turn、Run 和 Thread Context 都归属于它。Session Tree 是 Canonical Event Ledger 的持久投影，支持 Thread 分支与恢复。已发布 Artifact 不原地修改；更正创建新 revision。

从任意历史点创建分支时生成新的 `thread_id` 和 `parent_thread_id`。子 Thread 的 sequence 从 1 开始，其首个 `thread.forked` 事件引用父 `thread_id`、分叉 event ID/sequence 和继承 snapshot hash。新 Thread 继承分叉点可见的消息与 context snapshot，之后采用 copy-on-write 隔离；父 Thread 的后续 ctx 写入不能泄漏到子 Thread，子 Thread 写入也不能反向修改父 Thread。

Model Context compaction 不修改 Session/Event Ledger。其派生结果必须保存：

- summary 文本及范围级 annotations；
- 被压缩消息和 Trace Event 的可验证索引；
- 保留的 Evidence references；
- 生成 summary 的 model call、Skill、prompt 与 usage。

### 11.2 Thread Context (`ctx`)

每个 Thread 提供持久化 `ctx`，用于保存该对话范围内跨 Turn、Run、Expert 和应用重启仍需存在的结构化状态，例如用户在本 Thread 内确认的目标、约束、工作清单和领域对象引用。它不是临时 prompt scratchpad、ExpertTeam 单次运行的 shared memory、全局用户画像或 credential store。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ThreadContextValue {
    Inline(JsonValue),
    SecureReference { secure_ref: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadContextModelUse {
    Allowed,
    UserExcluded,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextEntry {
    pub session_id: SessionId,
    pub revision_ref: ThreadContextRevisionRef,
    pub previous_revision_ref: Option<ThreadContextRevisionRef>,
    pub schema_ref: SchemaRef,
    pub value_kind: ThreadContextValueKind,
    pub value_payload_ref: Option<PayloadRef>,
    pub value_hash: Sha256Digest,
    pub evidence_refs: Vec<SourceRevisionRef>,
    pub written_by: ActorRef,
    pub write_event_id: EventId,
    pub created_at: Timestamp,
    pub tombstone: bool,
    pub model_use: ThreadContextModelUse,
    pub proposal_id: Option<ThreadContextProposalId>,
    pub lineage_node_id: Option<LineageNodeId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextSnapshot {
    pub thread_id: ThreadId,
    pub snapshot_revision: u64,
    pub entries: Vec<ThreadContextEntry>,
    pub as_of_commit_position: Option<CommitPosition>,
    pub snapshot_hash: Sha256Digest,
}
```

四类数据保持独立，彼此只能通过不可变引用发生联系：

| 数据 | 用途 | 能否原地修改 | 恢复时的地位 |
| --- | --- | --- | --- |
| Thread Context | 当前 Thread 跨 Turn/Run 保留的结构化长期记忆 | 不能；写入新 revision | 从 Ledger 事件重建的持久领域状态 |
| Model Context | 某一次 Model Call 实际收到的有界材料快照 | 不能；每次调用创建新 snapshot | 精确重放和解释该次调用的输入记录 |
| Sandbox Workspace | 当前 Sandbox lease 中供 Tool 使用的临时可变文件 | 可以，但只在 lease 内 | 不是恢复依据；只能采用已封存的 Source/Artifact/checkpoint |
| Artifact Store | 已封存的中间产物和最终交付物 | 不能；修改、晋级和更正均创建新 revision | 按 Artifact lifecycle 恢复和校验 |

把 ctx 渲染进 Model Context 不会复制出新的长期记忆；把文件写进 Sandbox 不会创建 Source 或 Artifact；context summary 和 offloaded payload 也不会自动成为 Artifact。任何跨域采用都必须保存 exact revision/hash 和 lineage，并经过目标领域自己的校验事务。

约束如下：

- 逻辑 key 由 `namespace` 与 `key` 组成，显示为 `<owner namespace>/<name>`；Expert、Skill、Tool 和客户端只能写入 policy/manifest 授权的 namespace；
- `put`、`delete` 都生成追加写 `ThreadContextEvent`；删除写 tombstone，不抹除历史 revision。`previous_revision_ref` 必须指向实际基于的前一 revision，分支第一次改写继承项时指向父 Thread 的 revision；
- 写入必须携带 `expectedRevision: Option<u64>`：`None` 只允许创建不存在的 key，`Some(n)` 只允许基于当前 revision `n` 写入。冲突直接返回带当前 revision ref 的 typed conflict，不做 last-write-wins，也不自动重试覆盖；同一 Turn 的消息、ctx 写入和 Trace refs 在一个事务提交；
- Run 启动时固定不可变 `ThreadContextSnapshot`。运行中的 ctx 写入进入下一 snapshot，除非一次显式、被记录的 refresh；
- ctx 不自动注入所有模型 prompt。Runtime 按 Expert/Team 声明解析所需 key，记录 read event，并把实际使用的 entry revision 放入 model call `inputRefs`；
- 每次读取、写入、删除、分支继承和 snapshot refresh 都记录 `thread_id`、`run_id`/`turn_id`（如适用）、actor、key、revision 和 event ID；日志只记录引用与 hash，不泄露正文；
- ctx value 是派生输入或用户声明，不能仅因持久化就成为外部 Evidence。可核验事实必须携带合法 `evidenceRefs`，否则发布时按 `unsupported` 处理；
- ctx 写入先验证 schema、namespace 权限和敏感数据规则；密码、token、私钥及其他 secret 正文始终以 typed error 拒绝，用户批准也不能绕过。`SecureReference` 只保存平台安全存储产生的不透明 ID，不包含秘密内容，不能被 Context Builder 渲染给模型；只有获准 Tool 的 credential broker 可以在单次调用边界解析它；
- compaction 不删除 ctx 历史，导出必须包含当前 snapshot、事件链及其 Trace/Source references。

`ThreadContextSnapshot` 的 entries 按 namespace、key 和 revision 确定排序并计算 canonical hash。显式 refresh 不修改不可变 `RunSnapshot`；它在原有 permission ceiling 内创建新的 ctx snapshot 和 refresh record，后续 `ModelContextSnapshot` 引用新 snapshot。新增 namespace 权限、恢复被用户标为不可交给模型的条目或扩大能力仍需创建新 Run Snapshot。

ExpertTeam 的 shared memory 归属于一次 `team_run_id`，用于成员协作；Thread Context 归属于 `thread_id`，可跨多个 Team Run 持久存在。Team 只有在 manifest 明确声明 ctx namespace 读写权限时才能访问它，member 对 ctx 的读写仍逐条进入公共 Trace。

#### 11.2.1 记忆保存、抽取、索引和召回

EverOS 展示的“保存原始内容 -> 抽取记忆 -> 建立索引 -> 按任务召回 -> 展示来源 -> 后台反思”链路可作为产品流程参考，但 Arcwise 不采用 Markdown、SQLite 表或向量库作为可直接修改的正式记忆。Canonical Event Ledger 仍是唯一事实源，Search 只是可删除并重建的读取投影。

当前仓库已经实现这一合同的 Runtime 纵向基础链，但尚未把整个产品切片激活。公共合同和 Canonical Ledger 事件覆盖 Context revision、proposal、首次 namespace 授权、recall 和 Model Context snapshot；`arcwise-runtime` 已能追加写 put/delete、检查 expected revision、重放 snapshot、分支 copy-on-write、从已提交 Source 的 Unicode code-point range 创建候选、接受或拒绝候选、重建带密钥指纹索引、报告水位/完整状态、在召回返回前复核 revision/hash/权限/model-use、先提交 adopted/omitted 再装配模型输入，并由 Ledger validator 拒绝伪造或顺序非法的记忆事件。

当前索引是可从 Ledger 重建的进程内投影，还没有持久 projection checkpoint。Agent Loop 已为首轮、Tool 后续轮和恢复续跑的每次 Model Call 在 `ModelCallStarted` 前提交不可变 `ModelContextSnapshot`；`ModelRequest` 携带 snapshot ID/hash，provider dispatch 前从 Ledger 重新读取并核对 snapshot、Run/Turn/Call、Run Snapshot、逐项内容 hash 和完整 provider request hash，重试复用同一个请求。召回装配器也用同一算法把已采用 Context、基础输入和 Tool 历史固定成完整 provider request，并能从已提交 Context payload 重新打开和复核。

尚未完成的是由 Expert 合同驱动的自动 recall -> Agent Loop 接线，以及完整的通用 segment catalog、namespace 授权撤销、持久 projection checkpoint、完整 schema registry、TUI/Desktop 管理面、自动摘要/移存、Session 永久删除、credential broker 与跨 Runtime 实例的原子写入恢复。因此 `E2E-CTX-*`、`E2E-MCTX-*` 继续保持 planned，不能把当前基础链称为完整产品支持。Arcwise 只参考 EverOS 的流程，不兼容或集成其存储格式与 Runtime。

完整链路由现有 owner 分工完成，不增加第二套 Memory Runtime：

1. Message、UserInput、ToolResult、Source 和 Artifact owner 先保存原始内容、exact revision、hash 和可用范围；未提交内容不能被抽取为正式记忆来源；
2. 抽取 worker 只读取已提交且获权的内容，返回 typed `ThreadContextProposal`。proposal 包含目标 namespace/key、动作类型、建议 value ref/hash、expected revision、准确的原始 revision/range refs、抽取规则/模型版本、输入 hash 和安全分类结果；worker 无权写 Ledger 或 ctx projection；
3. Thread reducer 按 namespace ACL、首次类别授权、secret 检查、schema、expected revision 和 lineage 校验 proposal。成功时才在一个事务内提交 context revision、write event 和 lineage；拒绝、取消或崩溃不得留下半条正式记忆；
4. Search projector 只在 context commit 后索引当前分支的有效 revision，并保存 applied commit position、projection/tokenizer version 和 state hash。索引 lag、损坏、重建、清理和失败均显式报告；它可从 Ledger 与受保护 payload 重建，不能反向写 ctx；
5. Runtime 发起 recall 时固定 query hash、`as_of_commit_position`、principal、允许的 namespace、数量/时间预算、ranking policy 和 `Required | Optional` 要求。Search 返回 exact `ThreadContextRevisionRef` 候选，并在返回前重新核对当前 revision、权限、payload hash 与 `model_use`；旧 snippet 或旧向量不能绕过复核；
6. 命中只表示候选。Runtime 必须先提交 recall query/result 与逐条 adopted/omitted record，再由 Context Builder 把 adopted exact revisions 放入 `ModelContextSnapshot`。未采用的候选不能进入 provider request，也不能在 UI/Trace 中显示成“模型已读取”；
7. recall 为 `Required` 且索引不完整、复核失败或 lineage 缺失时，在 provider request 前提交 typed failure；`Optional` 可以省略，但必须记录候选 revision/hash 和稳定原因。空结果只有在 `complete: true` 时才表示确定没有命中；
8. 后台反思和去重 worker 同样只能创建 merge/replace/delete proposal。接受建议创建新 revision，拒绝不改变 ctx；任何 worker 都不能原地覆盖、静默删除或在没有当前授权时扩大记忆范围。

这条链的 lineage 必须从原始 revision/range 经过 extraction proposal、context revision、recall adoption 和 `ModelContextSegment` 连到受影响输出。Thread Context 是 origin，不自动成为外部 Evidence；原始事实没有外部证据时，召回后仍按 Expert 的 unsupported/strict evidence 合同处理。Session 永久删除计划同时覆盖 proposal payload、context 历史、Search token/fingerprint、snippet/cache 与相关派生摘要。

### 11.3 Model Context

`arcwise-runtime` 的 Context Builder 为每一次 model call 构建不可变 `ModelContextSnapshot`。它与 Thread Context 不同：前者是按 token 预算选择和渲染的临时输入，后者是持久领域数据。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextRequirement {
    RequiredExact,
    RequiredCompressible,
    Optional,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum ContextDisposition {
    IncludedExact,
    IncludedSummary { summary_payload_ref: PayloadRef },
    OmittedOptional { reason_code: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextSegment {
    pub segment_id: ContextSegmentId,
    pub kind: ContextSegmentKind,
    pub requirement: ContextRequirement,
    pub context_revision_ref: ThreadContextRevisionRef,
    pub input_hash: Sha256Digest,
    pub rendered_part_ref: Option<PayloadRef>,
    pub rendered_part_hash: Option<Sha256Digest>,
    pub estimated_tokens: u64,
    pub disposition: ContextDisposition,
    pub lineage_node_id: Option<LineageNodeId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelContextSnapshot {
    pub snapshot_id: ModelContextSnapshotId,
    pub model_call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub run_snapshot_hash: Sha256Digest,
    pub thread_context_snapshot_ref: Option<ThreadContextSnapshotRef>,
    pub recall_id: Option<ThreadContextRecallId>,
    pub assembly_policy_ref: ResourceRef,
    pub assembly_policy_hash: Sha256Digest,
    pub token_estimator_ref: ResourceRef,
    pub token_estimator_hash: Sha256Digest,
    pub token_budget: u64,
    pub ordered_segments: Vec<ModelContextSegment>,
    pub included_token_total: u64,
    pub provider_request_hash: Sha256Digest,
    pub snapshot_hash: Sha256Digest,
    pub created_by_event_id: EventId,
}

pub struct ModelRequest {
    pub call_ref: CallRef,
    pub run_id: RunId,
    pub turn_id: TurnId,
    pub run_snapshot_hash: Sha256Digest,
    pub model_context_snapshot_id: ModelContextSnapshotId,
    pub model_context_snapshot_hash: Sha256Digest,
    pub inputs: Vec<ModelInput>,
    pub tool_rounds: Vec<ModelToolRound>,
}

pub enum DomainEvent {
    ModelCallStarted {
        call_ref: CallRef,
        model_context_snapshot_id: ModelContextSnapshotId,
        model_context_snapshot_hash: Sha256Digest,
    },
    // ...
}
```

没有执行 Thread Context recall 的 Model Call 使用 `None/None` 和空的 Thread Context segment 列表，不能伪造一条 recall。`provider_request_hash` 不是“记忆片段 hash”，而是对 Call/Run/Turn、Run Snapshot、按序 inputs 和全部 Tool rounds 的完整请求材料计算；每个 input/Tool result 的正文必须先匹配自己的 content hash。snapshot 自身 hash 再覆盖该 request hash、装配规则、估算器、预算、Context refs 和有序 segment。snapshot ID 不进入稳定 snapshot hash，但进入实际 `ModelRequest` 和 attempt request hash，因此重复装配可以比较内容是否相同，同时每次调用仍有独立身份。

装配顺序为 Runtime policy、resolved execution contract、Expert/Skill 指令、授权的 ctx revisions、compaction summaries、最近 Message blocks 和当前 Tool observations。每个 segment 都携带原始 Event/Source/Artifact/Context revision refs 与 content hash，最终 snapshot hash 写入 model call event。

`ContextRequirement` 在装配前由版本化 Runtime assembly policy、Run Snapshot 中的执行/输出合同和当前步骤的 typed input 一起确定，模型和客户端不能自行降级：`RequiredExact` 必须按 exact bytes 进入请求；`RequiredCompressible` 只有在合同允许且摘要 lineage 完整时才能替换；`Optional` 可以省略，但必须以稳定原因记录。Runtime Base Policy、resolved execution contract、当前用户输入以及当前步骤明确依赖的 Tool/interaction 结果不能标为 `Optional`。

Context Builder 先产生完整 proposal，再统一做权限、hash、lineage、顺序和 token budget 校验；成功时在 `model.call.started` 之前原子提交 snapshot payload、`context.assembled` 和 hash。Ledger 拒绝未知、错配或重复使用的 snapshot 引用；provider adapter 只能消费通过 Ledger 回读验证的请求。相同 Run Snapshot、ctx snapshot、输入 revisions、assembly policy、token estimator 和预算必须产生相同的 segment 顺序、处置结果与 snapshot hash；时钟、并发完成顺序或客户端类型不能改变结果。

压缩和卸载遵守：

- 压缩只生成新的不可变 `DerivedContextSegment`，不删除或改写原事件，也不自动创建 Artifact；summary 必须指向覆盖的精确 sequence/range、原始 refs、生成模型、prompt hash 和自身内容 hash；
- offload 只把 exact payload 移入加密、按内容 hash 寻址的 payload store，不是 Sandbox Workspace 或 Artifact Store。模型只有在 assembly contract 允许时才看见带 lineage 的摘要和可寻址引用；offload 不改变原内容身份；
- 每次 context selection、drop、compression 和 offload 都产生事件，token estimator/version 与预算可重放；
- summary 是派生 origin，不自动成为 Evidence。发布内容仍必须追溯到压缩前的 Evidence；
- compactor 不能读取当前 Expert/actor 无权访问的 Source、ctx namespace 或成员私有输入；
- `Optional` 内容被省略时写明 revision、hash、estimated tokens 和 reason；不能用省略事件声称模型看过该内容。`RequiredExact` 裁剪任何字节都失败；`RequiredCompressible` 在摘要失败、hash 不符或 lineage 不完整时失败；
- 必需内容在允许压缩后仍超预算、压缩失败、offload 失败或 lineage 不完整时提交 typed `context.assembly.failed`，且不得出现 `model.call.started` 或 provider request；不能静默截断、改成 Optional、扩大预算或换模型；
- Context assembly/compression commit 前崩溃不会留下可调用的部分 snapshot；commit 后崩溃可由同一 snapshot hash 幂等恢复，不重新选择另一批内容；
- Runtime 不把私有 chain-of-thought 注入、压缩、导出或持久化。

### 11.4 公共数据格式

Session、Thread Context、Trace、Source metadata/revision、Artifact、Provenance export manifest、Voice Session、final transcript、TTS record 和 audio alignment schema 是公共格式。Desktop 产生的数据必须可以导出并由 TUI/SDK 读取，不得使用无法解释的私有来源字段锁定用户数据。

私有桌面 metadata 必须放在 namespaced extension entry 中；公共 Runtime 不认识时保留但不解释。

### 11.5 本地存储

- SQLite canonical store：不含用户正文的 Canonical Event Ledger、command/idempotency record、payload ownership/ref、projection checkpoint、Session/Thread、Trace/lineage/coverage projection、Artifact lifecycle、PendingInteraction、Voice/Sandbox metadata 和 Registry index；
- encrypted content-addressed payload store：Message/Context/Source/Tool/provider/Artifact/Voice 正文与媒体；每个 payload 使用独立数据密钥并由 owner Session deletion key 包装；
- SQLite search projection：公开能力 metadata 使用普通索引；受保护正文使用按 Session search key 生成的不可逆 token fingerprint，不把正文复制到 FTS row；
- optional DuckDB：经过 benchmark 和单独架构评审后启用的可重建 lineage/observability 分析 projection；不得保存唯一事实、参与业务双写或成为 publication validator 的输入；
- key store：版本化公共 adapter contract 连接平台安全存储，只负责正文密钥生成、包装、解包和销毁；Session/Policy 决定授权，数据库和 Arcwise 管理的 backup 只保存 opaque reference，不保存可独立恢复的 Session deletion/search/client-state key；provider/Tool credential 由独立 Credential Broker 边界处理；
- migration：Storage 在独占 store lock 下先创建只含 Ledger、密文和 opaque key refs 的加密备份，再执行显式版本迁移、调用领域 owner 的版本化解码/重建规则并完成完整性检查；失败必须回滚并保持 store 不可写，不能从备份恢复已销毁 key；
- store owner：同一 canonical store 同时只有一个 Runtime process 持有 OS file lock 和 SQLite writer queue；其他进程只能连接该 Runtime 或得到明确的 owner/incompatible/busy 错误，禁止直接打开 SQLite 写入；
- client control：同一 Session 同时只有一个 client control lease 可以提交用户 mutation；其他客户端只读。每个 Thread 仍只允许一个 active Run，ctx 额外使用 `expectedRevision`；后台 Run/Team worker 由 Runtime 内部 reducer 写入，不消费 client control lease。

Phase 0 已激活的 key-store adapter 为每个 payload 生成独立随机 data key；同一 Session 和 purpose 也不得复用。持久 key-state 只保存 owner Session、purpose、opaque `key_ref` 和由外部 wrapping key 加密后的 bytes，wrapping key 不进入该文件、SQLite、日志、诊断或 migration backup。当前公共 `XChaChaKeyWrapper` 只实现 wrapping 算法，生产调用方仍必须从平台 secure store adapter 取得 wrapping key；内存 key-store 仅用于确定性测试。Session destruction 原子移除全部 wrapped data key，并在同一持久状态中写入 destroyed tombstone 与不含密钥材料的 `KeyDestructionReceipt`；重复调用返回同一回执。提交前失败保留原 key，提交后但回执返回前进程退出时，重启从持久状态恢复同一回执并保持正文不可解密；state 损坏时明确失败且不得生成替代 key。

Phase 0 canonical schema version 为 v2。冻结的 v1 fixture 只能通过显式 migration runner 升级；普通 `SqliteLedger::open` 先只读检查版本，不得在旧库上执行 `CREATE IF NOT EXISTS` 后才报错。migration runner 必须持有 OS-backed `StoreOwnerLock`，先把数据库和内容寻址 `.blob` 密文写入 XChaCha20-Poly1305 加密 backup，且不包含 wrapped-key state，再在一个 exclusive SQLite transaction 内执行 schema change、Ledger replay、projection rebuild、state hash/integrity check、`migration_history` 和版本切换。backup、schema、rebuild、integrity 与 version switch 前后均有命名 fault checkpoint；最终 commit 前任一点失败都回滚并保持旧版本不可写。

搜索正文先用版本化 Unicode tokenizer 生成 term/位置，再以 Session search key 计算 keyed fingerprint 存入 SQLite；查询对调用者有权访问的 Session 计算相同 fingerprint，得到候选后临时解密原 payload 验证短语并生成 snippet。来源正文未按 Workspace 开启时不得生成词项。关闭索引或永久删除时删除对应词项；即使崩溃留下词项，Session key 销毁后也不能还原词或再次命中。tokenizer/version、最后应用的 `commit_position`、projection version 和 state hash 随索引保存；lag、损坏、重建和清理状态必须通过公共查询返回。

搜索查询的公共返回合同为：

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchProjectionReadiness {
    Complete,
    Lagging,
    Rebuilding,
    Cleaning,
    Failed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub object_ref: SearchObjectRef,
    pub matched_field: SearchField,
    pub verified_content_revision: Option<PayloadRef>,
    pub snippet: Option<AuthorizedSnippet>,
    pub stable_sort_key: SearchSortKey,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub as_of_commit_position: CommitPosition,
    pub indexed_through_commit_position: CommitPosition,
    pub readiness: SearchProjectionReadiness,
    pub complete: bool,
    pub projection_version: ProjectionVersion,
    pub tokenizer_version: TokenizerVersion,
    pub state_hash: Sha256Digest,
    pub results: Vec<SearchResult>,
    pub continuation: Option<SearchContinuation>,
    pub failure_ref: Option<ErrorRef>,
}
```

`complete: true` 只允许表示索引已经覆盖本次查询声明的 `as_of_commit_position`、相应清理已完成且 projection 校验通过。`Lagging`、`Rebuilding`、`Cleaning` 或 `Failed` 时即使 `results` 为空也必须返回 `complete: false` 和准确状态，客户端不得显示成“没有内容”。候选命中在返回前必须重新检查当前 principal 对原对象和原 revision 的权限，并临时解密原内容确认真实匹配；fingerprint、过期 snippet、标题或 metadata 命中都不能绕过这次检查。权限变化后无法重新确认的候选必须删除或变成不泄露内容的 opaque 结果，而不是展示旧 snippet。

Message、Artifact 正文和当前分支有效的 Thread Context revision 默认进入这份可重建 projection。Source 名称和公开 metadata 默认可索引，Source 正文只有 Workspace 明确启用后才进入；开关关闭、Context `model_use` 关闭、revision 被替代/删除、权限撤销或永久删除会把 readiness 置为 `Cleaning`，直到相应词项和 snippet cache 已验证清除。受保护正文只保存 keyed fingerprint，不保存明文词项、可逆 token dictionary 或绕过 Session deletion key 的副本。

通知同样不是第二份任务状态。Runtime 只根据已经提交的领域事件和当时有效的通知策略创建持久、可重建的 outbox intent：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationIntent {
    pub notification_id: NotificationId,
    pub source_event_id: EventId,
    pub policy_ref: ResolvedPolicyResource,
    pub channel: NotificationChannel,
    pub recipient_scope: NotificationRecipientScope,
    pub privacy_class: NotificationPrivacyClass,
    pub title_key: NotificationTemplateKey,
    pub redacted_arguments: BTreeMap<String, RedactedValue>,
    pub deduplication_id: Sha256Digest,
    pub created_at: Timestamp,
}
```

`deduplication_id` 由 source event ID、通知策略 hash、channel 和 recipient scope 的 canonical bytes 稳定计算。创建 intent 与 outbox checkpoint 幂等提交；重放、进程重启或重复观察同一事件不能产生第二条 intent。Desktop、TUI 和系统通知 adapter 只负责投递，使用稳定 ID 作为平台通知标识，并把 accepted/failed checkpoint 幂等写回 outbox；不支持幂等投递的平台必须明确记录 `delivery_outcome_unknown`，不能声称 exactly-once。投递成功、失败或未知都不能推进 Run/Team/Artifact 状态。投递 attempt、失败和重试进入诊断流；默认内容只包含定位所需的最小状态和 opaque ID，锁屏通知不得带用户正文、Source 标题、Tool 参数、私有能力名称或 secret。

DuckDB 默认不进入发行包。未来启用时只读取脱敏结构化 projection；不得保存可绕过 Session deletion key 的正文、token dictionary 或解密密钥。

Runtime store owner 使用 OS file lock 以及 lock file 中的 process identity、启动时间、generation 和 endpoint metadata 检测冲突；不得仅凭 PID 或文件存在与否删除锁。Phase 0 Rust adapter 使用 `fs2` 获取非阻塞独占锁：OS 锁是真实 owner 判据，metadata 只用于错误展示；旧 metadata 只有在成功取得 OS 锁后才能被新 generation 覆盖。Phase 0 的进程内 TUI 可以成为唯一 owner，第二进程得到明确 busy 错误；多客户端协议切片启用后，owner 暴露用户私有本地 endpoint，Desktop/TUI 都连接它。启动者退出时，存在 active Run 或其他 client 的 owner 不得被一并误杀。

Phase 0 的 SQLite adapter 在打开 store 时验证已有 projection 的 reducer version、metadata 与内部 state hash，并公开 `StoreHealth::Writable` 或带稳定错误码的 `StoreHealth::Blocked`。blocked store 拒绝 command commit 和 payload 注册；客户端缓存、旧 projection 或 recovery database 都不能解除该状态。只有从 Canonical Ledger 完整 replay、重建、验证并成功原子写入 projection 后才能恢复 `Writable`，重建失败继续保持 blocked。

Session control lease 带 `lease_id`、generation、owner client、acquired/renewed deadline。acquire、transfer、release 和经过 Runtime 判定的 expiry 是持久事件；高频 heartbeat 是 transient，不进入 Ledger。每条用户 mutation command 携带当前 lease ID/generation；缺少租约返回 `SESSION_CONTROL_LEASE_REQUIRED`，旧 generation 返回 `SESSION_CONTROL_LEASE_STALE`。在线移交在一个 transaction 中递增 generation、授予新 owner 并使旧 generation 失效：移交前已经 commit 的命令保持真实，尚未 commit、延迟到达或重试的旧 generation 命令全部拒绝，不能在新 owner 后补写。失联只在 Runtime 验证 heartbeat deadline 和 client connection generation 后提交 expiry，不能由另一个客户端自行宣布过期。read/query/subscription 不需要 control lease；写入权移交不提交、复制或合并任一客户端的未发送草稿，旧客户端只在自己的加密本地状态中保留它。

## 12. 实时语音交互

### 12.1 交互模型

第一版采用可组合的 cascaded pipeline：`microphone -> VAD -> streaming STT -> final user transcript -> Agent Loop -> validated spoken brief -> streaming TTS -> speaker`。它支持实时收音、partial transcript、分段播报和用户打断，同时保持文本 Agent Loop 为唯一执行权威。未来 speech-to-speech provider 也必须归一化为相同的 transcript、milestone、Trace 和 audio alignment 事件，不能输出无法审计的 audio-only 回答。

Voice Session 只能由用户显式开启。开启后输入与输出是两个正交状态机：输入可处于 `idle/listening/transcribing/finalizing/failed`，输出可处于 `idle/composing/validating/synthesizing/playing/interrupted/failed`；因此 Agent 执行、麦克风监听和 TTS 播放不会被一个含义模糊的 `isSpeaking` 布尔值绑定。

Voice Session 归属于 Thread，可跨多个 Run 保持开启；每个 Run 仍引用不可变 `ResolvedVoiceSnapshot`。在活跃 Run 中开启语音，只有该 Run 已预解析相同 snapshot hash 时才能激活并从下一个 eligible milestone 开始播报；否则返回 `VOICE_SNAPSHOT_MISSING`，新配置只进入下一 Run，不能热插入 provider 扩权。

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceSessionLifecycle {
    Starting,
    Active,
    Stopping,
    Stopped,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceInputState {
    Idle,
    Listening,
    Transcribing,
    Finalizing,
    AwaitingConfirmation,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceOutputState {
    Idle,
    Composing,
    Validating,
    Synthesizing,
    Playing,
    Interrupted,
    Failed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoiceStopReason {
    UserRequested,
    PermissionLost,
    DeviceLost,
    AdapterDisconnected,
    ProviderFailure,
    RuntimeShutdown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSessionState {
    pub voice_session_id: VoiceSessionId,
    pub thread_id: ThreadId,
    pub lifecycle: VoiceSessionLifecycle,
    pub input_state: VoiceInputState,
    pub output_state: VoiceOutputState,
    pub active_snapshot_hash: Sha256Digest,
    pub started_event_id: EventId,
    pub last_event_id: EventId,
    pub termination: Option<VoiceSessionTermination>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceSessionTermination {
    pub reason: VoiceStopReason,
    pub initiator: ActorRef,
    pub requested_at: Option<Timestamp>,
    pub effective_at: Timestamp,
    pub last_audio_segment_id: Option<AudioSegmentId>,
    pub last_playback_offset_ms: Option<u64>,
    pub error_ref: Option<ErrorRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedVoiceSnapshot {
    pub voice_session_id: VoiceSessionId,
    pub stt: ResolvedSpeechProvider,
    pub tts: ResolvedSpeechProvider,
    pub voice_ref: ResourceRef,
    pub input_locale: String,
    pub output_locale: String,
    pub duplex_mode: DuplexMode,
    pub echo_control: EchoControlPolicy,
    pub brief_policy: VoiceBriefPolicy,
    pub barge_in_policy: BargeInPolicy,
    pub retention_policy: AudioRetentionPolicy,
    pub snapshot_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceBriefPolicy {
    pub milestones: BTreeSet<VoiceMilestoneKind>,
    pub min_interval_ms: u64,
    pub coalesce_window_ms: u64,
    pub max_spoken_seconds: u32,
    pub include_next_step: bool,
}
```

Input、Output、Voice Session lifecycle、Run 和 Thread 分别迁移。Voice Session reducer 可以要求 Native Audio adapter 停止 capture/playback，并记录 acknowledgement，但不能替 Thread reducer 终止 Run；Thread reducer 也不能用 Run termination 伪造 Voice Session stop。每个进入终态的 Voice Session 恰好有一个 `VoiceSessionTermination`，且停止 capture、停止 playback 与提交 termination 的失败都必须可见。

STT、TTS、voice ID、codec、sample rate、locale、duplex/echo policy、brief composer model/skill、预算、重试策略和 provider content hash 都进入 Run/Voice snapshot。切换到未解析的 provider 或 voice 需要新快照；不能由 Desktop 私自 fallback 到系统声音。

Effective Voice policy 是 `Runtime 安全上限 ∩ 用户显式设置 ∩ Expert/Team 声明`。Expert 可以建议 milestone 与最大时长，但不能强制开启麦克风、扩大 retention、选择用户未授权的云 provider 或阻止用户随时 stop。

Native Audio adapter 必须在 start 时报告 full-duplex、echo control、route 和 latency capabilities。只有 echo control 满足 snapshot 要求时才能启用自动 barge-in；否则 Runtime 按已解析 policy 明确切换 half-duplex 或拒绝启动，不能把扬声器播放的 TTS 回声误当成用户输入，也不能静默声称正在 full-duplex。

### 12.2 输入语音与转写

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioDirection { Capture, Playback }

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioRetentionState {
    TransientStaging,
    SessionEncrypted,
    HashOnly,
    DeletionFailed,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptDeliveryPolicy {
    AwaitConfirmation,
    AutoSubmit,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptSubmissionKind {
    UserConfirmed,
    AutoSubmitted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStreamDescriptor {
    pub stream_id: AudioStreamId,
    pub voice_session_id: VoiceSessionId,
    pub generation: u64,
    pub direction: AudioDirection,
    pub protocol_version: ProtocolVersion,
    pub format: AudioFormat,
    pub max_frame_bytes: u32,
    pub max_buffered_frames: u32,
    pub descriptor_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSegmentRecord {
    pub segment_id: AudioSegmentId,
    pub stream_id: AudioStreamId,
    pub generation: u64,
    pub first_sequence: u64,
    pub last_sequence: u64,
    pub format: AudioFormat,
    pub duration_ms: u64,
    pub byte_length: u64,
    pub audio_hash: Sha256Digest,
    pub payload_ref: Option<PayloadRef>,
    pub retention_state: AudioRetentionState,
    pub ended_by_event_id: EventId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinalTranscriptRecord {
    pub transcript_revision_id: TranscriptRevisionId,
    pub voice_session_id: VoiceSessionId,
    pub audio_segment_id: AudioSegmentId,
    pub audio_hash: Sha256Digest,
    pub stt_call_id: SttCallId,
    pub stt_resource_ref: ResourceRef,
    pub content_ref: PayloadRef,
    pub content_hash: Sha256Digest,
    pub content_code_point_length: u64,
    pub locale: String,
    pub delivery_policy: TranscriptDeliveryPolicy,
    pub finalized_by_event_id: EventId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSubmissionRecord {
    pub transcript_revision_id: TranscriptRevisionId,
    pub kind: TranscriptSubmissionKind,
    pub message_revision_id: MessageRevisionId,
    pub submitted_by: ActorRef,
    pub submitted_by_event_id: EventId,
}
```

- 麦克风 PCM frame 是短生命周期 transport data，不逐帧写入 Event Ledger；ledger 记录 stream/segment ID、sequence range、时间、格式、字节数和 rolling hash；
- VAD 只决定 segment 边界，不获得 Tool 权限，也不能把背景声音直接变成命令；
- STT partial transcript 是 provisional UI event，不能进入 Model Context、Thread Context 或触发 Tool；
- STT final transcript 先封存为 `TranscriptRevision` 和 `UserAudio` Source，记录 audio segment hash、STT call、model、locale、置信元数据和 retention 状态；用户确认或 auto-submit 时才创建 Message/Turn；
- 用户修改误识别文本时创建新的 `HumanEdit` origin/revision，保留原 transcript 和 audio lineage，不原地覆盖；
- 语音用户输入与键盘输入具有相同权限。涉及副作用的 Tool 仍经过 `allow/deny/ask`，不能把说话人识别当授权凭证。

`AudioStreamDescriptor` 在第一帧前固定；sequence gap、generation/format 漂移、frame 超限、buffer overrun 或 channel disconnect 使相关输入/输出流明确失败，不能跳过坏帧继续。Event Ledger 不保存逐帧 payload，只保存 `AudioSegmentRecord`、hash、范围和终态；原生客户端缓存也不能在重启后补造缺失 segment。

partial 不创建 `FinalTranscriptRecord`；final 先原子提交 transcript、UserAudio/STT lineage 和 retention 结果。`delivery_policy` 固定本段 final 是等待确认还是自动发送；真正发送时另建不可变 `TranscriptSubmissionRecord` 和恰好一个 Message/Turn，不修改 final transcript。重复 final、确认或自动发送命令按 transcript revision 幂等，不能生成两个 Turn。

Raw audio retention 是显式策略：`session_encrypted` 在本地加密 blob store 保留可回放 Source；`hash_only_after_transcription` 在确认前只保留用独立 segment data key 加密的临时 staging。用户确认或 auto-submit 时，同一个 canonical transaction 创建 `TranscriptSubmissionRecord`、Message/Turn，销毁该 segment key 的唯一包装引用，并提交 `payload_ref: None`、audio hash 和 deletion receipt；事务失败则发送和密钥销毁都不成立。commit 后即使密文文件清理延迟也已不可解密，清理失败形成可见 maintenance error，但不会让 Ledger 虚假声称可回放。UI 必须显示当前策略；日志和 crash report 不写 PCM、完整 transcript 或声纹数据。

### 12.3 阶段总结与 TTS

“执行好一段内容”由 Runtime milestone 定义，而不是 token 数、墙钟定时器或模型随口声称完成。可配置 milestone 包括：

- plan step 确认完成；
- Tool phase 完成且 Observation 已提交；
- intermediate Artifact 通过验证；
- Team member/handoff 阶段完成；
- 等待用户确认或 external execution；
- Run 明确失败、取消；
- deliverable 发布。

高频 milestone 按 `coalesceWindowMs` 合并，且受最短间隔、最长朗读时长和 voice budget 限制；被合并的每个原始 event ref 都必须保留。默认 Brief 只回答“刚完成什么、得到什么、接下来做什么”，不复述 chain-of-thought，不朗读日志、代码块、Source 正文或未确认推测。

```text
eligible milestone events / validated artifacts
  -> provenance-scoped Brief Context
  -> Agent or deterministic Brief Composer
  -> sealed + validated intermediate SpokenBriefText
  -> TTS request using exact text hash
  -> audio frames + word/time alignment
  -> playback acknowledgement or interruption
```

`SpokenBriefText` 是 `role: intermediate`、`audience: user` 的不可变 Artifact，必须在播放前通过 origin/evidence/reference 校验。TTS 只能合成其精确文本 hash；TTS call 和 voice 是音频 origin，不是事实 Evidence。TTS 失败保留文字 Brief 并产生显式错误，不静默切换 provider；只有 `RunSnapshot` 内列出的 retry/fallback attempt 才能执行，且每次 attempt 都写 Trace。

Milestone eligibility、coalescing、Brief Context、`SpokenBriefText` 和 TTS request 都由公共 Runtime 产生并提交。Desktop/native audio adapter 只负责权限、设备、capture、playback 和真实 acknowledgement，不能依据 UI 状态另写或播放一份未进入 Ledger/Artifact/Provenance 的摘要。

最终 deliverable 的语音版本是 published Artifact 的派生 media representation，不能成为另一份内容不同的“口头最终答案”。进度 Brief 不进入 Conversation 的最终回答位置。

### 12.4 音频来源与时间轴

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioAlignmentPrecision {
    ProviderWordOrPhoneme,
    WholeSegment,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTextMapping {
    pub audio_segment_id: AudioSegmentId,
    pub audio_start_ms: u64,
    pub audio_end_ms: u64,
    pub spoken_text_artifact_ref: ArtifactRef,
    pub text_range: TextRange,
    pub text_content_hash: Sha256Digest,
    pub text_content_code_point_length: u64,
    pub precision: AudioAlignmentPrecision,
    pub provider_alignment_hash: Option<Sha256Digest>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackOutcome { Completed, Interrupted, Failed }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackAcknowledgement {
    pub playback_id: PlaybackId,
    pub voice_session_id: VoiceSessionId,
    pub audio_segment_id: AudioSegmentId,
    pub client_instance_id: ClientInstanceId,
    pub outcome: PlaybackOutcome,
    pub played_until_ms: u64,
    pub audio_hash: Sha256Digest,
    pub acknowledged_by_event_id: EventId,
}
```

TTS Provider 应返回 word/phoneme alignment；无法提供精细 alignment 时，Runtime 按独立合成 segment 建立保守的整段映射，不能猜测单词时间。每段可听输出都保存：spoken text Artifact ref、TTS call ID、voice/model ref、audio hash、segment/sequence、playback offset 和 alignment hash。

provider alignment 的每个时间范围必须连续、在音频时长内且指向 exact spoken text hash/range；校验失败不能降级成伪造的词级位置。若该 TTS contract 允许无精细 alignment，Runtime 丢弃无效 mapping 并生成一个明确 `WholeSegment` mapping；若合同要求精细 alignment，则 TTS call 失败。客户端只提交真实设备播放的 acknowledgement，不能仅因收到完整音频就报告 `Completed`。

用户点击 transcript 字词或拖动音频时间轴时，客户端先映射到 spoken text range，再沿现有 Origin/Evidence/Trace 查询来源。即使 retention policy 不保留音频 payload，文字、alignment metadata、audio hash 和 Trace 仍保留；UI 必须明确音频本体已不可回放。

### 12.5 Barge-in 与任务语义

检测到用户说话时，客户端立即停止本地 playback 并提交 `voice.playback.interrupted`，包含实际停止的 audio offset；已经听到的部分仍保留 Trace。默认 `bargeInPolicy` 是 `stop_playback_and_enqueue_input`：它不自动取消正在执行的 Tool。

final transcript 到达后创建新 Turn。是否取消当前 model generation、等待当前 Tool、或显式取消 Run 由 resolved policy 和用户意图决定：

- model generation 可在安全 checkpoint 取消并记录 aborted attempt；
- Tool 只有声明 cancellable 且 Runtime 确认取消后才能标为 aborted；
- 不可取消或已产生外部副作用的 Tool 必须继续报告真实状态；
- “停止播放”不等于“停止任务”，“停止任务”也不能伪造 Tool 已回滚。

Voice Session stop 会关闭麦克风和后续 TTS，等待已提交的 audio/event transaction 完成；失败时 UI 保持明确的 stopped/failed 状态，不在后台继续录音。

## 13. Arcwise OSS TUI

### 13.1 产品职责

TUI 是唯一开源最终用户客户端，必须能够完整完成：

- 创建、恢复、分支 Session；
- 使用 `/ctx list|get|put|delete` 查看和管理当前 Thread 的持久 ctx，并显示 revision、writer 和来源状态；
- 选择 Expert/ExpertTeam、Model 和 thinking level；
- 调用 Tool、加载 Skill、查看运行进度；
- 在存在公共 audio device adapter 时使用 `/voice start|stop|status`，查看 final transcript、Spoken Brief、播放/打断状态和来源；没有 adapter 时明确报告 capability unavailable；
- 用 `/artifacts` 区分 intermediate/deliverable 和 validated/published，检查 Sandbox profile、producer、hash 与晋级链；
- 查看 Source、Evidence、Trace 和 publication status；
- 导出公开 Session/Artifact 格式；
- 显示协议、工具、模型和来源错误，不隐藏失败。

### 13.2 TUI 来源交互

终端鼠标选区无法可靠返回结构化内容范围，因此不能假装复制 macOS 的任意字符拖选能力。TUI 使用稳定的语义导航：

- 每个事实 claim 显示紧凑来源标记，如 `[S1]`；
- 每个 block 有稳定、可复制的 block ID；
- 来源焦点模式用键盘在 claim/annotation 间移动；
- `/sources` 显示当前 Artifact 的来源列表；
- `/trace <block-id>` 显示该 block 的 origin/evidence/derivation；
- `/trace <block-id>:<start>-<end>` 查询精确 code point range；
- `/team` 展示成员状态、handoff、预算与失败原因；
- `/open-source <source-id>` 使用终端 pager 或系统默认应用打开授权内容；
- provisional output 与 published Artifact 使用明确不同的视觉状态；
- spoken brief 使用稳定的 transcript block/audio segment ID；`/trace <voice-segment-id>` 查询其文字、milestone、TTS 和 Evidence 链。

TUI 的 provenance 数据不是简化版，只是交互形式不同。

### 13.3 Runtime 集成

TUI 默认在同一进程内使用 Runtime SDK。所有事件先进入统一 event reducer，再驱动 UI，避免 UI callback 直接修改 Runtime 状态。

TUI 的 Run、Message、Artifact、错误、权限和 Provenance 视图只来自公共投影；滚动位置、焦点、选区、筛选和未发送草稿是本地 presentation state。需要跨重启恢复的草稿用平台 secure-store 管理的独立 client-state key 加密，不能写入 Ledger 或混入非交互命令输出。event gap、hash mismatch 或 projection version 不兼容时，TUI 停止 mutation、标记当前视图未同步并 replay；不能继续拿旧缓存显示为最新结果。

Phase 0 的 `arcwise` 可执行文件已经使用真实进程入口装配 `StoreOwnerLock`、持久 SQLite Ledger、加密 payload store、持久 wrapped-key state、独立 diagnostic store、公开 Base Agent Policy 和 OpenAI-compatible SSE provider。启动时扫描并明确终止旧的未完成 Run，但不自动创建 continuation。交互终端启用 raw mode、alternate screen 和 bracketed paste；正常退出以及 draw/event/resize 失败路径都尝试恢复光标、主屏幕和 raw mode，恢复自身失败会与原错误一起返回。当前全屏界面仍是 Phase 0 的 Conversation/Composer/Run/Tool/来源最小闭环，工作区恢复、四组完整导航、非交互命令、异步进度/停止和工作区级 Artifact 操作尚未完成，不能把 `TUI-001..011` 标为整体通过。

TUI 启动参数只保存非秘密配置。payload wrapping key 和可选 provider credential 必须由用户配置的独立可执行 adapter 从 stdout 提供；TUI 不经 shell 启动它、不传 stdin、不采集 stderr，不把输出写入参数、环境、日志、SQLite 或诊断，并把读取上限固定为 4096 bytes。命令失败、输出超限、编码错误、空 credential 或非 32-byte hexadecimal wrapping key 都使启动失败；超限进程先终止再等待，不能因填满 pipe 而挂起。该窄边界允许 TUI 对接用户选择的公共 secure-store/credential-store adapter，不把命令路径本身冒充 credential，也不改变 `key-store` 与 provider/Tool credential 两个领域的所有权。后续正式 credential broker 切片仍需把 provider 每次调用改为 opaque handle 的单次解析。

Phase 0 E2E aggregate harness 从 `docs/e2e-coverage.json` 读取单个 activated scenario 的完整 test target 集合，通过真实 Cargo test process 逐项执行 exact test，并记录 test source hash、退出状态、耗时以及 stdout/stderr hash；原始输出不写入 bundle。每次执行使用独立 evidence run 目录，不能消费旧 target evidence。aggregate JSON 和 JUnit 只在全部目标通过且 execution profile 要求的 evidence kind 全部存在时标记 `passing`；允许诊断 incomplete 的显式模式仍列出缺失种类，不能修改覆盖账本状态。每个聚合包还固定排除 Git 元数据、构建产物和 evidence 输出后的整个工作区源码 hash；源码、规范或 fixture 发生任何变化都会让旧包失效，不能只靠单个 test target 文件未变化继续接受旧证据。Harness 是测试逻辑，不进入产品 Runtime 或创建新产品 crate。

Phase 0 不构建或测试空的 helper transport。Desktop 切片激活 public `arcwise-runtime` helper 后，TUI 才可以在测试或故障隔离模式连接 helper；两个模式必须共享 command/event schema、行为 fixtures 和 golden projection，并产生相同的领域结果。

## 14. Arcwise Desktop 公共边界

### 14.1 客户端职责

闭源桌面客户端只负责：

- 原生窗口、导航、输入、selection 和渲染；
- 原生 microphone capture、speaker playback、audio device/permission 和 playback acknowledgement；
- OS credential、文件授权、通知、菜单、快捷键；
- Runtime helper 启动、监管和协议通信；
- license、entitlement 和签名更新；
- 用户同意后的桌面崩溃诊断；
- 将公开 Artifact/Trace/Voice events 投影为原生交互；
- 浏览、安装和启动已授权的商业 ExpertTeam package。

它不负责：

- Expert routing；
- ExpertTeam orchestration；
- Tool execution；
- Prompt/Skill 编译；
- claim/evidence 自动关联；
- publication validation；
- Model Context compression/offload。
- STT/TTS 选择、阶段 Brief 生成、audio provenance 或 barge-in 任务决策。

### 14.2 商业授权边界

- Desktop entitlement client 在登录、购买、下载和在线续期时调用商业服务，并把最小签名 authorization proof 交给公共 Capability Resolver；账号、支付、商店 token 和 private registry credential 不进入 Runtime。
- Runtime 只验证 proof 对 exact package、issuer signature 和时间范围的覆盖，并把 proof digest 固定到 Run Snapshot；它不自行查询账户或商业服务。
- Runtime 不接收“降低正确性”的 edition flag。
- License 失败返回明确产品错误，不把 Runtime 结果改写成空内容。
- 离线授权宽限期最多 30 天，状态和到期时间可见，不用无限 fallback；Run 中到期不打断当前 Run，到期后阻止新 Run。
- 私有 capability package 的下载权限由 registry 控制；本地执行仍走公共 Runtime。

### 14.3 私有客户端内部所有权

macOS App 只拥有 SwiftUI scenes/views、原生交互、Inspector、权限 sheet 和 Helper 监管，只消费 generated Swift protocol types 与 `desktop-domain` presentation model。`desktop-domain` 只拥有 selection、window/panel state、只读 client projection checkpoint、同步状态和 control-lease presentation；它不能复制 Run、Artifact、Trace 或权限状态机，也不能把 checkpoint 当当前事实。

草稿恢复默认关闭。用户启用后，TUI/Desktop 各自在本机使用平台 secure store 包装的独立 key，只加密保存最新未发送草稿，不记录逐键历史，也不跨客户端自动同步。只有 Runtime 成功提交输入后草稿才变成领域事实；发送成功、明确丢弃、Session 删除回执或 retention 到期必须清除本地密文。断线时可以继续编辑草稿，但不能离线排队 mutation。

`native-audio` 只负责 AVFoundation capture/playback、权限、设备变化、真实 sample level、PCM frame 和实际 playback acknowledgement。VAD、STT/TTS、milestone Brief、barge-in 决策和 audio provenance 全部属于公共 Voice；stop、disconnect 或 permission loss 后必须停止采集。

`licensing-client` 只拥有商业账户/购买/续期服务、private registry credential、安全存储和最小签名 authorization proof 获取；它只控制商业 package availability。`update-client` 只拥有签名 Desktop 与随附 released Runtime bundle 的检查、下载、校验、原子安装和回滚；capability package 更新仍属于公共 Capability Resolver。两者不得 patch Runtime、改变公共协议/校验或用 edition flag 降低正确性。

## 15. 当前 macOS UI 架构

### 15.1 平台与技术栈

- Apple Silicon M1 及后续芯片；
- `arm64` only；
- macOS 26+、Xcode 26 SDK、Swift 6.x；
- SwiftUI、Observation、Swift Concurrency；
- AVFoundation 用于 audio capture、format conversion 和 playback；平台 Speech/TTS 能力只能通过公共 Provider contract 接入；
- TextKit 2 / `NSTextView` 仅用于精确文本 selection；
- Developer ID、Hardened Runtime、notarization 直接分发；
- 不使用 Electron、Catalyst、Flutter 或共享跨平台 UI。

### 15.2 Scene 与布局

```swift
@main
struct ArcwiseApp: App {
  var body: some Scene {
    WindowGroup("Arcwise", id: "main") {
      ArcwiseRootView()
    }

    Window("Source", id: "source-preview") {
      SourcePreviewView()
    }

    Settings {
      SettingsView()
    }
  }
}
```

主窗口使用 `NavigationSplitView`：

- Sidebar：Session/Thread、Expert、ExpertTeam 和固定过滤器，保持原生 source-list 密度；
- Detail：Conversation、Run status 和 Composer；
- Inspector：当前 selection 对应的 Evidence、Source 和 Trace DAG；
- Inspector 的 Context 面板显示当前 Thread ctx 的 namespace、key、revision、writer 和 evidence 状态；编辑使用 schema-aware sheet，冲突必须可见；
- Inspector 的 Artifacts 面板分别展示“工作产物”和“最终交付”，并显示 status、audience、producer、Sandbox 和 `derivedFrom`；中间产物不得使用与最终交付相同的完成样式；
- Source Preview：并排核对网页快照、文件、PDF 或媒体；
- Settings：模型账户、默认 Expert/ExpertTeam、商业能力包、语音/声音、audio retention、数据、权限、更新和外观。

全局搜索挂在 `NavigationSplitView`。新会话、停止、重新运行、切换 Inspector 和打开来源同时提供 toolbar、menu command 和 keyboard shortcut。

### 15.3 Liquid Glass

优先使用系统 Liquid Glass：

- Arcwise 的标准产品配色采用品牌规范中的浅色矿物方案：产品自有内容画布使用矿物白，正文和已发布 Artifact 使用墨色，Origin/Trace 使用青绿，外部 Evidence/Source 使用蓝色，次级派生关系使用鼠尾草绿，Expert/ExpertTeam 综合节点和需关注的判断使用珊瑚红；
- 品牌色必须按语义使用且只做局部强调。大面积区域保持中性，不允许形成青绿、蓝色或珊瑚红单色统治的界面，也不建立另一套深色品牌身份；
- 系统 error、warning、success、focus、selection 和可访问性语义优先于品牌色。Increase Contrast、Reduce Transparency 或系统外观变化时允许颜色动态适配，但角色映射不得改变；
- Sidebar、toolbar、sheet、popover、inspector 使用系统材质，不覆盖不透明背景；
- toolbar 用 `ToolbarSpacer` 表达分组，tint 只表示运行、警告、成功等语义；
- 搜索使用 `searchable`，不自绘搜索框；
- 标准 Button、Menu、Toggle、Picker、Slider 优先；
- 只有 `SelectionTraceBar`、紧凑 Run status 等产品特有控件使用自定义 `glassEffect`；
- 相邻 glass elements 使用一个 `GlassEffectContainer`；形态切换使用稳定 identity 与 `glassEffectID`；
- 禁止装饰性 blur、暗色 scrim、渐变玻璃墙或每行一个玻璃卡片；
- Reduce Transparency、Increase Contrast 和 VoiceOver 下保持来源状态清晰。

### 15.4 精确范围选择

`TraceableTextView: NSViewRepresentable` 是唯一计划中的文本 AppKit bridge：

- 内部是只读 `NSTextView`/TextKit 2 与 `NSScrollView`；
- SwiftUI 持有 `OutputArtifact`、`OutputTarget` 和 Inspector state；
- Coordinator 只负责 delegate、selection callback 与 range conversion；
- `RangeMap` 把 UTF-16 `NSRange` 转成 Unicode code point target；
- `updateNSView` 仅在 `artifactId/revisionId/contentHash` 改变时更新内容；
- 表格/列表使用结构 `node` target，图片/图表框选产生 `media_region` target；
- AppKit 不持有 Source、Evidence、Trace、网络或持久化状态。

用户拖选任意文本后打开右侧原生 Inspector。选区横跨多个 annotation 时显示来源并集和覆盖条；包含 unsupported 范围时明确显示缺失证据。

### 15.5 SwiftUI 状态所有权

- `@State` 持有根 `@Observable AppModel`；
- `@SceneStorage` 只保存窗口级 Session/Artifact selection、滚动位置和 Inspector 状态，不保存领域事实；
- `@AppStorage` 只保存不属于公共 Profile 设置的客户端 presentation preference；产品通用设置通过 Runtime 的 Profile revision 写入；
- 需要恢复的 Composer 草稿进入独立加密 client-state store，不进入 `@SceneStorage` 明文、Ledger、搜索、诊断或 Provenance；
- Keychain 保存 credential；
- `RuntimeClient`、`SourceClient`、`UpdateClient` 使用 actor；
- `VoiceSessionController` 与 `NativeAudioController` 使用独立 actor；View 不持有 audio engine callback 状态；
- View 不解析 NDJSON、不保存 helper process handle、不直接写 SQLite；
- `AppModel` 只有在 client projection 连续应用到声明水位且 state hash 校验通过时才进入 current；stale、replaying、invalid 或 incompatible 状态下禁止 mutation，并给所有可能过期的结果统一加状态说明。

### 15.6 Voice UI

- toolbar 使用系统 microphone 图标控制 Voice Session，显示明确的 listening/processing/speaking/off/failed 状态和 tooltip；不使用装饰性呼吸球或伪 waveform；
- microphone 开启时始终显示系统权限状态与持续可见的录音指示，关闭窗口、切换账户或 stop 后立即停止 capture；
- Composer 同时显示可编辑 final transcript；partial transcript 使用 provisional 样式，不能伪装成已发送消息；
- Conversation 在对应 milestone 下显示紧凑 Spoken Brief transcript、播放/暂停、来源和打断位置，不把每段 Brief 做成独立浮动卡片；
- 实际采样数据可以驱动紧凑 audio level meter，但 Reduce Motion 下不做持续动画，VoiceOver 提供状态和 transcript；
- 用户拖动 playback timeline 或选择 Brief 文本时，Inspector 展示 milestone events、spoken text origins、Evidence、TTS call、voice 和 alignment 状态；
- barge-in 立即停播，不等待 SwiftUI animation；任务是否取消由 Runtime 返回状态决定，UI 不乐观显示 cancelled；
- microphone denied、device lost、STT/TTS failure、alignment missing 和 audio channel failure 都是明确状态，不自动切回未声明 provider。
- full/half-duplex 与 echo control 能力由 NativeAudioController 上报；能力不足时严格执行 Runtime 的拒绝或显式 half-duplex 决策。

### 15.7 macOS 私有目录

```text
apps/macos/Arcwise/
  App/ArcwiseApp.swift
  Views/Root/ArcwiseRootView.swift
  Views/Sidebar/SessionSidebarView.swift
  Views/Conversation/ConversationView.swift
  Views/Conversation/ComposerView.swift
  Views/Voice/VoiceControlBar.swift
  Views/Voice/SpokenBriefView.swift
  Views/Voice/VoiceSourceTimeline.swift
  Views/Trace/TraceInspectorView.swift
  Views/Trace/SourcePreviewView.swift
  Models/ArtifactModels.swift
  Models/SelectionModels.swift
  Stores/AppModel.swift
  Stores/WindowState.swift
  Services/VoiceSessionController.swift
  Services/NativeAudioController.swift
  Services/RuntimeClient.swift
  Services/SourceClient.swift
  Services/CredentialBroker.swift
  Services/UpdateClient.swift
  Bridges/TraceableTextView.swift
  Support/RangeMap.swift
```

## 16. 未来 Windows 客户端

Windows 是闭源 Desktop 的未来产品面，不属于当前实现阶段。

预设约束：

- 使用相同 public Runtime helper protocol 与公开数据格式；
- 倾向 Windows App SDK / WinUI 3 与 Fluent/Mica，正式开工前用 ADR 确认；
- 生成独立 C# protocol types；
- Windows Credential Manager、文件权限、签名和更新由 Windows client 自己处理；
- 不为了复用 macOS 视图而引入跨平台 UI framework；
- 可以共享领域名称、schema fixtures 和行为测试，不能共享 SwiftUI/AppKit view code。

在 Windows 阶段开始前，私有仓库只保留目录和 protocol conformance target，不提前建设虚假的通用 Desktop UI abstraction。

## 17. Runtime Protocol

本节定义 Desktop 和后续多客户端切片启用时必须实现的公共协议；Phase 0 只实现同语义的 Rust command/event interface，不启动 listener，也不以 mock helper 声称协议已经交付。

### 17.1 Transport

Phase 0 TUI 在进程内成为 canonical store owner，不启动协议 listener；第二进程尝试打开同一 store 时得到明确 busy/owner 错误。多客户端协议切片启用后，store owner 使用用户私有本地 endpoint：macOS/Linux 使用权限为当前 OS 用户的 Unix domain socket，Windows 阶段使用 named pipe。控制面在每条连接上使用 JSON-RPC 风格 NDJSON，不监听 TCP/localhost 端口；Runtime 通过 peer credential、store generation、handshake version/build hash 校验客户端，不能只相信客户端声明的名称。

Desktop App 优先连接兼容的现有 store owner；没有 owner 时启动并监管随应用签名分发的 Runtime helper。TUI 同样连接已有 owner，或在没有 owner 时以相同公开 Runtime 创建 owner。已有 owner 版本/hash 不兼容时明确失败，禁止另起第二个 writer。实时 PCM/encoded audio 不做 base64 NDJSON；原生音频客户端与 helper 协商独立全双工 socketpair/channel，使用版本化 length-prefixed binary frame。

- 每个控制连接的一行只能是一个完整协议 JSON；
- helper stdout/stderr 不承载领域成功响应，只输出受控生命周期/结构化诊断；
- endpoint discovery record 只保存 socket/pipe、owner process identity、generation 和兼容信息，不保存 credential 或用户正文；stale owner 必须通过 OS lock 与 process identity 共同验证；
- audio frame header 包含 protocol version、voice session/stream/segment ID、direction、sequence、monotonic timestamp、codec/format 和 payload length；控制事件只引用这些 ID/range/hash；
- audio channel 使用有界 buffer 与显式 backpressure。sequence gap、frame 超限、format 漂移、buffer overrun 或 channel 断开使相关 Voice Session 失败，不能悄悄丢 frame 后继续转写；
- App 对 helper binary、schema bundle、版本和 hash 做启动校验；
- Desktop 只有在 OS 签名、固定 runtime build hash、schema bundle hash 和 protocol compatibility 全部通过后才能启动自带 helper；任一不符返回明确错误，不能改用未校验副本；
- store owner 异常退出使其拥有的 active Run 进入恢复扫描，不能由任一客户端伪造成功；
- 活跃 Run 不自动伪恢复，恢复必须基于持久化事件并由用户触发；
- helper/control channel 断开时客户端立即进入 disconnected/stale，禁用新 mutation、停止原生 capture/playback，并保留最后可信水位；显示中的缓存必须标为未同步。supervisor 可以按版本化、有次数上限的策略重启进程，但不能自动 resume/continue Run，也不能无限重启掩盖根因；
- 重连后必须先 handshake、从最后可信 ACK replay、校验 projection state hash，再重新启用 mutation。超过重启上限、签名/版本不兼容或 replay 仍失败时保持明确终态和诊断入口；
- helper 是 public runtime release 的不可修改 artifact，私有仓库只 pin 版本和 checksum。

### 17.2 Handshake

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolHandshakeRequest {
    pub client_name: String,
    pub client_version: Version,
    pub supported_protocol_versions: Vec<ProtocolVersion>,
    pub expected_runtime_version: Option<Version>,
    pub audio_transport: Option<ClientAudioTransportCapabilities>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProtocolHandshakeResponse {
    pub protocol_version: ProtocolVersion,
    pub runtime_version: Version,
    pub runtime_build_hash: Sha256Digest,
    pub capabilities: Vec<CapabilityId>,
    pub audio_transport: Option<AudioTransportCapabilities>,
}
```

没有共同 protocol version、runtime hash 不匹配或 capability 缺失时直接失败。客户端不得猜测兼容。

### 17.3 Methods 与 Events

最小 methods：

```text
protocol.handshake
run.start
run.queue.create
run.queue.update
run.queue.cancel
run.stop
run.continue
run.resume
run.get
event.replay
event.subscribe
event.ack
search.query
search.status
settings.list
settings.get
settings.put
settings.delete
settings.resolve_run
notification.list
notification.delivery.report
session.list
session.open
session.close
session.delete
session.control.acquire
session.control.transfer
session.control.release
thread.fork
thread.close
user.action.record
thread.context.list
thread.context.get
thread.context.put
thread.context.delete
thread.context.refresh
artifact.list
artifact.get
artifact.traceQuery
provenance.export
provenance.verifyExport
sandbox.getCapabilities
sandbox.getExecution
source.get
source.listRevisions
evidence.get
expert.list
expert.resolve
team.list
team.resolve
team.getStatus
team.stop
team.member.stop
package.list
package.get
package.resolve
package.install.local
package.update.check
package.update.install
package.publisher.trust
package.publisher.untrust
package.lock.export
package.lock.import
capability.group.activate
capability.group.deactivate
interaction.respond
tool.outcome.query
tool.outcome.resolve
voice.session.start
voice.session.stop
voice.session.get
voice.input.start
voice.input.stop
voice.transcript.confirm
voice.transcript.correct
voice.playback.stop
voice.playback.ack
credential.provide
diagnostics.query
diagnostics.get_tree
diagnostics.export.preview
diagnostics.export.execute
diagnostics.disclose
```

最小 events：

```text
run.queued
run.queue.updated
run.queue.cancelled
run.snapshot.resolving
run.snapshot.resolved
run.snapshot.blocked
profile.setting.written
profile.setting.deleted
workspace.setting.written
workspace.setting.deleted
run.settings.resolved
run.settings.conflicted
run.started
run.stop_requested
run.cancelling
run.paused
run.resumed
run.continuation.created
run.cancelled
run.aborted
session.closed
session.control.acquired
session.control.transferred
session.control.released
session.control.expired
session.deletion.requested
session.deletion.completed
session.deletion.failed
thread.closed
team.started
team.stop_requested
team.stopping
team.budget_exhausted
team.deadline_exhausted
team.member.started
team.member.stop_requested
team.member.completed
team.member.failed
team.member.cancelled
team.member.aborted
team.handoff.offered
team.handoff.accepted
team.handoff.processing
team.handoff.acknowledged
team.handoff.rejected
team.handoff.failed
team.handoff.cancelled
team.memory.written
team.memory.read
team.synthesis.eligibility.checked
team.synthesis.started
team.synthesis.rejected
team.synthesis.completed
team.completed
team.failed
team.cancelled
team.aborted
package.install.started
package.install.completed
package.install.failed
package.update.checked
package.update.staged
package.update.activated
package.update.failed
package.publisher.trusted
package.publisher.untrusted
package.revocation.recorded
package.lock.exported
package.lock.imported
package.lock.import_failed
search.projection.lagging
search.projection.rebuilding
search.projection.cleaning
search.projection.ready
search.projection.failed
notification.intent.created
turn.started
user.action.recorded
input.contribution.recorded
message.started
message.preview.delta
message.delta
model.recovery_checkpoint.verified
message.ended
message.aborted
thread.context.read
thread.context.written
thread.context.deleted
thread.context.conflict
thread.context.snapshot.refreshed
thread.context.extraction.proposed
thread.context.extraction.rejected
thread.context.reflection.proposed
thread.context.recall.queried
thread.context.recall.completed
thread.context.recall.failed
thread.context.recall.adopted
thread.context.recall.omitted
context.assembled
context.assembly.failed
context.segment.omitted
context.compression.started
context.compression.completed
context.compression.failed
context.offloaded
context.offload.failed
capability.group.activated
capability.group.deactivated
interceptor.observed
interceptor.mutation.proposed
interceptor.mutation.applied
interceptor.failed
interaction.requested
interaction.resolved
interaction.cancelled
interaction.expired
model.call.started
model.attempt.started
model.attempt.completed
model.attempt.failed
model.attempt.aborted
model.call.completed
model.call.failed
model.call.aborted
tool.call.started
tool.attempt.started
tool.attempt.completed
tool.attempt.failed
tool.attempt.aborted
tool.attempt.outcome_unknown
tool.attempt.effect.recorded
tool.progress
tool.call.completed
tool.call.failed
tool.call.aborted
tool.call.outcome_unknown
tool.outcome.query.started
tool.outcome.query.completed
tool.outcome.query.failed
tool.outcome.resolved
sandbox.created
sandbox.policy.applied
sandbox.violation
sandbox.output.discovered
sandbox.output.imported
sandbox.destroyed
source.captured
provenance.compiling
provenance.validated
provenance.rejected
provenance.export.started
provenance.export.completed
provenance.export.failed
artifact.sealed
artifact.validating
artifact.validated
artifact.published
artifact.rejected
artifact.superseded
voice.session.started
voice.session.stopping
voice.session.stopped
voice.session.failed
voice.duplex.resolved
voice.input.started
voice.input.stopped
voice.input.segment.started
voice.input.segment.ended
voice.audio.segment.finalized
voice.audio.payload.deleted
voice.transcript.partial
voice.transcript.finalized
voice.transcript.confirmed
voice.transcript.auto_submitted
voice.transcript.corrected
voice.milestone.eligible
voice.milestone.coalesced
voice.brief.composing
voice.brief.validated
voice.brief.rejected
voice.tts.started
voice.tts.audio.available
voice.tts.completed
voice.tts.failed
voice.playback.started
voice.playback.completed
voice.playback.interrupted
voice.playback.failed
voice.barge_in.detected
voice.audio.channel.failed
credential.request
run.budget_exhausted
run.deadline_exhausted
run.failed
run.completed
```

`settings.put/delete` 的 scope 只能是 Profile 或 Workspace，并必须携带 expected revision；单次任务值通过 `run.start` 或 queued plan revision 提交，不写成共享设置。`settings.resolve_run` 是只读预检，实际激活仍由 Run reducer 在同一 transaction 固定设置结果与 snapshot。Profile/Workspace 设置事件用于重建版本历史；`run.settings.resolved/conflicted` 记录这次 Run 实际看到的输入水位、最终值来源、冲突和 settings hash。

`search.query/status` 始终返回索引水位、readiness、`complete` 和 state hash。`notification.intent.created` 只能由 Runtime 的 committed-event projector 幂等产生，外部客户端不能调用一个“创建通知”方法；`notification.delivery.report` 幂等更新 outbox delivery checkpoint 并生成关联诊断，不生成任务状态事件。诊断导出必须先 `diagnostics.export.preview` 得到固定 plan，再用该 plan hash 调用 `diagnostics.export.execute`；`diagnostics.disclose` 是本地 bundle 生成之后、针对 exact bundle digest 的另一项显式用户动作。

`run.start` 只为当前没有 active Run 的 Thread 创建并激活新 Run；已有 active Run 时使用 `run.queue.create`。`run.queue.update` 创建新的 plan revision，`run.queue.cancel` 只终止尚未激活的 queued Run。`run.stop` 请求安全停止 active Run。`run.resume` 只恢复仍在等待持久 `PendingInteraction` 的同一 Run；`run.continue` 从已经终止的 Run 创建新的 continuation Run，适用于崩溃恢复、停止后继续、增加预算或采用新设置。客户端不得用这些方法互相代替。

Team member 仍然提交完整的 `run.*`、`model.*`、`tool.*`、`sandbox.*` 和 Artifact/Provenance 事件，并在 scope 中携带 `teamRunId`、`memberId` 与 `memberRunId`；`team.member.*` 只记录 TeamRun 对成员生命周期的编排关系，不能替代成员自己的 Run 终止记录。`team.stop` 与 `team.member.stop` 是带 control lease 的用户 mutation；重复命令必须幂等，且只有 TeamRun reducer 可以据此推进 Team 状态。影响成员 Model Context 的 `team.memory.read` 必须在对应 `context.assembled` 前持久化 exact entry revision，未采用的浏览查询不伪造成模型读取。

`package.install.local`、`package.update.install`、publisher trust 变化和 lock import/export 是 Workspace scope mutation，只能由 Workspace admission owner 接受，并携带当前 Workspace 管理授权和幂等 key。安装/更新只有在完整验证与 Workspace transaction 成功后才可被 `package.resolve` 看见；staging 或 `package.update.staged` 不是已安装能力。TUF freshness 用于 catalog/update 元数据和新增安装，不要求每个公开能力 Run 都联网；离线激活只使用已经验证的本地 exact package、持久 trust 和已知 revocation 水位，商业能力另受 proof 的 `offline_until` 限制。

每个逻辑 ModelCall/ToolCall 有稳定 call ID；每次实际请求使用新的 attempt ID，并由 `attempt.started` 与恰好一个 attempt terminal event 闭合。call terminal event 只能在全部 attempt 已闭合后提交。最终成功不得删除、覆盖或折叠掉之前失败的 attempt。`tool.attempt.outcome_unknown` 和 `tool.call.outcome_unknown` 会阻止依赖它们的自动重试、Run continuation 与 queued Run 激活，直到外部结果得到明确处理。

`tool.outcome.query` 只能使用原 Tool/provider 暴露的只读 operation-status contract 和已保存的 `operation_ref`，查询自身也有 call/attempt/timeout 记录。`tool.outcome.resolve` 只接受经过校验的 provider receipt/status，或带 actor、Source revision、内容 hash 和 schema 校验的人工外部结果；一句没有依据的“应该成功了”不能把状态改成 `applied` 或 `known_not_applied`。用户可以明确放弃继续处理，但放弃只结束阻塞，不会把未知外部结果改写成已失败、已撤销或未执行。

`provenance.export` 是会写外部文件的用户 mutation，必须记录选择范围、授权/脱敏策略 hash、目标引用、manifest digest、signature status 和恰好一个 completed/failed 终态；日志和 Ledger 不保存明文导出路径或正文。`provenance.verifyExport` 是只读验证，可以针对任意本地包返回 schema、digest、entry、closure 和 signature 检查结果，不因“文件来自 Arcwise”而跳过验证。

`source.get` 必须接收 exact `SourceRevisionRef`，不能仅凭 `source_id` 自动选择“最新内容”；`source.listRevisions` 只返回调用者有权查看的 revision 列表和关系。Evidence、Lineage、Artifact、Model Context 与 export manifest 中的 Source 引用一律包含 revision ID。

持久服务端事件包含 `protocolVersion`、`commitPosition`、带 Profile/Workspace/Session/Thread ID 的 typed `scope`、`scopeSequence`、`eventId` 和 `traceId`，Run 相关事件还包含 `runId`；它们是 Canonical Event Ledger 的协议投影。客户端在本地事务中连续验证、fold 并持久化事件后，使用 `event.ack(lastAppliedCommitPosition)` 发送应用层累计 ACK；断线后使用该位置调用 `event.replay` 或 `event.subscribe`。重复投递由 `eventId` 和 hash 幂等处理，commit position/scope sequence gap、hash 不一致和非法生命周期使客户端停止 fold 并重放，不能跳过错误继续显示。

所有改变状态的 client command 携带稳定 `commandId`、`idempotencyKey`、`clientInstanceId`、typed command scope 和可选 `expectedScopeSequence`。Session/Thread 用户 mutation 另带 `sessionControlLeaseId` 与 generation；Workspace scope 的 package/trust mutation 另带当前 Workspace 管理授权，不能借某个 Session lease 修改全局能力。Runtime 在同一事务中提交幂等记录、领域事件、canonical lineage/payload refs 和 command result digest，commit 成功后才返回 accepted；响应丢失时，相同命令返回原 committed result，相同 key 不同 payload 返回硬错误。查询方法不需要幂等或 control lease。

`session.list` 返回一致性摘要快照及 `asOfCommitPosition`、projection version 和 state hash；客户端从该水位之后订阅事件，消除“拉取摘要后、建立订阅前”的漏窗。Session Summary 只由持久事件确定性 fold，包含其 `appliedCommitPosition`；投影落后或失败时必须显示同步/错误状态，不能以旧摘要声称最新。

`message.preview.delta`、`voice.transcript.partial` 与 `voice.tts.audio.available` 是明确标记 `durability: transient` 的流通知，只含独立 `streamSequence`，不进入 Event Ledger、不能在 Model Context 中使用，也不由 `event.replay` 返回。`message.delta` 是 Runtime 合并后写入 Ledger 的持久事件；final transcript、segment hash、Brief、TTS result 和 playback acknowledgement 同样持久。解析失败、schema 不匹配、未知 request ID、commit position/sequence 跳跃、hash 不一致或事件顺序非法时中止相关 Run/Voice Session。

### 17.4 Credential Broker

- TUI 使用用户配置的公共 credential-store adapter；macOS Desktop 从 Keychain、未来 Windows 从 Credential Manager 按 `credential.request` 解析 provider/Tool credential 的 opaque handle。正文密钥使用 6.7 与 11.5 定义的独立 key-store contract。
- request 必须绑定 exact principal、call、resource、scope、expiry 和 single-use 约束；授权由 Runtime/Policy 在调用 Broker 前完成，Broker 只强制验证绑定并通过受控 channel 短暂交付。
- credential 不写 helper 环境变量、Session、Ledger、Trace、Context、Artifact、Source、普通 RPC、stdout/stderr、日志、诊断包或 crash report；Arcwise 持久层只保存 opaque ref 和不含 secret 的使用审计。
- broker 拒绝、handle stale/mismatch、secure store 或 transport 失败时 provider/Tool call 明确失败，不降级匿名请求、不搜索环境变量，也不静默换凭据。

### 17.5 客户端投影与本地状态

Desktop、TUI 全屏模式和普通命令共享同一条原则：领域事实来自 Runtime，客户端只保存可丢弃的只读投影和明确分离的 presentation state。公共客户端同步状态至少表达：

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientSynchronizationState {
    Connecting,
    Replaying,
    Current,
    Stale,
    Invalid,
    Incompatible,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientProjectionCheckpoint {
    pub client_instance_id: ClientInstanceId,
    pub protocol_version: ProtocolVersion,
    pub projection_version: ProjectionVersion,
    pub last_applied_commit_position: CommitPosition,
    pub scope_heads: Vec<ScopeHead>,
    pub projection_state_hash: Sha256Digest,
    pub synchronization_state: ClientSynchronizationState,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalDraftEnvelope {
    pub client_instance_id: ClientInstanceId,
    pub workspace_id: WorkspaceId,
    pub session_id: SessionId,
    pub thread_id: ThreadId,
    pub local_revision: u64,
    pub encrypted_content_ref: EncryptedClientBlobRef,
    pub keyed_content_fingerprint: HmacSha256Digest,
    pub observed_control_lease_generation: Option<u64>,
    pub updated_at: Timestamp,
}
```

客户端只有在事件从最后 checkpoint 连续 fold、scope sequence/hash chain、projection version 和最终 state hash 全部通过时才能标记 `Current`。gap、未知必需事件、hash mismatch、非法生命周期或 reducer version 不兼容会先禁止 mutation，再 replay/rebuild；重放仍失败则保持 `Invalid` 或 `Incompatible`，不能跳过坏事件、用缓存补事实或显示默认 idle/success。read-only 查看旧内容可以保留，但所有可能过期的状态和操作都必须明确标记未同步。

窗口选择、滚动、焦点、Inspector 展开状态和筛选可以按 client/window 保存，不进入公共协议。只有用户明确开启 client-local 草稿恢复时才创建 `LocalDraftEnvelope`；它只保存当前未发送草稿，不保存逐键历史。正文使用与 Session payload key 不同、由平台 secure store 包装的 client-state key 加密，metadata 不含正文、裸内容 hash 或可搜索词项。草稿不会自动在窗口、TUI/Desktop 或设备间传输；发送成功、用户明确丢弃、Session 永久删除或对应 client-state retention 到期后清除。离线客户端下次看到 Session deletion receipt 时必须在展示或恢复草稿前先清除对应密文。发送时仍由客户端提交正常 input intent，只有 Runtime 成功提交 Message/UserInput 事件后它才成为领域事实和 Origin；本地 keyed fingerprint 不能作为已发送证明。

### 17.6 Helper 监管、控制租约与语义一致性

helper supervisor 状态至少区分 discovering、validating、starting、connecting、replaying、ready、disconnected、incompatible、restart-exhausted 和 failed。自动重启策略固定最大尝试次数、退避和总 deadline；每次 attempt 产生关联诊断。重启只恢复 Runtime 进程和事件投影，不恢复 microphone capture、speaker playback、active Run 或待发命令。客户端在 `ready + Current` 且持有当前 Session control lease 时才允许用户 mutation。

control lease 是服务端 fencing token，不是界面里的布尔值。transfer transaction 固定旧/新 client、旧/新 generation 和 commit position；旧 owner 收到 transfer event 后立即只读，尚未提交的命令即使稍后到达也由 Runtime 按 generation 拒绝。客户端不得乐观假设自己已取得写入权，也不得把本地草稿自动作为 transfer payload。Runtime 断开期间不允许离线排队用户 mutation；用户可以继续编辑本地草稿，重连、同步完成并重新取得 lease 后再明确发送。

跨客户端一致性比较的是语义，不要求复制布局。领域对象的可执行/不可执行动作及稳定禁用原因属于公共 Runtime projection；客户端只把它们映射成按钮、菜单、快捷键或命令，不能各自猜测权限和状态。公共 conformance oracle 在同一 `as_of_commit_position` 至少比较：对象 ID 与状态、动作及原因、typed error 与 cause、PendingInteraction、Artifact role/status/audience、Origin/Evidence/unsupported、Source/Trace refs、结果完整性和同步状态。Desktop 使用原生 accessibility role、label、value、focus、announcement 与系统 error/selection 语义；TUI 使用稳定文字、焦点标记、键盘操作、纯文本/JSON 和无颜色表达。颜色、动画、鼠标、触摸板、VoiceOver 或终端控制字符都不能承载另一端无法获得的唯一领域信息或唯一操作。

## 18. 安全与信任

- Tool 返回的网页、文件和 API 数据是不可信输入，不能被当系统指令执行。
- 需要隔离的 Tool 只能经声明的 Sandbox Provider 执行；强隔离不可用时失败，不得回退宿主执行。
- Sandbox image 以 digest 锁定，输入只读、输出经 importer、网络默认拒绝；guest 不能读取 credential、Session 数据库、Artifact Store 或未授权宿主路径。
- 未来若经 ADR 启用 `trusted_host`，必须按其真实名称展示并获得显式授权，不能在事件、日志或 UI 中标记为 sandboxed；第一版一律拒绝且不展示入口。
- Expert 声明能力不等于获得权限；Policy Engine 按用户、项目、Run 和 Tool call 判定。
- Tool call policy 必须产生 `allow`、`deny` 或 `ask` 及命中的 rule ID；第一版不提供绕过安全检查的 `bypass` 模式。无人响应时按 resolved policy 拒绝或保持等待，不能自行放行。
- Capability Group activation 只能收窄 `RunSnapshot` 中已解析的能力；interceptor 与 HITL 响应也不能扩权。
- 项目目录必须显式信任；授权外路径访问失败并记录准确路径。
- Source/Evidence 继承原数据策略，查询正文前再次授权。
- 私有 capability package 与公共 package 都验证 publisher、版本和内容 hash。
- 每个成员的有效权限分别计算为 `团队权限上限 ∩ 成员策略 ∩ 用户/项目授权`；不得合并其他成员权限，也不得通过 handoff 绕过 Tool/Source policy。
- 私有 Team package 的 catalog metadata 与执行内容分离；未授权用户只能看到允许公开的名称、版本和产品描述。
- Desktop helper、schema 和资源参与签名/hash 校验。
- 麦克风只能在用户显式开启且 UI 持续显示 active indicator 时采集；stop、权限撤销、device loss、account switch 或 helper disconnect 必须关闭 capture；第一版不提供后台常听或 wake word。
- Voice Provider 的本地/云端处理位置、audio retention 和传输目的必须在启用前可见；raw audio、transcript 和 voiceprint 不进入普通日志、analytics、crash report 或 licensing service。
- STT transcript 是用户输入 origin，不是身份认证。重放音频、合成语音或说出“我同意”不能绕过 principal/HITL 校验。
- TTS 只接收已验证 SpokenBriefText 和所需最小 metadata；Source 正文、credential、未采用 intermediate 与 private member context 不得为改善语气而额外发送。
- 日志默认只写 ID、hash、状态和安全摘要，不写 credential、完整 prompt 或受限正文。
- Desktop licensing service 不获得 Session/Source 正文访问权。

## 19. 可观测性

可观测性是 Runtime 的一级公共能力，不是各模块自行打印的附属日志。每个 Rust 层、Runtime helper、SDK/TUI 进程边界、provider/out-of-process extension、sandbox supervisor，以及 Desktop 的公开 bridge 都必须使用同一版本化诊断 contract。私有 Desktop UI 可以增加本地展示字段，但不得改变、截断或伪造公共诊断链。

它与其他三类记录严格分域：Canonical Event Ledger 记录权威领域事实，Trace DAG 记录输出的来源与派生，Observability 记录一次操作如何执行、耗时、重试和失败。凡是会影响 Run、Artifact、权限或发布结果的失败，必须先成为带稳定 error code 的 Ledger/Trace 事实；诊断记录以其 event/call/resource ref 为锚点，不能单独声称领域结果已经发生。

### 19.1 统一操作诊断

所有可失败或跨边界的操作必须围绕同一个 `OperationDiagnostic` 生命周期发出 `started` 与恰好一个终态 `succeeded`、`failed`、`cancelled` 或 `abandoned`。父操作结束前不得留下未解释的子操作；Runtime crash 导致无法得到结果时，恢复流程补写 `abandoned`，保留最后 checkpoint 和 external-side-effect 状态，不得猜测成功。

```rust
pub struct OperationDiagnostic {
    pub diagnostic_id: DiagnosticId,
    pub trace_id: TraceId,
    pub parent_diagnostic_id: Option<DiagnosticId>,
    pub operation_kind: OperationKind,
    pub stage: OperationStage,
    pub status: DiagnosticStatus,
    pub thread_id: Option<ThreadId>,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub resource_refs: Vec<DiagnosticResourceRef>,
    pub causation_command_id: Option<CommandId>,
    pub ledger_event_refs: Vec<EventId>,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub retry: RetryDiagnostic,
    pub outcome: DiagnosticOutcome,
    pub failure: Option<DiagnosticFailure>,
}

pub struct DiagnosticFailure {
    pub error_code: ErrorCode,
    pub failure_class: FailureClass,
    pub safe_summary: String,
    pub cause_diagnostic_id: Option<DiagnosticId>,
    pub provider_error_ref: Option<RedactedBlobRef>,
    pub external_side_effect_status: ExternalSideEffectStatus,
}
```

`OperationKind` 至少覆盖 command admission、ledger append/fold/replay、Run transition、prompt assembly、model attempt、Tool validation/execution、policy decision、sandbox lifecycle、Artifact import/publication、provenance validation、team handoff/member run、voice stage、protocol request 和 helper lifecycle。`OperationStage` 必须足以定位失败发生在解析、预检、调度、外部调用、结果校验、持久化、投影或恢复中的哪一步；不得以自由文本代替稳定枚举。

诊断记录必须包含尝试次数、retry policy ref、deadline/budget、provider request ID（若存在）、输入/输出的 hash 或受控 ref、准确的资源 ID、上游 cause 和安全摘要。完整 provider error、stderr、prompt、Tool payload 或受限 Source 正文只可保存为遵守权限、加密与 retention 的 `RedactedBlobRef`；普通日志、metric label、crash report 和远程 exporter 一律不得携带这些正文。

`DiagnosticContext` 在调用边界显式传递，至少带 `trace_id`、`thread_id`、`run_id`、`turn_id`、parent diagnostic、command 与资源 refs。不得依赖线程局部隐式上下文跨 async task、FFI 或进程边界传递；接收端缺失或冲突时返回 `DIAGNOSTIC_CONTEXT_INVALID` 并记录本地 health failure。任何 adapter 接收到外部错误后必须保留 provider/native error category 和受控内容 ref，映射为公共 `ErrorCode`，不能只留下“调用失败”。

诊断存储是可查询的 append-only 诊断流，可按 `diagnostic_id`、trace、Thread/Run/Turn、任一 resource/call ID、时间、operation kind、stage、status、error code 和 cause 链查询，并能从一个 ToolCall 或 ModelCall 展开完整 attempt tree。它不是可重放领域真相，允许按诊断 retention 清除受控 payload，但必须保留 ID、时间、关系、code、hash、redaction state 和清除记录，保证历史失败仍可解释。

### 19.2 跨层接入和失败规则

- `arcwise-contracts` 拥有上述 schema、枚举和 JSON Schema snapshot；各语言 binding 只能生成，不得各自定义诊断模型。
- `arcwise-observability` 拥有 context propagation、schema validation、redaction、local diagnostic store、query API、exporter 和 health projection；所有领域模块只能通过它创建/结束诊断。
- Runtime reducer 在提交领域 failure/termination 时写入其 diagnostic refs；Tool、LLM、Sandbox、Voice、Policy、Storage、Protocol 和 Team 模块必须让每次 attempt 与相应 Ledger/Trace event 双向可达。
- 客户端和 helper 把公共 context 通过版本化 protocol header 传递；本地 UI、native I/O 和 bridge failure 也必须生成关联 diagnostic。客户端不得以网络日志替代 Runtime 诊断，Desktop 不得把私有 license/update telemetry 混入公共诊断流。
- `diagnostic` exporter 或展示投影失败不得改写领域结果，但必须产生本地 health record、递增 metric，并让诊断查询显示 exporter failure；schema、redaction 或关联完整性失败不得静默丢弃记录，调用方必须收到 typed failure。required audit/ledger failure 始终按其领域 policy fail closed。
- 诊断事件不得驱动状态机、隐式 retry、provider fallback 或权限决策。重试只可由已解析 policy 启动，并为每个 attempt 建立新的 child diagnostic；最终成功不得覆盖前序失败。

Phase 0 当前已启用的实现仍遵守“四个真实 crate”的边界：公共 `DiagnosticId`、`TraceId`、`DiagnosticContext`、operation/stage/status 枚举和查询结果由 `arcwise-contracts` 定义；append-only diagnostic store 暂时是 `arcwise-runtime` 的内部模块，不提前创建空的 `arcwise-observability` crate。Engine 构造时必须显式取得一个 `DiagnosticStore`，调用方不能退化为无诊断运行；TUI/后续 Desktop 生产装配必须给它持久化路径，内存 store 只用于测试。

当前 diagnostic store 使用独立的 SQLite schema v2。主诊断流只追加 `started`、单一 terminal 和 payload-retention tombstone 事件，查询结果由事件 fold 得到；独立 health 流只追加 context、schema、redaction 和 exporter failure。两条流使用不同的表，主流即使出现无法解析的记录，health 查询仍必须可用。v1 store 打开时在一个事务内新增 health 表并升级版本，既有主流记录保持不变；未知版本或缺失 v2 表直接失败。store 可按 diagnostic、trace、Thread/Run/Turn、call/resource、operation/stage/status、error/cause 和时间过滤主流，也可按 health ID、component、stable error code、context、resource 和时间查询 health；health 记录总数提供本地单调失败计数。两条流都不更新或删除旧记录，也不成为可重放的领域事实源。payload 清理只移除受控 `PayloadRef`，保留 hash、关系和 tombstone；重启后查询语义不变。

Phase 0 的机器可审阅 Trace 由 Canonical Event Ledger 中目标 Run 的真实领域事件确定性投影，保留 event ID、sequence、commit position、Run/Turn/Message/ModelCall/ToolCall/Artifact 引用、事件类型和前一事件 hash，并对有序记录计算自验证 state hash。结构化日志由 append-only diagnostic store 的真实查询结果投影，保留关联 ID、阶段、状态、时间、attempt、稳定错误类别和外部副作用状态，并独立计算 state hash。两种导出都不得包含 Message、Source、Tool result、provider response 或 credential 正文，也不得由场景名称、测试断言或固定计数伪造。

本切片已接入 Model attempt、Tool validation/execution 和 Provenance validation。调用方通过 `submit_text_with_context` 显式传入 context，Runtime 校验并补齐本次生成的 Thread/Run/Turn/call/command ID；普通 `submit_text` 为单进程调用生成新的 trace。Tool validation、Tool execution、第二次 Model call 和 Provenance validation 是首个 Model attempt 的受测子操作；父操作不能在仍有 started 子操作时结束。终态只在对应 Ledger terminal event 成功提交后写入 diagnostic stream，并保存相关 event ref；正文不写诊断。恢复流程在提交 `RunRecoveryAborted` 后按子到父顺序把未结束操作标记为 `abandoned`，保留 `outcome_unknown`，迟到 worker 不得再追加第二个终态。

进程内 diagnostic health boundary 也已启用：缺失或冲突的 `DiagnosticContext`、无法 fold 的主流 schema，以及 redaction/exporter adapter 失败，都会先追加带独立 health ID 的固定安全记录，再把同一 ID 和 stable `ErrorCode` 返回调用方。adapter 原始错误不进入 health record 或返回错误；成功的 guarded operation 不产生失败记录。当前尚未启用跨进程 context header、真实诊断 exporter、授权 bundle 和 TUI/Desktop 诊断入口，因此不能据此把完整 `E2E-OBS-003` 标为通过。

### 19.3 用户和运维查询

公共 SDK 提供只读 `diagnostics.query`、`diagnostics.get_tree` 和两步诊断导出。TUI 至少能从 Run、ToolCall、ModelCall 和 typed error 打开诊断树；Desktop 的 Run/Trace Inspector 显示 stage、attempt、耗时、stable code、安全摘要、cause chain、关联 Ledger/Trace refs 和 payload 是否已被 retention 清除。诊断视图不得向无权主体透露 prompt、credential、私有 capability 内容或 Source 正文。

导出预览不是一个大概估算，而是一份不可变执行计划：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticExportCategoryPlan {
    pub category: DiagnosticCategory,
    pub required: bool,
    pub record_count: u64,
    pub estimated_bytes: u64,
    pub omission_reason: Option<StableReasonCode>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticExportPlan {
    pub plan_id: DiagnosticExportPlanId,
    pub selected_object_refs: Vec<DiagnosticResourceRef>,
    pub time_range: ClosedOpenTimeRange,
    pub categories: Vec<DiagnosticExportCategoryPlan>,
    pub as_of_ledger_commit_position: CommitPosition,
    pub as_of_diagnostic_position: DiagnosticPosition,
    pub estimated_bundle_bytes: u64,
    pub permission_snapshot_hash: Sha256Digest,
    pub redaction_policy_ref: ResolvedPolicyResource,
    pub redaction_policy_hash: Sha256Digest,
    pub expires_at: Timestamp,
    pub plan_hash: Sha256Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticBundleReceipt {
    pub plan_id: DiagnosticExportPlanId,
    pub plan_hash: Sha256Digest,
    pub bundle_digest: Sha256Digest,
    pub manifest_hash: Sha256Digest,
    pub created_at: Timestamp,
}
```

preview 固定选择对象、时间范围、required/optional 类别、每类数量、预计大小、Ledger/诊断水位、权限快照、脱敏规则和 plan hash。execute 只能读取计划允许且不晚于相应水位的记录，不能顺手加入后来出现的对象或扩大时间范围。执行前重新验证 plan hash、有效期、权限和内容 revision；权限、正文、选择范围或脱敏策略发生变化时返回 stale failure，要求重新预览，不能静默缩小或扩大后继续。required 类别缺失、脱敏失败或输出清单与 plan 不一致时不生成可交付 bundle。

诊断默认只保存在本机。生成本地 bundle 不等于同意上传；发送给支持服务或任意远端必须是另一项显式用户动作，授权中绑定 exact `bundle_digest`、目标和一次性用途。任何后台 telemetry、崩溃上报或 license/update 服务都不能复用本地导出同意。retention 可以删除受保护 payload，但必须留下 diagnostic/event/resource ID、时间、稳定错误码、关系、hash、redaction state 和 tombstone；被删除的正文不得由搜索索引、缓存或 bundle 恢复。搜索或诊断 projection 失败必须可见，但不能把已经提交的 Run 成功改成失败，也不能把失败改成成功。

结构化字段：

```text
trace_id, run_id, turn_id, session_id, artifact_id, artifact_revision_id,
event_id, event_sequence, event_hash, projection_version, checkpoint_sequence,
command_id, client_instance_id, commit_position, client_ack_position,
ledger_head_position, session_summary_projection_position,
expert_ref, model_call_id, tool_call_id, source_id,
team_ref, team_run_id, member_id, member_run_id, handoff_id,
interaction_id, interaction_kind, capability_group_id, interceptor_ref,
voice_session_id, audio_stream_id, audio_segment_id, stt_call_id, tts_call_id,
voice_ref, audio_format, audio_sequence, transcript_revision_id,
voice_milestone_kind, spoken_brief_id, playback_offset_ms, barge_in_reason,
search_as_of_commit_position, search_indexed_through_commit_position,
search_readiness, search_complete, search_projection_state_hash,
setting_key, setting_source, setting_revision, settings_hash,
notification_id, notification_deduplication_id, notification_channel,
diagnostic_export_plan_id, diagnostic_export_plan_hash, diagnostic_bundle_digest,
client_synchronization_state, client_projection_state_hash,
session_control_lease_id, session_control_lease_generation,
helper_supervisor_state, helper_restart_attempt, client_draft_store_status,
base_agent_policy_ref, base_agent_policy_hash, prompt_assembly_hash,
sandbox_id, sandbox_provider_ref, sandbox_profile_hash, image_digest,
artifact_role, artifact_status, artifact_audience,
client_kind, client_version, runtime_version, protocol_version,
event_type, sequence, status, duration_ms, error_code
```

关键指标：

- Run 成功率、失败阶段和耗时；
- Event Ledger append/fold/replay/checkpoint 校验失败与 projection lag；
- Model Context token 预算、压缩/offload 次数、lineage coverage 和失败；
- HITL 等待时长、过期/重复响应、resume/cancel 结果；
- Interceptor observer/mutator 耗时、proposal rejection 和 replay mismatch；
- Voice Session 启停/失败、STT final latency/word error eval、Brief compose/validate latency、milestone coalescing、TTS first-audio latency、播放完成/打断、audio backpressure 和 alignment coverage；
- provider/tool error 与 retry attempts；
- Base Agent Policy 解析/hash/provider support 失败、package 指令冲突和 prompt assembly 版本分布；
- WASI/out-of-process extension ABI、签名、schema 和 capability negotiation 失败；
- Sandbox 启动耗时、violation、资源超限、销毁失败与 host-execution 授权；
- intermediate 数量/字节、rejection、retention、deliverable 晋级和悬空引用；
- origin coverage、factual evidence coverage、unsupported claims；
- lineage query depth/rows/truncation、root closure failure、projection watermark/lag/rebuild 和 SQLite/DuckDB parity（启用时）；
- protocol parse/sequence/compatibility failure；
- helper crash 和 restart；
- search projection readiness、watermark、rebuild/cleaning failure 和 permission recheck failure；
- setting revision conflict、Run settings resolution/hash 和被阻止的启动；
- notification intent deduplication、delivery attempt/failure 和 adapter restart；
- diagnostic export preview/execute mismatch、redaction failure、retention tombstone 和 explicit disclosure；
- client projection stale/invalid、replay/rebuild、control lease rejection、helper validation/restart 和 draft-store failure；
- TUI/Desktop provenance parity；
- Team member success、handoff count、budget usage、synthesis coverage；
- compaction 与 export 后 lineage 完整率；
- Expert/Tool/Skill/Model 版本分布。

稳定错误 code：

```text
CAPABILITY_NOT_FOUND
CAPABILITY_VERSION_CONFLICT
CAPABILITY_GROUP_INVALID
CAPABILITY_EXPANSION_FORBIDDEN
BASE_AGENT_POLICY_MISSING
BASE_AGENT_POLICY_HASH_MISMATCH
PROMPT_ASSEMBLY_CONFLICT
MODEL_CONTEXT_BUDGET_EXCEEDED
MODEL_CONTEXT_COMPRESSION_FAILED
MODEL_CONTEXT_LINEAGE_INCOMPLETE
PROVIDER_SYSTEM_POLICY_UNSUPPORTED
COMMAND_IDEMPOTENCY_CONFLICT
COMMAND_RESULT_NOT_COMMITTED
EVENT_COMMIT_POSITION_INVALID
EVENT_ACK_INVALID
EVENT_REPLAY_GAP
EVENT_ID_CONFLICT
CLIENT_CURSOR_AHEAD_OF_LEDGER
CLIENT_PROJECTION_STALE
CLIENT_PROJECTION_INVALID
CLIENT_DRAFT_STORE_FAILED
EVENT_SEQUENCE_INVALID
EVENT_HASH_CHAIN_INVALID
EVENT_FOLD_FAILED
PROJECTION_CHECKPOINT_INVALID
PROJECTION_REDUCER_VERSION_MISMATCH
ANALYTICAL_PROJECTION_LAGGED
ANALYTICAL_PROJECTION_INVALID
ANALYTICAL_PROJECTION_REBUILD_FAILED
SEARCH_PROJECTION_FAILED
SEARCH_PERMISSION_RECHECK_FAILED
SEARCH_INDEX_CLEANUP_FAILED
SESSION_SUMMARY_SNAPSHOT_INVALID
SESSION_SUMMARY_PROJECTION_LAGGED
SESSION_SUMMARY_PROJECTION_FAILED
INTERCEPTOR_ORDER_INVALID
INTERCEPTOR_MUTATION_REJECTED
INTERCEPTOR_REPLAY_MISMATCH
DIAGNOSTIC_CONTEXT_INVALID
DIAGNOSTIC_SCHEMA_INVALID
DIAGNOSTIC_REDACTION_FAILED
DIAGNOSTIC_ASSOCIATION_INVALID
DIAGNOSTIC_STORE_FAILED
DIAGNOSTIC_EXPORTER_UNAVAILABLE
DIAGNOSTIC_EXPORT_PLAN_STALE
DIAGNOSTIC_EXPORT_SCOPE_MISMATCH
DIAGNOSTIC_REMOTE_CONSENT_REQUIRED
SETTING_REVISION_CONFLICT
SETTING_RESOLUTION_CONFLICT
NOTIFICATION_INTENT_INVALID
SESSION_CONTROL_LEASE_REQUIRED
SESSION_CONTROL_LEASE_STALE
RUNTIME_HELPER_SIGNATURE_INVALID
RUNTIME_RESTART_EXHAUSTED
INTERACTION_NOT_FOUND
INTERACTION_RESPONSE_INVALID
INTERACTION_EXPIRED
RUN_RESUME_CHECKPOINT_INVALID
EXTENSION_ABI_INCOMPATIBLE
EXTENSION_SCHEMA_INVALID
TEAM_MEMBER_NOT_FOUND
TEAM_HANDOFF_NOT_ALLOWED
TEAM_MEMBER_FAILED
TEAM_BUDGET_EXCEEDED
TEAM_SYNTHESIS_INCOMPLETE
MODEL_UNAVAILABLE
VOICE_SNAPSHOT_MISSING
VOICE_PROVIDER_UNAVAILABLE
VOICE_AUDIO_PERMISSION_DENIED
VOICE_AUDIO_DEVICE_LOST
VOICE_AUDIO_CHANNEL_FAILED
VOICE_AUDIO_SEQUENCE_INVALID
VOICE_AUDIO_FORMAT_CHANGED
VOICE_AUDIO_BUFFER_OVERRUN
VOICE_ECHO_CONTROL_UNAVAILABLE
VOICE_STT_FAILED
VOICE_TRANSCRIPT_FINALIZATION_FAILED
VOICE_BRIEF_VALIDATION_FAILED
VOICE_TTS_FAILED
VOICE_ALIGNMENT_INVALID
VOICE_PLAYBACK_ACK_INVALID
TOOL_ARGUMENT_INVALID
TOOL_EXECUTION_FAILED
EXTERNAL_OPERATION_OUTCOME_UNKNOWN
SANDBOX_PROVIDER_UNAVAILABLE
SANDBOX_PROFILE_UNENFORCEABLE
SANDBOX_START_FAILED
SANDBOX_POLICY_VIOLATION
SANDBOX_RESOURCE_EXCEEDED
SANDBOX_OUTPUT_INVALID
HOST_EXECUTION_NOT_AUTHORIZED
SOURCE_CAPTURE_FAILED
EVIDENCE_REFERENCE_INVALID
LINEAGE_REFERENCE_INVALID
LINEAGE_CYCLE_DETECTED
LINEAGE_ROOT_CLOSURE_INCOMPLETE
PROVENANCE_COVERAGE_INCOMPLETE
SOURCE_ACCESS_DENIED
PROTOCOL_INCOMPATIBLE
PROTOCOL_MESSAGE_INVALID
PROTOCOL_SEQUENCE_INVALID
RUNTIME_HELPER_EXITED
RUNTIME_BUILD_MISMATCH
ARTIFACT_PUBLICATION_FAILED
ARTIFACT_STATE_TRANSITION_INVALID
ARTIFACT_ROLE_INVALID
ARTIFACT_IMPORT_FAILED
ARTIFACT_INTERMEDIATE_UNVALIDATED
PACKAGE_MANIFEST_INVALID
PACKAGE_IDENTITY_CONFLICT
PACKAGE_SIGNATURE_INVALID
PACKAGE_PUBLISHER_UNTRUSTED
PACKAGE_DEPENDENCY_MISSING
PACKAGE_DEPENDENCY_CYCLE
PACKAGE_DEPENDENCY_CONFLICT
PACKAGE_REVOKED
PACKAGE_INSTALL_FAILED
REGISTRY_METADATA_INVALID
REGISTRY_METADATA_EXPIRED
CAPABILITY_ADMISSION_PROOF_INVALID
CAPABILITY_ADMISSION_PROOF_EXPIRED
```

商业客户端的登录、购买和账户错误如 `DESKTOP_LICENSE_REQUIRED` 属于私有客户端域，不进入公共 Runtime error enum。公共 `CAPABILITY_ADMISSION_PROOF_*` 只表示提供给 resolver 的最小签名证明无法激活 exact package，不表达价格、账户或支付状态。

## 20. 构建与发布

Arcwise 将端到端自动化作为纵向切片和发布的强制门禁。规范、覆盖模型、Harness、CI 分层及 Phase 0 required 场景见 [`e2e-testing.md`](e2e-testing.md)。每个已激活功能必须通过稳定的功能 ID 到场景 ID 映射证明成功、失败与恢复语义；代码覆盖率不能替代领域状态、Ledger、typed termination 和 Provenance 断言。

### 20.1 公共发布

- public release pipeline 是公共发布 metadata 与顺序的唯一 owner；release manifest 固定所有 artifact exact version/digest、schema/protocol version、image lock、SBOM 和 compatibility matrix；
- 独立发布 Rust Runtime SDK、TUI、`arcwise-runtime`、`arcwise-sandboxd`、`arcwise-voice`、窄 Swift Apple bridge、固定 sandbox image lock、schema/audio bundle 和 extension SDK；
- 每个发布包含版本、checksum、SBOM 和 protocol compatibility matrix；
- CI 必须通过 `cargo fmt --check`、Clippy `-D warnings`、workspace tests、schema snapshot diff、protocol conformance、dependency license/advisory 和 forbidden-unsafe 检查；
- Run/Artifact/Thread Context/Voice Session 状态机使用 property tests 验证非法迁移、重放确定性、并发冲突和崩溃恢复；
- Package conformance 使用 canonical manifest、签名/trust、依赖图、TUF、revocation、原子安装和 authorization proof fixtures 验证解析确定性、攻击拒绝与崩溃恢复；
- Voice conformance 使用固定 PCM/transcript/alignment fixtures 验证 chunk 边界无关性、final transcript 唯一性、milestone 去重、Brief 来源覆盖、TTS text hash、barge-in offset 和 audio channel backpressure；
- `arcwise-sandboxd`、Apple bridge、Apple Containerization dependency、guest kernel/rootfs 和 OCI image 全部 pin digest/version，并进入 SBOM 与签名清单；
- DuckDB analytical projection 启用时，DuckDB/Rust client/extension 版本、benchmark fixture、SQLite parity、projector crash/rebuild 和 migration tests 全部进入 release gate；未启用时发行包不得预装 DuckDB 占位依赖；
- TUI 与 helper 对同一 fixture 生成相同 Artifact hash；
- schema breaking change 必须增加 major protocol version；
- persisted data migration 与 runtime release 同步测试。

### 20.2 私有 macOS 发布

- 私有 CI 只拉取经过校验的公共 release artifact；
- Rust `arcwise-runtime`、`arcwise-sandboxd` 和 Apple bridge 作为 exact public release 的签名 bundle resources，不在私有 CI 中打补丁、重编译或与其他 release 混用；vendor bundle 必须逐项验证 public manifest/checksum/signature/SBOM；
- App、helper、update manifest 都使用签名与 notarization；
- 运行协议 conformance、client projection replay/hash、加密草稿、单 owner、generation-fenced control lease、有界 helper restart、语义/辅助功能 parity、Keychain、helper crash、microphone permission/device loss、barge-in 和 Voice UI tests；
- 自动更新必须支持签名验证、失败回滚和明确错误。

### 20.3 私有能力包发布

- 独立构建 Expert/ExpertTeam/Skill/Tool packages，不经过 Desktop App 构建任务；
- 每个 package 包含 canonical manifest、逐文件 hash、dependency lock、content hash、Ed25519 publisher signature 和 compatibility range；
- private Registry 与公共 Registry 使用同一 Package/lock schema 和 TUF 元数据验证；Registry download entitlement 不能替代 publisher signature 或 Runtime contract 校验；
- private evals 不进入交付包；CI 只发布通过 provenance、handoff、budget 和 failure-policy tests 的 artifact；
- registry entitlement client 只处理账户、catalog/download 和签名 proof 获取；Runtime 仍按公共 schema 解析包并只校验最小 authorization proof；
- 撤销 package 时发布签名、只追加的 exact ref 记录并保留历史 hash 和 metadata，使旧 Session/Trace 仍可解释；禁止用新内容覆盖旧版本。

### 20.4 跨仓库变更顺序

1. 公共仓库新增向后兼容 schema 或创建新 protocol version。
2. 发布 public prerelease artifact 和 generated contract。
3. 私有 macOS client 与私有 capability packages 分别通过 conformance tests。
4. 发布公共 stable runtime。
5. 发布兼容的 signed commercial packages。
6. 更新私有 pinned runtime 并发布 Desktop。

禁止先在私有仓库依赖未发布字段，再回头补公共协议。

## 21. 实施阶段

### Phase 0：最小文本闭环

- 建立 4-crate Rust 2024 workspace，pin toolchain/Cargo.lock，启用 lint；
- 在 `arcwise-contracts` 定义首条闭环实际使用的 ID、command、event 和 typed error；
- 在 `arcwise-runtime` 内实现 E/T/C/S/L/V 六个 module、单 owner reducer 和 SQLite append-only ledger；
- 接入一个支持显式 cancellation token 的 OpenAI-compatible LLM provider；provider 使用 SSE `start -> delta* -> end`，Runtime 负责 Unicode-safe durable delta；Tool 可使用 Snapshot 固定的有限安全重试，模型重试、fallback 和 provider catalog 暂不实现；
- TUI 使用真实全屏进程入口和进程内 Runtime 提交文本，显示 Run 状态、最终文本、Tool 结果、范围来源和显式错误；PTY 场景验证 Unicode 输入、resize、命令搜索、退出恢复和持久 Ledger/diagnostic 结果；
- 定义最小 `LineageNode`、`DerivationEdge` 和 selector mapping；最终文本的每个范围至少映射到 UserInput、ModelGeneration 或 ToolObservation origin，并能通过 `lineage.ancestors` 递归到合法 root；引用未知 origin、出现 cycle 或 root closure 不完整时拒绝发布；
- 用确定性 fake provider 完成端到端测试。
- 建立 `docs/e2e-testing.md` 定义的黑盒 harness，以 `docs/e2e-coverage.json` 维护覆盖账本，并生成机器可读报告和 Phase 0 全部 required 场景证据；

验收：`E2E-RUN-*`、`E2E-FAIL-*`、`E2E-PROV-*`、`E2E-REC-*`、`E2E-KEY-*`、`E2E-MIGRATE-*`、`E2E-REPLAY-*`、`E2E-CMD-*` 和 `E2E-OBS-*` 的 Phase 0 required 场景全部通过；一次无工具 Run 和一次单 Tool Run 可完成、失败或取消；杀进程后能从 ledger 重建相同 Run/Message 投影；正文密钥不会进入数据库或备份，旧 schema 的迁移失败会回滚并停止写入；工具参数错误、provider 错误、存储错误和来源校验错误均不能表现为成功；没有为后续能力创建空 crate。

### Phase 1：让单 Agent 闭环可靠

- 完成流式 backpressure、timeout、取消和 provider protocol failure 矩阵，并在已有 Tool attempt events 上增加模型有限重试、deadline 与 token/cost budget 联合裁决；
- 允许模型在同一 Run 中连续多轮请求 Tool，并在每轮边界保存可恢复的完整 Tool 对话和 lineage；
- 增加多 ToolCall 的一对一 call/result 关联，不用单个 Step 覆盖多个结果；
- 增加 `allow/deny/ask`、持久 PendingInteraction 和 checkpoint resume；
- 增加最小 Artifact sealing，以及 deliverable validation/publish 状态；
- 增加一个隔离 Tool 的真实用例，再据此定义 `SandboxProvider` contract；
- 完成 Runtime Base Agent Policy 装配和 hash；
- 保持公共 Rust command/event interface 可由 TUI 进程内调用；helper transport 延后到 Desktop 切片，不为路线图预建空进程边界。

当前已激活并通过 `E2E-RUN-002`、`E2E-RETRY-001/002`、`E2E-TOOL-001`、`E2E-HITL-001/002/003/004` 与 `E2E-ART-002` 的纵向切片包括：Model/Tool 有限重试、逐 attempt 终态和诊断、用量未知的诚实表达、token/cost/deadline fail-closed 门禁、外部副作用 `outcome_unknown` 的查询/人工补录/放弃/恢复、同一 Run 内连续多轮 Tool、按轮保存并回送完整 Tool 历史、任意轮次的持久确认和重启恢复、单次 Model 响应内多 ToolCall 的整批预检查与逐项 call/result/lineage 关联、checkpoint resume 和 TUI 逐项确认界面，以及最终文本的独立 Artifact payload、不可重复封存、显式状态链和 canonical publication gate。完整授权范围与 Desktop 确认界面、批次逐项取消选择、参数 revision、max turns/Tool calls、Artifact candidate/revision family/更正/导出、真实隔离 Tool 等其余项目仍未激活，不能因 Phase 1 已进入实施就声称完成。

验收：带多个 ToolCall 和一次 `ask -> pause -> restart -> resume` 的 Run 可重放；重复 command 幂等；外部副作用结果未知时显式停在 `outcome_unknown`；published deliverable 的 origin coverage 完整。

### Phase 2：当前 macOS UI

- SwiftUI App shell：`WindowGroup + NavigationSplitView + Inspector + Settings`；
- system Liquid Glass toolbar/sidebar/inspector；
- RuntimeClient、helper supervisor、mock events；
- client projection checkpoint/state hash、本地加密草稿和 stale/invalid/incompatible 状态；
- Conversation、Composer、Run progress、Settings；
- 单 Runtime owner discovery、签名/hash/version 校验、有界 helper restart 和 replay 后解锁；
- 多窗口 Session control lease generation fencing、显式 transfer 和 read-only state；
- 与 TUI 共享的 semantic action/error/provenance fixtures，以及 VoiceOver/键盘/无颜色 parity；
- 原生 permission/external-execution sheet、持久等待状态和重启后 resume；
- AVFoundation NativeAudioController、microphone permission、Voice control mock states 和 framed socketpair transport；
- Keychain broker 和项目目录授权；
- Rust `arcwise-sandboxd`、窄 Swift Apple bridge、Apple Containerization strong-vm provider、固定 OCI image digest、Sandbox candidate staging/capture 与公共 Artifacts import/sealing。

验收：Apple Silicon Mac 上可启动签名 helper 和 strong-vm sandbox，通过 mock/real fixture 完成全交互流程；断线、缓存损坏、第二 writer、旧 lease command、签名/version 不兼容、断网、越界写、资源超限、恶意 symlink 和 provider 不可用都产生可诊断硬失败，不自动继续 Run、不执行宿主回退。TUI/Desktop 在相同水位的状态、动作、错误和 Provenance 语义一致。

### Phase 3：Provenance 全链路

- Source/Evidence/Trace DAG、Canonical Data Lineage Graph、OutputArtifact、publication validator；
- 完成 `ancestors`、`descendants`、`paths`、selection-level `explain`、权限裁剪和 lineage export；
- 用生产规模 fixture 对 SQLite lineage projection 做冷/热查询 benchmark；只有已定义 SLO 不满足且 DuckDB 显著改善目标 workload 时，才启用可重建 DuckDB analytical projection；
- `TemporalRange`、spoken text/audio alignment 和 UserAudio/STT/TTS origin；
- intermediate -> deliverable 晋级链、Sandbox execution provenance 与 Artifact retention；
- TUI `[S1]`/`/trace` 来源导航；
- macOS `TraceableTextView`、RangeMap、Trace Inspector、Source Preview；
- TUI/Desktop provenance parity fixtures。

验收：两种客户端查询同一 Artifact 得到相同 origin/evidence；macOS 任意 selection 可精确映射，TUI 可按 block/range 查询；未验证中间产物无法发布为最终交付。

### Context 纵向切片：长期记忆与模型输入

- 实现 Thread Context append-only revision、expected revision conflict、分支 copy-on-write、ACL、secret 拒绝和首次类别授权；
- 实现只产生 proposal 的记忆抽取与后台反思，proposal 保留 exact 原始 revision/range、抽取资源版本和 input hash；
- 让 Search projection 索引有效 Context revision，并提供 watermark、readiness、complete、state hash、权限复核和可重建语义；
- 实现 recall query/result/adopted/omitted 事件，以及先记录采用再固定 `ModelContextSnapshot` 的顺序；
- 实现确定性 Model Context 装配、token budget、带来源摘要和 offload；
- 通过 `E2E-CTX-*` 与 `E2E-MCTX-*` 的成功、拒绝、索引不完整、修订失效、重启和 lineage 场景。

验收：一条用户消息中的约束可以被提议、确认、写入、索引，并在后续任务中以准确 revision 被召回和采用；任一步失败都不会留下正式半状态，修改/删除/撤权后旧候选不能进入模型，结果能回到原文范围且不会把记忆冒充外部证据。

### Phase 4：实时语音闭环

- streaming VAD/STT、final transcript sealing 和 transcript correction lineage；
- meaningful milestone/coalescing policy、Spoken Brief composer 与 validation gate；
- streaming TTS、word/time alignment、playback acknowledgement 和 barge-in；
- macOS Voice control、transcript、audio source timeline、retention settings 和 VoiceOver；
- TUI voice status/transcript/source navigation 与可选 public audio adapter；
- audio privacy、device loss、provider failure、backpressure 和 restart conformance tests。

验收：开启 Voice Session 后，用户可实时说话；每个配置的完成阶段只生成一次有来源短总结并经 TTS 播放；打断能立即停播且不会谎报 Tool 取消；任意已听音频范围可回到 spoken text、milestone、origin/evidence 和 TTS call。

### Phase 5：Expert/ExpertTeam 生态与商业能力

- Expert/ExpertTeam registry、Team Orchestrator、semver resolution、resource lock；
- member run、handoff、shared memory、failure policy 和 synthesis provenance；
- 公共 package publishing；
- 独立私有 capability repository/registry 与 Desktop entitlement client；
- 签名更新和用户同意的诊断导出。

验收：公共与私有 ExpertTeam 都通过同一 Runtime 执行；每个成员、handoff 和 synthesis 可追踪；license 失败不影响公共核心正确性。

### Phase 6：未来 Windows

- Windows UI ADR；
- C# generated protocol types 与 conformance client；
- WinUI 3/Fluent UI、Credential Manager、签名更新；
- 与 macOS/TUI 的 Artifact/Trace parity。

在 Phase 2-5 完成前不启动 Windows UI 实现。

## 22. 第一版明确不做

- 不公开 macOS 或 Windows GUI 源码。
- 不把核心 Runtime、Provenance 或 extension contracts 闭源化。
- 不在公共仓库加入 license checks 或 proprietary service credentials。
- 不把闭源 ExpertTeam 源码放进 Desktop UI 仓库或公共仓库。
- 不声称下发到本机的闭源团队包具有绝对保密性。
- 不做 Web、Electron、Catalyst、Flutter 或共享跨平台 Desktop UI。
- 不做自治多 Agent 社会或无限递归委派。
- 不允许模型在 Run 中动态安装能力、创建任意 Expert 类型或扩大 `RunSnapshot` 权限。
- 不把 Local/host workspace 作为需要隔离执行的默认后端。
- 不建设远程多租户资源共享控制面；第一版只保留可版本化的本地 principal/resource policy contract。
- 不用向量相似度自动制造来源关系。
- 不用单一“可信分数”替代 evidence coverage。
- 不提供远程多租户控制面或云同步。
- 不做后台常听、wake word、speaker identity authentication 或声纹库。
- 不播放尚未封存和验证来源的逐 token TTS，不接受没有 canonical transcript 的 audio-only Agent 输出。
- 不把“用户打断播放”自动解释为 Tool 已取消或外部副作用已回滚。
- 不允许 provenance 失败后降级为无来源答案。
- 当前不实现 Windows UI，只保留公共协议兼容性。

## 23. 关键架构决策

| 决策 | 结论 | 原因 |
| --- | --- | --- |
| 产品模型 | 开放核心 + TUI OSS + Desktop proprietary | 保留社区生态，同时形成桌面商业产品 |
| 仓库边界 | 公共与私有物理分仓 | 降低源码泄漏和错误依赖风险 |
| 执行内核 | 单一公开 Rust 2024 Agent Runtime | 类型安全、单二进制交付，并防止版本语义漂移 |
| 物理拆分 | Phase 0 只建四个真实 crate；逻辑 owner 先以内部分层实现 | 先守住职责，再由真实复用、安全或发布需求触发拆包，避免空框架 |
| 公共合同 owner | `arcwise-contracts` 是 public ID/command/event/error/schema 的唯一 Rust 源 | 防止 crate、Swift、TypeScript 或 C# 各自发展领域模型 |
| Runtime/Events 分工 | Runtime 决定领域迁移并产出 proposal；Events 负责 admission、原子提交、幂等与 replay | 分开产品规则和可靠持久化，又禁止绕过 Ledger |
| Storage 分工 | 只拥有物理 transaction/blob/lock/migration/projection primitive | 数据库失败清楚可见，但存储层不偷偷制定领域规则 |
| SDK/Helper 分工 | SDK 是统一公开入口；Helper 只增加私有本地 transport/peer/handshake | 进程内与子进程路径共享结果语义，不产生 Desktop 后门 |
| 客户端 owner | TUI/Desktop 只拥有交互、只读投影和本地 presentation state | 保持原生体验，同时禁止客户端数据库、领域判断和自行发布 |
| Agent 约束 | versioned Base Agent Policy + Rust enforcement | 把行为思想注入模型，同时不把安全寄托在 prompt 上 |
| 客户端协议 | 公开、版本化 NDJSON-RPC；用户私有 Unix socket / future named pipe | 支持单 store owner 与多客户端，且不暴露 TCP listener |
| TUI 集成 | 默认同进程 Rust SDK | 低延迟、易调试，helper 用 parity tests 保证一致 |
| Desktop 集成 | 签名 public Rust helper；连接或创建唯一 store owner | 隔离 UI 与 Runtime，避免第二 writer 和 TCP listener |
| 客户端状态 | 领域投影与本地 presentation state 分离；草稿独立加密 | 缓存和草稿可恢复，但不会变成第二事实源或未发送输入 |
| Helper 监管 | 签名/hash/version 校验 + 有界重启 + 重放后再解锁写入 | 断线不显示伪当前状态，也不自动继续未完成 Run |
| 多窗口写入权 | 服务端 generation-fenced Session lease | 原子移交写入权，并拒绝旧窗口迟到或重试的 mutation |
| 客户端一致性 | 相同状态、动作、错误和来源语义；平台使用原生交互与辅助功能 | 允许布局不同，但不允许 Desktop/TUI 正确性或可访问性缩水 |
| 扩展 ABI | 声明式包 + WIT/WASI + out-of-process | 避免不稳定 Rust dylib ABI 和第三方代码污染内核 |
| 专家模型 | 声明式能力组合 | 可版本化、可审计、支持公共/私有包 |
| 团队模型 | 公共 ExpertTeam Orchestrator + 公私有 Team packages | 保持执行语义公开，允许专有团队内容商业化 |
| 闭源团队仓库 | 独立 `arcwise-commercial-capabilities` | 与 UI、Runtime 分离，降低泄漏和耦合风险 |
| 来源模型 | Origin/Evidence 分离 | 不把模型生成伪装成事实证据 |
| 历史模型 | Session Tree + linear Thread + Trace DAG + Data Lineage DAG | 分别表达对话聚合、执行过程和数据内容的多输入派生 |
| 事件模型 | Profile/Workspace/Session/Thread scoped Canonical Event Ledger + deterministic projections | 让机器通用设置、Workspace 状态、Session 生命周期和 Thread 执行共享真相且各自有序 |
| Thread ctx | 追加写、版本化、expected revision、分支 copy-on-write、namespace 权限且拒绝 secret 正文 | 跨 Turn 持久化对话状态，同时保持隔离、并发安全与来源可审计 |
| Model Context | 每次调用固定确定性 snapshot；输入预先分为 exact 必需、可摘要必需和可省略，压缩/offload 保留 lineage | 不把模型输入、Thread 长期记忆、Sandbox 文件和 Artifact 混为一体，也不在容量不足时静默截断 |
| 生命周期扩展 | Observer 只读；Mutator 受权、排序、记录并重校验 | 保留扩展性，同时阻止静默改写控制流、权限和来源 |
| 动态能力 | Group 只能激活 Snapshot 内子集 | 支持按需暴露能力，但禁止 Run 中扩权和版本漂移 |
| HITL | 持久 PendingInteraction + checkpoint resume | 人工确认和外部执行可重启、可审计、exactly-once |
| 实时语音 | 公共 `arcwise-voice` + 私有原生 Audio I/O | 核心 STT/TTS/milestone/provenance 语义公开，macOS 保持原生体验 |
| Voice 状态 | Voice Session、input、output、Run 与 Thread 分别迁移，终态原因 typed | 立即停录/停播不伪造任务、Tool 或会话已经停止 |
| 音频传输 | 有界版本化 binary frames；Ledger 只存 segment/hash/终态 | 保持实时吞吐，同时让缺帧、格式漂移和恢复失败可检测 |
| 分段播报 | validated Spoken Brief -> TTS | 每完成一个明确阶段就短总结，同时避免朗读未验证 token 和 chain-of-thought |
| 语音溯源 | transcript range + audio temporal range + alignment | 任意已听片段可回到 milestone、文字、Origin/Evidence 与 TTS call |
| Barge-in | 先停播放，再按 policy 处理 Run | 保持对话实时性，但不伪造 Tool cancellation 或 rollback |
| Sandbox | 公共 provider contract；macOS 首发 Apple Containerization strong-vm | 匹配 Apple Silicon/macOS 26，隔离任意代码并避免宿主权限继承 |
| Apple 平台桥 | 窄 Swift bridge，Rust 持有全部领域语义 | 使用官方 Swift-only API，同时保持核心与状态机全 Rust |
| 输出模型 | candidate + immutable Artifact；role/status/audience 三轴 | 清楚区分中间产物、最终交付、校验状态和可见范围 |
| macOS UI | SwiftUI + system Liquid Glass | 原生桌面体验与系统可访问性 |
| 产品配色 | 浅色矿物语义色系统 | 用中性画布突出专家、来源和证据，同时避免装饰性品牌色干扰高密度工作界面 |
| macOS 文本 | 窄 `NSTextView` bridge | 精确 selection，不污染 SwiftUI 状态架构 |
| Windows UI | 未来原生实现，不提前抽象 | 避免用假复用约束当前 macOS 产品 |
| 事实存储 | 无正文 SQLite Ledger + Session-keyed encrypted content-addressed payloads | 同时满足追加审计、原子引用和可验证永久删除 |
| 正文密钥 | 独立 key-store 只生成、包装、解包、销毁；权限由 Session/Policy 决定 | 数据库只保存 opaque ref，也不把 provider/Tool credential broker 混成正文密钥 owner |
| 永久删除 | Session 固定完整计划，各 owner 清理并回执，最后保留最少 deletion receipt | 不改写 Ledger 位置，也不让备份、索引或单组件回执冒充全部完成 |
| 数据迁移 | Storage 加密备份、迁移、完整性检查、失败回滚；领域 owner 提供解码/重建规则 | 迁移失败禁止继续写，也不能从备份恢复已销毁 key |
| 本地并发 | 单 Runtime store owner + Session client control lease + Thread active Run invariant | 支持 Desktop/TUI 只读并存、明确移交和分支后台并行，避免多 writer |
| 全文搜索 | SQLite keyed-token projection，命中后临时解密验证 | 默认使用 SQLite，同时不留下绕过 Session 删除密钥的明文副本 |
| 搜索完整性 | 每次查询返回目标水位、已索引水位、readiness、complete 和 state hash | 索引落后、重建、清理或失败时不能把空结果冒充“没有内容” |
| 设置解析 | Profile/Workspace revision + 单次任务值，激活时固定进 Run Snapshot | 保留最终值、来源与冲突，之后修改只影响新 Run |
| 通知投递 | committed event 派生持久去重 intent，客户端 adapter 只投递 | 重启不重复通知，投递失败也不改写任务事实 |
| 诊断导出 | 固定 preview plan 后精确执行；远程发送另行绑定 bundle digest 同意 | 防止预览后扩张范围，并保持诊断默认只在本机 |
| 分析查询 | SQLite projection 默认；DuckDB 仅作 benchmark-gated 可重建 projection | 保持单一事实源，同时为跨 Run 血缘审计和批量导出保留列式分析能力 |
| 状态所有权 | Session、Thread、Team Run、Member Run 和 Voice Session 各有唯一逻辑 owner | 允许异步工作并行，但所有状态变化仍能确定排序和重放 |
| 运行快照 | 激活前原子提交不可变 Run Snapshot | 防止执行中版本、设置、权限、预算或商业授权漂移 |
| 排队执行 | 入队固定输入和资源；前置 Run 结束后再锁定精确 Context 水位 | 既让后续任务看到前置结果，也不误收无关的新输入 |
| 流式消息 | provider token transient；Runtime 合并后的 Unicode-safe delta durable | 保持低延迟，同时保证崩溃后可重建且不伪造字符范围 |
| 自动重试 | 仅按 Snapshot 中有限规则，在能证明安全时重试 | 防止重复外部副作用、隐藏失败或无限消耗预算 |
| 恢复与续跑 | Ledger replay + Session checkpoint decision；等待交互可恢复同一 Run，其他终止后创建带 lineage 的新 Run | 不建 recovery database，不改写历史和预算，也不猜测未知外部结果 |
| Runtime 进程边界 | Phase 0 TUI 进程内调用；Desktop 切片才启用 public helper | 先验证真实闭环，避免空协议实现；启用后仍共享同一核心语义 |
| 第三方可执行扩展 | WIT/WASI 组件或独立进程均在 Sandbox worker；禁止第三方动态库进入 Runtime | 隔离崩溃、依赖和权限，阻止扩展取得内部可变状态 |
| 第一版程序执行 | 只允许 strong Sandbox，`TrustedHost` 保留但不可激活 | 隔离不可用时明确失败，不用宿主回退换取表面成功 |
| Sandbox 生命周期 | 每个 Run/Member Run 独立 lease，同一 lease 内顺序复用；并行 child 只通过封存引用合并 | 支持多步编译测试，同时隔离团队成员和并发写入 |
| Tool 外部影响 | 每个 attempt 固定 effect class、幂等 key 和真实副作用状态；unknown 阻止重试 | 防止断线后重复修改外部系统，也不让后一次成功覆盖前序风险 |
| 项目写回 | Sandbox 只产出候选变更，内置文件操作校验后原子写回 | 防止任意程序直接修改用户目录，并检测目标版本冲突 |
| Sandbox 联网与凭据 | 默认断网；明确目标经 broker 访问，凭据按单次请求注入 | 限制数据外发范围，避免秘密进入 guest、日志或历史 |
| Provenance 三层记录 | Ledger 记事实、Trace 记执行、Lineage 记内容派生 | 保持唯一真相，同时让运行诊断和内容解释各自清晰 |
| 文字范围 | exact content 上的半开 Unicode code-point range，不做规范化 | 跨 Rust/Swift/TUI 稳定定位中文、组合字符和 emoji，不把字节位置冒充字符位置 |
| Source 身份 | Provenance Source Capture 复制、hash、封存后建立稳定 Source ID + 不可变 revision | adapter 不能自行建立可信事实，原文件或网页变化也不让旧结果漂移到新内容 |
| 发布事务 | sealed revision 两阶段编译/校验，终态事件原子提交 | Origin 永远严格，Evidence 按 Expert 合同，失败不能留下部分发布 |
| Artifact 修订 | candidate 非 Artifact；sealed revision 不可变，晋级和更正创建新 revision | 保留采用链、旧版本和拒绝原因，防止改标签或覆盖历史 |
| Provenance 导出 | Provenance 固定范围并生成可读报告 + RFC 8785 manifest + SHA-256 文件清单；独立验证与签名状态显式 | 客户端不自行拼包，同时支持人工与机器审阅并区分自洽校验和身份认证 |
| 能力包身份 | PackageId/version + canonical manifest/content digest；每 Run 每 PackageId 一个 exact version | 防止同版本换内容、运行中解析漂移和依赖歧义 |
| 包签名与更新 | Ed25519 publisher signature + scoped trust + TUF Registry metadata + 原子安装 | 分开验证内容发布者和更新渠道，并拒绝回退、混用与半安装 |
| 包撤销 | 签名只追加的本地已知水位；阻止新 Run，不远程改写 active/history | 离线也不恢复已知风险，同时保持不可变 Run 和历史真实性 |
| 商业授权 | 私有客户端获取 proof；公共 resolver 只验证 exact package/time 并保存最小结果 | 把账户、支付和下载凭据留在 Runtime 外，又让商业能力准入可审计 |
| 开源许可证 | 保持现状，发布前 ADR 决策 | 不擅自改变法律和商业边界 |

## 24. 参考项目取舍矩阵

Arcwise 是独立设计，不追求与 `pi`、AgentScope 或 EverOS API/存储格式兼容。参考项目只帮助暴露设计问题，最终约束由 Arcwise 的 provenance-first、local-first、fail-closed 目标决定。

| 主题 | `pi` 可借鉴 | AgentScope 2.0.5 可借鉴 | Arcwise 的改造或拒绝 |
| --- | --- | --- | --- |
| Agent Loop | 清晰的 model/tool turn 循环与 save point | Agent 作为无状态 reasoning/action engine | Rust 单 owner reducer；权威状态在 Event Ledger，不复制两者类层级 |
| 消息流 | 类型化 Agent events | `start -> delta -> end` 且 Message 可由事件 fold | 采用 canonical fold；禁止持久化 private chain-of-thought |
| Context | Session tree 与 compaction save point | 注入、压缩、offload 分离 | 新建 `arcwise-context`；所有摘要保留原始 lineage，Thread `ctx` 单独建模 |
| Tool/Skill | Tool schema、extension registration、带来源 Skill | Toolkit 与 Tool Group | 公共 schema/WIT；Group 只能收窄不可变 Snapshot，不能动态扩权 |
| Middleware | extension event subscription | onion lifecycle middleware | 拆为只读 Observer 与受控 Mutator；每次变换可追踪并重新校验 |
| 权限/HITL | 工具调用边界明确 | `allow/deny/ask`、确认与 external execution pause | 持久 PendingInteraction/checkpoint；不提供绕过安全检查的默认模式 |
| Team | 不作为主要参考 | 独立 worker session、inbox/wakeup | 采用独立 member run；拒绝 prompt 标签消息、默认共享可变 workspace 和无限动态派生 |
| Workspace | 容器化可选 | 多种 Workspace backend 与 lifecycle manager | Sandbox、Thread Context、Model Context、Artifact Store 分域；required sandbox 永不回退 host |
| Resource sharing | 无公共控制面 | 身份策略与 credential 脱敏 | 只借鉴 opaque credential/ref 和 policy interface；第一版不建设多租户服务 |
| Voice | 不作为主要参考 | 不作为本轮主要参考 | Arcwise 独立定义 validated milestone Brief、TTS temporal provenance、binary audio channel 与 barge-in 语义 |
| Provenance/Artifact | 没有 Arcwise 所需完整发布门 | 没有范围级 evidence publication gate | Arcwise 原创核心：Origin/Evidence、Trace DAG、Artifact 三轴和严格 publication validator |
| 产品/UI | TUI 交互可参考 | Web/service 示例可参考 | OSS 仅 TUI；闭源 macOS SwiftUI/Liquid Glass；UI 不拥有领域真相 |

EverOS 仅用于补充比较长期记忆流程：Arcwise 借鉴其把保存、抽取、索引、召回、来源查看和后台整理连成可见闭环的做法；拒绝把可编辑 Markdown 或向量索引作为第二事实源，也不直接复用其 memory schema、数据库布局或运行时组件。

## 25. 设计依据

本文参考本机 `pi` 项目 commit `24bace27cf308c89707cf8005b4795d873e23f17`：

- [Agent state、Tool result 和事件模型](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/agent/src/types.ts#L327-L437)
- [Agent Loop 的模型/工具循环和 turn save point](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/agent/src/agent-loop.ts#L152-L274)
- [带来源标签的 Skill 加载](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/agent/src/harness/skills.ts#L77-L100)
- [Tool schema、执行和渲染扩展协议](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/coding-agent/src/core/extensions/types.ts#L441-L492)
- [Extension 事件订阅和 Tool 注册](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/coding-agent/src/core/extensions/types.ts#L1170-L1232)
- [Provider 注册协议](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/coding-agent/src/core/extensions/types.ts#L1388-L1408)
- [追加写 Session Tree](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/coding-agent/src/core/session-manager.ts#L845-L855)
- [pi 的容器化选择与默认宿主权限说明](https://github.com/earendil-works/pi/blob/24bace27cf308c89707cf8005b4795d873e23f17/packages/coding-agent/docs/containerization.md)

AgentScope 使用用户给出的 2.0.5dev 文档地址进行核对；该地址当前返回 404，因此设计审阅固定到官方 2.0.5 中文版，而不是随 `dev` 内容漂移：

- [消息与事件](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/message-and-event)
- [Agent 概述](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/agent/overview)
- [Context 概述](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/context/overview)
- [Tool 概述](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/tool/overview)
- [权限系统](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/permission-system/overview)
- [人机交互](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/agent/human-in-the-loop)
- [中断智能体](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/agent/interrupt-agent)
- [中间件](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/middleware)
- [Workspace 概述](https://docs.agentscope.io/versions/2.0.5/zh/building-blocks/workspace/overview)
- [智能体团队](https://docs.agentscope.io/versions/2.0.5/zh/deploy/agent-team)
- [资源共享](https://docs.agentscope.io/versions/2.0.5/zh/deploy/sharing)
- [工作区管理](https://docs.agentscope.io/versions/2.0.5/zh/deploy/workspace-manager)
- [Rust 2024 Edition Guide](https://doc.rust-lang.org/edition-guide/rust-2024/index.html)
- [Tokio：Rust asynchronous runtime](https://tokio.rs/)
- [Wasmtime Component Model](https://docs.wasmtime.dev/component-model.html)
- [Apple Containerization：Apple Silicon 上基于 Virtualization.framework 的每容器轻量 VM](https://github.com/apple/containerization)
- [EverOS：长期记忆保存、抽取、索引、召回与来源展示的参考实现](https://github.com/evermind-ai/everos)

Arcwise 不复制 `pi` 的 TypeScript Runtime，也不复制 AgentScope 的 Python API 或 service architecture。`pi` 当前固定 commit 使用 MIT License，AgentScope 代码许可必须在任何源码移植前单独核对；若未来移植具体源码或 fixture，必须记录来源、保留许可声明并进行独立审查，不能把“参考架构”当作免除许可证义务。双版本仓库边界、Rust Runtime、Base Agent Policy、Canonical Event Ledger、Context 分域、受控 Interceptor、持久 HITL、provenance-first Voice Session、公共 Runtime Protocol、Sandbox fail-closed contract、Artifact 三轴状态、TUI/Desktop parity、范围/时间轴 Provenance Artifact 和闭源原生客户端共同构成 Arcwise 的独立设计。
