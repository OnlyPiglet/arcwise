# Arcwise 双版本模块架构

状态：Draft v3.0
日期：2026-07-28
架构单一事实源：本文档

## 1. 产品目标

完整的用户可见功能、后台能力、产品菜单和条件能力矩阵见 [`docs/product-capabilities.md`](product-capabilities.md)。会话命令幂等、持久事件 ACK/replay、全局提交游标、中间态恢复和摘要同步契约见 [`docs/session-delivery-reliability.md`](session-delivery-reliability.md)。本文继续作为产品方向、模块边界、协议和持久化语义的单一事实源。

Arcwise 是一个 provenance-first 专家工作框架。它用 Expert 组合 LLM、Tool、Skill、策略、权限和输出契约，并保证每段用户可见输出都能回溯到产生它的输入、模型调用、工具观察、计算步骤或人工编辑。名称中的 `Arc` 对应 Trace DAG 中连接输入、执行、证据与结论的派生边，`wise` 对应由版本化能力组合出的专家判断；产品承诺是 **Expert work, evidence attached.** Arcwise 从零定义自己的 Rust 领域模型、状态机和公共协议；`pi` 与 AgentScope 只用于比较成熟项目的取舍，不是依赖、兼容目标或实现蓝图。

品牌主图标由三条保持可辨识的来源路径、一个带证据孔的专家核心和一条已发布结论路径构成。品牌源文件位于 `assets/brand/arcwise-icon-v3.svg`，语义、颜色和字体规范位于 `assets/brand/README.md`。Desktop 的产品自有界面必须从一个共享主题定义消费该规范中的语义色 token，Feature 不得维护局部颜色真相；系统状态和系统材质仍由 macOS 控制。Desktop 所有由 Arcwise 提供并渲染的文字统一使用 SIL OFL 1.1 授权的 Source Han Sans SC，代码和对齐技术值使用 Source Han Mono；macOS 自己渲染的系统界面与 TUI 分别保留系统字体和用户终端字体。Desktop 必须随包保留上游字体授权与版权声明，字体缺失或注册失败不得静默回退。产品名称和品牌语义发生变化时，必须同步更新本文与品牌规范。

产品采用两个发行面：

1. **Arcwise OSS**：唯一开源最终用户客户端是 TUI。
2. **Arcwise Desktop**：闭源商业产品；当前开发 macOS 原生客户端，未来增加 Windows 原生客户端。

能力内容另有一个独立商业域：

3. **Arcwise Commercial Capabilities**：闭源 Expert、ExpertTeam、Skill、Tool、私有知识配置和评测资产的仓库与 Registry。

“开源版只有 TUI”不意味着核心 Runtime 闭源。为了让 TUI 可审计、可扩展并形成 Tool/Skill/LLM 生态，Runtime、SDK、扩展协议、Provenance、Session 和 wire protocol 必须公开。商业差异来自桌面体验、原生系统集成、商业服务和可选私有能力包，而不是私有分叉的 Agent Loop。

当前研发重点是先验证公共 Runtime 的最小文本闭环，再接入闭源 macOS UI。只固定该闭环实际需要的公共协议和开闭源边界，不提前冻结 Voice、Team 或 Windows 的细节协议。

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

首版明确不做 Context compression、Thread Context、ExpertTeam、Voice、WASI 插件、通用 interceptor、商业 registry 或多客户端协议完备化。它们必须建立在已验证的单 Agent 文本闭环上，而不是与闭环并行铺开。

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

首版 TUI 进程内调用 `arcwise-runtime`。开始 Desktop 集成时才增加同名 Runtime binary，作为薄协议适配器且不包含业务决策；开始隔离工具阶段时才增加 `arcwise-sandboxd`。Apple Containerization bridge 同样延后到 Sandbox 纵向切片，并保持只翻译已解析 VM 操作和事件的窄边界。届时 conformance tests 必须证明进程内与 helper 路径事件顺序和输出结果一致。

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
| `events` | 追加写 Event Ledger、序列校验、fold、checkpoint、投影重建 | 直接执行 Tool、修改历史事件 |
| `llm` | provider 适配、模型目录、流式响应、usage | 专家路由、来源校验 |
| `voice` | Voice Session、VAD/STT/TTS 协调、milestone brief、barge-in、audio lineage | 直接控制私有 UI、绕过 publication/provenance、后台偷录 |
| `tools` | schema、注册、权限预检、执行、Observation | 绕过 Sandbox Provider、生成最终回答 |
| `sandbox` | 隔离 profile、工作区、挂载、资源限制、网络代理、输出候选捕获 | 决定产物是否最终、静默转到宿主执行 |
| `artifacts` | candidate 导入、hash/封存、role/status/audience、revision、retention | 绕过来源校验发布 |
| `skills` | 发现、解析、hash、版本锁定、prompt 编译 | 执行副作用 |
| `experts` | manifest、registry、路由、依赖解析 | 新建另一套 Agent Loop |
| `teams` | Team manifest、成员图、handoff、共享上下文、合成和失败策略 | 私有团队内容、第二套 Runtime |
| `runtime` | Run/Turn 状态机、上下文快照、队列、调度 | UI、license、自动更新 |
| `context` | 每次 model call 的 prompt 装配、token 预算、压缩和 offload lineage | Thread 持久数据、Sandbox 文件、偷偷删除历史 |
| `interceptors` | 类型化生命周期 Observer、受权 Mutator、顺序与审计 | 绕过 policy、扩大 Run 能力、静默替换模型或结果 |
| `provenance` | Source、Evidence、Trace DAG、range annotation、校验 | 用户界面和商业权限 |
| `session` | Session/Thread 投影、Thread Context、分支与恢复 | 丢弃原始 lineage、无审计地原地覆盖 ctx |
| `policy` | Tool/Source/Model 权限和项目信任 | 静默降级 |
| `storage` | 事务、SQLite、本地 blob、迁移 | 领域决策 |
| `observability` | 统一诊断记录、结构化日志、metrics、trace export 与跨层查询 | 改变运行结果、替代 Ledger 或 Provenance |
| `tui` | 终端布局、输入、来源导航、快捷操作 | Runtime 业务逻辑 |
| `sdk` | 公共 embedding API | 私有桌面特例 |
| `arcwise-runtime` binary | 协议握手、消息转发、进程退出语义 | Agent 业务逻辑 |

### 6.1 Rust 内核约束

