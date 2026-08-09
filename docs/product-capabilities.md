# Arcwise 产品能力目录

状态：Draft v1.12
日期：2026-08-09
上位架构：[architecture.md](architecture.md)  
模块定义：[modules.md](modules.md)
已确认交付门禁：`QA1-QA6`

可用于排期和验收的编号清单见：[feature-checklist.md](feature-checklist.md)。

逐项确认用户行为、失败表现和验收条件的功能规格见：[specs/README.md](specs/README.md)。

会话投递、ACK/replay、命令幂等、中间态恢复和左侧摘要同步的专项规格见：[session-delivery-reliability.md](session-delivery-reliability.md)。

本文是 Arcwise 当前规划产品能力的完整目录，用于产品设计、菜单规划、需求拆分、验收和版本排期。它描述“产品应该具备什么能力”，不表示这些能力已经实现。当前仓库尚未建立 Rust workspace 或 Desktop 工程，实际实现状态必须由后续 roadmap 或 issue 单独维护。

`docs/architecture.md` 仍是技术与产品边界的单一事实源。本文不得定义与其冲突的 Runtime、Provenance、Session、Voice、Sandbox 或开闭源语义。

Arcwise 是一个框架。Provenance、Expert、Artifact、可靠恢复、原生 Desktop、Voice 和 ExpertTeam 是共同构成目标产品的能力柱，不要求从中选择一个永久的“唯一主价值”。实施阶段仍需按依赖关系逐个激活纵向切片；尚未激活或尚未通过 required scenario 的能力不得被描述为已经实现。

## 1. 产品面

| 产品面 | 能力范围 |
| --- | --- |
| Arcwise OSS | 公共 Runtime、TUI、Expert/ExpertTeam、Tool、Skill、LLM、Voice、Session、Artifact、Provenance、Sandbox、SDK 和协议 |
| Arcwise Desktop | macOS 原生客户端、原生音频、系统权限、Keychain、商业授权、签名更新和更完整的可视化交互 |
| Arcwise Commercial Capabilities | 私有 Expert、ExpertTeam、Skill、Tool、知识配置、评测和签名 Registry |

公共与私有产品使用同一 Runtime Contract。Desktop 和商业能力不得复制或修改 Agent Loop、Team orchestration、Artifact lifecycle 或数据血缘规则。

## 2. 一级产品菜单

```text
Arcwise
├── 工作区
├── 会话
├── 专家
├── 专家团队
├── 工具与技能
├── 工作产物
├── 数据血缘溯源
├── 语音
├── 能力中心
├── 搜索
├── 通知
├── 诊断
├── 设置
└── 账户与商业服务（Desktop）
```

Desktop 推荐将高频导航放在左侧，将对象详情放在右侧 Inspector：

```text
左侧导航                           右侧 Inspector
工作区                             当前 Run
├── 新建会话                       Sources / Evidence
├── 搜索                           数据血缘 / Trace
├── 会话摘要列表                   Artifacts
├── 工作产物                       Thread Context
├── 专家 / 专家团队                Team
└── 设置                           Diagnostics
```

已确认的首版 Desktop 导航以会话、工作产物、Expert 和 ExpertTeam 为左侧主要入口。来源和事实依据跟随当前内容在正文标记与右侧 Inspector 中展示；Voice 位于当前会话工具栏；设置使用 macOS 标准设置窗口。

## 3. 工作区

工作区是用户组织项目和会话的产品导航边界，不是 Runtime 的 Sandbox Execution Workspace。

### 3.1 工作区管理

- 新建、打开、切换和关闭工作区；
- 允许不绑定本地目录的纯会话工作区；
- 一个工作区可以授权多个本地目录；
- 最近工作区；
- 工作区名称、路径和基本信息；
- 工作区级搜索；
- 工作区设置和默认能力；
- 工作区级会话、Artifact、Source 和诊断入口；
- 工作区不可用、移动或权限失效的显式错误。

### 3.2 文件与项目授权

- 选择本地项目目录；
- 每个目录分别展示读取、写入和导出权限，并可单独收紧、修复或撤销；
- macOS security-scoped bookmark；
- 文件读取、写入和导出授权；
- 授权范围展示与撤销；
- 失效 bookmark 修复；
- 禁止把工作区目录授权自动扩大为 Sandbox 或 Tool 权限。

## 4. 会话

Session 是一棵持久对话分支的聚合；Thread 是其中一条可继续执行的线性分支；Turn 是一次用户输入；Run 是 Expert 或 ExpertTeam 对该 Turn 的一次执行。

### 4.1 会话生命周期

- 新建、打开、关闭和恢复会话；
- 会话标题、重命名、置顶、归档和删除；
- 第一条任务发送后自动生成一次标题；后续只建议不自动修改，用户手动改名后永不自动覆盖；
- 最近会话、运行中会话、等待确认会话和失败会话；
- 会话导出与跨客户端读取；
- 导出前确认范围；默认包含消息、Artifact、来源关系和来源 metadata，Source payload、raw audio 和诊断内容需用户另选，credential 永不导出；
- 崩溃后从 Event Ledger 和 checkpoint 恢复；
- 更正通过新 revision 完成，不原地修改已发布产物；
- 归档只改变列表展示，不停止任务或破坏恢复能力；
- 清理或永久删除正在运行、等待确认或结果未知的会话前，必须先停止任务并提示仍可能存在的外部影响。

### 4.2 左侧会话摘要

左侧会话摘要是 Session、Thread、Run、PendingInteraction、Artifact、Provenance、Team 和 Voice 的只读组合投影，不是独立事实源。

每条摘要至少支持：

- 会话标题；
- 最近一条可展示消息或已发布交付物摘要；
- 最后活动时间；
- 当前 Thread 和分支标记；
- 当前或最近使用的 Expert/ExpertTeam；
- Run 状态：运行、等待、失败、取消、完成；
- PendingInteraction 等待授权状态；
- Team Run 进度、失败成员数和 synthesis 状态；
- intermediate 和 deliverable 数量及发布状态；
- Provenance 校验、Evidence coverage 和 unsupported claim 状态；
- Voice Session 状态；
- 未读、置顶、选中和归档等客户端展示状态。

摘要必须由已提交事件更新。provisional stream 可以形成“运行中”提示，但不能冒充已发布答案；摘要投影失败必须明确显示，不能静默展示陈旧内容。

### 4.3 Thread 与分支

- 查看当前 Thread；
- 查看 Session Tree；
- 从任意已发送 User Message 或 published Agent answer 创建新分支；provisional stream、状态和错误消息不能作为分叉点；
- 新 Thread ID、父 Thread ID 和 fork event；
- 继承分叉点可见消息和 Context snapshot；
- 分支后的 Context copy-on-write；
- 父子 Thread 后续写入隔离；
- 在线性 Thread 与分支树之间导航。

### 4.4 对话消息

- 用户消息和 Agent 消息；
- `start -> delta* -> end` 流式事件；
- provisional 流式内容；
- published deliverable 主回答；
- intermediate 工作产物区域；
- 系统状态、进度、等待和错误消息；
- 复制、引用、预览和导出；
- HumanEdit 更正和 revision；
- 从消息打开 Source、Evidence、Trace、Run 和 Artifact。

