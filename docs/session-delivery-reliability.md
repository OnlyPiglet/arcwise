# Arcwise 会话投递、确定性与摘要同步

状态：Draft v1.5
日期：2026-08-09
上位架构：[architecture.md](architecture.md)  
产品能力：[product-capabilities.md](product-capabilities.md)  
功能清单：[feature-checklist.md](feature-checklist.md)

本文定义会话命令、持久事件、客户端消费、断线重放、中间态恢复和左侧会话摘要同步的可靠性契约。该契约适用于进程内 TUI SDK、NDJSON-RPC helper 和未来 Windows client；不同客户端不得实现不同的交付语义。

当前仓库尚无 Runtime 实现。本文是实施规格，不表示这些保证已经由代码验证。

## 1. 目标

会话链路必须保证：

- 已确认成功的命令对应的领域事件已经持久提交；
- 同一命令因超时或断线重试时不会创建第二个 Turn、Run、ToolCall 或外部副作用意图；
- 持久事件允许重复投递，但客户端应用结果保持唯一；
- 客户端能检测 sequence gap、hash mismatch、非法生命周期和投影版本漂移；
- 断线或进程崩溃后从最后连续应用位置恢复；
- 所有已开始的领域操作最终具有成功、失败、取消、中止或结果未知状态；
- 左侧会话摘要不漏掉拉取与订阅之间发生的事件；
- 摘要可以证明自己同步到哪个 Ledger 位置，不能用陈旧缓存假装最新；
- transient 流通知即使丢失，也不影响最终 Message、Run、Artifact、错误和摘要重建。

## 2. 不使用 TCP ACK 作为领域保证

TCP ACK 只证明对端网络栈收到了字节，不能证明：

- Runtime 已提交 SQLite 事务；
- 客户端 reducer 已经验证并应用事件；
- 客户端已将投影和游标写入持久存储；
- 请求响应丢失后，服务端是否已经执行命令；
- 进程重启后从哪个领域事件继续；
- 外部 Tool 是否已经产生不可撤销副作用。

因此 Arcwise 使用应用层协议：

```text
at-least-once durable event delivery
  + idempotent command admission
  + idempotent deterministic reducers
  + contiguous durable cursor acknowledgement
  + replay from Canonical Event Ledger
  = effectively-once projected state
```

这里不声称网络或外部世界存在绝对 exactly-once。`exactly-once` 只用于描述由同一 Ledger 历史 fold 得到的领域投影效果。

## 3. 三类顺序

### 3.1 `commit_position`

`commit_position` 是本地 Canonical Event Ledger 中跨 Profile、Workspace、Session 和 Thread scope 全局单调递增、不可复用的持久事件位置。它用于：

- 客户端 durable event subscription；
- `event.replay`；
- 累计 ACK；
- 工作区会话摘要水位；
- projection lag 检测；
- 一致性快照与增量事件衔接。

SQLite 第一版使用单 writer transaction 分配位置。同一事务提交多个事件时，每个事件仍获得唯一且连续的 `commit_position`。事务回滚后未发布这些位置；实现可以留下数值空洞，但 replay API 返回的 `next_expected_position` 必须明确，使客户端不从纯数值连续性猜测是否丢事件。第一版建议不复用回滚位置，并通过服务端 replay metadata 判断连续性。

### 3.2 `scope_sequence`

`scope_sequence` 表示单个 Profile、Workspace、Session 或 Thread scope 内的领域顺序。Thread scope 的该字段在代码中可以使用 `thread_sequence` 类型别名。它和 `previous_hash`/`event_hash` 一起验证：

- Profile 机器通用设置版本；
- Workspace 设置、能力安装和授权状态；
- Session 生命周期、永久删除和 client control lease；
- Message `start -> delta* -> end`；
- Run、Tool、Artifact 和 PendingInteraction 状态迁移；
- Thread Context revision；
- Thread fork ancestry；
- 同一 scope 是否出现事件缺失、重复或重排。

协议字段名固定为 `scopeSequence`；typed scope 同时携带合法的 Profile/Workspace/Session/Thread ID 组合。Thread command 可以在 SDK 中暴露 `expected_thread_sequence` 便利类型，但 wire command 使用统一的 `expectedScopeSequence`，Ledger 不再假装所有事件都属于 Thread。