- `arcwise-contracts` 中的 Rust newtype/enum 是内核类型源，经 Serde/Schemars 生成并提交 JSON Schema snapshot；Swift、TypeScript 和未来 C# 类型都从 schema 生成，禁止手写漂移协议；
- workspace 默认 `unsafe_code = "forbid"`。必须使用 FFI 或系统 API 的代码只能进入边界 crate，附安全不变量、测试和 ADR，不能让 `unsafe` 渗入 Runtime 状态机；
- Run、Artifact、Thread Context 和 Trace 的状态变更由单 owner reducer/actor 串行提交；异步任务返回 typed command/result，不直接共享可变领域状态；
- 可恢复外部失败使用公开错误 enum；违反已验证内存/状态不变量才允许 panic，并必须终止相关进程，不用 `unwrap`/`expect` 处理正常输入；
- canonical wire/storage hash 使用 SHA-256；ID 使用强类型 UUID，时间统一 RFC 3339 UTC；不得因 crate 默认值改变公共格式；
- Expert 与 Skill 是声明式、带 hash 的数据包。内置 Tool/LLM provider 实现 Rust trait；第三方或闭源可执行扩展优先使用 WASI Component Model + versioned WIT，必须访问宿主能力时使用显式 out-of-process protocol；
- 禁止把不稳定 Rust dylib ABI 当插件协议，禁止第三方代码直接加载进 Runtime 进程。WASM/out-of-process 扩展仍经过 Policy、Sandbox、Trace 与 Artifact gate。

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
- handoff 是显式事件，记录发送者、接收者、输入 Artifact/Source refs 和原因；
- shared memory 只追加结构化 entry，每条 entry 保留写入成员与来源；
- 成员不能读取未在 manifest/policy 中授权的其他成员私有上下文；
- 最终 synthesis 指向所有被采用的成员 Artifact 和 Evidence；
- 默认 `failurePolicy: fail-team`，不静默跳过失败成员；
- 允许部分结果时必须在 manifest/output contract 中显式声明，并在最终 Artifact 标记缺失成员和 coverage。
- 每个成员拥有独立 Run 状态、事件序列、Model Context 和 Sandbox lease；共享只通过带类型的 handoff、授权的 team memory entry 或 Artifact reference 发生；
- 第一版团队拓扑和成员类型由已签名 manifest 固定。模型不能临时发明新 Expert、递归创建团队或扩大成员权限；团队变更需要新的 Run Snapshot；
- 成员通信是结构化 inbox event，不使用伪装成用户消息的 prompt 标签；消息接收、唤醒、处理和确认都可重放；
- 团队默认不共享可变 Execution Workspace。确需共享输入时挂载不可变 Source/Artifact；共享写目录必须由单独 ADR 和冲突模型定义。

### 7.3 Run Snapshot

每次 Run 开始时解析出不可变快照：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSnapshot {
    pub run_id: RunId,
    pub thread_id: ThreadId,
    pub base_agent_policy: ResolvedPolicyResource,
    pub prompt_assembly_hash: Sha256Digest,
    pub entrypoint: Entrypoint,
    pub primary: ExpertExecutionSnapshot,
    pub team: Option<ResolvedTeamSnapshot>,
    pub member_snapshots: BTreeMap<MemberId, ExpertExecutionSnapshot>,
    pub thread_context: ThreadContextSnapshot,
    pub voice: Option<ResolvedVoiceSnapshot>,
    pub capability_groups: Vec<ResolvedCapabilityGroup>,
    pub interceptors: Vec<ResolvedInterceptor>,
    pub resource_lock: BTreeMap<ResourceRef, Sha256Digest>,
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

`resourceLock` 固定所有能力的精确版本与内容 hash。Registry 在 Run 中途更新只影响下一次 Run。`voice` 固定本次 Run 可使用的 STT、TTS、voice、brief policy 与 retention contract；UI 开关只激活或停用已经解析的 `voice-interaction` Capability Group。`capabilityGroups` 只是快照内已授权能力的命名子集；运行时可以激活或停用子集，但不能借此解析新 Tool、Skill、Model、Expert、Voice Provider 或网络/文件权限。任何能力扩张都必须结束当前 Run，重新解析并生成新的 `RunSnapshot`。

### 7.4 公共与私有能力包

- 公共包与私有包使用相同 manifest、schema、签名和执行接口。
- `source` metadata 记录包来源、版本、publisher 和内容 hash。
- 私有 registry 认证由 Desktop 或独立 package client 处理，Runtime 只接收已解析、已授权的 package reference。
- 缺失 package、版本冲突、签名失败或权限不足必须阻止 Run 创建。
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
}
```

Tool 内部接口返回 `Result<ToolResult<TDetails>, ToolFailure>`；失败分支不能携带可被误当成成功的 content。wire protocol 将 `ToolFailure` 编码为显式 tagged failure。禁止返回伪造空结果、过期缓存或正常文案掩盖失败。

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
- 流式 message events 与 tool calls；
- 原始响应的受控 hash 或加密 blob reference；
- `model_call_id`，作为生成内容的 origin。

重试是显式 policy。每个 attempt 都必须进入 Trace Ledger，不能用最终成功覆盖前序失败。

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
    pub sandbox_id: SandboxId,
    pub run_id: RunId,
    pub tool_call_id: ToolCallId,
    pub provider_ref: ResourceRef,
    pub profile_hash: Sha256Digest,
    pub image_digest: Sha256Digest,
    pub input_mount_hashes: Vec<Sha256Digest>,
    pub exit_code: Option<i32>,
    pub violation_refs: Vec<ViolationId>,
    pub output_candidate_refs: Vec<ArtifactCandidateId>,
}
```

当前 Apple Silicon / macOS 26+ 的首个 `strong-vm` provider 使用 Apple Containerization。Rust `arcwise-sandboxd` 负责 profile 校验、生命周期、资源审计、网络 broker 和 Artifact importer；窄 Swift `apple-container-bridge` 只调用官方 API 创建 VM、执行进程和回传原始事件。依赖与桥协议 pin 精确版本，避免上游 API 变化渗入 Runtime contract。`trusted_host` 是独立执行目标而不是 Sandbox Profile，只用于用户明确授权、必须调用 macOS 原生能力的 Tool；UI 必须标明权限范围并逐次或按项目授权。

Sandbox workspace 固定为：