### 4.5 输入与 Composer

- 文本输入、发送和取消；
- 文件、文件夹、Source 和 Artifact 引用；
- Expert、ExpertTeam、Model 和 Capability Group 选择；
- Voice 开关；
- 同一 Thread 有 Run 执行时，新输入明确选择排队（默认）、停止当前 Run 后执行或创建新分支执行；不得静默注入当前 Run；
- 输入长度、附件、权限和 schema 预检；
- 键盘、粘贴、拖放和系统文件选择器；
- 手动键入、粘贴、语音转写、消息引用、Source/Artifact 范围引用和文件引用按片段区分；
- 混合输入保留每个文本范围/附件的采集方式、来源引用、selector、采用时 hash 和用户 action；
- 编辑、移除引用、取消、确认和发送等领域行为进入 Canonical Event Ledger；
- 默认不采集逐键记录、鼠标轨迹、未提交草稿或未采用的剪贴板内容；
- 默认不持久化未发送草稿；用户可显式开启 client-local 最新草稿恢复，发送/放弃后删除，不进入 Session、搜索或导出；
- 发送后以原子事务创建 UserAction、InputContribution、SourceRecord、Message 和 Turn 关联。

## 5. Agent 运行

### 5.1 Run 与 Turn

- 创建 Turn 和 Run；
- 同一 Thread 同时只允许一个 active Run；并行任务必须进入独立分支；
- Run Snapshot 创建与冻结；
- queued、running、waiting、compiling provenance、validating、published、failed、cancelled 和 aborted 状态；
- 执行阶段、进度、耗时和预算；
- 进度只显示真实阶段和可验证数量；只有工作本身提供确定总量时才显示百分比，禁止模型猜测进度或剩余时间；
- 暂停、恢复、取消和显式重试；
- Run、Turn、Message 和 Artifact 关联；
- `run.completed` 与 `artifact.published` 的明确区分。
- 每个 Run 恰好一个 RunTermination，保存终态、停止原因、发起者、请求/实际停止时间、最后事件/checkpoint、错误与受影响 call；
- 正常完成、用户主动停止、LLM 失败、Tool 失败、Policy 拒绝、Provenance 拒绝、预算/超时、Runtime/依赖失败分别建模；
- 用户停止请求先作为 UserAction 落账，确认安全取消后才显示 cancelled；
- Run 停止不自动关闭 Thread/Session，Session/Thread 仅由显式关闭事件终止；
- Voice Session 停止原因与 Run termination 分开保存；
- 重启后默认不自动继续未完成 Run；只有能证明没有外部影响且存在可靠 checkpoint 时，才向用户提供显式继续操作；
- 结果未知的外部动作阻止后续自动执行；用户可以查询外部状态、补录带来源的实际结果或放弃并新建 Run。
- 新输入排队后立即持久保存但不进入当前 Run；可在开始前取消或创建 HumanEdit revision；
- 预算使用到 75%/90% 时分别提醒，达到上限或下一步确定超限时停止；active Run 不允许加预算，使用更高预算创建引用原 Run 的 continuation Run；
- 重新运行提供“原设置重试”（默认）与“当前设置重新运行”，两者都创建新 Run；原资源不可用时禁止静默替换。

### 5.2 Run Snapshot

- 固定 Base Agent Policy 和 prompt assembly hash；
- 固定 Expert 或 ExpertTeam；
- 固定 Model、Tool、Skill 和权限；
- 固定 Thread Context snapshot；
- 固定 Voice provider、voice 和 brief policy；
- 固定 Capability Groups 和 Interceptors；
- 固定所有 resource version 和 content hash；
- 运行中禁止安装、解析或授权新能力。

### 5.3 Agent Loop

- Model 调用；
- 默认展示明确标为 provisional/尚未检查的模型流；用户可在设置中隐藏，隐藏不改变领域记录；
- Tool call proposal；
- Tool 执行和 Observation 回填；
- 多轮 model/tool 循环；
- Context 重装配；
- max turns、Tool calls、token、时间和团队预算；
- cancellation 和 timeout；
- Expert 可以预先声明有限 retry 次数和间隔；每次 attempt 可见且可追踪，达到上限后停止并等待用户决定；
- typed worker result 返回 single-owner reducer；
- 所有状态变化先进入 Canonical Event Ledger。

## 6. 专家

### 6.1 专家浏览

- 公共、私有、已安装、最近使用和收藏专家；
- 搜索、筛选和查看详情；
- 名称、说明、版本、发布者、签名和内容 hash；
- 兼容版本和依赖状态；
- 首版内置“通用任务 Expert”和“严格证据 Expert”；
- 首版支持从本地目录安装 Expert，在线商店后续启用且未启用前不显示假入口；
- 公开 Expert 展示完整工作说明；商业 Expert 可以隐藏具体工作秘诀，但必须展示用途、发布者、版本、权限、能力要求、交付标准、证据要求和稳定内容指纹。

### 6.2 专家定义

- 路由意图和优先级；
- Expert instructions；
- Model 能力要求和偏好；
- Tool 与 Skill 依赖；
- 网络、文件、Context 等权限；
- 输出 schema 和 Provenance 策略；
- Voice milestone policy；
- Turn、Tool、token 和 timeout 预算。

### 6.3 专家解析与运行

- Expert 是不可变、带版本和内容指纹的工作配置，只配置统一的公共 Agent Loop，不拥有另一套执行引擎；
- 首版由用户显式选择 Expert；系统可以推荐，但用户确认前不得自动选择或开始任务；
- semver 解析；
- dependency lock；
- package signature/hash；
- Model 能力匹配；
- 权限和 Base Policy 冲突检查；
- 解析结果写入不可变 Run Snapshot；
- 缺失、冲突或不兼容时阻止 Run 创建；
- Run 开始前，用户可以更换满足要求的 Model、调整预算、关闭可选 Tool 或进一步收紧权限；不得删除必需能力、扩大权限或降低 Evidence 要求；
- Expert 更新只影响更新后创建的新 Run，不改变正在执行或已完成的 Run。

## 7. 专家团队

专家团队是一级产品能力，负责多 Expert 分工、协作、交接和最终合成；它不是多个聊天窗口的简单组合。

### 7.1 团队浏览与管理

- 公共、私有、已安装、最近使用和收藏团队；
- 团队搜索、安装、更新和移除；
- 团队名称、说明、版本、发布者、签名和兼容性；
- 团队成员、Coordinator、拓扑、权限、预算和输出契约详情；
- 团队功能首次交付时提供两个可运行的公开示例：四人证据研究团队（规划、研究、核查、汇总）和四人软件变更团队（代码理解、修改、验证、复核汇总）。

### 7.2 团队定义

- Coordinator；
- 固定成员及其 Expert 版本；
- 首版同时支持 sequential、parallel 和 coordinator 三种预先声明的工作方式；
- allowed handoff graph；
- append-only Team Memory schema；
- Thread Context namespace 权限；
- required members；
- failure policy；
- designated synthesizer；
- output schema、Provenance 和总预算。

### 7.3 团队运行

