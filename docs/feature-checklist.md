# Arcwise 功能清单

状态：Draft v1.15
日期：2026-08-11
能力详情：[product-capabilities.md](product-capabilities.md)

功能规格：[specs/README.md](specs/README.md)

架构定义：[architecture.md](architecture.md)
已确认交付门禁：`QA1-QA6`

本文用于产品评审、版本规划和实现验收。当前仓库已经完成 Phase 0 的最小文本闭环，并按纵向切片实施 Phase 1 的可靠重试、外部结果处理和单 Tool 权限确认；已经存在的局部代码和测试不等于整个功能完成，因此在 required E2E 与机器可读证据闭合前仍保持 `[ ] 待实现`。功能完成后必须有代码、测试和可验证产品行为作为依据，才能改为 `[x] 已验证`。

功能编号是产品范围目录，不表示并行开发顺序，也不授权预建对应 crate。实施必须一次完成一个可运行纵向切片；当前激活范围包括：TUI 文本输入 -> 单 Agent Run -> Model/Tool loop -> 事件持久化 -> 带 origin coverage 的文本 deliverable，以及已列入 required E2E 的 Phase 1 可靠性和权限切片。Thread Context/Model Context 的 Runtime 基础链正在实现，但尚未达到产品激活门槛；Team、Voice、商业能力和通用插件系统保持未激活。

## 1. 工作区与导航

- [ ] `WS-001` 新建、打开、切换和关闭工作区
- [ ] `WS-002` 最近工作区列表
- [ ] `WS-003` 工作区名称、路径和基本信息
- [ ] `WS-004` 本地项目目录授权与权限失效恢复
- [ ] `WS-005` 工作区搜索
- [ ] `WS-006` 工作区级会话、Artifact 和诊断入口
- [ ] `WS-007` 左侧主导航
- [ ] `WS-008` 右侧 Inspector
- [ ] `WS-009` 不绑定本地目录的纯会话工作区
- [ ] `WS-010` 一个工作区多个目录及逐目录读/写/导出权限、修复和撤销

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
- [ ] `SES-027` 只从已发送 User Message 或 published Agent answer 创建分支
- [ ] `SES-028` 首条任务后生成一次标题；后续只建议，手动改名后永不自动覆盖
- [ ] `SES-029` 导出范围确认；默认消息/Artifact/来源关系与 metadata，Source payload/raw audio/诊断另选，credential 禁止导出
- [ ] `SES-030` Session 永久删除先固定覆盖 key、payload、Search、Artifact/candidate、projection/checkpoint/cache、迁移备份引用和已启用客户端草稿的完整计划；各 owner 回执齐全后才完成，Ledger 只保留最小删除回执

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
- [ ] `CHAT-017` 默认不保存草稿；可显式开启 client-local 最新草稿恢复，发送/放弃后删除且不进入 Session/搜索/导出
- [ ] `CHAT-018` 同一 Thread 运行中发送新消息时明确选择排队（默认）、停止后执行或创建新分支；不得注入当前 Run
- [ ] `CHAT-019` provisional 模型文字默认显示并标为尚未检查，可在设置中隐藏且不影响领域记录

## 4. 单专家 Expert

