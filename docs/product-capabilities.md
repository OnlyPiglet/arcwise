# Arcwise 产品能力目录

状态：Draft v1.0  
日期：2026-07-28  
上位架构：[architecture.md](architecture.md)  
模块定义：[modules.md](modules.md)

可用于排期和验收的编号清单见：[feature-checklist.md](feature-checklist.md)。

会话投递、ACK/replay、命令幂等、中间态恢复和左侧摘要同步的专项规格见：[session-delivery-reliability.md](session-delivery-reliability.md)。

本文是 Arcwise 当前规划产品能力的完整目录，用于产品设计、菜单规划、需求拆分、验收和版本排期。它描述“产品应该具备什么能力”，不表示这些能力已经实现。当前仓库尚未建立 Rust workspace 或 Desktop 工程，实际实现状态必须由后续 roadmap 或 issue 单独维护。

`docs/architecture.md` 仍是技术与产品边界的单一事实源。本文不得定义与其冲突的 Runtime、Provenance、Session、Voice、Sandbox 或开闭源语义。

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

## 3. 工作区

工作区是用户组织项目和会话的产品导航边界，不是 Runtime 的 Sandbox Execution Workspace。

### 3.1 工作区管理

- 新建、打开、切换和关闭工作区；
- 最近工作区；
- 工作区名称、路径和基本信息；
- 工作区级搜索；
- 工作区设置和默认能力；
- 工作区级会话、Artifact、Source 和诊断入口；
- 工作区不可用、移动或权限失效的显式错误。

### 3.2 文件与项目授权

- 选择本地项目目录；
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
- 最近会话、运行中会话、等待确认会话和失败会话；
- 会话导出与跨客户端读取；
- 崩溃后从 Event Ledger 和 checkpoint 恢复；
- 更正通过新 revision 完成，不原地修改已发布产物。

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
- 从任意历史事件创建新分支；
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
- 输入长度、附件、权限和 schema 预检；
- 键盘、粘贴、拖放和系统文件选择器；
- 手动键入、粘贴、语音转写、消息引用、Source/Artifact 范围引用和文件引用按片段区分；
- 混合输入保留每个文本范围/附件的采集方式、来源引用、selector、采用时 hash 和用户 action；
- 编辑、移除引用、取消、确认和发送等领域行为进入 Canonical Event Ledger；
- 默认不采集逐键记录、鼠标轨迹、未提交草稿或未采用的剪贴板内容；
- 发送后以原子事务创建 UserAction、InputContribution、SourceRecord、Message 和 Turn 关联。

## 5. Agent 运行

### 5.1 Run 与 Turn

- 创建 Turn 和 Run；
- Run Snapshot 创建与冻结；
- queued、running、waiting、compiling provenance、validating、published、failed、cancelled 和 aborted 状态；
- 执行阶段、进度、耗时和预算；
- 暂停、恢复、取消和显式重试；
- Run、Turn、Message 和 Artifact 关联；
- `run.completed` 与 `artifact.published` 的明确区分。
- 每个 Run 恰好一个 RunTermination，保存终态、停止原因、发起者、请求/实际停止时间、最后事件/checkpoint、错误与受影响 call；
- 正常完成、用户主动停止、LLM 失败、Tool 失败、Policy 拒绝、Provenance 拒绝、预算/超时、Runtime/依赖失败分别建模；
- 用户停止请求先作为 UserAction 落账，确认安全取消后才显示 cancelled；
- Run 停止不自动关闭 Thread/Session，Session/Thread 仅由显式关闭事件终止；
- Voice Session 停止原因与 Run termination 分开保存。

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
- Tool call proposal；
- Tool 执行和 Observation 回填；
- 多轮 model/tool 循环；
- Context 重装配；
- max turns、Tool calls、token、时间和团队预算；
- cancellation 和 timeout；
- typed worker result 返回 single-owner reducer；
- 所有状态变化先进入 Canonical Event Ledger。

## 6. 专家

### 6.1 专家浏览

- 公共、私有、已安装、最近使用和收藏专家；
- 搜索、筛选和查看详情；
- 名称、说明、版本、发布者、签名和内容 hash；
- 兼容版本和依赖状态。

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

- 显式选择或意图路由；
- semver 解析；
- dependency lock；
- package signature/hash；
- Model 能力匹配；
- 权限和 Base Policy 冲突检查；
- 解析结果写入不可变 Run Snapshot；
- 缺失、冲突或不兼容时阻止 Run 创建。

## 7. 专家团队

专家团队是一级产品能力，负责多 Expert 分工、协作、交接和最终合成；它不是多个聊天窗口的简单组合。

### 7.1 团队浏览与管理

- 公共、私有、已安装、最近使用和收藏团队；
- 团队搜索、安装、更新和移除；
- 团队名称、说明、版本、发布者、签名和兼容性；
- 团队成员、Coordinator、拓扑、权限、预算和输出契约详情。

### 7.2 团队定义

