# Arcwise 功能清单

状态：Draft v1.0  
日期：2026-07-28  
能力详情：[product-capabilities.md](product-capabilities.md)  
架构定义：[architecture.md](architecture.md)

本文用于产品评审、版本规划和实现验收。当前仓库尚未进入代码实施阶段，因此所有功能统一标记为 `[ ] 待实现`。功能完成后必须有代码、测试或可验证产品行为作为依据，才能改为 `[x] 已验证`。

功能编号是产品范围目录，不表示并行开发顺序，也不授权预建对应 crate。实施必须一次完成一个可运行纵向切片；当前唯一激活切片是：TUI 文本输入 -> 单 Agent Run -> Model/Tool loop -> 事件持久化 -> 带 origin coverage 的文本 deliverable。该切片通过端到端恢复和失败测试前，Team、Voice、Thread Context、商业能力和通用插件系统保持未激活。

## 1. 工作区与导航

- [ ] `WS-001` 新建、打开、切换和关闭工作区
- [ ] `WS-002` 最近工作区列表
- [ ] `WS-003` 工作区名称、路径和基本信息
- [ ] `WS-004` 本地项目目录授权与权限失效恢复
- [ ] `WS-005` 工作区搜索
- [ ] `WS-006` 工作区级会话、Artifact 和诊断入口
- [ ] `WS-007` 左侧主导航
- [ ] `WS-008` 右侧 Inspector

## 2. 会话

- [ ] `SES-001` 新建、打开、关闭和恢复会话
- [ ] `SES-002` 会话标题、重命名、置顶、归档和删除
- [ ] `SES-003` 会话搜索、排序和状态筛选
- [ ] `SES-004` 左侧会话摘要列表
- [ ] `SES-005` 摘要显示标题、最近内容和活动时间
- [ ] `SES-006` 摘要显示 Expert 或 ExpertTeam
- [ ] `SES-007` 摘要显示 Run、等待授权和失败状态
- [ ] `SES-008` 摘要显示 Team 成员、合成和失败状态
- [ ] `SES-009` 摘要显示 Artifact、Provenance 和 Voice 状态
- [ ] `SES-010` 会话未读、置顶、选中和归档展示状态
- [ ] `SES-011` Session Tree 和 Thread 列表
- [ ] `SES-012` 从历史事件创建 Thread 分支
- [ ] `SES-013` 父子 Thread 导航和 copy-on-write 隔离
- [ ] `SES-014` Session 导出和跨客户端读取
- [ ] `SES-015` 崩溃后会话恢复
- [ ] `SES-016` 状态命令使用 command ID 和 idempotency key
- [ ] `SES-017` Runtime commit 成功后才确认命令
- [ ] `SES-018` 持久事件全局 commit position
- [ ] `SES-019` 客户端累计 ACK 和持久应用游标
- [ ] `SES-020` 断线后按 commit position replay/subscribe
- [ ] `SES-021` 重复事件幂等 fold 和 hash 冲突检测
- [ ] `SES-022` 会话摘要一致性快照和 as-of 水位
- [ ] `SES-023` 摘要 snapshot/subscription 无漏窗衔接
- [ ] `SES-024` 摘要 projection lag、version 和 state hash
- [ ] `SES-025` 非终态启动恢复扫描
- [ ] `SES-026` 外部副作用 outcome_unknown 状态

## 3. 对话与输入