Expert 是不可变、带版本和内容指纹的专业工作配置，拥有自己的指令、Model、Tool、Skill、权限、输出契约和预算；它使用统一公共 Agent Loop，不拥有另一套执行引擎。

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
- [ ] `TEAM-008` Team Memory schema、当前 Team Run scope、append-only revision 和与 Thread Context 分离
- [ ] `TEAM-009` Thread Context namespace 权限
- [ ] `TEAM-010` Required members
- [ ] `TEAM-011` Team failure policy
- [ ] `TEAM-012` Designated synthesizer
- [ ] `TEAM-013` Team output schema 和 Provenance contract
- [ ] `TEAM-014` Team 总预算、成员预算和 timeout；团队总预算硬性覆盖并行成员、全部 attempt、Handoff 和 Synthesis
- [ ] `TEAM-015` Team Run 和独立 Member Run；拓扑、成员要求、预算、权限和失败规则在激活前固定
- [ ] `TEAM-016` 成员独立状态、Event stream、Model Context、Tool Call、预算和 termination
- [ ] `TEAM-017` 成员独立 Sandbox lease
- [ ] `TEAM-018` 成员任务、状态、Tool、Model、预算和错误展示
- [ ] `TEAM-019` Typed inbox 和成员唤醒
- [ ] `TEAM-020` Handoff offered、accepted、processing、acknowledged 及拒绝/失败/取消可重放生命周期
- [ ] `TEAM-021` Handoff Source、Evidence 和 Artifact 引用
- [ ] `TEAM-022` Team Memory writer ACL、schema、来源、previous revision、冲突和确定顺序
- [ ] `TEAM-023` 成员 intermediate Artifact
- [ ] `TEAM-024` 固定 Ledger 水位的 Synthesis eligibility，检查 required member 和 unresolved external effect
- [ ] `TEAM-025` 成员失败和 Team 失败展示
- [ ] `TEAM-026` 明确声明的部分结果路径及缺失成员、未完成任务和受影响结论标记
- [ ] `TEAM-027` Synthesis 输入收集
- [ ] `TEAM-028` Coordinator 或指定 Synthesizer 合成
- [ ] `TEAM-029` 被采用的成员 Artifact、Handoff、Memory 和缺失/失败 required member 血缘覆盖
- [ ] `TEAM-030` Team deliverable publication
- [ ] `TEAM-031` 首批公开四人证据研究团队和四人软件变更团队可完成真实任务
- [ ] `TEAM-032` sequential、parallel 和 coordinator 三种预先声明的工作方式
- [ ] `TEAM-033` Run 前可停用 optional member、调整团队/成员预算和收紧权限；Run 后固定
- [ ] `TEAM-034` 默认整体进度并可展开成员任务、Model/Tool、费用、Artifact、Handoff 和错误
- [ ] `TEAM-035` 停止 Team/optional member，等待并保留真实 member termination/outcome_unknown，以及停止 required member 后的失败或预先允许的不完整结果

## 6. Agent Runtime

- [ ] `RUN-001` Turn 和 Run 创建
- [ ] `RUN-002` Run Snapshot 激活前原子创建；输入、Context 水位、资源版本、设置、权限、预算、重试和授权冻结
- [ ] `RUN-003` Run 状态机和状态展示
- [x] `RUN-004` Model/Tool 多轮 Agent Loop
- [ ] `RUN-005` Run 暂停、恢复、取消和失败
- [ ] `RUN-006` Run、Turn、Message 和 Artifact 关联
- [ ] `RUN-007` max turns、Tool calls、token、时间和总预算
- [ ] `RUN-008` Session、Thread、Team Run、Member Run 和 Voice Session 各有唯一逻辑状态 owner
- [ ] `RUN-009` typed async worker result 带 snapshot/generation/call/attempt 关联；迟到、重复或过期结果不能改状态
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
- [ ] `RUN-021` 同一 Thread 同时只允许一个 active Run；并行任务使用独立分支
- [ ] `RUN-022` QueuedRunPlan 固定输入、设置、资源、权限、预算和前置 Run；不进入当前 Run，开始前可取消或创建新 revision
- [ ] `RUN-023` 进度只显示真实阶段/可验证数量，禁止模型猜测百分比和剩余时间
- [ ] `RUN-024` 预算 75%/90% 提醒，超限前停止；active Run 不加预算，以 continuation Run 继续
- [ ] `RUN-025` 重新运行明确区分原设置重试（默认）与当前设置重新运行，均创建新 Run 且不静默替换资源

## 7. Model、Tool 与 Skill