- Coordinator；
- 固定成员及其 Expert 版本；
- coordinator、sequential、parallel 等已声明拓扑；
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
- 独立成员 Event stream、Model Context 和 Sandbox lease；
- 成员任务、状态、Model Call、Tool Call、预算和错误；
- 成员 intermediate Artifact；
- required member completion；
- Team budget 和 timeout；
- 默认成员失败导致 Team 失败；
- 只有 manifest 明确允许时才能产生标记完整的部分结果。

### 7.4 团队协作

- typed inbox；
- Handoff 发送者、接收者、原因和时间；
- Handoff 输入 Source、Evidence 和 Artifact refs；
- Handoff 接收、唤醒、处理和确认；
- append-only Team Memory；
- Memory writer、来源和 revision；
- 禁止伪装用户消息、共享未授权私有 Context 或默认共享 mutable workspace。

### 7.5 团队合成

- 检查 required members；
- 收集被采用的成员 Artifact 和 Evidence；
- 指定 synthesizer 执行最终合成；
- 覆盖成员失败、Handoff 和 Team Memory lineage；
- 生成新的 deliverable，不原地翻转成员 intermediate role；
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

### 8.2 Tool

- Tool 列表、搜索、详情、版本和来源；
- argument schema 和 output schema；
- Tool permissions；
- execution target；
- ToolCall revision；
- allow/deny/ask 预检；
- 执行、取消、timeout 和 retry；
- stdout/stderr、结构化结果和 usage；
- Observation、Source 和 Evidence capture；
- 失败不能返回貌似成功的 content。

### 8.3 Skill

- Skill 列表、搜索、详情和版本；
- manifest、instructions 和 content hash；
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
- readonly Source/Artifact mounts；
- 独立 output root；
- 网络 allowlist/deny policy；
- CPU、内存、磁盘、时间和进程资源限制；
- VM/container start、exec、stop 和 cleanup；
- stdout/stderr 和 execution record；
- network、filesystem、resource 和 symlink violation；
- output candidate capture；
- provider unavailable/profile unenforceable 时硬失败；
- required sandbox 永不回退宿主执行；
- `trusted_host` 是独立且需要明确授权的执行目标。

## 11. 工作产物

### 11.1 产物浏览

- 全部、中间、最终、已发布、已拒绝和已替代产物；
- 当前会话、Run、Team member 和工作区范围筛选；
- 文本、结构化数据、文件、图片、音频和其他媒体预览；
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
- rejection reason 和 candidate hash 保留。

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
- Origin coverage；
- factual Evidence coverage；
- supported、partially supported、unsupported 和 not applicable；
- 未知引用、hash 不匹配、权限不足和发布失败；
- 上游来源与下游产物数量；
- Team、Context、Sandbox 和 Voice 血缘状态。

### 12.2 Source

- UserInput、UserAudio；
- SystemInstruction 和 Skill；
- ToolObservation、Document、Web、Database 和 API；
- ModelGeneration；
- SpeechRecognition 和 SpeechSynthesis；
- Computation 和 HumanEdit；
- title、locator、captured time、content hash、Artifact ref 和 access policy；
- 外部网页/API 保留快照或 hash，不能只保存可变化 URL。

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

- Trace timeline 和 DAG；
- User input、Model Call、Tool Call、Skill、Context、Sandbox、Team 和 Artifact 节点；
- input/output refs；
- parent event；
- started/succeeded/failed/aborted；
- actor、时间、错误和 node hash；
- 上游反查、下游查询、路径高亮、筛选和导出；
- cycle、unknown reference 和 replay mismatch 检查。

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
- Desktop 原生 selection 和 TUI block/range 查询。

### 12.6 Artifact 血缘

- candidate producer；
- intermediate 和 deliverable；
- `derived_from_artifact_refs`；
- revision 和 supersedes；
- publication lifecycle；
- adopted intermediate coverage；
- retention 后仍保留 metadata、hash 和 producer event，避免悬空边。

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
- 导出 Trace、Evidence package 和审计报告；
- TUI/Desktop 对同一 Artifact 返回一致血缘结果。

## 13. Thread Context 与 Model Context

### 13.1 Thread Context

- Thread 范围持久结构化数据；
- namespace/key/schema/value/hash；
- inline 或 blob value；
- revision 和 expected revision；
- append-only put/delete/tombstone；
- namespace ACL；
- read/write/delete events；
- immutable snapshot；
- branch copy-on-write；
- Context 中的事实仍需 Evidence；
- secret 不得存入 Context。

### 13.2 Model Context

- 每次 Model Call 的不可变输入快照；
- Base Policy、ResolvedPolicy、Expert、Skill、Context、Message、Tool Observation 的固定装配顺序；
- token estimator 和 budget；
- segment selection/drop event；
- compaction 和 offload；
- summary lineage；
- prompt assembly hash；
- unauthorized Source/Context 禁止读取；
- lineage 不完整时 Model Call 失败。

## 14. 实时语音

### 14.1 Voice Session

- 用户显式开启和关闭；
- Voice Session 归属 Thread，可跨多个 Run；
- 输入和输出两个独立状态机；
- microphone permission 和 device；
- duplex/echo control capability negotiation；
- 不支持时明确使用已解析 half-duplex policy 或失败；
- 无后台监听和 wake word。