- [ ] `CHAT-001` Conversation 消息列表
- [ ] `CHAT-002` 用户消息和 Agent 消息
- [ ] `CHAT-003` `start -> delta* -> end` 流式输出
- [ ] `CHAT-004` provisional 内容与 published 回答区别展示
- [ ] `CHAT-005` intermediate 工作产物区域
- [ ] `CHAT-006` 系统进度、等待、取消和错误消息
- [ ] `CHAT-007` 文本 Composer
- [ ] `CHAT-008` 文件、文件夹、Source 和 Artifact 引用
- [ ] `CHAT-009` Expert、ExpertTeam、Model 和能力组选择
- [ ] `CHAT-010` 发送、停止、重新运行和取消
- [ ] `CHAT-011` 复制、引用、预览和导出内容
- [ ] `CHAT-012` HumanEdit 消息更正和 revision
- [ ] `CHAT-013` 从消息打开 Source、Trace、Run 和 Artifact
- [ ] `CHAT-014` 手动键入、粘贴、语音、消息/Source/Artifact/File 引用按输入片段记录
- [ ] `CHAT-015` UserAction、InputContribution、Message 和 Turn 原子提交
- [ ] `CHAT-016` 编辑、移除引用、取消、确认和发送的行为 revision/因果链

## 4. 单专家 Expert

Expert 是一个可独立运行的专业执行单元，拥有自己的指令、Model、Tool、Skill、权限、输出契约和预算。

- [ ] `EXP-001` 公共、私有、已安装和最近使用专家列表
- [ ] `EXP-002` 专家搜索、筛选、收藏和详情
- [ ] `EXP-003` 专家名称、说明、版本、发布者和签名
- [ ] `EXP-004` 专家意图路由和优先级
- [ ] `EXP-005` Expert instructions
- [ ] `EXP-006` Model 能力要求和选择策略
- [ ] `EXP-007` Tool 依赖和权限
- [ ] `EXP-008` Skill 依赖和版本锁定
- [ ] `EXP-009` 文件、网络和 Thread Context 权限
- [ ] `EXP-010` 输出 schema 和 Provenance 要求
- [ ] `EXP-011` Voice milestone policy
- [ ] `EXP-012` Turn、Tool、token 和 timeout 预算
- [ ] `EXP-013` Expert package semver、hash 和 dependency lock
- [ ] `EXP-014` Expert 与 Base Agent Policy 冲突检查
- [ ] `EXP-015` 单 Expert Run Snapshot
- [ ] `EXP-016` 单 Expert intermediate 和 deliverable

## 5. 专家团队 ExpertTeam

ExpertTeam 是多个 Expert 的受控协作编排，拥有 Coordinator、成员图、Handoff、Team Memory、失败策略和最终合成契约。它不复制 Agent Runtime。

- [ ] `TEAM-001` 公共、私有、已安装和最近使用团队列表
- [ ] `TEAM-002` 团队搜索、筛选、收藏和详情
- [ ] `TEAM-003` 团队名称、说明、版本、发布者和签名
- [ ] `TEAM-004` Coordinator 配置
- [ ] `TEAM-005` 固定成员和成员 Expert 版本
- [ ] `TEAM-006` 团队拓扑
- [ ] `TEAM-007` Allowed Handoff graph
- [ ] `TEAM-008` Team Memory schema 和 append-only 写入
- [ ] `TEAM-009` Thread Context namespace 权限
- [ ] `TEAM-010` Required members
- [ ] `TEAM-011` Team failure policy
- [ ] `TEAM-012` Designated synthesizer
- [ ] `TEAM-013` Team output schema 和 Provenance contract
- [ ] `TEAM-014` Team 总预算、成员预算和 timeout
- [ ] `TEAM-015` Team Run 和独立 Member Run
- [ ] `TEAM-016` 成员独立 Event stream 和 Model Context
- [ ] `TEAM-017` 成员独立 Sandbox lease
- [ ] `TEAM-018` 成员任务、状态、Tool、Model、预算和错误展示
- [ ] `TEAM-019` Typed inbox 和成员唤醒
- [ ] `TEAM-020` Handoff 发送、接收、处理和确认
- [ ] `TEAM-021` Handoff Source、Evidence 和 Artifact 引用
- [ ] `TEAM-022` Team Memory writer、来源和 revision
- [ ] `TEAM-023` 成员 intermediate Artifact
- [ ] `TEAM-024` Required member completion check
- [ ] `TEAM-025` 成员失败和 Team 失败展示
- [ ] `TEAM-026` 明确声明的部分结果路径
- [ ] `TEAM-027` Synthesis 输入收集
- [ ] `TEAM-028` Coordinator 或指定 Synthesizer 合成
- [ ] `TEAM-029` 成员、Handoff、Memory 和 Artifact 血缘覆盖
- [ ] `TEAM-030` Team deliverable publication