### 3.3 `stream_sequence`

`stream_sequence` 只用于 transient stream，例如 STT partial、未封存 token UI update 或 TTS audio availability。它：

- 不进入 Canonical Event Ledger；
- 不由 `event.replay` 返回；
- 不推进 durable ACK；
- 出现 gap 时只能丢弃或重启该 transient view；
- 不得影响 Model Context、最终 Message、Artifact、错误或会话摘要。

## 4. 持久事件信封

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
```

约束：

- `event_id` 全局唯一；
- `commit_position` 只由 Ledger append transaction 分配；
- `scope_sequence` 只在当前 typed scope 内递增；
- `previous_hash` 指向同一 scope 的前一个持久事件；
- `event_hash` 覆盖除自身外的 canonical envelope，包括 `commit_position`；
- 命令产生的所有事件记录同一个 `causation_command_id`；
- 服务端只能在事务 commit 后向客户端发布事件；
- 发布失败不回滚已提交事实，客户端通过 replay 重新获得事件。

## 5. 命令幂等

### 5.1 Command envelope

所有改变领域状态的 client command 使用：

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandEnvelope<T> {
    pub request_id: RequestId,
    pub command_id: CommandId,
    pub idempotency_key: IdempotencyKey,
    pub client_instance_id: ClientInstanceId,
    pub scope: EventScope,
    pub expected_scope_sequence: Option<u64>,
    pub session_control_lease: Option<SessionControlLeaseRef>,
    pub payload: T,
}
```

- `request_id` 只关联一次 transport request/response，可以在重试时变化；
- `command_id` 表示同一个领域命令，重试时必须保持不变；
- `idempotency_key` 至少在 principal + method scope 内唯一；
- `expected_scope_sequence` 用于需要 optimistic concurrency 的命令；
- 用户 mutation 必须携带当前 Session control lease ID/generation；query 和 Runtime 内部 worker result 不需要冒充 client lease；
- query method 不要求幂等记录，因为它们不改变领域状态。

### 5.2 Admission transaction

状态命令在同一个数据库事务中：

1. 查询 `command_id`/`idempotency_key`；
2. 若已完成，验证 method、principal 和 payload hash 一致，返回原 committed result；
3. 若 key 相同但 payload 不同，返回 `COMMAND_IDEMPOTENCY_CONFLICT`；
4. 验证 expected sequence、schema、permission 和领域状态；
5. 追加全部领域事件；
6. 保存 command result digest、first/last commit position 和状态；
7. commit；
8. commit 成功后才返回 accepted/completed response 和发布事件。

若响应丢失，客户端使用同一 `command_id` 重试。Runtime 返回第一次提交的结果，不创建第二个 Turn、Run 或 Interaction。

## 6. Durable Event Delivery 与 ACK

### 6.1 累计 ACK

增加协议方法：

```text
event.subscribe(afterCommitPosition, clientInstanceId)
event.replay(afterCommitPosition, limit)
event.ack(clientInstanceId, lastAppliedCommitPosition)
```

`event.ack` 是累计 ACK，含义是客户端已验证并持久应用所有不晚于该位置的可见持久事件。ACK 不是对某个 JSON frame 的网络确认。

客户端必须按顺序执行：

1. 收到 durable event batch；
2. 验证 protocol/schema、commit metadata、Thread sequence/hash 和生命周期；
3. 在一个本地事务中 fold UI projection 并保存 `last_applied_commit_position`；
4. 本地事务成功后发送累计 ACK；
5. ACK 发送失败可以重试，不回滚已应用投影。

客户端不能先 ACK 再更新投影。否则客户端在两者之间崩溃会永久跳过尚未应用的事件。

### 6.2 重复和缺失

- `event_id` 已应用且 hash 相同：幂等忽略；
- `event_id` 相同但内容/hash 不同：`EVENT_ID_CONFLICT`，停止相关订阅；
- 收到位置晚于服务端声明的 `next_expected_position`：停止 fold 并 replay；
- Thread sequence gap/hash chain 断裂：停止该 Thread 投影并 replay；
- replay 后仍不一致：标记 Session 不可安全读取并显示 corruption error；
- 不允许跳过错误事件继续显示后续状态。