- `/arcwise/in`：按 Source/Artifact hash 挂载的只读输入，不直接挂载用户主目录；
- `/arcwise/work`：本次 Tool call 的临时 copy-on-write 工作区，结束后不可作为持久数据引用；
- `/arcwise/out`：唯一允许导入产物的 staging 目录；Sandbox 不能直接写 Artifact Store 或用户选定的导出目录；
- network 默认 deny；allowlist 流量经过 host broker，记录目标、结果和流量摘要，credential 由 broker 注入单次请求，不进入 guest 文件系统；
- CPU、内存、运行时间、进程数、输出字节数必须有硬限制；超限产生 typed failure 和 `sandbox.violation`；
- output importer 拒绝越界路径、symlink、hard link、device、socket、未声明文件、hash 变化和超限内容；接受的普通文件按实际字节计算 hash、识别媒体类型并生成 `ArtifactCandidate`；
- Sandbox 销毁前必须完成 execution record、stdout/stderr hash、候选清单和退出状态提交；销毁失败可记录清理告警，但不能把执行结果伪装成未发生。

Sandbox 内程序只能建议 candidate 的名称、媒体类型和 intended role。`role: deliverable` 只能由 Runtime Orchestrator 根据 Expert/Team output contract 授予，Tool 或 guest 进程无权自行宣布“最终产物”。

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

Runtime 的权威历史是一条按 Thread 分区、追加写且带 sequence/hash chain 的 `EventEnvelope` 序列。Message、Run 状态、Team 状态、Trace DAG、Artifact 状态和客户端视图都是由相应 reducer fold 得到的投影，不允许作为第二份权威状态独立写入。

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub event_id: EventId,
    pub commit_position: CommitPosition,
    pub thread_id: ThreadId,
    pub run_id: Option<RunId>,
    pub turn_id: Option<TurnId>,
    pub sequence: u64,
    pub causation_command_id: Option<CommandId>,
    pub event: DomainEvent,
    pub occurred_at: Timestamp,
    pub previous_hash: Option<Sha256Digest>,
    pub event_hash: Sha256Digest,
}
```

`commit_position` 是本地 Ledger 中跨 Thread 全局单调递增的持久位置，用于客户端 ACK/replay、工作区摘要水位和 projection lag；`sequence` 是当前 Thread 内顺序，代码和文档中称为 `thread_sequence`；transient 流通知使用独立 `stream_sequence`。三者不得混用。命令产生的事件记录 `causation_command_id`，`event_hash` 覆盖除自身以外的 canonical envelope，包括已提交的 `commit_position`。

模型和 Tool 的流式内容统一使用 `start -> delta* -> end` 生命周期。`delta` 只用于 provisional projection；只有合法的 `end` 能关闭流。完整 Message 必须能够仅从事件 fold 重建，断线客户端用 sequence 续传，不要求 Runtime 重放模型请求。重复 ID、sequence gap、hash chain 断裂、`delta` 无 start、重复 end 或 end 后 delta 都是协议错误。

用户在 Composer、消息、Source、Artifact、文件选择器和 Voice UI 中产生的领域行为也是 Ledger 事实。客户端提交版本化 `UserActionIntent`，Runtime 校验 actor、目标、revision、range、权限和内容 hash 后生成 `user.action.recorded`；客户端不得直接写事件。至少记录发送、编辑、更正、粘贴、拖放、选择文件、添加/移除引用、引用消息或 Source/Artifact 范围、切换输入方式、取消和确认。事件包含 `action_id`、actor、client instance、action kind、发生时间、目标 refs、前后 revision/hash、因果 command，以及适用的 `thread_id`、`run_id`、`turn_id` 和 `message_id`。

这里的“记录用户行为”指会改变领域状态、输入含义、权限决策或可追溯结果的语义动作，不是无边界遥测。默认不保存逐键 keystroke、鼠标轨迹、未提交草稿正文或剪贴板中未被采用的内容；诊断 telemetry 与 Canonical Event Ledger 分域，不能成为 Session 真相。若产品未来需要草稿历史，必须另行定义显式启用、retention、加密和删除协议，不能偷偷复用行为事件。

可持久化内容块只包含用户可见文本、简洁 rationale、Tool call/result、Source/Evidence/Artifact 引用、状态和结构化数据。Arcwise 不定义、不请求、不保存模型私有 chain-of-thought；provider 返回的隐藏 reasoning 不进入公开事件或 Source body。

投影 checkpoint 只用于加速启动，必须记录覆盖的最后 sequence、reducer version 和 state hash。checkpoint 校验失败时从 Event Ledger 重建；Event Ledger 损坏时明确失败，不能拿旧 projection 假装成功。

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
created
  -> resolving_capabilities
  -> running
running
  -> paused_waiting_user_approval | paused_waiting_external_result
paused_waiting_*
  -> running (resume from persisted checkpoint)
running
  -> compiling_provenance
  -> validating
  -> published

任何阶段 -> failed | cancelled | aborted
```