## 6. Agent Runtime

- [ ] `RUN-001` Turn 和 Run 创建
- [ ] `RUN-002` Run Snapshot 创建与冻结
- [ ] `RUN-003` Run 状态机和状态展示
- [ ] `RUN-004` Model/Tool 多轮 Agent Loop
- [ ] `RUN-005` Run 暂停、恢复、取消和失败
- [ ] `RUN-006` Run、Turn、Message 和 Artifact 关联
- [ ] `RUN-007` max turns、Tool calls、token、时间和总预算
- [ ] `RUN-008` single-owner reducer
- [ ] `RUN-009` typed async worker result
- [ ] `RUN-010` `run.completed` 与 `artifact.published` 分离
- [ ] `RUN-011` Runtime Base Agent Policy 装配和 hash
- [ ] `RUN-012` Snapshot 内 Capability Group 激活与停用
- [ ] `RUN-013` 运行中能力扩张拒绝
- [ ] `RUN-014` Observer 和受权 Mutator
- [ ] `RUN-015` 每个 Run 恰好一个 typed RunTermination
- [ ] `RUN-016` 正常完成、用户停止、LLM/Tool/Policy/Provenance/预算/Runtime/依赖停止原因
- [ ] `RUN-017` 用户 stop request action、取消确认和 requested/effective 时间
- [ ] `RUN-018` LLM failure 保留 provider attempt、typed error 和最后有效 stream/checkpoint
- [ ] `RUN-019` Run、Thread/Session 与 Voice Session 终止生命周期隔离
- [ ] `RUN-020` 外部副作用 outcome_unknown 在终止和恢复后保持

## 7. Model、Tool 与 Skill

- [ ] `MODEL-001` Provider 和 Model 列表及能力说明
- [ ] `MODEL-002` Model 参数和 context limit
- [ ] `MODEL-003` opaque credential broker
- [ ] `MODEL-004` streaming response 和 tool call proposal
- [ ] `MODEL-005` provider request ID、usage 和 metadata
- [ ] `MODEL-006` 显式 retry policy 和 attempt trace
- [ ] `MODEL-007` Model 取消、timeout 和 typed failure
- [ ] `TOOL-001` Tool 列表、搜索、详情、版本和来源
- [ ] `TOOL-002` argument/output schema
- [ ] `TOOL-003` Tool permission 和 execution target
- [ ] `TOOL-004` ToolCall revision
- [ ] `TOOL-005` Tool 执行、取消、timeout 和失败
- [ ] `TOOL-006` ToolResult、Observation、Source 和 Evidence
- [ ] `TOOL-007` Tool 失败禁止伪装成功内容
- [ ] `SKILL-001` Skill 列表、搜索、详情和版本
- [ ] `SKILL-002` manifest、instructions 和 content hash
- [ ] `SKILL-003` allowed Tools 和 required capabilities
- [ ] `SKILL-004` Skill prompt compilation 和 injection Trace

## 8. 权限与人工确认

- [ ] `HITL-001` `allow/deny/ask` 权限决策
- [ ] `HITL-002` Tool、文件、网络、Context 和 Sandbox scope
- [ ] `HITL-003` 持久 PendingInteraction
- [ ] `HITL-004` 权限确认界面
- [ ] `HITL-005` 允许、拒绝、取消和过期
- [ ] `HITL-006` request hash 和 responder identity
- [ ] `HITL-007` 修改参数后创建新 ToolCall revision
- [ ] `HITL-008` checkpoint 和进程重启后恢复
- [ ] `HITL-009` exactly-once interaction consumption
- [ ] `HITL-010` external execution 和结果录入
- [ ] `HITL-011` external result schema、Source 和 Evidence 校验