- [ ] `MODEL-001` Provider 和 Model 列表及能力说明
- [ ] `MODEL-002` Model 参数和 context limit
- [ ] `MODEL-003` opaque credential broker
- [ ] `MODEL-004` provider token transient；Runtime 合并 Unicode-safe durable Message delta，并支持完整 end 或显式 aborted
- [ ] `MODEL-005` provider request ID、usage 和 metadata
- [ ] `MODEL-006` Snapshot 固定有限 retry policy；仅在可证明安全且预算允许时执行，每个 attempt 独立闭合和计费
- [ ] `MODEL-007` Model 取消、timeout 和 typed failure
- [ ] `TOOL-001` Tool 列表、搜索、详情、版本和来源
- [ ] `TOOL-002` argument/output schema
- [ ] `TOOL-003` Tool permission 和 execution target；第一版任意程序只能解析为 strong Sandbox
- [ ] `TOOL-004` ToolCall revision
- [ ] `TOOL-005` Tool 执行、取消、timeout 和失败
- [ ] `TOOL-006` ToolResult、Observation、Source 和 Evidence
- [ ] `TOOL-007` Tool 失败禁止伪装成功内容
- [ ] `TOOL-008` 首批内置文件读取/搜索、受控原子文件修改、隔离命令和网页/API 工具
- [ ] `TOOL-009` 第三方可执行 Tool 仅通过 Sandbox worker 中的 versioned WIT/WASI 或独立进程协议运行；禁止动态库进入 Runtime 权威进程
- [ ] `TOOL-010` Tool effect class、稳定 idempotency key、逐 attempt 外部影响状态和 outcome_unknown 安全重试门禁
- [x] `TOOL-011` 单次 Model 响应的有序多 ToolCall、整批预检查、逐调用 provider/call/result 关联和共同回送
- [ ] `SKILL-001` Skill 列表、搜索、详情和版本
- [ ] `SKILL-002` manifest、instructions 和 content hash；Skill 是声明式资源，本身没有代码执行权
- [ ] `SKILL-003` allowed Tools 和 required capabilities
- [ ] `SKILL-004` Skill prompt compilation 和 injection Trace
- [ ] `SKILL-005` 公开 Skill 完整说明，以及商业 Skill 的方法隐藏与权限/数据去向/影响/交付/来源透明边界

## 8. 权限与人工确认

- [x] `HITL-001` `allow/deny/ask` 权限决策
- [ ] `HITL-002` Tool、文件、网络、Context 和 Sandbox scope
- [x] `HITL-003` 持久 PendingInteraction
- [x] `HITL-004` 权限确认界面
- [x] `HITL-005` 允许、拒绝、取消和过期
- [x] `HITL-006` request hash 和 responder identity
- [ ] `HITL-007` 修改参数后创建新 ToolCall revision
- [x] `HITL-008` checkpoint 和进程重启后恢复
- [x] `HITL-009` exactly-once interaction consumption
- [ ] `HITL-010` external execution 和结果录入
- [ ] `HITL-011` external result schema、Source 和 Evidence 校验
- [ ] `HITL-012` 授权工作区读取默认允许；写入、联网和隔离执行默认询问
- [ ] `HITL-013` 普通授权限本次/当前会话/当前工作区，高风险外部动作只允许逐次确认
- [ ] `HITL-014` 同风险明确范围批量确认、逐项取消选择和范围变化后重新确认
- [x] `HITL-015` 同风险多 ToolCall 整批确认保存全部逐项范围，并在进程重启后恢复原批次一次性消费

当前 Phase 1 已实现 Tool manifest 对文件、网络、Thread Context 与 Sandbox 精确目标的声明和解析，PendingInteraction 持久保存全部目标并纳入 request hash，TUI 逐项显示，重启批准前重新解析并严格比较。真实 filesystem/network/context broker 与 SandboxProvider 尚未接入这些目标做物理强制执行，因此 `HITL-002`、`HITL-012`、`HITL-013` 和 `HITL-014` 继续保持未完成。

## 9. Sandbox

- [ ] `SBX-001` Sandbox provider 和 profile
- [ ] `SBX-002` strong-vm isolation
- [ ] `SBX-003` 固定 OCI image digest
- [ ] `SBX-004` readonly Source/Artifact mounts；禁止把用户项目直接作为可写目录挂载
- [ ] `SBX-005` 每个 Run/Member Run 独立 lease、同 Run 顺序复用 workdir、每个 ToolCall 独立 output staging 和候选捕获
- [ ] `SBX-006` 网络默认拒绝；明确 scheme/host/port/操作经 broker，凭据按单次请求注入且不进入 guest/日志/历史
- [ ] `SBX-007` CPU、内存、磁盘、时间和进程限制
- [ ] `SBX-008` stdout/stderr 和 execution record
- [ ] `SBX-009` 文件、网络、资源和 symlink violation
- [ ] `SBX-010` VM/container cleanup；终止或崩溃后 continuation 创建新 lease，不重新附着未封存工作目录
- [ ] `SBX-011` required Sandbox 禁止 host fallback
- [ ] `SBX-012` 未来经独立 ADR 才可启用的显式 trusted-host execution；第一版不可激活
- [ ] `SBX-013` 第一版关闭 trusted-host，客户端只允许隔离执行且不显示宿主机高级开关
- [ ] `SBX-014` Sandbox 候选变更经路径、base hash、授权和 provenance 校验后，由内置文件操作原子写回
- [ ] `SBX-015` `/in` 只读、`/work` 临时可变、`/out/<tool-call-id>` 独立 staging；导入后候选以 payload ref/byte length/hash 固定，路径不是内容身份
- [ ] `SBX-016` 并行执行使用 child lease，不能合并可变目录，只能通过已导入且 hash 可验证的 Source/Artifact candidate 传递结果