每次状态迁移都写结构化事件和日志。每个 Run 必须且只能提交一个 terminal event，携带同一版本的 `RunTermination`；不能只从最后一条日志、断开的 stream 或缺失事件推测停止原因。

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
    pub last_checkpoint_sequence: Option<u64>,
    pub error_ref: Option<ErrorRef>,
    pub affected_call_refs: Vec<CallRef>,
    pub partial_artifact_refs: Vec<ArtifactRef>,
    pub external_side_effect_status: ExternalSideEffectStatus,
}
```

映射必须确定：正常完成写 `run.completed + NormalCompletion`；用户点击停止或发出取消命令写 `user.action.recorded(stop_requested)`，Runtime 完成安全取消后写 `run.cancelled + UserRequestedStop`；LLM provider/schema/stream 失败写 `run.failed + ModelFailure` 并引用具体 model attempt/error；Runtime/helper 崩溃或依赖断开在恢复扫描后写 `run.aborted` 或可证明的 `run.failed`，不能伪装成用户取消或正常完成。若 Tool 外部副作用状态不确定，termination 必须保留 `outcome_unknown`，禁止自动重试。

`run.completed` 只表示执行正常结束；只有 `artifact.published` 表示存在可作为正常答案展示的 Artifact。LLM 失败、用户停止或单个 Run 正常完成都不会自动关闭 Thread/Session，用户仍可继续输入或重试。Session/Thread 只有显式 `session.close`/`thread.close` 才写关闭事件及 `normal_close`、`user_requested_close`、`retention_expired` 或 `administrative_close` 原因；关闭不改写其历史。Voice Session 同样独立记录 `user_requested_stop`、`permission_lost`、`device_lost`、`adapter_disconnected`、`provider_failure` 或 `runtime_shutdown`，不能用 Voice 停止原因代替 Run termination。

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
    pub checkpoint_sequence: u64,
    pub kind: InteractionKind,
    pub tool_call_refs: Vec<ToolCallRef>,
    pub requested_from: PrincipalRef,
    pub expires_at: Option<Timestamp>,
    pub request_hash: Sha256Digest,
}
```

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
    pub kind: SourceKind,
    pub title: String,
    pub locator: Option<String>,
    pub captured_at: Timestamp,
    pub content_hash: Sha256Digest,
    pub artifact_ref: Option<ArtifactRef>,
    pub access_policy_ref: PolicyRef,
    pub metadata: BTreeMap<String, JsonValue>,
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
    Source(SourceId),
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
    pub content_hash: Sha256Digest,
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
    pub selector: EvidenceSelector,
    pub quote: Option<String>,
    pub fragment_hash: Sha256Digest,
}
```

网页和外部 API 必须保留捕获快照或内容 hash，不能只保存可能变化的 URL。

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

Session Tree 回答“对话按什么路径发生”，Trace DAG 回答“结果由哪些输入派生”。两者都是 Event Ledger 的投影，通过 `ledger_event_id`、`thread_id`、`run_id`、`turn_id`、`message_id` 和 `artifact_id` 关联。Trace 的 `node_hash` 保护 DAG 节点内容，但不建立第二条事件 hash chain。

### 10.3 Output Artifact

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactCandidate {
    pub candidate_id: ArtifactCandidateId,
    pub run_id: RunId,
    pub producer_event_id: TraceEventId,
    pub sandbox_id: Option<SandboxId>,
    pub staged_path: Option<SandboxPath>,
    pub intended_role: ArtifactRole,
    pub media_type: String,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PathSegment { Key(String), Index(u64) }

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputArtifact {
    pub artifact_id: ArtifactId,
    pub revision_id: ArtifactRevisionId,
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
        start_code_point: u32,
        end_code_point: u32,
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

Artifact 不用文件名、目录名、模型措辞或单一 `final` 布尔值表达状态。状态迁移由 `artifacts` 模块校验：

`status` 是追加写 `ArtifactLifecycleEvent` 的物化投影，不是可随意更新的字段。内容、role、audience、producer 和历史状态均不可原地修改。合法主路径是 `sealed -> validating -> validated`；只有 validated deliverable 可以继续到 `published`，只有 published revision 可以在替代 revision 发布后到 `superseded`。校验失败从 `validating` 进入 `rejected`，其他迁移均为硬错误。

- candidate 仍在 staging，可变化且不能被其他 Run 引用；
- `sealed` 后内容不可变，任何修改生成新 revision；
- `validated intermediate` 可以作为后续模型调用、handoff 或 synthesis 的输入，但不能占据最终回答位置；
- `published` 只允许 `role: deliverable`、`audience: user` 且通过 output schema、权限、来源覆盖和 Evidence 校验的 revision；
- intermediate 到 deliverable 的“晋级”创建新的 deliverable revision，并通过 `derivedFromArtifactRefs` 指回中间产物，不原地翻转 role；
- ExpertTeam member 输出默认是 `intermediate + validated + team`，Team synthesis 输出才可以成为 `deliverable + published + user`；
- `rejected` 保留失败原因和候选 hash；`superseded` 仍可查询、不可覆盖或删除。

已发布 deliverable 引用的 intermediate 必须保留。未被引用的 intermediate 按显式 retention policy 清理；清理只移除 payload，metadata、hash、producer event 和 rejection/expiration event 继续保留，以免 Trace 出现悬空边。

客户端使用字段而不是猜测内容来显示标记：

- provisional stream 显示运行中状态，不分配 Artifact 编号；
- TUI 将 intermediate 标为 `[I1] 工作产物 · validated`，deliverable 标为 `[D1] 最终交付 · published`，编号在当前 Run 内稳定；
- macOS 使用系统图标、文本和 VoiceOver label 同时表达“工作产物”或“最终交付”，旁边单独显示 lifecycle status 和 revision；颜色只作辅助；
- intermediate 默认收纳在 Run 的可展开“工作产物”区域，用户可以预览、追踪、固定或导出；它不能伪装成主回答；
- 只有 published deliverable 进入 Conversation 的主回答位置；rejected 使用系统错误语义，superseded 明示替代 revision 并保留查看入口。

范围使用 Unicode code point。各客户端负责本地 selection index 到 `OutputTarget` 的精确映射，不能从渲染后的字符串或像素位置猜来源。

### 10.4 发布校验

1. 每个可见文本范围、结构节点和可选媒体区域都有 origin。
2. `factual` claim 必须有 evidence；严格模式不允许 `unsupported`。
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
    Blob { blob_ref: BlobRef },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextEntry {
    pub thread_id: ThreadId,
    pub namespace: String,
    pub key: String,
    pub revision: u64,
    pub schema_ref: SchemaRef,
    pub value: ThreadContextValue,
    pub value_hash: Sha256Digest,
    pub evidence_refs: Vec<EvidenceId>,
    pub written_by: ActorRef,
    pub write_event_id: ThreadContextEventId,
    pub created_at: Timestamp,
    pub tombstone: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadContextSnapshot {
    pub thread_id: ThreadId,
    pub snapshot_revision: u64,
    pub entries: Vec<ThreadContextEntry>,
    pub snapshot_hash: Sha256Digest,
}
```

约束如下：

- 逻辑 key 由 `namespace` 与 `key` 组成，显示为 `<owner namespace>/<name>`；Expert、Skill、Tool 和客户端只能写入 policy/manifest 授权的 namespace；
- `put`、`delete` 都生成追加写 `ThreadContextEvent`；删除写 tombstone，不抹除历史 revision；
- 写入必须携带 `expectedRevision`，冲突直接返回 typed conflict，不做 last-write-wins；同一 Turn 的消息、ctx 写入和 Trace refs 在一个事务提交；
- Run 启动时固定不可变 `ThreadContextSnapshot`。运行中的 ctx 写入进入下一 snapshot，除非一次显式、被记录的 refresh；
- ctx 不自动注入所有模型 prompt。Runtime 按 Expert/Team 声明解析所需 key，记录 read event，并把实际使用的 entry revision 放入 model call `inputRefs`；
- 每次读取、写入、删除、分支继承和 snapshot refresh 都记录 `thread_id`、`run_id`/`turn_id`（如适用）、actor、key、revision 和 event ID；日志只记录引用与 hash，不泄露正文；
- ctx value 是派生输入或用户声明，不能仅因持久化就成为外部 Evidence。可核验事实必须携带合法 `evidenceRefs`，否则发布时按 `unsupported` 处理；
- ctx 不保存 secret。凭证只能保存平台安全存储中的 opaque reference，且读取仍受 Tool/Model policy 控制；
- compaction 不删除 ctx 历史，导出必须包含当前 snapshot、事件链及其 Trace/Source references。