## 9. Sandbox

- [ ] `SBX-001` Sandbox provider 和 profile
- [ ] `SBX-002` strong-vm isolation
- [ ] `SBX-003` 固定 OCI image digest
- [ ] `SBX-004` readonly Source/Artifact mounts
- [ ] `SBX-005` output root 和输出捕获
- [ ] `SBX-006` 网络策略
- [ ] `SBX-007` CPU、内存、磁盘、时间和进程限制
- [ ] `SBX-008` stdout/stderr 和 execution record
- [ ] `SBX-009` 文件、网络、资源和 symlink violation
- [ ] `SBX-010` VM/container cleanup
- [ ] `SBX-011` required Sandbox 禁止 host fallback
- [ ] `SBX-012` 显式授权的 trusted-host execution

## 10. 工作产物 Artifact

- [ ] `ART-001` Artifact 列表、搜索、筛选和预览
- [ ] `ART-002` candidate import 和 content hash
- [ ] `ART-003` immutable sealing
- [ ] `ART-004` intermediate 和 deliverable role
- [ ] `ART-005` runtime、team 和 user audience
- [ ] `ART-006` sealed、validating、validated、published、rejected、superseded 状态
- [ ] `ART-007` intermediate 到 deliverable 的新 revision
- [ ] `ART-008` published Artifact 不可原地修改
- [ ] `ART-009` correction 和 superseding revision
- [ ] `ART-010` rejection reason 和 candidate hash
- [ ] `ART-011` Artifact 下载、导出和固定
- [ ] `ART-012` Artifact retention 和 payload cleanup
- [ ] `ART-013` 只有 validated deliverable 可以 published

## 11. 数据血缘溯源

- [ ] `PROV-001` 会话、Run、回答和 Artifact 血缘总览
- [ ] `PROV-002` Source 列表和 Source Preview
- [ ] `PROV-003` UserInput、Document、Web、API、Database 等 SourceKind
- [ ] `PROV-004` Source locator、capture time、hash 和 access policy
- [ ] `PROV-005` Evidence Fragment 和原始位置
- [ ] `PROV-006` Origin 与外部 Evidence 分离
- [ ] `PROV-006A` 内容 origin 与 InputContribution 采集方式分离
- [ ] `PROV-006B` 混合输入全文范围和结构化附件 contribution coverage
- [ ] `PROV-006C` 引用目标 revision、selector、采用时 hash 和 UserAction 可追溯
- [ ] `PROV-007` Trace timeline
- [ ] `PROV-008` Trace DAG
- [ ] `PROV-009` Trace 上游、下游和路径查询
- [ ] `PROV-010` Model、Tool、Skill、Context、Team、Sandbox 和 Artifact 节点
- [ ] `PROV-011` TextRange 血缘
- [ ] `PROV-012` Structured Node 血缘
- [ ] `PROV-013` MediaRegion 血缘
- [ ] `PROV-014` Audio TemporalRange 血缘
- [ ] `PROV-015` Claim type 和 support status
- [ ] `PROV-016` Origin coverage
- [ ] `PROV-017` Factual Evidence coverage
- [ ] `PROV-018` Unsupported claim 展示
- [ ] `PROV-019` Source、Evidence、Event 和 Context revision 校验
- [ ] `PROV-020` hash、range、node path 和 DAG cycle 校验
- [ ] `PROV-021` Artifact candidate/intermediate/deliverable lineage
- [ ] `PROV-022` Artifact revision 和 supersedes lineage
- [ ] `PROV-023` Team member、Handoff、Memory 和 Synthesis lineage
- [ ] `PROV-024` Thread Context read/write/revision lineage
- [ ] `PROV-025` Model Context compaction/offload lineage
- [ ] `PROV-026` Voice STT/Brief/TTS/alignment lineage
- [ ] `PROV-027` Publication validation gate
- [ ] `PROV-028` Validation failure 禁止无来源降级发布
- [ ] `PROV-029` Trace 和 Evidence package 导出
- [ ] `PROV-030` TUI/Desktop provenance parity