## 10. 工作产物 Artifact

- [ ] `ART-001` Artifact 列表、搜索、筛选和预览
- [ ] `ART-002` candidate import 和 content hash；candidate、流式草稿和普通文件尚无 Artifact 身份
- [x] `ART-003` sealing 创建稳定 Artifact revision；内容、role、audience 和 producer 不可原地修改
- [x] `ART-004` intermediate 和 deliverable role
- [x] `ART-005` runtime、team 和 user audience
- [ ] `ART-006` sealed、validating、validated、published、rejected、superseded 状态
- [ ] `ART-007` intermediate 到 deliverable 创建新 revision 并引用实际采用的 intermediate
- [ ] `ART-008` published Artifact 不可原地修改；旧 revision 内容、状态和来源永久保持
- [ ] `ART-009` correction 创建新 revision 和 superseding relation，并重新通过完整发布校验
- [ ] `ART-010` rejection reason 和 candidate hash
- [ ] `ART-011` Artifact 下载、导出和固定
- [ ] `ART-012` Artifact retention 和 payload cleanup
- [x] `ART-013` 只有 validated deliverable 可以 published

## 11. 数据血缘溯源

- [ ] `PROV-001` 会话、Run、回答和 Artifact 血缘总览
- [ ] `PROV-002` Source 列表和 Source Preview
- [ ] `PROV-003` UserInput、Document、Web、API、Database 等 SourceKind
- [ ] `PROV-004` 稳定 Source ID、不可变 revision/snapshot、previous revision、locator、capture time、hash 和 access policy
- [ ] `PROV-005` Evidence Fragment 指向精确 Source revision、selector、原始位置和 hash
- [ ] `PROV-006` Origin 与外部 Evidence 分离
- [ ] `PROV-006A` 内容 origin 与 InputContribution 采集方式分离
- [ ] `PROV-006B` 混合输入全文范围和结构化附件 contribution coverage
- [ ] `PROV-006C` 引用目标 revision、selector、采用时 hash 和 UserAction 可追溯
- [ ] `PROV-007` Trace timeline 只表达模型、工具、校验等执行过程，不替代内容 lineage
- [ ] `PROV-008` Ledger 唯一事实、Trace 执行投影、Data Lineage 内容投影三层分离并稳定关联
- [ ] `PROV-009` Trace 上游、下游和路径查询
- [ ] `PROV-010` Model、Tool、Skill、Context、Team、Sandbox 和 Artifact 节点
- [ ] `PROV-011` exact content 上 `[start,end)` 半开 Unicode code-point TextRange，绑定 content hash/总长度且不做规范化
- [ ] `PROV-012` Structured Node 血缘
- [ ] `PROV-013` MediaRegion 血缘
- [ ] `PROV-014` Audio TemporalRange 血缘
- [ ] `PROV-015` Claim type 和 support status；未分类或含糊的语义内容按 factual，unsupported marker 由 Runtime schema 固定且客户端不能隐藏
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
- [ ] `PROV-027` sealed revision 两阶段编译/校验和原子 publication gate；Origin 永远严格，Evidence 按不可变 Expert/Run policy
- [ ] `PROV-028` Validation failure 禁止无来源降级发布
- [ ] `PROV-029` `report.md` + RFC 8785 manifest + SHA-256 文件清单的 Provenance 包；遗漏/脱敏及 unsigned/invalid/valid-untrusted/valid-trusted 状态可验证且不混淆自洽与身份认证
- [ ] `PROV-030` TUI/Desktop provenance parity
- [ ] `PROV-031` immutable LineageNode、DerivationEdge 和 canonical Ledger facts
- [ ] `PROV-032` typed derivation relation 与 Whole/TextRange/StructuredPath/MediaRegion/TemporalRange parent-child mapping
- [ ] `PROV-033` parent 因果顺序、合法 root、DAG cycle 和递归 root closure 校验
- [ ] `PROV-034` 固定 `as_of_commit_position` 的 ancestors、descendants、paths 和 selection-level explain
- [ ] `PROV-035` lineage 查询 budget、显式 truncation/continuation 和未授权 opaque node
- [ ] `PROV-036` Source Capture 是创建可信 Source revision 的唯一边界；UserInput、本地文件、Tool result 和网页/API adapter 只提供原始采集结果，复制、hash、封存、权限或提交失败不产生 Source 事实
- [ ] `PROV-037` Provenance Export 先固定对象/revision/水位/权限/脱敏/payload 范围，再生成一致的可读报告和机器 manifest；客户端不能拼包，独立 verifier 不信任生成端
- [ ] `PROV-038` 记忆从原始 revision/range、抽取候选、Context revision、召回采用、Model Context segment 到受影响输出的完整 lineage