- `team_run_id`；
- 每个成员独立 `member_run_id`；
- 每个成员有独立任务状态、Event stream、Model Context、Tool Call、Sandbox lease、预算和失败结果；
- 成员任务、状态、Model Call、Tool Call、预算和错误；
- 成员 intermediate Artifact；
- required member completion；
- Team budget 和 timeout 是所有成员、全部尝试、交接和最终汇总合计的硬上限，并行执行或重复交接不能绕过；
- Run 开始前，用户可以停用 optional member、调整团队/成员预算和进一步收紧权限；required member 不能删除，Run 开始后成员、分工、预算、权限和拓扑固定；
- 默认 required member 失败导致 Team 失败；
- 只有 manifest 预先明确允许时才能产生部分结果，并醒目标记缺失成员、未完成任务和受影响结论；
- 默认显示团队整体进度，用户可展开成员任务、Model/Tool、费用、Artifact、Handoff 和错误；
- 用户可停止整个 Team 或 optional member；停止请求传播到成员，但必须等待并保留每个成员的真实结束结果和“结果未知”；停止 required member 时 Team 失败，或在预先允许时进入不完整结果流程；运行中不能添加新成员。

### 7.4 团队协作

- typed inbox；
- Handoff 发送者、接收者、原因和时间；
- Handoff 输入 Source、Evidence 和 Artifact refs；
- Handoff 接收、唤醒、处理和确认；
- append-only Team Memory，只属于当前 Team Run，与 Thread Context 分开；
- Memory writer、来源和 revision；
- 禁止伪装用户消息、共享未授权私有 Context 或默认共享 mutable workspace。

### 7.5 团队合成

- 检查 required members；
- 在固定的事件位置生成可查询的“是否允许汇总”检查结果；required member 未完成或外部影响仍为“结果未知”时阻止汇总；
- 收集被采用的成员 Artifact 和 Evidence；
- 指定 synthesizer 执行最终合成；
- 覆盖成员失败、Handoff 和 Team Memory lineage；
- 普通成员只产生 intermediate Artifact；只有预先指定的 synthesizer 可以请求新的 deliverable，不原地翻转成员 intermediate role；
- 提前允许的不完整结果必须写明缺失或失败的 required member、未完成任务和受影响结论；
- 通过统一 publication gate 后发布团队交付物。

## 8. 模型、工具与技能

### 8.1 Model 与 Provider

- Provider 和 Model 列表；
- Model capability、context limit 和参数；
- 默认 Model 和 Expert model policy；
- opaque credential broker；
- request/response metadata 和 provider request ID；
- streaming delta、tool call、usage 和取消；
- retry policy 及每次 attempt 记录；
- authentication、rate limit、timeout、protocol 和 capability failure。
- 内置 provider 可以是公开 Rust 实现；第三方或商业可执行 provider 只能在 Sandbox worker 中使用受限组件或独立进程协议，不能作为动态库加载进 Runtime；

### 8.2 Tool

- Tool 列表、搜索、详情、版本和来源；
- 首批内置文件读取/搜索、文件修改、隔离命令执行和网页/API 获取，全部使用公开 Tool 合同；
- argument schema 和 output schema；
- Tool permissions；
- execution target；
- ToolCall revision；
- allow/deny/ask 预检；
- 执行、取消、timeout 和 retry；
- stdout/stderr、结构化结果和 usage；
- Observation、Source 和 Evidence capture；
- 失败不能返回貌似成功的 content；
- 第三方或商业可执行 Tool 只能通过受限组件或独立进程运行，仍由 Runtime 统一检查权限、隔离、结果和来源；
- 第三方可执行代码不能以动态库进入 Runtime 权威进程；受限组件和独立进程都由 Sandbox provider 启动，只获得本次调用已授权的能力句柄；
- Tool 在执行前固定只读、本地修改、可安全重复的外部修改或不可安全重复的外部修改类别；每次尝试分别记录是否尚未发出、确认未生效、已经生效或结果未知；
- 同一逻辑操作安全重试时保持同一个重复请求保护编号，但每次尝试都有独立编号；参数或范围变化必须创建新操作版本；

### 8.3 Skill

- Skill 列表、搜索、详情和版本；
- manifest、instructions 和 content hash；
- Skill 是声明式说明和资源，本身不能执行代码，只能请求任务快照中已有的 Tool；
- Skill 包内脚本、安装命令、hook 或初始化步骤不会在安装、加载或注入时执行；
- 公开 Skill 展示完整工作说明；商业 Skill 可以隐藏具体方法，但必须展示权限、数据去向、外部影响、交付标准、来源要求和稳定内容指纹；
- allowed Tools 和 required capabilities；
- Expert 依赖解析；
- prompt segment 编译；
- Skill injection Trace；
- 冲突、签名、hash 和权限失败。

### 8.4 Capability Group

- 查看 Snapshot 中已解析的能力组；
- 激活或停用其中的能力子集；
- 记录激活事件；
- 禁止借激活解析新 Tool、Skill、Model、Expert 或权限。

### 8.5 Lifecycle Interceptor

- Observer 只读订阅；
- Mutator snapshot authorization；
- deterministic ordering；
- before/after hash；
- mutation Trace；
- schema、permission、provenance 和 publication 再校验；
- crash、timeout、顺序和 replay mismatch 显式失败。

## 9. 权限与人工确认

### 9.1 权限决策

- `allow`、`deny`、`ask`；
- Tool、文件、网络、Source、Context、Model 和 Sandbox scope；
- 已授权工作区中的读取/搜索默认允许；写入、联网和隔离执行默认询问；
- 普通授权可限本次、当前会话或当前工作区；高风险外部动作只允许逐次确认，第一版不提供跨工作区永久允许；
- 项目信任和 principal；
- 决策理由和 policy trace；
- deny 立即失败，不能静默降级。

### 9.2 PendingInteraction

- 持久等待记录；
- permission 和 external execution 类型；
- interaction ID、request hash 和 checkpoint；
- 批准、拒绝、取消和过期；
- responder identity；
- 逐个 ToolCall 决策；
- 同风险、同用途和同期限的明确多文件/多域名范围可在一个界面确认并逐项取消选择；高风险外部动作不批量确认；
- 不接受未展开的通配范围；新增目标或参数/范围变化创建新 ToolCall revision 并重新确认；
- 编辑参数时创建新 ToolCall revision；
- 重启后恢复；
- unknown、stale、duplicate 和 unauthorized response 拒绝；
- exactly-once resume。

### 9.3 外部执行

- 展示待执行动作和参数；
- 记录实际执行 actor；
- 输入外部结果；
- Tool output schema 校验；
- Source/Evidence capture 和 content hash；
- 外部失败、取消和超时；
- 客户端声明不能自动成为可信 ToolResult。

## 10. Sandbox