## 12. Thread Context 与 Model Context

- [ ] `CTX-001` Thread Context namespace/key/schema/value
- [ ] `CTX-002` append-only put/delete/tombstone
- [ ] `CTX-003` expected revision 和冲突错误
- [ ] `CTX-004` Context ACL
- [ ] `CTX-005` Context read/write/delete events
- [ ] `CTX-006` immutable Context snapshot
- [ ] `CTX-007` branch copy-on-write
- [ ] `CTX-008` Context 事实仍需 Evidence
- [ ] `CTX-009` secret 禁止存入 Context
- [ ] `MCTX-001` 每次 Model Call 的 Model Context Snapshot
- [ ] `MCTX-002` 固定 Prompt 装配顺序
- [ ] `MCTX-003` token estimator 和 budget
- [ ] `MCTX-004` Context selection 和 drop events
- [ ] `MCTX-005` provenance-preserving compaction
- [ ] `MCTX-006` content-addressed offload
- [ ] `MCTX-007` prompt assembly hash
- [ ] `MCTX-008` lineage 不完整时阻止 Model Call

## 13. 实时语音

- [ ] `VOICE-001` 显式开启和关闭 Voice Session
- [ ] `VOICE-002` 麦克风权限、设备和实际 sample level
- [ ] `VOICE-003` PCM framed binary audio channel
- [ ] `VOICE-004` audio format、sequence、buffer 和 backpressure
- [ ] `VOICE-005` VAD 和 streaming STT
- [ ] `VOICE-006` partial transcript 展示
- [ ] `VOICE-007` final transcript 才能触发 Turn
- [ ] `VOICE-008` Transcript HumanEdit revision
- [ ] `VOICE-009` meaningful milestone detection
- [ ] `VOICE-010` Spoken Brief composition 和 validation
- [ ] `VOICE-011` streaming TTS
- [ ] `VOICE-012` 真实 provider alignment 或 whole-segment mapping
- [ ] `VOICE-013` 播放、暂停、停止和 acknowledgement
- [ ] `VOICE-014` Barge-in 立即停播
- [ ] `VOICE-015` Barge-in 不伪造 Tool 或 Run cancellation
- [ ] `VOICE-016` UserAudio/STT/Brief/TTS temporal provenance
- [ ] `VOICE-017` duplex、echo control 和 half-duplex negotiation
- [ ] `VOICE-018` audio retention 和隐私设置

## 14. 搜索、通知与设置

- [ ] `SEARCH-001` 搜索工作区、会话和消息
- [ ] `SEARCH-002` 搜索 Artifact、Source、Evidence 和 Trace
- [ ] `SEARCH-003` 搜索 Expert、ExpertTeam、Tool、Skill 和 Package
- [ ] `SEARCH-004` 状态、时间、类型、成员和来源筛选
- [ ] `NOTIFY-001` Run 完成、失败、取消和等待授权通知
- [ ] `NOTIFY-002` Tool、Model、Sandbox、Team 和 Voice failure 通知
- [ ] `NOTIFY-003` Artifact 发布和 Provenance failure 通知
- [ ] `SET-001` 通用、工作区、Model 和 Provider 设置
- [ ] `SET-002` Tool、网络、文件和 trusted-host 权限设置
- [ ] `SET-003` Sandbox 和 Voice 设置
- [ ] `SET-004` Artifact、Source、Audio 和诊断保留设置
- [ ] `SET-005` 通知、快捷键、隐私和可访问性