ExpertTeam 的 shared memory 归属于一次 `team_run_id`，用于成员协作；Thread Context 归属于 `thread_id`，可跨多个 Team Run 持久存在。Team 只有在 manifest 明确声明 ctx namespace 读写权限时才能访问它，member 对 ctx 的读写仍逐条进入公共 Trace。

### 11.3 Model Context

`arcwise-context` 为每一次 model call 构建不可变 `ModelContextSnapshot`。它与 Thread Context 不同：前者是按 token 预算选择和渲染的临时输入，后者是持久领域数据。

装配顺序为 Runtime policy、resolved execution contract、Expert/Skill 指令、授权的 ctx revisions、compaction summaries、最近 Message blocks 和当前 Tool observations。每个 segment 都携带原始 Event/Source/Artifact/Context revision refs 与 content hash，最终 snapshot hash 写入 model call event。

压缩和卸载遵守：

- 压缩只生成新的 summary Artifact/ContextSegment，不删除或改写原事件；summary 必须指向覆盖的精确 sequence range、原始 refs、生成模型和 prompt hash；
- offload 目标是 content-addressed Blob/Artifact Store，不是 Sandbox workspace；Tool 大结果被截断时，模型看见摘要和可寻址引用；
- 每次 context selection、drop、compression 和 offload 都产生事件，token estimator/version 与预算可重放；
- summary 是派生 origin，不自动成为 Evidence。发布内容仍必须追溯到压缩前的 Evidence；
- compactor 不能读取当前 Expert/actor 无权访问的 Source、ctx namespace 或成员私有输入；
- 预算不足、压缩失败、offload 失败或 lineage 不完整使 model call 失败，不静默截断关键内容；
- Runtime 不把私有 chain-of-thought 注入、压缩、导出或持久化。

### 11.4 公共数据格式

Session、Thread Context、Trace、Source metadata、Artifact、Voice Session、final transcript、TTS record 和 audio alignment schema 是公共格式。Desktop 产生的数据必须可以导出并由 TUI/SDK 读取，不得使用无法解释的私有来源字段锁定用户数据。

私有桌面 metadata 必须放在 namespaced extension entry 中；公共 Runtime 不认识时保留但不解释。

### 11.5 本地存储

- SQLite：Canonical Event Ledger、projection checkpoint、Session/Thread、ThreadContextEvent、ContextSnapshot、Trace projection、Artifact metadata/lifecycle、PendingInteraction、VoiceSession/Transcript/TTS/Alignment metadata、SandboxExecutionRecord、Source metadata、Registry index；
- content-addressed blob store：网页快照、文件片段、provider response 和媒体；
- credential：客户端平台安全存储，数据库只保存 reference；
- migration：显式版本、事务执行、失败前备份、失败后不继续启动写操作；
- concurrent writer：同一 Thread 只允许一个写 lease，ctx 额外使用 `expectedRevision`；TUI 与 Desktop 不得同时写同一 leaf。

## 12. 实时语音交互

### 12.1 交互模型

第一版采用可组合的 cascaded pipeline：`microphone -> VAD -> streaming STT -> final user transcript -> Agent Loop -> validated spoken brief -> streaming TTS -> speaker`。它支持实时收音、partial transcript、分段播报和用户打断，同时保持文本 Agent Loop 为唯一执行权威。未来 speech-to-speech provider 也必须归一化为相同的 transcript、milestone、Trace 和 audio alignment 事件，不能输出无法审计的 audio-only 回答。

Voice Session 只能由用户显式开启。开启后输入与输出是两个正交状态机：输入可处于 `idle/listening/transcribing/finalizing/failed`，输出可处于 `idle/composing/validating/synthesizing/playing/interrupted/failed`；因此 Agent 执行、麦克风监听和 TTS 播放不会被一个含义模糊的 `isSpeaking` 布尔值绑定。

Voice Session 归属于 Thread，可跨多个 Run 保持开启；每个 Run 仍引用不可变 `ResolvedVoiceSnapshot`。在活跃 Run 中开启语音，只有该 Run 已预解析相同 snapshot hash 时才能激活并从下一个 eligible milestone 开始播报；否则返回 `VOICE_SNAPSHOT_MISSING`，新配置只进入下一 Run，不能热插入 provider 扩权。