### 14.2 输入语音

- PCM capture 和 framed binary channel；
- audio format、sequence、buffer 和 backpressure；
- VAD；
- streaming STT partial；
- final transcript 才能创建 Turn；
- transcript correction 创建 HumanEdit revision；
- UserAudio/STT lineage；
- permission、device、channel、buffer 和 STT failure。

### 14.3 阶段播报

- meaningful completed milestone；
- milestone eligibility、coalescing 和 deduplication；
- 简短 Spoken Brief：已完成、关键结果、下一步；
- Brief schema、时长、来源和 Evidence 校验；
- streaming TTS；
- voice/provider 必须来自 Run Snapshot；
- 不逐 token 朗读，不输出 private chain-of-thought。

### 14.4 播放与 Barge-in

- 播放、暂停和停止；
- playback acknowledgement；
- 用户说话触发停止播放；
- 不自动把停止播放解释为 Run 或 Tool cancellation；
- 不声称外部副作用已回滚；
- 实际 sample level，可访问性和 Reduce Motion。

## 15. 搜索与导航

- 搜索工作区和会话；
- 搜索 Message、Artifact、Source、Evidence 和 Trace Event；
- 搜索 Expert、ExpertTeam、Tool、Skill 和 capability package；
- 按状态、时间、类型、发布者、Run、成员和来源筛选；
- 从会话摘要进入 Conversation；
- 从输出范围进入 Source/Trace Inspector；
- 从 Trace 进入 Tool、Model、Context、Team 和 Artifact；
- 从 Source 反查所有下游产物。

## 16. 通知与状态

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

- SQLite 保存 Ledger、projection、Session/Thread、Context、Trace、Artifact metadata、PendingInteraction、Voice、Sandbox 和 Registry index；
- content-addressed blobs 保存 Source snapshot、文件、大 Tool 结果、provider response、Artifact 和媒体；
- credential 只保存平台安全存储 reference；
- migration version、事务、备份和失败停止写入；
- 同一 Thread 单 writer lease；
- Context optimistic revision。

### 17.3 导出与互操作

- Session 和 Session Tree；
- Thread Context snapshot 和事件链；
- Message、Run 和 Trace；
- Source/Evidence metadata；
- Artifact 和 revision；
- Voice transcript、TTS 和 alignment；
- Desktop namespaced extension metadata；
- Desktop 产生的数据可由 TUI/SDK 读取；
- compaction、导出和客户端切换保留 lineage。

### 17.4 崩溃恢复

- Runtime/helper crash 检测；
- 未提交事务回滚；
- Event Ledger replay；
- checkpoint 校验；
- 未完成 Run 状态恢复；
- PendingInteraction 恢复；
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
- secret、Source 正文和 private chain-of-thought 脱敏。

### 18.2 诊断界面

- Runtime 和 helper health；
- protocol/build/schema 版本；
- Event sequence 和 checkpoint；
- storage integrity 和 migration；
- active Run、PendingInteraction 和 Thread lease；
- Model/Tool/Sandbox/Voice provider 状态；
- structured error 和关联 ID；
- 用户同意后的诊断包导出；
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

### 20.1 OSS TUI

- 工作区和会话列表；
- 会话摘要和状态；
- Conversation、Composer 和流式输出；
- Expert/Team、Model 和 Tool 状态；
- intermediate/published Artifact；
- `[S1]` 来源标记；
- Source、Evidence 和 `/trace` 导航；
- PendingInteraction；
- Voice 状态、transcript 和可选 public audio adapter；
- 所有 typed failure 可见；
- 默认进程内 SDK，helper 路径通过 parity tests 保持一致。

### 20.2 macOS Desktop

- macOS 26+ / arm64；
- `WindowGroup`、`Settings`、`NavigationSplitView`；
- toolbar、commands、searchable 和 Inspector；
- 系统 Liquid Glass；
- Conversation、Composer、Run progress 和会话摘要；
- Artifact、Trace、Source/Evidence views；
- 窄 `NSTextView` bridge 实现精确 range selection；
- permission/external execution sheet；
- helper supervisor 和 Runtime protocol client；
- AVFoundation native audio；
- Keychain、文件授权、通知和签名更新；
- VoiceOver、键盘、菜单、窗口 resize、Reduce Transparency 和 Increase Contrast。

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
- manifest、dependency lock、version、content hash、publisher signature 和 compatibility range；
- 历史版本 metadata/hash 保留；
- revoked package 状态；
- private registry credential 不进入公共仓库。

### 21.2 Desktop 商业能力

- 账户和 entitlement；
- 商业 capability discovery、purchase/install UI；
- license failure 只影响商业功能可用性；
- license 不进入公共 Agent Loop，不改变 Tool result 或 Provenance；
- signed update、校验、安装、失败回滚；
- bundled public Runtime 不允许私有 patch。

## 22. 设置

- 通用与工作区设置；
- Model、Provider 和 credential；
- Expert/Team 默认选择；
- Tool、文件、网络和 trusted-host permission；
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