## 15. 存储、恢复与诊断

- [ ] `EVT-001` Append-only Canonical Event Ledger
- [ ] `EVT-002` event sequence、checksum 和 atomic batch
- [ ] `EVT-003` deterministic fold 和 projection rebuild
- [ ] `EVT-004` projection checkpoint
- [ ] `EVT-005` 跨 Thread 全局 commit position
- [ ] `EVT-006` 应用层 event subscribe、ACK 和 replay
- [ ] `EVT-007` Command admission 与事件原子提交
- [ ] `STORE-001` SQLite 领域 metadata 存储
- [ ] `STORE-002` content-addressed blob store
- [ ] `STORE-003` credential 只保存安全存储引用
- [ ] `STORE-004` schema migration、备份和失败停止写入
- [ ] `STORE-005` 单 Thread writer lease
- [ ] `REC-001` Runtime/helper crash 检测
- [ ] `REC-002` 未提交事务回滚和 Event replay
- [ ] `REC-003` PendingInteraction 和未完成 Run 恢复
- [ ] `REC-004` Sandbox staging 清理和 Voice 停止
- [ ] `OBS-001` 结构化日志、metrics 和 trace
- [ ] `OBS-002` `thread_id/run_id/turn_id` 和资源 ID
- [ ] `OBS-003` 状态迁移、duration、usage、retry 和错误 cause
- [ ] `OBS-004` 日志 secret、Source 正文和 chain-of-thought 脱敏
- [ ] `OBS-005` 版本化 `OperationDiagnostic` lifecycle、显式跨 async/FFI/进程 `DiagnosticContext` 传播和 operation/stage 枚举
- [ ] `OBS-006` Tool、Model、Sandbox、Policy、Storage、Protocol、Voice 和 Team attempt 诊断树；终态关联 Ledger/Trace/typed error
- [ ] `OBS-007` append-only diagnostic store、按 Run/Turn/resource/call/error/cause 查询、payload retention tombstone 和授权诊断包
- [ ] `OBS-008` exporter、schema、redaction 或 context failure 的 typed health record；禁止静默丢失诊断
- [ ] `DIAG-001` Runtime/helper/protocol/build health
- [ ] `DIAG-002` Event、storage、provider 和 Sandbox 状态
- [ ] `DIAG-003` 错误详情和关联 ID
- [ ] `DIAG-004` 用户同意后的诊断包导出
- [ ] `DIAG-005` TUI/Desktop 从 Run、ToolCall、ModelCall 和 typed error 打开受权诊断树

## 16. 客户端与可访问性

- [ ] `TUI-001` OSS TUI 工作区、会话、Conversation 和 Composer
- [ ] `TUI-002` TUI Run、Team、Artifact 和错误展示
- [ ] `TUI-003` `[S1]`、Source、Evidence 和 Trace 导航
- [ ] `TUI-004` TUI Voice 状态和 transcript
- [ ] `MAC-001` macOS `WindowGroup`、`NavigationSplitView` 和 Inspector
- [ ] `MAC-002` 原生 toolbar、commands、searchable 和 Settings
- [ ] `MAC-003` 精确文本 selection 和 RangeMap
- [ ] `MAC-004` 原生权限 Sheet、文件授权和 Keychain
- [ ] `MAC-005` AVFoundation Audio I/O
- [ ] `MAC-006` 签名 helper、更新和诊断
- [ ] `A11Y-001` 键盘、菜单、窗口 resize 和 tooltips
- [ ] `A11Y-002` VoiceOver、Reduce Transparency、Increase Contrast 和 Reduce Motion
- [ ] `PARITY-001` TUI 与 helper 行为一致
- [ ] `PARITY-002` TUI 与 Desktop Artifact/Provenance 一致

## 17. 能力中心与商业服务