- Sandbox provider 和 profile；
- strong-vm isolation；
- 固定 OCI image digest；
- 每个 Run/Member Run 独立 lease；同一 Run 的命令按顺序复用临时工作目录，终止后不得由 continuation 重新附着；
- readonly Source/Artifact mounts，不把用户项目直接挂成可写目录；
- 每个 ToolCall 独立 output staging 和候选结果；
- 网络默认拒绝，明确目标经 broker 访问；credential 按单次请求注入，不进入 guest、日志或历史；
- CPU、内存、磁盘、时间和进程资源限制；
- VM/container start、exec、stop 和 cleanup；
- stdout/stderr 和 execution record；
- network、filesystem、resource 和 symlink violation；
- output candidate capture；
- 候选文件或修改经路径、base hash、授权和 provenance 检查后，才由受控内置文件操作原子写回项目；
- provider unavailable/profile unenforceable 时硬失败；
- required sandbox 永不回退宿主执行；
- `trusted_host` 只作为未来协议类型保留，第一版 resolver、policy 和客户端全部拒绝激活；
- 第一版不提供宿主机执行高级开关；所有命令和程序只在满足要求的隔离环境中运行。

## 11. 工作产物

### 11.1 产物浏览

- 全部、中间、最终、已发布、已拒绝和已替代产物；
- 当前会话、Run、Team member 和工作区范围筛选；
- Desktop 和 TUI 的首个可用版本都提供工作区级浏览、筛选、搜索、打开来源、固定、下载和导出；
- Arcwise 可以封存任意文件；首版直接预览文本、结构化数据和图片，其他文件至少可验证和下载，完整音频预览随 Voice 功能启用；
- 下载、导出、固定和 retention 信息；
- 查看来源、Evidence、Trace 和 revision。

### 11.2 Artifact 生命周期

- Sandbox output 或 streamed draft 仍是 provisional；
- Artifact candidate；
- import 和 content hash；
- immutable seal；
- `role`: intermediate/deliverable；
- `status`: sealed/validating/validated/published/rejected/superseded；
- `audience`: runtime/team/user；
- intermediate 到 deliverable 创建新 revision；
- published 内容不可原地修改；
- correction 通过 superseding revision；
- rejection reason 和 candidate hash 保留；
- 每个正常最终回答对应一份正式 deliverable，聊天窗口只显示同一内容的阅读投影，不保存另一份可分叉的答案；
- 用户可以基于 intermediate 发起新的合成任务，但不能通过改标签将其直接变成 deliverable；
- Artifact payload 默认跟随 Session 保存，固定后不参与自动清理；清除单份 payload 时保留 hash、来源关系和删除记录；
- 永久删除整个 Session 时清除其消息、Artifact 正文和文件；其他 Session 的既有引用只保留“来源已删除”状态，不保留原文副本。

### 11.3 Publication

- output schema；
- audience 和 permission；
- Origin coverage；
- factual Evidence coverage；
- adopted intermediate coverage；
- Team member/handoff/memory coverage；
- Source、Evidence、Event 和 Context revision 存在性；
- hash 和范围合法性；
- 只有 validated deliverable 可以 published；
- validation failure 禁止降级为无来源答案。

## 12. 数据血缘溯源

数据血缘溯源是一级产品能力，统一包含 Source、Evidence、Trace、范围映射、Artifact lineage、Context lineage、Team lineage 和 Voice temporal lineage。

### 12.1 血缘总览

- 当前会话、Thread、Run、回答和 Artifact 的血缘总览；
- Desktop 在正文旁提供轻量来源标记，并在右侧详情区展示完整来源；TUI 提供段落/文字范围标记和详情导航；
- Origin coverage；
- factual Evidence coverage；
- supported、partially supported、unsupported 和 not applicable；
- 普通 Expert 可以发布醒目标记为“缺少依据”的事实；证据要求严格的 Expert 必须拒绝发布缺少依据的事实；
- 未知引用、hash 不匹配、权限不足和发布失败；
- 上游来源与下游产物数量；
- Team、Context、Sandbox 和 Voice 血缘状态。
- 发布只针对不可变 sealed revision；来源编译和校验成功后原子写入 validated/published，失败原子写入 rejected，不能留下半发布状态。

### 12.2 Source

- UserInput、UserAudio；
- SystemInstruction 和 Skill；
- ToolObservation、Document、Web、Database 和 API；
- ModelGeneration；
- SpeechRecognition 和 SpeechSynthesis；
- Computation 和 HumanEdit；
- 稳定 Source ID、不可变 Source revision、前一 revision、title、locator、captured time、content hash、Artifact ref 和 access policy；
- 本地文件、外部网页和 API 保存采用时加密快照及 hash，不能只保存路径或可变化 URL；原内容变化创建新 revision，旧引用不漂移；
- 第一版来源预览支持用户输入、本地文件、工具结果、网页快照和 API 返回；数据库内容在对应数据库工具启用后加入；

### 12.2.1 用户动作与输入贡献

- UserAction 保存会改变领域状态、输入语义、权限决策或结果血缘的用户行为；
- InputContribution 保存 `typed`、`pasted`、`voice_transcript`、`message_quote`、`source_reference`、`artifact_reference`、`file_reference` 和 `human_edit`；
- 内容 origin 与采集方式分开建模，同一消息支持多种 contribution 混合；
- 引用保存不可变目标 revision、精确 range/selector 和采用时 hash，不只保存路径或展示文本；
- 行为、输入贡献、消息 revision 与下游 Trace 可双向查询和导出；
- 引用过期、hash mismatch、range 缺口或权限失败时拒绝发送，不静默转成手动输入。

### 12.3 Evidence

- Evidence Fragment；
- Source 关联；
- selector、quote 和 fragment hash；
- 原始位置和 Source Preview；
- Evidence access permission；
- 外部事实与模型生成 Origin 的区分；
- Thread Context、Model Call、STT 和 TTS 不自动成为外部 Evidence。

### 12.4 Trace DAG

- Canonical Event Ledger 是唯一事实源，Trace 是“如何执行”的投影，Data Lineage 是“内容如何派生”的投影，三者不互相替代；
- Trace timeline 和 DAG；
- User input、Model Call、Tool Call、Skill、Context、Sandbox、Team 和 Artifact 节点；
- input/output refs；
- parent event；
- started/succeeded/failed/aborted；
- actor、时间、错误和 node hash；
- 上游反查、下游查询、路径高亮、筛选和导出；
- cycle、unknown reference 和 replay mismatch 检查。

### 12.4.1 Canonical Data Lineage Graph

- 每份可寻址数据使用 immutable `LineageNode`，内容变化创建新 revision/node；
- `DerivationEdge` 表达 child 数据实际采用的一个或多个 parent 数据，不以单一 `parent_id` 限制多输入派生；
- typed relation 包含 extract、transform、summarize、combine、quote、transcribe、edit 和 synthesize；
- child/parent mapping 支持 Whole、TextRange、StructuredPath、MediaRegion 和 TemporalRange；
- parent 必须先于 child 提交；self-edge、future parent、cycle、unknown ref 和未授权 ref 硬失败；
- 所有非 root 节点必须递归到带 hash 的 CapturedSource、锁定资源或明确 Runtime primitive fact；Model、Tool、Context、Artifact、summary 和 HumanEdit 不能截断来源链；
- canonical node/edge 随 Runtime 领域事件原子提交，客户端、Tool、模型和查询投影都不能直接写入；
- payload retention 后保留 hash、selector、producer event 和 tombstone metadata，避免悬空边。

### 12.4.2 血缘查询