## 12. Thread Context 与 Model Context

当前已有 10 个 Context/Memory 定向自动化测试，并在既有 Agent Loop 测试中覆盖首轮、重试、Tool 后续轮和恢复续跑的 snapshot 绑定。保存、冲突、分支、权限/秘密拒绝、Source Unicode range 候选、确认、可重建索引、召回采用/省略、模型输入快照、反思建议和伪造事件拒绝已有 Runtime 基础实现；已采用 Context、基础输入和 Tool 历史使用同一完整 request hash，provider dispatch 前回读 Ledger 验证，重试不能换 snapshot。Expert 合同驱动的自动 recall -> Agent Loop 接线、客户端交互、撤权、持久索引、完整 segment/budget 装配、压缩/移存和永久删除仍未完成，因此本节在 required E2E 与机器证据闭合前仍全部保持 `[ ]`。

- [ ] `CTX-001` Thread Context namespace/key/schema/value
- [ ] `CTX-002` append-only put/delete/tombstone
- [ ] `CTX-003` expected revision 和冲突错误
- [ ] `CTX-004` Context ACL
- [ ] `CTX-005` Context read/write/delete events
- [ ] `CTX-006` immutable Context snapshot
- [ ] `CTX-007` branch copy-on-write
- [ ] `CTX-008` Context 事实仍需 Evidence
- [ ] `CTX-009` secret 禁止存入 Context
- [ ] `CTX-010` 用户直接新增/修订/删除长期记忆并保留普通变更版本
- [ ] `CTX-011` Expert 按会话和记忆类别首次申请写入，扩大范围或删除时重新确认
- [ ] `CTX-012` 默认展示全部有效记忆的易读摘要，并可展开完整内容、来源和历史
- [ ] `CTX-013` 长期记忆可保留但禁止进入模型、自动摘要和 Expert/Team 自动输入
- [ ] `CTX-014` 永久删除 Session 时清除长期记忆与历史正文，跨 Session 引用只保留来源已删除状态
- [ ] `CTX-015` secret 正文无条件拒绝；安全存储不透明引用不进入 Model Context，只能由获准 credential broker 解析
- [ ] `CTX-016` 记忆抽取只从已提交且获权内容产生带 exact revision/range、抽取资源版本和 input hash 的候选；候选不能直接写入正式记忆
- [ ] `CTX-017` 后台反思只创建可见的 merge/replace/delete 候选；通过同一授权、校验和冲突检查后才创建新 revision
- [ ] `MCTX-001` 每次 Model Call 的 Model Context Snapshot
- [ ] `MCTX-002` 固定 Prompt 装配顺序
- [ ] `MCTX-003` token estimator 和 budget
- [ ] `MCTX-004` Context selection 和 drop events
- [ ] `MCTX-005` provenance-preserving compaction
- [ ] `MCTX-006` content-addressed offload
- [ ] `MCTX-007` prompt assembly hash
- [ ] `MCTX-008` lineage 不完整时阻止 Model Call
- [ ] `MCTX-009` 自动摘要提供非阻塞可见提示，并可定位覆盖的原消息、ToolResult 和 Context revision
- [ ] `MCTX-010` 输入预先分类为 exact 必需、可摘要必需或可省略；省略必须保存 revision/hash 和稳定原因
- [ ] `MCTX-011` 相同 Run/Context/input revision、装配规则、token estimator 和预算产生相同有序 snapshot 与 request hash
- [ ] `MCTX-012` 必需内容超预算、压缩/offload 失败或 lineage 不完整时在 provider request 前 typed failure
- [ ] `MCTX-013` 记忆召回固定查询范围和索引水位，先持久化 exact revision 的 adopted/omitted 结果，再创建 Model Context Snapshot；必需召回不完整时阻止 provider request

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
- [ ] `VOICE-019` final transcript 默认进入 Composer 等待确认；用户可在风险提示后开启自动发送
- [ ] `VOICE-020` Voice 只有输入与阶段播报都可用、可停止、可恢复且有来源时才算已交付
- [ ] `VOICE-021` 默认提交文字后删除 raw audio；可显式启用随 Session 加密保存
- [ ] `VOICE-022` 默认重要步骤/等待/失败/最终播报、相邻进度合并，以及关闭/只播最终结果设置
- [ ] `VOICE-023` “停止播放”立即停声音；“停止任务”经 final transcript 提交 stop request；含糊表达不猜测取消
- [ ] `VOICE-024` Desktop 原生 Audio I/O；TUI 始终显示文字/状态/来源并通过可选 public audio adapter 录音播放
- [ ] `VOICE-025` Voice Session、输入、输出、Run 和 Thread 独立状态机与 typed termination；停止一个不伪造其他状态
- [ ] `VOICE-026` audio frame 只走版本化 binary transport；Ledger 持久化 segment sequence range/format/duration/bytes/hash/retention/终态而非逐帧 payload
- [ ] `VOICE-027` milestone、Spoken Brief 和 TTS request 只由公共 Runtime 生成；原生客户端只负责 Audio I/O、权限和真实 playback acknowledgement