### 6.3 ACK 存储与清理

服务端按 `client_instance_id` 保存最后 ACK 作为诊断和增量同步提示。Event Ledger 的正确性不得依赖客户端在线 ACK；第一版 local-first Ledger retention 由 Session/Artifact retention policy 决定，不能因为某个客户端 ACK 就删除审计历史。

## 7. Transient 与 Durable 边界

| 数据 | Durable | 可 replay | 推进摘要 |
| --- | --- | --- | --- |
| User final message | 是 | 是 | 是 |
| Run/Tool/Team 状态 | 是 | 是 | 是 |
| PendingInteraction | 是 | 是 | 是 |
| typed failure/aborted | 是 | 是 | 是 |
| final Message | 是 | 是 | 是 |
| Artifact lifecycle | 是 | 是 | 是 |
| final STT transcript | 是 | 是 | 是 |
| TTS result/playback ack | 是 | 是 | 按摘要字段决定 |
| provider token/chunk | 否 | 否 | 否 |
| Runtime 合并后的 `message.delta` | 是 | 是 | 只能显示运行中 |
| STT partial | 否 | 否 | 否 |
| audio-available notification | 否 | 否 | 否 |
| 动画、spinner、瞬时音量 | 否 | 否 | 否 |

provider 原始 token/chunk 只用于低延迟显示，通过 transient `message.preview.delta` 和独立 `stream_sequence` 发送。Runtime 的唯一 stream assembler 按版本化的字节数或时间上限合并 token，确保不拆坏 Unicode，再写入 durable `message.delta` 和加密 payload。客户端不能把 transient preview 缓存补写成领域事实。

`message.started -> message.delta* -> message.ended` 必须能重建完整 Message。每个 durable delta 都带 generation、连续 index、累计 Unicode range、payload hash 和前一 delta hash；`message.ended` 再保存完整正文引用、hash、delta 数量和 Unicode 长度。进程在 end 前失败时，恢复扫描追加 `message.aborted`，保留醒目标记的未完成文字供查看，但它不能成为正常答案、Thread Context 摘要或可发布 Artifact。

### 7.1 排队任务

同一 Thread 只能有一个 active Run。active Run 执行时，新任务先提交 `QueuedRunPlan`，固定输入 revision、用户选定的设置、Expert/Team、能力版本、权限上限、预算和前置 Run；此时不能调用 Model、Tool、Sandbox 或其他外部服务。

排队任务只有在前置 Run 已有确定终态、外部结果没有 `outcome_unknown`、最终 Context 水位已经确定且不可变 `RunSnapshot` 已原子提交后才能激活。修改排队任务会新增 plan revision，取消只终止该 queued Run。Runtime 重启后从 Ledger 重建这些 plan，不得丢队、自动换版本或把后来无关的输入加入它的 Context。

## 8. 中间态闭合

### 8.1 终态要求

每个持久 `started` 状态必须由以下之一闭合：

```text
completed | published | rejected | failed | cancelled | aborted | outcome_unknown
```

适用对象包括 Run、Turn、Message、ModelCall、ToolCall、Sandbox execution、Team/Member Run、Artifact validation、PendingInteraction、Voice Session、STT/TTS 和 playback。

`outcome_unknown` 仅用于外部副作用已经可能发生、但 Runtime 无法证明成功或失败的情况。它是阻塞后续自动执行的显式状态，不是普通失败别名。

### 8.2 启动恢复扫描

恢复只读取 Canonical Event Ledger、Events checkpoint 和可重建 projection，不建立独立 recovery database、恢复状态表或客户端 shadow truth。组件顺序固定为：Events replay 已提交事实并识别未闭合对象，Session 校验 checkpoint/Thread 水位和继续资格，Runtime 为旧 Run 生成真实终态，并仅在用户明确继续后创建新的 continuation Run。

Runtime 启动时：