- `ancestors` 逐层回到合法 roots；
- `descendants` 查询一份 Source 影响的下游数据和 Artifact；
- `paths` 查询两个 node 间的确定派生路径；
- `explain` 对指定 selection 返回采用的 parent ranges、producer Trace 与 Evidence 状态；
- 查询固定 `as_of_commit_position`、projection version 和 state hash；
- depth/row/byte/execution budget 超限返回显式 incomplete、continuation 和 truncation reason；
- 未授权 node 返回 opaque/redacted placeholder 保持链连续，但不泄露 locator、title、selector 或正文；
- publication validation 使用 canonical snapshot，不依赖滞后、分页或权限裁剪后的外部查询结果。

### 12.5 输出范围血缘

- TextRange；
- Structured Node；
- MediaRegion；
- Audio TemporalRange；
- Origin refs；
- Evidence refs；
- derivation event；
- claim type 和 support status；
- Unicode code point 范围；
- 统一使用 `[start, end)` 半开区间，绑定 exact content hash 和总 code-point 长度；原文不为范围映射做 Unicode 规范化；
- 第一版即记录精确 Unicode 文字范围；无法获得更细粒度来源时使用诚实的整段映射，不伪造精度；
- Desktop 原生 selection 和 TUI block/range 查询。

### 12.6 Artifact 血缘

- candidate producer；
- intermediate 和 deliverable；
- `derived_from_artifact_refs`；
- revision 和 supersedes；
- publication lifecycle；
- adopted intermediate coverage；
- retention 后仍保留 metadata、hash 和 producer event，避免悬空边。
- candidate 和流式草稿没有 Artifact 身份；封存才创建 revision，晋级、更正、内容或 role/audience 变化都创建新 revision，published revision 不可覆盖；

### 12.7 Team 血缘

- Team Run 和 Member Run；
- 成员输入、Tool、Source、Evidence 和 Artifact；
- Handoff 发送者、接收者和引用；
- Team Memory writer 和来源；
- required member 和失败成员；
- synthesis 采用的成员产物；
- 最终 Team deliverable 的完整派生路径。

### 12.8 Context 血缘

- Thread Context read/write/delete；
- key、namespace 和 exact revision；
- Context snapshot 和 branch inheritance；
- Model Context selection；
- compaction summary 覆盖的原事件范围；
- offload blob/Artifact ref；
- summary 是派生 Origin，不自动成为 Evidence。

### 12.9 Voice 血缘

- UserAudio segment；
- STT final transcript 和 correction；
- milestone event；
- Spoken Brief text 和 Evidence；
- TTS call、voice、text hash；
- provider alignment 或保守 whole-segment mapping；
- playback acknowledgement；
- 任意已听时间范围回到 spoken text、milestone、Origin 和 Evidence。

### 12.10 血缘操作

- 查看原始 Source/Evidence；
- 从输出范围定位上游；
- 从 Source 查询下游回答和 Artifact；
- 比较 Artifact revision；
- 查看失败和 rejected publication 原因；
- 导出同时包含供人阅读的报告和供程序核对的文件清单；
- Provenance 包包含 `report.md`、RFC 8785 canonical `manifest.json`、manifest digest 和获准 payload；逐文件保存路径、大小、media type 与 SHA-256；
- unsigned 导出明确标为未签名，只能验证文件与 manifest 自洽，不能证明整包未被替换或作者身份；Ed25519 验证区分无效签名、有效但未信任公钥和有效可信公钥；
- 导出 Trace、Evidence package 和审计报告；
- TUI/Desktop 对同一 Artifact 返回一致血缘结果。

## 13. Thread Context 与 Model Context

Thread Context、每次 Model Call 的输入快照、Sandbox 临时目录和 Artifact Store 是四类独立数据。内容跨域使用时只传递经过校验的不可变 revision/hash 和来源关系；写进临时目录、进入模型输入或生成自动摘要都不会自动创建长期记忆或正式 Artifact。

### 13.1 Thread Context

- Thread 范围持久结构化数据；
- 用户可以直接新增、修订和删除；普通变化创建新版本，已完成任务继续引用当时版本；
- Expert 在当前 Session 首次写入目标、限制、偏好、项目状态等记忆类别时询问；同 Expert 同类普通写入不重复询问，扩大范围或删除时重新确认；
- 默认展示全部有效条目的易读摘要，可展开完整内容、来源、写入原因和修改历史；
- 用户可将条目标为“不交给模型”；内容仍保留供用户查看，但不进入后续模型调用、自动摘要或 Expert/Team 自动输入；
- namespace/key/schema/value/hash；
- inline 或 blob value；
- revision 和 expected revision；
- append-only put/delete/tombstone；
- namespace ACL；
- read/write/delete events；
- immutable snapshot；
- branch copy-on-write；
- Context 中的事实仍需 Evidence；
- secret 正文即使获得用户确认也拒绝写入 Context；只允许保存安全存储生成的不透明引用，且该引用不交给模型，只能由获准 Tool 的凭据边界解析；
- 永久删除 Session 时清除 Context 正文及历史；跨 Session 既有引用只保留来源已删除、内容指纹和必要删除记录。

### 13.2 Model Context

- 每次 Model Call 的不可变输入快照；
- 快照固定实际输入的顺序、版本、内容 hash、来源引用、token estimator、预算、取舍结果和最终 request hash；相同输入与规则产生相同快照；
- Base Policy、ResolvedPolicy、Expert、Skill、Context、Message、Tool Observation 的固定装配顺序；
- token estimator 和 budget；
- segment selection/drop event；
- 输入在装配前分为必须原样保留、允许带来源摘要的必需内容和可以省略的补充内容；客户端或模型不能自行降低要求；
- compaction 和 offload；
- summary lineage；
- 自动摘要显示非阻塞提示，用户可查看摘要内容及其覆盖的原消息、ToolResult 和 Context revision；
- 摘要无法回到原内容或省略必需输入时阻止 Model Call，不静默截断；
- 省略补充内容时明确记录内容 revision/hash 和原因；必需内容仍装不下时在请求模型前明确失败；
- prompt assembly hash；
- unauthorized Source/Context 禁止读取；
- lineage 不完整时 Model Call 失败。

## 14. 实时语音

### 14.1 Voice Session

- 用户显式开启和关闭；
- Voice Session 归属 Thread，可跨多个 Run；
- 输入和输出两个独立状态机；
- Voice Session、输入、输出、Run 和 Thread 分别记录状态与结束原因；停止其中一个不能直接改写其他状态；
- microphone permission 和 device；
- duplex/echo control capability negotiation；
- 不支持时明确使用已解析 half-duplex policy 或失败；
- 无后台监听和 wake word；
- Voice 只有在语音输入和经校验的阶段播报两条流程都可用、可停止、可恢复且有来源记录时才标记为已交付。

### 14.2 输入语音