## 14. 搜索、通知与设置

- [ ] `SEARCH-001` 搜索工作区、会话和消息
- [ ] `SEARCH-002` 搜索 Artifact、Source、Evidence 和 Trace
- [ ] `SEARCH-003` 搜索 Expert、ExpertTeam、Tool、Skill 和 Package
- [ ] `SEARCH-004` 状态、时间、类型、成员和来源筛选
- [ ] `SEARCH-005` 默认索引 Message/Artifact 正文和 Source metadata，Source 正文按 Workspace 显式开启并可验证清理
- [ ] `SEARCH-006` 每次查询返回目标/已索引 commit position、完整/落后/重建/清理/失败状态、complete 与 state hash；不完整空结果不冒充无内容
- [ ] `SEARCH-007` 受保护正文仅保存 keyed fingerprint；候选返回前核对原 revision 与当前权限，旧索引/snippet 不泄露内容
- [ ] `SEARCH-008` 当前分支有效的 Thread Context revision 进入带水位、版本和 state hash 的可重建索引；替代、删除、禁止模型使用或撤权后清理旧候选
- [ ] `NOTIFY-001` Run 完成、失败、取消和等待授权通知
- [ ] `NOTIFY-002` Tool、Model、Sandbox、Team 和 Voice failure 通知
- [ ] `NOTIFY-003` Artifact 发布和 Provenance failure 通知
- [ ] `NOTIFY-004` 默认仅等待用户、失败、取消和最终完成通知；中间 Artifact 通知需显式开启
- [ ] `NOTIFY-005` committed event 派生持久且稳定去重的通知 intent；adapter 投递失败只进入诊断且隐私最小化
- [ ] `SET-001` 通用、工作区、Model 和 Provider 设置
- [ ] `SET-002` Tool、网络、文件和 trusted-host 权限设置
- [ ] `SET-003` Sandbox 和 Voice 设置
- [ ] `SET-004` Artifact、Source、Audio 和诊断保留设置
- [ ] `SET-005` 通知、快捷键、隐私和可访问性
- [ ] `SET-006` Base/Expert 必要条件不可覆盖；任务/Workspace/通用/Expert 建议优先级及最终值来源/冲突展示
- [ ] `SET-007` Profile/Workspace 设置追加版本并检查 expected revision；Run Snapshot 固定最终值、来源、冲突和 settings hash，后续修改只影响新 Run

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
- [ ] `STORE-004` schema migration 在独占写锁下执行迁移前加密备份、领域版本化解码/重建、完整性检查和失败回滚；迁移未成功时禁止写入
- [ ] `STORE-005` 同一 canonical store 只有一个 Runtime process 持有 OS lock 和 SQLite writer queue；客户端不能直接打开数据库或启动第二 writer
- [ ] `STORE-006` benchmark-gated DuckDB lineage/observability analytical projection；默认不启用
- [ ] `STORE-007` DuckDB commit-position watermark、幂等 replay、全量 rebuild、SQLite parity 和禁止业务双写
- [ ] `KEY-001` 正文 key-store 生成、包装、解包和销毁 Message/Source/Context/Artifact/Voice 的密钥，并与 provider/Tool credential broker 分离
- [ ] `KEY-002` Session/Policy 决定 key operation 权限；数据库、Ledger、blob metadata、备份、日志、诊断和普通 client protocol 只保存 opaque key reference 与非敏感回执
- [ ] `KEY-003` secure store 锁定、损坏或销毁失败时明确失败且不生成替代 key；已销毁 Session key 不能从 migration/rollback backup 恢复
- [ ] `REC-001` Runtime/helper crash 检测
- [ ] `REC-002` 未提交事务回滚和 Event replay
- [ ] `REC-003` PendingInteraction 从 checkpoint 恢复同一 Run；active Run 崩溃后旧 Run 终止并以新 continuation Run 恢复
- [ ] `REC-004` Sandbox staging 清理和 Voice 停止
- [ ] `REC-005` active Run 重启后不自动继续；只有无外部影响且 checkpoint 可靠时才提供用户确认的新 recovery continuation Run
- [ ] `REC-006` outcome_unknown 支持查询、带 Source 的结果补录或放弃，并在解决前阻止自动继续/重试
- [ ] `REC-007` 归档不影响恢复；删除 running/waiting/outcome_unknown Session 前先停止并提示外部风险
- [ ] `REC-008` 恢复只使用 Canonical Event Ledger、可校验 checkpoint 和可重建 projection；不建立 recovery database，checkpoint/版本/hash 无法校验时阻止写入且不回退客户端缓存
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
- [ ] `DIAG-006` 诊断导出按入口预选对象或由用户选择对象/时间，默认不导出整个 Workspace
- [ ] `DIAG-007` 导出前预览类别、数量、时间、大小和脱敏，可取消非必需类别且脱敏失败时阻止导出
- [ ] `DIAG-008` 预览生成不可变导出计划；执行不扩大范围，权限/正文/选择/脱敏变化必须重新预览
- [ ] `DIAG-009` 诊断默认仅本地；远程发送按 exact bundle digest 单独同意，retention 删除正文后保留 ID、错误码、关系和 tombstone