1. 校验 Ledger、checkpoint 和 reducer version；
2. 从 Ledger 重建所有非终态对象；
3. 重建 queued plan；未激活的 queued Run 保持排队或明确 blocked，不标成 active；
4. 对 `message.started` 后没有合法 end 的 Message 追加 `message.aborted`；
5. Runtime 根据 replay 得到的最后已知事实，先关闭活动 Model/Tool attempt 和逻辑 call，再对 active execution 中断的旧 Run 追加恰好一个 typed termination，不能把它改回 running，也不能把 helper/进程退出猜成用户停止、正常完成或 Tool 失败；
6. 仅对已经完整提交 checkpoint 的 waiting `PendingInteraction` 恢复同一个 Run，响应仍只能消费一次；
7. Session 仅在旧 Run checkpoint 完整、Thread 水位和输入 hash 可验证且外部副作用明确为 none/known 时返回 eligible；普通 durable delta 不是可采用 checkpoint，模型服务还必须提交稳定 checkpoint ref、累计正文 hash 和 Unicode 长度，Runtime 复核 delta chain、range 和 lineage 后才能采用；用户明确继续后，Runtime 创建带 predecessor、checkpoint 和新 `RunSnapshot` 的 recovery continuation Run，不自动执行，也不复用旧 `run_id`；
8. 对无法从 provider receipt、operation-status contract 或用户补录的可验证结果确定的外部副作用记录 `outcome_unknown`，禁止自动重试、续跑或激活依赖它的 queued Run；缺少成功回执不等于失败，进程退出也不等于未执行；
9. 清理未导入 staging，但保留审计记录；
10. 在恢复完成前，会话摘要显示 `recovering`，不能显示 `running` 或 `completed`。

客户端超时或 helper 断开不能自行将操作标为失败。领域终态只能来自 Runtime 持久事件。

同一个 Run 只在 `paused_waiting_user_approval` 或 `paused_waiting_external_result` 且对应 `PendingInteraction` 仍有效时使用 `run.resume`。active execution 崩溃、用户停止、预算或期限耗尽、增加预算、重试以及设置/资源变化，都先终止旧 Run，再通过 `run.continue` 创建新 Run。新 Run 记录 predecessor、原因、采用的 checkpoint 和输入/Artifact/Source 引用，并重新生成不可变 Snapshot；旧 Run 的事件、用量和终态永远不改写。

checkpoint 可以删除并从 Ledger 重建，不是另一份 Run 真相。恢复扫描本身的进度通过结构化诊断和可重建 projection 展示；若 Ledger、checkpoint、版本或 hash 无法校验，store 保持 blocked 并返回 typed failure，不能切换到 recovery database、旧缓存或客户端副本继续写。

## 9. 外部副作用

Tool 的网络请求、付款、消息发送、远端写入或宿主文件修改不能仅靠 Ledger 实现绝对 exactly-once。

规则：

- 支持 provider idempotency key 时，传入稳定 `tool_call_id` 或显式 operation key；
- Tool intent、稳定 `operation_ref`、idempotency key hash 和查询支持声明在调用外部系统前持久化；
- 成功结果和 provider operation ID 在推进 Run 前持久化；
- 不支持幂等的危险操作必须经过 HITL；
- 连接中断且无法查询 provider 状态时进入 `outcome_unknown`；
- `outcome_unknown` 禁止自动重试，必须由用户查询、确认或补录结果；
- 不能把“没有收到响应”解释为“没有执行”。

用户处理 `outcome_unknown` 时可以：

1. 通过 Tool/provider 支持的查询能力核对外部实际状态；
2. 补录实际结果及其 Source，并重新经过 output schema、permission 和 provenance 校验；
3. 确认放弃当前 Run，再创建新 Run。

状态查询只能调用原 Tool/provider 的只读 `query_outcome` 合同，并使用原 `operation_ref`。不支持查询是明确能力状态，不能伪装成查询失败或 `known_not_applied`。每次查询先持久化独立 query call、attempt 和 timeout，再以 completed、failed 或 aborted 闭合；超时保持 unresolved，Runtime 重启会中止未闭合查询，迟到结果不得写回。确认 `Applied` 的响应先封存为 Source；continuation Snapshot 固定原 call 和 Source revision，把结果作为独立 Tool 输入采用，并同时保留 UserInput 与结果 Source lineage，不得重放旧 mutation。

结果未解决前不得自动恢复依赖步骤或重新执行同一外部动作。客户端默认显示易懂摘要，并允许展开每个 Model/Tool attempt；完整事件、稳定错误码和关联 ID 进入诊断视图与授权导出。