```rust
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

STT、TTS、voice ID、codec、sample rate、locale、duplex/echo policy、brief composer model/skill、预算、重试策略和 provider content hash 都进入 Run/Voice snapshot。切换到未解析的 provider 或 voice 需要新快照；不能由 Desktop 私自 fallback 到系统声音。

Effective Voice policy 是 `Runtime 安全上限 ∩ 用户显式设置 ∩ Expert/Team 声明`。Expert 可以建议 milestone 与最大时长，但不能强制开启麦克风、扩大 retention、选择用户未授权的云 provider 或阻止用户随时 stop。

Native Audio adapter 必须在 start 时报告 full-duplex、echo control、route 和 latency capabilities。只有 echo control 满足 snapshot 要求时才能启用自动 barge-in；否则 Runtime 按已解析 policy 明确切换 half-duplex 或拒绝启动，不能把扬声器播放的 TTS 回声误当成用户输入，也不能静默声称正在 full-duplex。

### 12.2 输入语音与转写

- 麦克风 PCM frame 是短生命周期 transport data，不逐帧写入 Event Ledger；ledger 记录 stream/segment ID、sequence range、时间、格式、字节数和 rolling hash；
- VAD 只决定 segment 边界，不获得 Tool 权限，也不能把背景声音直接变成命令；
- STT partial transcript 是 provisional UI event，不能进入 Model Context、Thread Context 或触发 Tool；
- STT final transcript 封存为用户 Message 和 `UserAudio` Source，记录 audio segment hash、STT call、model、locale、置信元数据和 retention 状态；
- 用户修改误识别文本时创建新的 `HumanEdit` origin/revision，保留原 transcript 和 audio lineage，不原地覆盖；
- 语音用户输入与键盘输入具有相同权限。涉及副作用的 Tool 仍经过 `allow/deny/ask`，不能把说话人识别当授权凭证。

Raw audio retention 是显式策略：`session_encrypted` 在本地加密 blob store 保留可回放 Source，`hash_only_after_transcription` 在 final transcript 提交后删除 payload 但保留 hash 和删除事件。UI 必须显示当前策略；日志和 crash report 不写 PCM、完整 transcript 或声纹数据。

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

最终 deliverable 的语音版本是 published Artifact 的派生 media representation，不能成为另一份内容不同的“口头最终答案”。进度 Brief 不进入 Conversation 的最终回答位置。

### 12.4 音频来源与时间轴

TTS Provider 应返回 word/phoneme alignment；无法提供精细 alignment 时，Runtime 按独立合成 segment 建立保守的整段映射，不能猜测单词时间。每段可听输出都保存：spoken text Artifact ref、TTS call ID、voice/model ref、audio hash、segment/sequence、playback offset 和 alignment hash。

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

用于测试或故障隔离时，TUI 可以切换到 public `arcwise-runtime` helper；两个模式共享协议 fixtures 与 golden artifacts。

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

- 客户端启动或商业服务调用时验证 entitlement。
- Runtime 不接收“降低正确性”的 edition flag。
- License 失败返回明确产品错误，不把 Runtime 结果改写成空内容。
- 离线授权宽限期是显式策略，状态和到期时间可见，不用无限 fallback。
- 私有 capability package 的下载权限由 registry 控制；本地执行仍走公共 Runtime。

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
- `@SceneStorage` 保存窗口级 Session/Artifact selection 和 Inspector 状态；
- `@AppStorage` 保存普通偏好；
- Keychain 保存 credential；
- `RuntimeClient`、`SourceClient`、`UpdateClient` 使用 actor；
- `VoiceSessionController` 与 `NativeAudioController` 使用独立 actor；View 不持有 audio engine callback 状态；
- View 不解析 NDJSON、不保存 helper process handle、不直接写 SQLite。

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

### 17.1 Transport

Desktop App 启动并监管随应用签名分发的 Runtime helper。控制面使用 JSON-RPC 风格 NDJSON 通过 stdin/stdout 通信，不监听 localhost 端口。实时 PCM/encoded audio 不做 base64 NDJSON；App 启动 helper 时额外传入继承的全双工 socketpair file descriptor，使用版本化 length-prefixed binary frame。

- stdout 每行只能是一个完整协议 JSON；
- stderr 只输出结构化诊断；
- audio frame header 包含 protocol version、voice session/stream/segment ID、direction、sequence、monotonic timestamp、codec/format 和 payload length；控制事件只引用这些 ID/range/hash；
- audio channel 使用有界 buffer 与显式 backpressure。sequence gap、frame 超限、format 漂移、buffer overrun 或 channel 断开使相关 Voice Session 失败，不能悄悄丢 frame 后继续转写；
- App 对 helper binary、schema bundle、版本和 hash 做启动校验；
- helper 异常退出立即失败当前 Run；
- 活跃 Run 不自动伪恢复，恢复必须基于持久化事件并由用户触发；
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
run.cancel
run.resume
run.get
event.replay
event.subscribe
event.ack
session.list
session.open
session.close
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
sandbox.getCapabilities
sandbox.getExecution
source.get
evidence.get
expert.list
expert.resolve
team.list
team.resolve
team.getStatus
capability.group.activate
capability.group.deactivate
interaction.respond
voice.session.start
voice.session.stop
voice.session.get
voice.playback.ack
credential.provide
```

最小 events：

```text
run.started
run.paused
run.resumed
run.cancelled
run.aborted
session.closed
thread.closed
team.started
team.member.started
team.handoff
team.member.completed
team.completed
turn.started
user.action.recorded
input.contribution.recorded
message.started
message.delta
message.ended
thread.context.read
thread.context.written
thread.context.deleted
thread.context.conflict
context.assembled
context.compression.started
context.compression.completed
context.offloaded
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
tool.started
tool.progress
tool.completed
tool.aborted
sandbox.created
sandbox.policy.applied
sandbox.violation
sandbox.output.discovered
sandbox.destroyed
source.captured
provenance.compiling
provenance.validated
artifact.sealed
artifact.validating
artifact.validated
artifact.published
artifact.rejected
artifact.superseded
voice.session.started
voice.session.stopped
voice.session.failed
voice.input.started
voice.input.segment.started
voice.input.segment.ended
voice.transcript.partial
voice.transcript.finalized
voice.milestone.eligible
voice.milestone.coalesced
voice.brief.composing
voice.brief.validated
voice.tts.started
voice.tts.audio.available
voice.tts.completed
voice.tts.failed
voice.playback.started
voice.playback.completed
voice.playback.interrupted
voice.barge_in.detected
voice.audio.channel.failed
credential.request
run.failed
run.completed
```

持久服务端事件包含 `protocolVersion`、`commitPosition`、`threadId`、`sequence`、`eventId` 和 `traceId`，Run 相关事件还包含 `runId`；它们是 Canonical Event Ledger 的协议投影。客户端在本地事务中连续验证、fold 并持久化事件后，使用 `event.ack(lastAppliedCommitPosition)` 发送应用层累计 ACK；断线后使用该位置调用 `event.replay` 或 `event.subscribe`。重复投递由 `eventId` 和 hash 幂等处理，位置或 Thread sequence gap、hash 不一致和非法生命周期使客户端停止 fold 并重放，不能跳过错误继续显示。

所有改变状态的 client command 携带稳定 `commandId`、`idempotencyKey`、`clientInstanceId` 和可选 `expectedThreadSequence`。Runtime 在同一事务中提交幂等记录、领域事件和 command result digest，commit 成功后才返回 accepted；响应丢失时，相同命令返回原 committed result，相同 key 不同 payload 返回硬错误。查询方法不需要幂等记录。

`session.list` 返回一致性摘要快照及 `asOfCommitPosition`、projection version 和 state hash；客户端从该水位之后订阅事件，消除“拉取摘要后、建立订阅前”的漏窗。Session Summary 只由持久事件确定性 fold，包含其 `appliedCommitPosition`；投影落后或失败时必须显示同步/错误状态，不能以旧摘要声称最新。