## 16. 客户端与可访问性

- [ ] `TUI-001` OSS TUI 工作区、会话、Conversation 和 Composer
- [ ] `TUI-002` TUI Run、Team、错误展示和工作区级 Artifact 浏览/筛选/搜索/来源/固定/导出
- [ ] `TUI-003` `[S1]`、Source、Evidence 和 Trace 导航
- [ ] `TUI-004` TUI Voice 状态和 transcript
- [ ] `TUI-005` 默认全屏交互，并提供共享同一 Runtime 的普通命令与纯文本/JSON 输出
- [ ] `TUI-006` 启动恢复上次工作区/会话，失效时明确报错后进入选择器且不自动继续 Run
- [ ] `TUI-007` 会话、Artifact、Expert/ExpertTeam、诊断四组顶层导航和全局命令搜索
- [ ] `TUI-008` 宽终端正文/详情分栏，窄终端独立详情页并保持位置、选择和筛选
- [ ] `TUI-009` 非交互提交并等待、状态查询和导出；权限等待返回稳定状态/ID且不自动批准
- [ ] `TUI-010` 全功能纯键盘操作，鼠标仅增强，无颜色/鼠标时信息完整
- [ ] `TUI-011` 领域投影与本地 presentation state 分离；显式开启恢复后的当前草稿独立加密，未同步/无效投影禁止 mutation 且不冒充最新
- [ ] `MAC-001` macOS `WindowGroup`、一个工作区一个窗口、左侧会话/Artifact/Expert/ExpertTeam 和右侧 Inspector
- [ ] `MAC-002` 原生 toolbar、commands、searchable 和 Settings
- [ ] `MAC-003` 精确文本 selection 和 RangeMap
- [ ] `MAC-004` 原生权限 Sheet、文件授权和 Keychain
- [ ] `MAC-005` AVFoundation Audio I/O
- [ ] `MAC-006` 签名 helper、更新和诊断
- [ ] `MAC-007` 首次启动最少设置并直达新会话；后续恢复上次工作区、窗口和会话
- [ ] `MAC-008` 多窗口可只读查看同一 Session，同一时间只有一个窗口拥有写入权并支持显式切换
- [ ] `MAC-009` 首个签名 beta 支持本地 Expert 和签名更新，不显示未启用的商业账户/购买/能力商店入口
- [ ] `MAC-010` Desktop 领域视图只来自已校验 Runtime projection；显式开启恢复后的当前草稿独立加密且发送前不进入 Ledger/Model/Provenance
- [ ] `MAC-011` 连接或校验签名/hash/version 后启动唯一 helper；断线立即禁写停音频、有界重启、replay 后再恢复且不自动继续 Run
- [ ] `MAC-012` Session control lease 使用 generation fencing 原子移交；旧 generation 迟到/重试命令拒绝并保留本地草稿
- [ ] `A11Y-001` 键盘、菜单、窗口 resize 和 tooltips
- [ ] `A11Y-002` VoiceOver、Reduce Transparency、Increase Contrast 和 Reduce Motion
- [ ] `A11Y-003` 状态、动作、禁用原因、错误和来源通过原生辅助功能或稳定文字表达，不依赖颜色、动画或指针
- [ ] `PARITY-001` Desktop/helper 切片启用后，TUI 进程内路径与真实 helper 子进程行为一致
- [ ] `PARITY-002` TUI 与 Desktop Artifact/Provenance 一致
- [ ] `PARITY-003` TUI 与 Desktop 搜索对象/权限/结果及诊断详情/导出范围一致
- [ ] `PARITY-004` 相同水位下 TUI/Desktop 的对象状态、可用动作、错误、PendingInteraction、Artifact 和 Provenance 语义一致