有限重试必须在 Run 开始前由 Expert/Run Snapshot 固定次数、间隔、适用错误、deadline、预算计算和幂等要求。一个逻辑 ModelCall/ToolCall 保持稳定 call ID，每个实际请求使用新的 attempt ID，并独立记录开始、终态、用量、provider operation ID 和错误原因；所有失败尝试也计入预算。

只有错误明确允许、预算和期限未超、上一尝试没有产生已采用的 Tool intent，并且 Runtime 能证明外部系统未接受请求或能查询到安全状态时，才可自动重试。改变外部状态的 Tool 若没有稳定幂等键，或断线后结果不可查询，直接进入 `outcome_unknown`。达到上限后停止并等待用户决定，不能无限后台重试、静默换 provider 或换一个 call ID 绕过限制。

### 9.1 归档与删除

- 归档只改变客户端展示，不改变 Run、PendingInteraction、recovery 或 retention 状态；
- 清理或永久删除处于 running、waiting 或 `outcome_unknown` 的 Session 前，用户必须先提交 stop，并等待确定终态或明确承认外部结果仍未知；
- 删除本地 Session 不代表撤销已经可能发生的外部副作用，UI 必须在最终确认前明确提示；
- 具体 payload、Ledger 和跨 Session 引用删除语义由 Artifact/Session retention contract 共同决定。

## 10. 会话摘要投影

### 10.1 数据模型

```rust
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummaryProjection {
    pub session_id: SessionId,
    pub active_thread_id: ThreadId,
    pub title: String,
    pub preview: Option<SummaryPreview>,
    pub last_activity_at: Timestamp,
    pub run_status: Option<RunStatus>,
    pub pending_interaction_count: u32,
    pub active_expert_or_team: Option<ResourceRef>,
    pub team_status: Option<TeamSummaryStatus>,
    pub artifact_status: Option<ArtifactSummaryStatus>,
    pub provenance_status: Option<ProvenanceSummaryStatus>,
    pub voice_status: Option<VoiceSessionStatus>,
    pub latest_error: Option<ErrorSummary>,
    pub applied_commit_position: CommitPosition,
    pub reducer_version: ProjectionVersion,
    pub state_hash: Sha256Digest,
}
```

摘要只由 committed durable events 通过确定性 reducer 生成。未读、置顶、选中和折叠属于 namespaced client presentation metadata，不能覆盖领域摘要字段。

上面的结构是鉴权后的协议视图：Runtime 读取加密 `PayloadRef` 后才填充 `title` 和 `preview`。SQLite 中的持久摘要投影只保存受保护引用、hash 和非正文状态字段，不能把会话标题或预览明文落库；Session 永久删除时这些引用和缓存一并清除。

### 10.2 快照加水位

首次加载或完整刷新采用：

1. 服务端开始一致性只读事务；
2. 读取当前 Ledger head `H`；
3. 返回所有摘要在 `H` 位置的投影；
4. response 包含 `as_of_commit_position = H`、`projection_version` 和 collection hash；
5. 客户端安装摘要快照；
6. 客户端订阅 `event.subscribe(afterCommitPosition = H)`；
7. 后续事件逐个更新本地摘要并推进 ACK。

该顺序消除“先拉摘要、再订阅”之间的事件漏窗。服务端实现可以先建立订阅再返回快照，但对外仍必须提供一个无歧义水位。

### 10.3 Projection lag

- 同步投影：Ledger event 与 server summary projection 在同一事务更新，最简单但增加写事务成本；
- 异步投影：允许 server summary 落后，但必须暴露 `projection_position` 和 `ledger_head_position`；
- `projection_position < ledger_head_position` 时客户端显示同步中；
- lag 超过阈值或 reducer 失败时显示投影错误，不能继续声称摘要最新；
- checkpoint/state hash/reducer version 不一致时从 Ledger 重建；
- 旧摘要 cache 只能作为明确标记的离线视图。

第一版建议 Session Summary 使用同步事务投影。其字段很小，换取更简单的正确性和更低的 UI 状态歧义。

### 10.4 摘要预览规则