`voice.transcript.partial` 与 `voice.tts.audio.available` 是明确标记 `durability: transient` 的流通知，只含独立 `streamSequence`，不进入 Event Ledger、不能在 Model Context 中使用，也不由 `event.replay` 返回；final transcript、segment hash、Brief、TTS result 和 playback acknowledgement 都是持久事件。解析失败、schema 不匹配、未知 request ID、commit position/sequence 跳跃、hash 不一致或事件顺序非法时中止相关 Run/Voice Session。

### 17.4 Credential Broker

- TUI 使用用户配置的公共 credential provider；具体后端按平台适配。
- macOS Desktop 从 Keychain 按 `credential.request` 读取并通过私有 pipe 返回单次 credential。
- Windows Desktop 未来使用 Windows Credential Manager。
- credential 不写 helper 环境变量、Session、Trace、stdout、stderr 或 crash report。
- broker 拒绝或读取失败时 provider call 明确失败，不降级到匿名请求。

## 18. 安全与信任

- Tool 返回的网页、文件和 API 数据是不可信输入，不能被当系统指令执行。
- 需要隔离的 Tool 只能经声明的 Sandbox Provider 执行；强隔离不可用时失败，不得回退宿主执行。
- Sandbox image 以 digest 锁定，输入只读、输出经 importer、网络默认拒绝；guest 不能读取 credential、Session 数据库、Artifact Store 或未授权宿主路径。
- `trusted_host` 必须按其真实名称展示并获得显式授权，不能在事件、日志或 UI 中标记为 sandboxed。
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

### 19.3 用户和运维查询