## 17. 能力中心与商业服务

- [ ] `PKG-001` 公共和私有 Package Registry
- [ ] `PKG-002` Expert、ExpertTeam、Skill 和 Tool package
- [ ] `PKG-003` Package 搜索、详情、安装、更新和移除
- [ ] `PKG-004` manifest、dependency lock、hash、签名和 compatibility
- [ ] `PKG-005` 历史版本和 revoked metadata 保留
- [ ] `PKG-006` 开发模式逐次确认未签名本地能力，并在安装/选择/Run/导出中持续标为未经验证
- [ ] `PKG-007` 官方商店发布者确认、自动检查与人工审核，且保留本地和其他 Registry 分发渠道
- [ ] `PKG-008` 默认仅检查并提醒更新；单能力可自动安装不增加权限/要求的兼容修订版本
- [ ] `PKG-009` 本机已知 revoked 版本在离线状态也不能创建新 Run
- [ ] `PKG-010` 精确版本 lock manifest、可再分发离线包和导入时禁止静默替换版本
- [ ] `PKG-011` PackageId + version + canonical manifest/content digest 不可变身份；同版本异内容硬失败
- [ ] `PKG-012` 完整依赖图确定性解析、每 PackageId 单一准确版本、循环/缺失/冲突失败且 Run 中不下载
- [ ] `PKG-013` trusted signed、valid-untrusted、unsigned-development、invalid 四种信任状态；invalid 不可降级安装
- [ ] `PKG-014` TUF registry metadata、不可执行 staging、完整校验和原子安装/更新
- [ ] `PKG-015` publisher/获准 namespace Registry 签名的只追加 revocation 水位；离线、回拨时间和切换 Registry 不可恢复已撤销版本，active Run 不改写
- [ ] `BIZ-001` Desktop 账户和 entitlement
- [ ] `BIZ-002` 商业 capability discovery 和安装 UI
- [ ] `BIZ-003` License failure 不改变公共 Runtime 结果
- [ ] `BIZ-004` 签名更新、校验、安装和失败回滚
- [ ] `BIZ-005` Bundled public Runtime 禁止私有 patch
- [ ] `BIZ-006` 商业能力在线检查后离线 30 天；Run 中到期不打断，过期后阻止新 Run
- [ ] `BIZ-007` 商业能力跨机器只导出引用/hash，禁止导出 credential/license/无权分发内容并在目标机重新授权
- [ ] `BIZ-008` 最小签名 authorization proof 精确覆盖 package refs、issuer 和离线有效期；Runtime 不接收账户/支付/商店 token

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
- [ ] `INV-016` Canonical lineage 只由 Runtime 随 Ledger 事务提交；SQLite/DuckDB/UI projection 均为只读且可重建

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
- 每个已激活功能 ID 必须映射到 `docs/e2e-testing.md` 定义的 required 自动化场景，并由 `docs/e2e-coverage.json` 通过机器校验；不存在场景、场景未通过或缺少机器可读证据时不得标记为“已验证”；
- required 场景必须覆盖适用的成功、校验/拒绝、依赖失败、取消/超时、崩溃恢复、幂等重放和可观测性路径；
- mock、截图或代码覆盖率数字不能单独作为功能完成证明。