- 优先使用最近 published deliverable 的安全摘要；
- 没有 deliverable 时可使用最近完整 user message 的截断预览；
- provisional token 不能成为持久 preview；
- rejected/failed 状态不能被上一条成功 preview 掩盖；
- preview 只保存允许展示的短文本或 Artifact ref，不复制受限 Source body；
- 自动生成标题或摘要必须是持久事件，记录生成来源和 model call；
- 自动生成失败时保留显式“未命名会话”，不使用看似正确的旧标题。

## 11. 摘要状态优先级

摘要不能用最后一个 callback 覆盖状态。建议 reducer 使用明确优先级：

```text
corrupt / projection_failed
  > outcome_unknown
  > recovering
  > waiting_user_approval / waiting_external_result
  > failed
  > running
  > validating / publishing
  > published
  > cancelled / aborted
  > idle
```

优先级只决定摘要显示，不改变领域对象真实状态。用户展开摘要后必须能看到 Run、Tool、Interaction、Artifact 等各自状态，不能用一个会话级状态抹平细节。

## 12. 错误不可遗漏

- 所有改变用户理解或后续控制流的错误必须是 durable domain event；
- required observer、projection、schema、sequence、hash、storage、policy 和 publication failure 必须终止受影响操作；
- diagnostic telemetry exporter failure 可以不改变领域结果，但必须进入本地 health/metric；
- `latest_error` 是摘要投影，不替代完整 error event；
- 客户端不得过滤未知 error code 并继续；协议 major/minor compatibility 决定能否安全展示；
- error event 必须包含 typed scope，以及适用的 thread/run/turn 和相关 resource IDs、stage、cause、retry classification；
- ACK 仅确认错误事件已应用，不表示错误已解决；
- “已读/已处理”是单独 presentation 或 resolution event，不能删除错误历史。

## 13. 并发与多客户端

- 同一 canonical store 只有一个 Runtime process 和 SQLite writer queue；
- 同一 Session 只有一个 client control lease 可以提交用户 mutation，TUI 与 Desktop 的其他连接只读；
- command 使用 `expected_scope_sequence` 和 lease generation 拒绝陈旧写入；
- 同一 Thread 只有一个 active Run；Runtime 内部的 Run/Team worker event 不依赖 client control lease，不同 Thread 可以并行；
- Thread Context 额外使用 `expectedRevision`；
- acquire/transfer/release/expiry 是持久事件，heartbeat 是 transient；Runtime 验证断线与 deadline 后才提交 expiry；
- transfer 在一个 transaction 中递增 generation 并撤销旧 owner；旧 generation 尚未 commit、迟到或重试的 mutation 全部返回 `SESSION_CONTROL_LEASE_STALE`，已经 commit 的命令不回滚；
- client ACK 独立保存，不能让一个客户端替另一个客户端确认；
- Session Summary 的领域内容相同，未读/选中等 presentation metadata 可以按客户端不同；
- client control 移交不改变 active Run owner、Run Snapshot 或历史事件，也不复制、发送或合并客户端本地草稿；
- Runtime 断开或 client projection 不再 current 时停止新 mutation。客户端可以继续编辑独立加密的本地草稿，但同步完成并重新取得 lease 前不能离线排队发送；
- 客户端投影 checkpoint、草稿、窗口选择和滚动位置都不是 Ledger 事实；event gap/hash/version 错误必须 replay 或明确失败，不能拿旧缓存冒充 current。

## 14. 协议错误

新增稳定错误码：

```text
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
SESSION_CONTROL_LEASE_REQUIRED
SESSION_CONTROL_LEASE_STALE
SESSION_SUMMARY_SNAPSHOT_INVALID
SESSION_SUMMARY_PROJECTION_LAGGED
SESSION_SUMMARY_PROJECTION_FAILED
PROJECTION_REDUCER_VERSION_MISMATCH
EXTERNAL_OPERATION_OUTCOME_UNKNOWN
```

错误不能转换成空会话列表、旧摘要、默认 idle 或重新执行命令。

## 15. 验证与测试

### 15.1 Command tests

- 同一 command 重复 1、10、100 次只产生一组领域事件；
- 响应发送前断连，使用同一 key 重试返回原结果；
- 相同 key 不同 payload 硬失败；
- 并发重复命令只有一个事务获胜；
- expected sequence 冲突不产生领域事件。
- queued plan 的 create/update/cancel 各自幂等，旧 plan revision 永远不能激活；
- `run.resume` 不能用于已终止 Run，`run.continue` 永远创建新的 run ID。