- PCM capture 和 framed binary channel；
- audio format、sequence、buffer 和 backpressure；
- 音频帧走独立版本化二进制通道，不逐帧写 Event Ledger；持久历史只记录 stream/segment、sequence range、格式、时长、字节数、hash 和终态；
- VAD；
- streaming STT partial；
- final transcript 才能创建 Turn；默认先进入 Composer 等待用户确认，用户可在明确风险提示后开启自动发送；
- transcript correction 创建 HumanEdit revision；
- UserAudio/STT lineage；
- 默认在 final transcript 提交后删除 raw audio，只保留 transcript、hash 和删除记录；用户可显式启用随 Session 加密保存；
- “停止任务”必须先形成 final transcript，再提交与按钮相同的 stop request；含糊表达不能猜成取消；
- permission、device、channel、buffer 和 STT failure。

### 14.3 阶段播报

- meaningful completed milestone；
- milestone eligibility、coalescing 和 deduplication；
- 默认在重要步骤完成、等待用户、失败/取消和最终完成时播报；相邻进度合并，用户可以关闭播报或只播最终结果；
- 简短 Spoken Brief：已完成、关键结果、下一步；
- Brief schema、时长、来源和 Evidence 校验；
- milestone、Brief 和 TTS request 只由公共 Runtime 产生；原生客户端不能生成或播放未记录的口头摘要；
- streaming TTS；
- voice/provider 必须来自 Run Snapshot；
- 不逐 token 朗读，不输出 private chain-of-thought。

### 14.4 播放与 Barge-in

- 播放、暂停和停止；
- playback acknowledgement；
- acknowledgement 记录真实播放终态和实际播放位置；收到完整音频不等于已经播放完成；
- 按钮停止播放始终可用；只有设备与 provider 的 echo control 满足要求时，用户说话才自动停止播放，否则明确使用 half-duplex；
- 不自动把停止播放解释为 Run 或 Tool cancellation；
- 不声称外部副作用已回滚；
- 实际 sample level，可访问性和 Reduce Motion。

## 15. 搜索与导航

- 搜索工作区和会话；
- 搜索 Message、Artifact、Source、Evidence 和 Trace Event；
- 默认全文索引 Message/Artifact，Source 默认只索引名称与 metadata；Source 正文由用户按 Workspace 明确开启，关闭后删除正文索引副本；
- 搜索索引是可从事件账本重建的本地副本，不保存受保护正文的明文词项；
- 每次搜索都返回“查询看到的账本位置”“索引完成到的位置”、完整/落后/重建/清理/失败状态和结果完整性；不能把不完整空结果说成没有内容；
- 命中后重新检查当前权限并核对原文，过期索引、旧摘要或旧权限不能泄露结果；
- 搜索 Expert、ExpertTeam、Tool、Skill 和 capability package；
- 按状态、时间、类型、发布者、Run、成员和来源筛选；
- 从会话摘要进入 Conversation；
- 从输出范围进入 Source/Trace Inspector；
- 从 Trace 进入 Tool、Model、Context、Team 和 Artifact；
- 从 Source 反查所有下游产物。

## 16. 通知与状态

- 默认通知等待用户、失败、取消和最终完成；中间 Artifact、成员完成和普通进度默认不通知，可由用户开启；
- Runtime 只根据已经保存成功的领域事件生成持久通知意图；同一事件、策略和渠道有稳定去重编号，重启或重放不会重复通知；
- Desktop、TUI 和系统 adapter 只负责把通知送出去；送达失败只进入诊断，不改变 Run、Team 或 Artifact 的真实状态；
- 锁屏和系统通知默认只显示最少状态与不透明编号，不显示用户正文、Source 标题、Tool 参数、私有能力名称或凭据；
- Run 完成、失败和取消；
- 等待用户授权；
- Tool、Model、Sandbox、Team 和 Voice failure；
- Artifact validated、published、rejected 和 superseded；
- Provenance coverage failure；
- Context revision conflict；
- helper crash 和恢复；
- Desktop 系统通知必须由用户设置控制。

## 17. 存储、导出与恢复

### 17.1 Canonical Event Ledger

- append-only events；
- stream sequence 和 checksum；
- atomic batch append；
- deterministic fold；
- projection checkpoint；
- replay 和 projection rebuild；
- sequence/hash/fold failure 显式中止；
- 禁止修改或跳过历史事件。

### 17.2 本地存储

- SQLite 保存 Ledger、projection、Session/Thread、Context、Trace/lineage/coverage、Artifact metadata、PendingInteraction、Voice、Sandbox 和 Registry index；
- 加密 content-addressed blobs 保存 Source snapshot、文件、大 Tool 结果、provider response、Artifact 和媒体；每个 payload 使用独立 data key，并由 owner Session key 包装；
- DuckDB 仅在生产规模 benchmark 证明 SQLite 未满足已定义 SLO 后，作为可删除、可重建的跨 Run lineage/observability 分析 projection；
- DuckDB 不保存唯一事实、不参与 SQLite 业务双写、不参与 publication validation，按 Ledger commit position 幂等 replay 并维护独立 watermark；
- DuckDB lag、checksum/schema mismatch 和 rebuild failure 显式可见；客户端只能通过 Runtime query contract 读取，不能直接打开数据库文件；
- 正文 key-store 只负责密钥生成、包装、解包和销毁；Session/Policy 决定权限，数据库、备份、日志、诊断和普通客户端协议只保存 opaque reference；
- provider/Tool credential 由独立 Credential Broker 处理，同样只在持久层保存平台安全存储 reference，不能与正文密钥互相代替；
- migration 在独占写锁下先生成只含 Ledger、密文和 opaque key refs 的加密备份，再执行领域版本化解码/重建与完整性检查；失败回滚并保持禁止写入，已销毁 key 不从备份恢复；
- 同一 canonical store 只有一个 Runtime process 持有 OS lock 和 SQLite writer queue，客户端不直接写数据库；
- 同一 Session 只有一个客户端 control lease 可提交用户操作；每个 Thread 只有一个 active Run，不同 Thread 可并行；
- Context optimistic revision。

### 17.3 永久删除

- Session owner 先确认 Run/外部结果状态，并固定覆盖 key、payload、Search、Artifact/candidate、projection/checkpoint/cache、迁移备份引用和已启用客户端草稿的完整删除计划；
- Key Store、Storage、Search、Artifact 和客户端草稿等 owner 只清理自己负责的数据，并返回绑定同一 plan hash 的回执；
- 密钥销毁后正文立即不可读取；其他清理尚未完成时必须显示“正文已不可读取，清理未完成”；
- 只有全部 Arcwise 管理目标回执齐全后才能显示永久删除完成；Ledger 不改写，只保留不含正文和密钥的最小删除回执与必要 tombstone；
- 用户主动导出、原始工作区文件及操作系统或第三方备份不由 Arcwise 删除，确认界面必须提前说明。

### 17.4 设置版本与任务锁定

- 机器通用设置、Workspace 设置和单次任务设置是三层不同数据；机器通用设置与 Workspace 设置都有追加版本，写入时检查当前版本；
- 最终值按不可覆盖规则、Expert 必要条件、单次任务、Workspace、机器通用设置和 Expert 建议解析；
- Run 启动前保存每项最终值、来源、被覆盖版本、冲突和整体设置 hash；未解决冲突阻止启动；
- Run 启动后设置不再变化；后来修改通用或 Workspace 设置只影响新 Run，不改写运行中、已排队锁定部分或历史 Run。

### 17.5 导出与互操作