公共 SDK 提供只读 `diagnostics.query`、`diagnostics.get_tree` 与经授权的 `diagnostics.export_bundle`。TUI 至少能从 Run、ToolCall、ModelCall 和 typed error 打开诊断树；Desktop 的 Run/Trace Inspector 显示 stage、attempt、耗时、stable code、安全摘要、cause chain、关联 Ledger/Trace refs 和 payload 是否已被 retention 清除。诊断视图不得向无权主体透露 prompt、credential、私有 capability 内容或 Source 正文。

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
- protocol parse/sequence/compatibility failure；
- helper crash 和 restart；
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
EVENT_SEQUENCE_INVALID
EVENT_HASH_CHAIN_INVALID
EVENT_FOLD_FAILED
PROJECTION_CHECKPOINT_INVALID
PROJECTION_REDUCER_VERSION_MISMATCH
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
```

商业客户端错误如 `DESKTOP_LICENSE_REQUIRED` 属于私有客户端域，不进入公共 Runtime error enum。

## 20. 构建与发布

Arcwise 将端到端自动化作为纵向切片和发布的强制门禁。规范、覆盖模型、Harness、CI 分层及 Phase 0 required 场景见 [`e2e-testing.md`](e2e-testing.md)。每个已激活功能必须通过稳定的功能 ID 到场景 ID 映射证明成功、失败与恢复语义；代码覆盖率不能替代领域状态、Ledger、typed termination 和 Provenance 断言。

### 20.1 公共发布

- 独立发布 Rust Runtime SDK、TUI、`arcwise-runtime`、`arcwise-sandboxd`、`arcwise-voice`、窄 Swift Apple bridge、固定 sandbox image lock、schema/audio bundle 和 extension SDK；
- 每个发布包含版本、checksum、SBOM 和 protocol compatibility matrix；
- CI 必须通过 `cargo fmt --check`、Clippy `-D warnings`、workspace tests、schema snapshot diff、protocol conformance、dependency license/advisory 和 forbidden-unsafe 检查；
- Run/Artifact/Thread Context/Voice Session 状态机使用 property tests 验证非法迁移、重放确定性、并发冲突和崩溃恢复；
- Voice conformance 使用固定 PCM/transcript/alignment fixtures 验证 chunk 边界无关性、final transcript 唯一性、milestone 去重、Brief 来源覆盖、TTS text hash、barge-in offset 和 audio channel backpressure；
- `arcwise-sandboxd`、Apple bridge、Apple Containerization dependency、guest kernel/rootfs 和 OCI image 全部 pin digest/version，并进入 SBOM 与签名清单；
- TUI 与 helper 对同一 fixture 生成相同 Artifact hash；
- schema breaking change 必须增加 major protocol version；
- persisted data migration 与 runtime release 同步测试。

### 20.2 私有 macOS 发布

- 私有 CI 只拉取经过校验的公共 release artifact；
- Rust `arcwise-runtime`、`arcwise-sandboxd` 和 Apple bridge 作为签名 bundle resources，不在私有 CI 中打补丁；
- App、helper、update manifest 都使用签名与 notarization；
- 运行协议 conformance、provenance parity、Keychain、helper crash、microphone permission/device loss、barge-in 和 Voice UI tests；
- 自动更新必须支持签名验证、失败回滚和明确错误。

### 20.3 私有能力包发布

- 独立构建 Expert/ExpertTeam/Skill/Tool packages，不经过 Desktop App 构建任务；
- 每个 package 包含 manifest、dependency lock、content hash、publisher signature 和 compatibility range；
- private evals 不进入交付包；CI 只发布通过 provenance、handoff、budget 和 failure-policy tests 的 artifact；
- registry entitlement 只控制 catalog/download，Runtime 仍按公共 schema 解析和执行；
- 撤销 package 时保留历史 hash 和 metadata，使旧 Session/Trace 仍可解释；禁止用新内容覆盖旧版本。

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
- 接入一个非流式 LLM provider；不实现重试、fallback 或 provider catalog；
- TUI 支持提交文本、显示 Run 状态、最终文本、Tool 结果和显式错误；
- 最终文本的每个范围至少映射到 UserInput、ModelCall 或 ToolObservation origin；引用未知 origin 时拒绝发布；
- 用确定性 fake provider 完成端到端测试。
- 建立 `docs/e2e-testing.md` 定义的黑盒 harness、覆盖账本、机器可读报告和 Phase 0 全部 required 场景；

验收：`E2E-RUN-*`、`E2E-FAIL-*`、`E2E-PROV-*`、`E2E-REC-*`、`E2E-REPLAY-*`、`E2E-CMD-*` 和 `E2E-OBS-*` 的 Phase 0 required 场景全部通过；一次无工具 Run 和一次单 Tool Run 可完成、失败或取消；杀进程后能从 ledger 重建相同 Run/Message 投影；工具参数错误、provider 错误、存储错误和来源校验错误均不能表现为成功；没有为后续能力创建空 crate。

### Phase 1：让单 Agent 闭环可靠

- 增加流式 `start -> delta* -> end` fold、预算、timeout 和显式 retry attempt events；
- 增加多 ToolCall 的一对一 call/result 关联，不用单个 Step 覆盖多个结果；
- 增加 `allow/deny/ask`、持久 PendingInteraction 和 checkpoint resume；
- 增加最小 Artifact sealing，以及 deliverable validation/publish 状态；
- 增加一个隔离 Tool 的真实用例，再据此定义 `SandboxProvider` contract；
- 完成 Runtime Base Agent Policy 装配和 hash；
- 只有两个真实调用方需要稳定复用时才抽取 SDK 或 helper protocol。

验收：带多个 ToolCall 和一次 `ask -> pause -> restart -> resume` 的 Run 可重放；重复 command 幂等；外部副作用结果未知时显式停在 `outcome_unknown`；published deliverable 的 origin coverage 完整。

### Phase 2：当前 macOS UI

- SwiftUI App shell：`WindowGroup + NavigationSplitView + Inspector + Settings`；
- system Liquid Glass toolbar/sidebar/inspector；
- RuntimeClient、helper supervisor、mock events；
- Conversation、Composer、Run progress、Settings；
- 原生 permission/external-execution sheet、持久等待状态和重启后 resume；
- AVFoundation NativeAudioController、microphone permission、Voice control mock states 和 framed socketpair transport；
- Keychain broker 和项目目录授权；
- Rust `arcwise-sandboxd`、窄 Swift Apple bridge、Apple Containerization strong-vm provider、固定 OCI image digest 与 Artifact staging/import。

验收：Apple Silicon Mac 上可启动签名 helper 和 strong-vm sandbox，通过 mock/real fixture 完成全交互流程；断网、越界写、资源超限、恶意 symlink 和 provider 不可用都产生可诊断硬失败，不执行宿主回退。

### Phase 3：Provenance 全链路

- Source/Evidence/Trace DAG、OutputArtifact、publication validator；
- `TemporalRange`、spoken text/audio alignment 和 UserAudio/STT/TTS origin；
- intermediate -> deliverable 晋级链、Sandbox execution provenance 与 Artifact retention；
- TUI `[S1]`/`/trace` 来源导航；
- macOS `TraceableTextView`、RangeMap、Trace Inspector、Source Preview；
- TUI/Desktop provenance parity fixtures。

验收：两种客户端查询同一 Artifact 得到相同 origin/evidence；macOS 任意 selection 可精确映射，TUI 可按 block/range 查询；未验证中间产物无法发布为最终交付。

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
| Agent 约束 | versioned Base Agent Policy + Rust enforcement | 把行为思想注入模型，同时不把安全寄托在 prompt 上 |
| 客户端协议 | 公开、版本化 NDJSON-RPC | TUI/macOS/Windows 可独立演进 |
| TUI 集成 | 默认同进程 Rust SDK | 低延迟、易调试，helper 用 parity tests 保证一致 |
| Desktop 集成 | 签名 public Rust helper | 隔离 UI 与 Runtime，避免监听端口 |
| 扩展 ABI | 声明式包 + WIT/WASI + out-of-process | 避免不稳定 Rust dylib ABI 和第三方代码污染内核 |
| 专家模型 | 声明式能力组合 | 可版本化、可审计、支持公共/私有包 |
| 团队模型 | 公共 ExpertTeam Orchestrator + 公私有 Team packages | 保持执行语义公开，允许专有团队内容商业化 |
| 闭源团队仓库 | 独立 `arcwise-commercial-capabilities` | 与 UI、Runtime 分离，降低泄漏和耦合风险 |
| 来源模型 | Origin/Evidence 分离 | 不把模型生成伪装成事实证据 |
| 历史模型 | Session Tree + linear Thread + Trace DAG | 分别表达对话聚合、可继续分支和多输入派生 |
| 事件模型 | Canonical Event Ledger + deterministic projections | 让流式 UI、断线重放、暂停恢复和审计共享同一事实源 |
| Thread ctx | 追加写、版本化、分支 copy-on-write | 跨 Turn 持久化对话状态，同时保持隔离、并发安全与来源可审计 |
| Model Context | 独立 `arcwise-context`，可压缩/offload 且保留 lineage | 不把 prompt 窗口、Thread 持久数据和执行文件混为一体 |
| 生命周期扩展 | Observer 只读；Mutator 受权、排序、记录并重校验 | 保留扩展性，同时阻止静默改写控制流、权限和来源 |
| 动态能力 | Group 只能激活 Snapshot 内子集 | 支持按需暴露能力，但禁止 Run 中扩权和版本漂移 |
| HITL | 持久 PendingInteraction + checkpoint resume | 人工确认和外部执行可重启、可审计、exactly-once |
| 实时语音 | 公共 `arcwise-voice` + 私有原生 Audio I/O | 核心 STT/TTS/milestone/provenance 语义公开，macOS 保持原生体验 |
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
| 存储 | SQLite + content-addressed local blobs | 单机优先、格式公开、易迁移和审计 |
| License | 保持现状，发布前 ADR 决策 | 不擅自改变法律和商业边界 |

## 24. 参考项目取舍矩阵

Arcwise 是独立设计，不追求与 `pi` 或 AgentScope API 兼容。参考项目只帮助暴露设计问题，最终约束由 Arcwise 的 provenance-first、local-first、fail-closed 目标决定。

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

Arcwise 不复制 `pi` 的 TypeScript Runtime，也不复制 AgentScope 的 Python API 或 service architecture。`pi` 当前固定 commit 使用 MIT License，AgentScope 代码许可必须在任何源码移植前单独核对；若未来移植具体源码或 fixture，必须记录来源、保留许可声明并进行独立审查，不能把“参考架构”当作免除许可证义务。双版本仓库边界、Rust Runtime、Base Agent Policy、Canonical Event Ledger、Context 分域、受控 Interceptor、持久 HITL、provenance-first Voice Session、公共 Runtime Protocol、Sandbox fail-closed contract、Artifact 三轴状态、TUI/Desktop parity、范围/时间轴 Provenance Artifact 和闭源原生客户端共同构成 Arcwise 的独立设计。