### 15.2 Delivery tests

- 每个 frame 后随机断连并从 ACK cursor replay；
- ACK 丢失导致重复投递但投影 hash 不变；
- 客户端在 fold 后、ACK 前崩溃，重启后重复应用结果不变；
- event gap、duplicate、reorder 和 hash mutation 被检测；
- replay batch boundary 不改变最终 projection；
- transient event 丢失不影响最终 durable state。
- projection gap/hash/version 不符时 mutation 立即禁用；只有 replay/rebuild 后 state hash 一致才恢复 current；
- 显式开启草稿恢复后，未发送草稿跨客户端重启可从加密本地 store 恢复，但 Ledger、搜索、诊断、模型请求和 Provenance 中都不存在正文；默认关闭时不留下草稿；
- provider token 任意丢失、重复或重排不改变 durable Message；
- Unicode 跨 chunk 拆分后仍产生连续 range，durable delta gap 或 hash 错误阻止 `message.ended`；
- `message.started` 后崩溃产生 `message.aborted`，未完成文字不会进入正常答案或发布流程。

### 15.3 Summary tests

- 在 summary snapshot 和 subscribe 之间并发提交事件，不漏更新；
- 多 Thread 并发事件按 commit position 得到确定性工作区摘要；
- reducer 重放产生相同 state hash；
- reducer version 变化触发 rebuild；
- projection lag 和 failure 显式展示；
- failed/rejected/outcome_unknown 不被旧成功 preview 隐藏。

### 15.4 Recovery tests

- 在每个领域状态迁移前后注入进程崩溃；
- queued plan 重启后保持相同 revision、资源锁和前置关系；
- active Run 崩溃后旧 Run 取得唯一终态，恢复操作创建带 predecessor 的新 Run；
- 删除全部 checkpoint/projection 后只用 Ledger 重建，结果与原 projection state hash 相同；代码与持久 schema 中不存在独立 recovery database 或可写恢复真相；
- PendingInteraction 重启后可恢复同一 Run，响应仍可 exactly-once 消费；
- 增加预算、停止后继续和修改设置都创建新 Snapshot，不改写旧 Run；
- started without terminal 能明确成为 aborted、failed 或 outcome_unknown；
- Tool 外部副作用响应丢失时不自动重试；
- 缺少 receipt、helper 退出或超时都不会被猜成 Tool 成功/失败/未执行，而是保持 `outcome_unknown` 直到得到可验证结果；
- operation-status 查询严格复用 dispatch 前提交的 operation ID；成功、失败、超时和重启中断都有闭合事件，重复 command 不重复查询；
- `Applied` 结果通过 Source 和新 continuation Snapshot 进入 Model Context，旧外部动作调用次数保持不变；
- provider 已确认的模型 checkpoint 通过累计正文 hash、Unicode 长度、原 call/Message 和 lineage 复核后作为独立 Assistant 输入；未确认 delta 不采用；
- Model/Tool 每个 attempt 恰有一个终态，最终成功不覆盖前序失败；
- Tool 有限重试保持同一逻辑 call、参数 hash、operation ref 和 idempotency key；错误白名单、attempt 上限和 backoff 固定在 Snapshot，`outcome_unknown` 永远阻止 retry；
- Ledger corruption 阻止展示伪造的正常摘要。
- helper 断开立即停止 mutation、capture 和 playback；有界重启不会自动 resume/continue active Run，重连先 replay 再恢复操作；
- 两个客户端并发 transfer/submit 时只有当前 generation 的命令可提交，旧 owner 草稿保留在本地且不会自动发送。

### 15.5 验收标准

以下条件全部成立前，产品不得声称“会话不会漏消息或状态”：

- command idempotency conformance 通过；
- durable delivery/ACK/replay conformance 通过；
- deterministic projection property tests 通过；
- summary snapshot-watermark race tests 通过；
- crash injection 和 recovery tests 通过；
- external Tool `outcome_unknown` tests 通过；
- TUI、helper 和 Desktop 使用同一 fixture 得到相同 projection hash。