- Session 和 Session Tree；
- Thread Context snapshot 和事件链；
- Message、Run 和 Trace；
- Source/Evidence metadata；
- Artifact 和 revision；
- Voice transcript、TTS 和 alignment；
- Desktop namespaced extension metadata；
- Desktop 产生的数据可由 TUI/SDK 读取；
- compaction、导出和客户端切换保留 lineage。
- Provenance 导出由 Provenance 组件固定对象、revision、水位、权限、脱敏和 payload 范围，并生成一致的可读报告与机器 manifest；Runtime 只协调命令提交，客户端只选择对象和保存位置；
- 公共独立 verifier 不信任生成端，重新检查 schema、文件 hash、引用闭包和签名状态。

### 17.6 崩溃恢复

- Runtime/helper crash 检测；
- 未提交事务回滚；
- Event Ledger replay；
- checkpoint 校验；
- 不建立 recovery database；checkpoint、reducer version 或 hash 无法校验时阻止写入，不使用客户端缓存或旧投影冒充当前状态；
- active Run 崩溃后写入明确终态，并在安全时通过引用旧 Run 的新 continuation Run 恢复；
- PendingInteraction 从已提交 checkpoint 恢复同一 Run；
- sandbox staging 清理；
- Voice capture/playback 停止；
- 不确定状态必须显式暴露，不能猜测成功。

## 18. 可观测性与诊断

### 18.1 结构化可观测性

- 日志、metrics 和 trace；
- `thread_id`、`run_id`、`turn_id`；
- Message、ModelCall、ToolCall、MemberRun、Sandbox、Artifact、Source、Voice 等资源 ID；
- 状态迁移、输入引用、输出引用和错误 cause；
- duration、usage、budget、retry 和 cancellation；
- Origin/Evidence coverage；
- compaction/export lineage 完整率；
- lineage root closure、查询 truncation、分析投影 watermark/lag/rebuild 和 SQLite/DuckDB parity（启用时）；
- secret、Source 正文和 private chain-of-thought 脱敏。

### 18.2 诊断界面

- Runtime 和 helper health；
- protocol/build/schema 版本；
- Event sequence 和 checkpoint；
- storage integrity 和 migration；
- active Run、PendingInteraction 和 Thread lease；
- Model/Tool/Sandbox/Voice provider 状态；
- structured error 和关联 ID；
- 从具体对象导出时默认选择该对象及必要关联记录；从诊断中心导出时用户选择对象和时间范围；
- 导出前先生成固定计划，列出对象、时间、必需/可选类别、每类数量、大小、权限状态和脱敏方式；用户确认后只能按这份计划执行；
- 预览后权限、正文、选择范围或脱敏规则变化时必须重新预览，不能在背后扩大或缩小后继续；
- 诊断默认只留在本机；生成文件不等于允许上传，发送远端时必须再次明确确认具体文件、目标和用途；
- 保留期可以删除受保护正文，但要留下编号、错误码、关系和“内容已删除”记录；搜索或诊断副本失败不改变任务结果；
- TUI 与 Desktop 提供相同诊断深度、关联 ID、范围选择和预览信息；
- Desktop crash/update diagnostics。

## 19. 安全与隐私

- Base Agent Policy 为公开、版本化、不可覆盖资源；
- Prompt 不是安全边界，Rust validators 强制执行；
- Source、网页、Tool output 视为不可信数据；
- capability、principal、resource 和 namespace scope；
- credential opaque reference；
- third-party executable extension 使用 WIT/WASI 或显式进程协议；
- 禁止第三方 Rust dylib 进入 Runtime；
- Sandbox fail closed；
- Source 和 Artifact access policy；
- audio/source/artifact retention；
- 不收集或持久化 private chain-of-thought；
- published Artifact immutable；
- package hash、签名、publisher 和 compatibility；
- public/private repository 硬边界。

## 20. 客户端能力

所有客户端共同遵守：

- 消息、任务、工作产物、错误、权限和来源状态只来自 Runtime 已保存的事件；本地缓存落后、损坏或版本不兼容时显示未同步并禁止写入，不能继续显示成最新成功结果；
- 未发送草稿、滚动位置、选择、焦点、筛选和打开的详情属于客户端本地状态；草稿恢复默认关闭，用户明确开启后，当前草稿独立加密保存，发送前不进入事件历史、搜索、模型输入或来源记录；
- 客户端重连后先重放并校验到最新水位，再恢复写入；Runtime 重启不自动继续任务、录音或播放；
- 同一 Session 只有当前租约 generation 的客户端可以写入；切换写入权后旧客户端立即只读，迟到命令被拒绝但本地草稿保留；
- TUI 与 Desktop 对同一状态提供相同的可执行动作、错误原因和来源信息；界面布局可以不同，键盘、文字和辅助功能不能成为降级版本。

### 20.1 OSS TUI

- 默认进入全屏交互界面；同一程序提供普通命令、纯文本和稳定 JSON 输出，脚本不需要进入全屏；
- 启动恢复上次工作区和会话；目标失效时先显示具体错误再进入选择器，不自动继续未完成 Run；
- 顶层固定为会话、Artifact、Expert/ExpertTeam 和诊断四组，并提供全局命令搜索；
- 工作区和会话列表；
- 会话摘要和状态；
- Conversation、Composer 和流式输出；
- Expert/Team、Model 和 Tool 状态；
- 工作区级 Artifact 浏览、筛选、搜索、打开来源、固定、下载和导出；
- `[S1]` 来源标记；
- Source、Evidence 和 `/trace` 导航；
- PendingInteraction；
- 宽终端同时显示正文和详情；窄终端使用可返回且保持位置/选择/筛选的独立详情页；
- 首版非交互命令支持提交并等待、状态查询和导出；遇到权限确认时返回稳定等待状态及 ID，不自动批准；
- 所有核心流程可纯键盘完成，鼠标只作为增强；无颜色或鼠标时信息不缺失；
- Voice 状态、transcript、Spoken Brief、播放/打断状态和来源；实际录音/播放由可安装的 public audio adapter 提供，缺失时明确显示不可用；
- 所有 typed failure 可见；
- 默认进程内 SDK，helper 路径通过 parity tests 保持一致；
- 本地投影未同步时停止 mutation 并明确显示 replay/invalid/incompatible，当前草稿可以加密恢复但不进入普通命令输出。

### 20.2 macOS Desktop