- [ ] `PKG-001` 公共和私有 Package Registry
- [ ] `PKG-002` Expert、ExpertTeam、Skill 和 Tool package
- [ ] `PKG-003` Package 搜索、详情、安装、更新和移除
- [ ] `PKG-004` manifest、dependency lock、hash、签名和 compatibility
- [ ] `PKG-005` 历史版本和 revoked metadata 保留
- [ ] `BIZ-001` Desktop 账户和 entitlement
- [ ] `BIZ-002` 商业 capability discovery 和安装 UI
- [ ] `BIZ-003` License failure 不改变公共 Runtime 结果
- [ ] `BIZ-004` 签名更新、校验、安装和失败回滚
- [ ] `BIZ-005` Bundled public Runtime 禁止私有 patch

## 18. 安全与产品不变量

- [ ] `INV-001` Runtime 是唯一执行权威
- [ ] `INV-002` Event Ledger 是唯一可重放事实源
- [ ] `INV-003` UI 和会话摘要只读投影
- [ ] `INV-004` Origin 与 Evidence 分离
- [ ] `INV-005` Event、Model Context、Thread Context、Sandbox Workspace 和 Artifact Store 分域
- [ ] `INV-006` stream delta 和 Sandbox file 不是 Artifact
- [ ] `INV-007` 只有 validated deliverable 可以 published
- [ ] `INV-008` required Sandbox 永不回退 host
- [ ] `INV-009` Team 成员独立运行并通过 typed channel 协作
- [ ] `INV-010` STT partial 不触发 Turn
- [ ] `INV-011` TTS 只播放已验证 Spoken Brief
- [ ] `INV-012` 错误必须 typed、可见、可追踪
- [ ] `INV-013` 不持久化 private chain-of-thought
- [ ] `INV-014` 公共 Runtime 不依赖 Desktop、License 或私有能力源码
- [ ] `INV-015` 架构和能力变化同步更新文档

## 19. Expert 与 ExpertTeam 边界验收

- [ ] `BOUND-001` Expert 可以不依赖 Team 独立运行
- [ ] `BOUND-002` ExpertTeam 只引用 Expert，不复制 Expert 实现
- [ ] `BOUND-003` ExpertTeam 不建立第二套 Agent Loop
- [ ] `BOUND-004` 每个成员有独立 Run、Context、Event stream 和 Sandbox lease
- [ ] `BOUND-005` 成员只通过 Handoff、Team Memory 和不可变引用共享
- [ ] `BOUND-006` 普通成员默认只能提交 intermediate
- [ ] `BOUND-007` 只有指定 Synthesizer 可以提交 Team deliverable
- [ ] `BOUND-008` Team deliverable 覆盖所有采用成员及其 Evidence
- [ ] `BOUND-009` 成员失败不会从 Team Trace 中消失
- [ ] `BOUND-010` 同一个 Expert 可以独立运行，也可以被多个 Team 引用

## 20. 状态维护规则

功能状态只允许以下值：

```text
[ ] 待实现
[-] 实现中
[x] 已验证
```

状态更新要求：

- “实现中”必须关联实际代码或可执行设计任务；
- “已验证”必须有测试、fixture 或可复现产品行为；
- 只有文档、原型或 mock 时不能标记为已验证；
- 失败路径、可观测性和权限校验未完成时，相关功能不能标记为已验证；
- ExpertTeam 功能必须同时通过成员隔离、Handoff 和 synthesis provenance 测试；
- 数据血缘功能必须通过完整 Origin coverage、Evidence coverage 和客户端 parity 测试。
- 每个已激活功能 ID 必须映射到 `docs/e2e-testing.md` 定义的 required 自动化场景；不存在场景、场景未通过或缺少机器可读证据时不得标记为“已验证”；
- required 场景必须覆盖适用的成功、校验/拒绝、依赖失败、取消/超时、崩溃恢复、幂等重放和可观测性路径；
- mock、截图或代码覆盖率数字不能单独作为功能完成证明。