- macOS 26+ / arm64；
- 启动时恢复上次工作区、窗口和会话；首次启动完成最少的模型账户和数据位置设置后直接进入新会话；
- `WindowGroup`、`Settings`、`NavigationSplitView`；
- toolbar、commands、searchable 和 Inspector；
- 系统 Liquid Glass；
- Conversation、Composer、Run progress 和会话摘要；
- Conversation 与 Artifact 阅读共用中间主区域并可自然切换，右侧 Inspector 跟随当前内容；
- Artifact、Trace、Source/Evidence views；
- 工作区级 Artifact 浏览、筛选、搜索、打开来源、固定、下载和导出；
- 窄 `NSTextView` bridge 实现精确 range selection；
- permission/external execution sheet；
- helper supervisor 和 Runtime protocol client；
- 优先连接现有唯一 Runtime；没有 owner 时才校验签名、build/schema hash 和版本后启动自带 helper，不兼容时不另起第二个 writer；
- AVFoundation native audio；
- Keychain、文件授权、通知和签名更新；
- 一个窗口对应一个工作区；允许多工作区窗口和多窗口只读查看同一 Session，但同一 Session 同时只有一个窗口拥有写入权；
- helper 断开时立即禁用写入、停止录音/播放并标记缓存未同步；只进行有次数上限的进程重启，重连 replay 完成前不恢复写入或自动继续 Run；
- VoiceOver、键盘、菜单、窗口 resize、Reduce Transparency 和 Increase Contrast；
- 首个签名 beta 支持本地 Expert 安装和 Arcwise 应用自身的签名自动更新；商业账户、在线购买和能力商店后续启用，未启用前不显示入口。

### 20.3 Windows Desktop（未来）

- 使用相同公共 protocol 和 generated C# types；
- 原生 WinUI 3/Fluent UI；
- Credential Manager 和签名更新；
- Artifact/Trace/Provenance 与 TUI/macOS parity；
- 当前阶段不实现，也不为其提前引入跨平台 UI 抽象。

## 21. 能力中心与商业服务

### 21.1 Package Registry

- 公共和私有 catalog；
- Expert、ExpertTeam、Skill 和 Tool package；
- 搜索、详情、安装、更新和移除；
- 每个包由能力类型、名称、发布者、准确版本、规范内容清单和内容指纹唯一确定；相同身份和版本出现不同内容时拒绝；
- 创建 Run 前确定性解析完整依赖图，同一能力在一个 Run 中只允许一个准确版本；循环、缺失和冲突明确失败，Run 中不下载或换包；
- 开发模式允许逐次确认安装未签名本地能力；在安装、选择、Run 和导出中持续标为未经验证，关闭开发模式后不能用于新 Run；
- 分开显示可信签名、签名有效但发布者未信任、开发模式未签名和签名无效；签名无效在开发模式也拒绝；
- 官方商店要求发布者身份确认、自动安全/兼容检查和人工审核；本地目录及其他 Registry 仍可分发并清楚标记来源；
- manifest、dependency lock、version、content hash、publisher signature 和 compatibility range；Registry 更新元数据使用 TUF 防止篡改、回退和不同版本混用；
- 默认只检查并提醒更新；用户可按能力开启自动更新，但仅限不增加权限、依赖边界、交付或来源要求的兼容修订版本；
- 下载先进入临时区，完整检查后一次性启用；更新只影响之后创建的新 Run，失败时保留完整旧版本；
- 历史版本 metadata/hash 保留；
- signed、append-only revoked package 状态；本机已知撤销版本即使离线、回拨时间或切换 Registry 也不能创建新 Run，active Run 不被远程改写；
- 导出精确版本 lock manifest 和许可允许的离线包；导入时禁止静默替换版本；
- private registry credential 不进入公共仓库。

### 21.2 Desktop 商业能力

- 账户和 entitlement；
- 商业 capability discovery、purchase/install UI；
- Desktop/独立客户端处理登录、购买和在线 entitlement；Runtime 只验证覆盖准确 package refs 与有效期的最小签名授权证明；
- license failure 只影响商业功能可用性；账号、支付、商店 token 和 private registry credential 不进入 Runtime；
- license 不进入公共 Agent Loop，不改变 Tool result 或 Provenance；
- 在线授权检查后可离线使用 30 天；授权在 Run 中到期不打断该 Run，到期后阻止使用该商业能力创建新 Run；
- 跨机器清单只携带商业能力引用和 hash，不导出 credential、license 或无权再分发内容，目标机器重新授权；
- signed update、校验、安装、失败回滚；
- bundled public Runtime 不允许私有 patch；
- 商业账户、在线购买和能力商店不进入首个签名 beta，启用前不显示不可用入口。

## 22. 设置

- 通用与工作区设置；
- Base Policy 与 Expert 必要条件不可覆盖；其他值按单次任务、工作区、通用设置、Expert 建议取值；
- Run 前显示最终生效值、来源、被覆盖值和冲突；冲突未解决时阻止 Run 创建；
- Model、Provider 和 credential；
- Expert/Team 默认选择；
- Tool、文件和网络权限；未来经 ADR 启用 trusted-host 后才显示对应 permission；
- Sandbox profile；
- Voice、microphone、speaker、STT/TTS 和 retention；
- Artifact、Source 和诊断保留；
- 通知；
- 快捷键和命令；
- 可访问性；
- 隐私和诊断导出同意；
- update channel 和版本信息。

## 23. 条件能力矩阵

| 条件 | 额外启用能力 |
| --- | --- |
| 普通文本会话 | Session、Thread、Message、Run、Expert、Model、Context、Artifact、Provenance、Storage |
| 调用 Tool | Policy、PendingInteraction、Sandbox/trusted-host、Observation、Source/Evidence |
| 使用 ExpertTeam | Member Run、Handoff、Team Memory、成员 Artifact、Synthesis 和 Team lineage |
| 开启语音 | Native/Public Audio、VAD、STT、Spoken Brief、TTS、Alignment、Barge-in |
| 创建分支 | Session Tree、Thread fork、Context copy-on-write 和 branch lineage |
| 使用 Desktop | 原生 UI、helper、Keychain、系统文件授权、通知、更新和商业 entitlement |
| 安装商业能力 | private registry、license、signature、package compatibility 和公共 Runtime loader |

## 24. 产品不变量

- 左侧会话摘要、UI Inspector 和搜索结果都是 Event Ledger 派生投影，不是可写事实源；
- 专家团队和数据血缘溯源是一级产品能力；
- Runtime 是唯一执行权威，TUI/Desktop 不复制业务状态机；
- Origin 和 Evidence 分离；
- Event Ledger、Model Context、Thread Context、Execution Workspace 和 Artifact Store 分域；
- Stream delta 和 Sandbox file 不是 Artifact；
- 只有 validated deliverable 可以 published；
- 发布内容必须具备完整 Origin coverage，事实性主张必须满足 Evidence contract；
- required Sandbox 失败时禁止 host fallback；
- Team 成员独立运行，通过 typed Handoff、授权 Memory 和不可变引用协作；
- STT partial 不触发 Turn，TTS 只播放已验证 Spoken Brief；
- Barge-in 停止播放，不伪造 Tool 取消或副作用回滚；
- 所有关键失败必须 typed、可见、可追踪，不能返回空结果或旧内容掩盖问题；
- 关键路径必须携带 `thread_id`、`run_id`、`turn_id` 和相关资源 ID；
- 模块、协议、持久化或产品方向变化时同步更新本文与 `docs/architecture.md`。

## 25. 当前实现状态

截至 2026-07-28，公共仓库主要包含架构、模块、策略和品牌文档，尚未创建 Rust workspace、TUI 或 Desktop 实现。因此本文中的能力状态统一为“已规划、待实现”。在代码实施开始后，应新增单独的能力状态表，以 `未开始 / 实现中 / 已实现 / 已验证 / 已发布` 跟踪，不得仅凭本文条目声称功能已经完成。
