# Arcwise 端到端自动化测试策略

状态：Normative v1.25
日期：2026-08-11
架构定义：[architecture.md](architecture.md)
功能范围：[feature-checklist.md](feature-checklist.md)
机器可读覆盖账本：[e2e-coverage.json](e2e-coverage.json)
已确认交付门禁：`QA1-QA6`

## 1. 目标与完成定义

Arcwise 的产品行为必须可以从公开入口自动执行，并从 Canonical Event Ledger、结构化 Trace、Artifact Store 和客户端可见状态中自动判定结果。E2E 是每个纵向切片的交付条件，不是实现完成后的补充工作。

“全场景覆盖”指所有已激活功能的场景矩阵闭合，不表示仅追求一个代码覆盖率数字。一个功能只有同时满足以下条件才可在功能清单中标记为 `[x] 已验证`：

1. 每个可观察行为至少关联一个稳定的 `E2E-*` 场景；
2. 正常、拒绝/校验失败、依赖失败、取消/超时、崩溃恢复和幂等重放中适用的路径均已自动化；
3. 场景断言用户可见结果、最终领域状态、持久事件、typed error/termination 和 provenance，不只断言进程退出码或截图；
4. 测试在干净环境可重复运行，fixture、时钟、随机种子、provider 输出和外部依赖版本均被固定；
5. CI 保存机器可读报告、结构化日志、Trace、ledger 摘要和失败时的诊断 Artifact；
6. 相关 required E2E 在目标平台通过，并进入发布门禁。

未激活能力必须保留为待实现，不得创建永远通过的 placeholder test，也不得用 mock UI 演示将功能标记为已验证。

## 2. 覆盖模型

场景从功能清单生成和维护，每个场景至少声明以下维度：

| 维度 | 必填内容 |
| --- | --- |
| `scenario_id` | 稳定的 `E2E-<DOMAIN>-NNN` |
| `requirements` | 一个或多个 `feature-checklist.md` 功能 ID |
| `surface` | Runtime SDK、TUI、helper protocol、macOS Desktop、未来 Windows |
| `preconditions` | schema/protocol 版本、Run Snapshot、权限、fixture 和初始 ledger |
| `stimulus` | 用户动作、协议命令、故障注入或生命周期事件 |
| `oracle` | UI/CLI、事件序列、投影 hash、Artifact/provenance 和 typed failure 断言 |
| `faults` | 明确的失败点；无故障时写 `none` |
| `recovery` | restart、replay、resume 或 `not_applicable` |
| `platform` | hermetic、macOS 26 arm64、Apple Containerization 或后续 Windows |
| `tier` | PR、merge、nightly、release |
| `artifacts` | 报告、log/trace、ledger 摘要、截图/录屏或音频诊断引用 |

`docs/e2e-coverage.json` 是机器可读覆盖账本。它记录场景所属阶段、是否已激活、实现状态、执行入口、目标平台、门禁等级和所需证据；规范中的行为与断言仍以本文为准。覆盖账本必须能双向查询：功能 ID 能找到全部 required 场景，场景能找到其验证的功能 ID。CI 校验所有已激活功能都存在 required 场景，所有 `[x]` 功能的 required 场景都已通过；孤立、重复或引用未知功能 ID 的场景是硬错误。`crates/arcwise-runtime/tests/e2e_coverage.rs` 负责执行该一致性检查；`passing` 场景若没有真实测试函数和已生成证据文件，校验必须失败。

组合覆盖采用显式风险模型，避免不可维护的全笛卡尔积：

- 每个独立状态迁移和 typed failure 必须至少单独覆盖；
- 跨边界组合使用 pairwise coverage；安全、权限、持久化、外部副作用和 provenance 不变量使用指定的高风险多维组合；
- 每个生产协议版本至少与其声明支持的最旧和最新客户端/Runtime 组合验证；
- 真实 provider 的非确定性质量不作为 PR 门禁，契约行为使用 deterministic fake；真实服务 smoke/eval 在隔离 CI 中运行且失败必须显式可见。

Rust 单元测试、property test、schema test、conformance test 和 UI component test 仍然必需。E2E 不替代较低层测试；低层测试负责穷举状态空间，E2E 负责证明真实产品边界可以贯通。

## 3. Harness 架构

公共仓库在首个实现切片中建立一个 Rust 驱动的黑盒 harness。它只通过与真实客户端相同的 public command/runtime contract 驱动系统，不直接写数据库、调用 reducer 私有 API 或篡改投影来制造前置状态。

E2E Harness 是测试场景、feature-to-scenario 覆盖账本、确定性 fixture/fake、真实边界 fault injection、跨客户端 oracle、机器可读 evidence bundle 和 CI/release gate 的唯一逻辑 owner。它不是产品 Runtime 服务，初期位于公共测试目录，不要求独立 crate。产品模块不能反向依赖 Harness；Harness 只能使用公开 SDK/protocol/client surface 与只读 Ledger/Trace/Artifact inspector。

Harness 提供：

- deterministic fake LLM、Tool、clock、ID generator 和受控 filesystem；
- 进程生命周期控制与明确的 crash/fault injection point；
- 临时独立数据目录、固定 locale/timezone 和资源上限；
- ledger/Trace/Artifact 的只读检查器和敏感信息过滤；
- canonical projection hash 与 golden protocol fixture；
- JUnit-compatible 结果和包含 `scenario_id`、`thread_id`、`run_id`、`turn_id` 的诊断 bundle。

Fault injection 必须位于命名明确、可观测的真实边界，例如 event commit 前后、provider response 前后、Tool side effect acknowledgement 前后和 Artifact publication validation。禁止用 sleep 猜测竞态，禁止在 production 代码中加入吞错测试分支。测试专用依赖通过显式构造注入，生产配置若误用 test provider 必须启动失败。

客户端测试共享同一批领域 fixture 和 oracle：

- TUI 使用 pseudo-terminal 驱动按键、resize、退出和重启，并断言终端语义及 ledger；
- helper surface 启用后使用真实子进程和版本化 wire protocol；Phase 0 不创建 mock helper 或把它列为门禁；
- macOS Desktop 使用 XCUITest/Swift Testing 驱动真实 App 与签名测试 helper，并额外覆盖权限、窗口、菜单、VoiceOver 标识和平台生命周期；
- Voice 使用固定 PCM/transcript/alignment fixture；少量设备级测试验证 AVFoundation 路径，不能用假波形替代真实 sample 断言；
- Sandbox 同时运行 hermetic mock conformance 与 Apple Silicon 上的真实 strong-vm suite。

Phase 0 TUI 黑盒 harness 固定使用 `portable-pty 0.9.0` 创建真实子进程终端，以 `vt100 0.15.2` 按终端 cell 语义解析 Ratatui 输出；不能直接在原始 ANSI byte stream 中搜索中文宽字符。场景使用本地 OpenAI-compatible SSE fixture 但经过真实 HTTP provider adapter，并在进程退出后只读检查持久 Ledger 和 diagnostic store。每次成功运行在 `target/e2e-evidence/` 写入不含正文的 JSON evidence 和由 `junit-report 0.9.1` 生成的 JUnit XML；CI 可通过 `ARCWISE_E2E_EVIDENCE_DIR` 指定保留目录。单个测试生成的局部证据不能替代场景中其他 test target 的 oracle，只有聚合包包含场景全部目标后才能在覆盖账本标为 `passing`。

场景聚合使用默认 ignored 的 `arcwise-runtime/tests/e2e_harness.rs`，必须显式提供 `ARCWISE_E2E_SCENARIO`。Harness 只执行覆盖账本中该场景的 exact targets，拒绝递归执行自身；每次使用独立 target-evidence 目录并保存 test source、stdout、stderr、local evidence 和 JUnit 的 SHA-256。Trace 必须由目标 Run 的 Canonical Event Ledger 事件投影，structured log 必须由 append-only diagnostic store 投影；二者都计算可复核 state hash 且不含受保护正文，不能用测试元数据合成占位文件。默认任一 target 失败或 profile evidence 缺失都会使聚合失败；`ARCWISE_E2E_ALLOW_INCOMPLETE=1` 只用于生成带 `missingEvidence` 的诊断包，不构成门禁通过，也不得据此把 coverage status 改为 `passing`。

聚合包同时保存整个工作区源码的 SHA-256，计算范围包括代码、规范、fixture、workspace 配置和 lockfile，排除 `.git/`、`target/`、`docs/e2e-evidence/` 与 `.DS_Store`。覆盖审计按同一确定性 framing 和路径排序重新计算；任一输入文件新增、删除、改名或内容变化都会使旧 evidence bundle 失效。coverage ledger 自身仍另存独立 hash，便于区分“场景状态或目标变化”和“其他实现输入变化”。

## 4. CI 与发布门禁

| Tier | 触发 | 范围 | 门禁 |
| --- | --- | --- | --- |
| PR | 每次变更 | 受影响 required 场景、核心 happy/failure/recovery smoke | 必须通过 |
| Merge | 主分支提交 | 全部 hermetic required E2E、schema/conformance、覆盖账本校验 | 必须通过 |
| Nightly | 定时 | 平台矩阵、长时、故障注入、race/load、真实 sandbox/provider smoke | 失败告警且不得静默忽略 |
| Release | 候选发布 | 全部 required 场景、兼容矩阵、签名 bundle、迁移与升级/回滚 | 必须通过 |

Flaky test 是产品或 harness 缺陷。重试不得把失败变成成功；CI 可以重复执行以采集诊断，但最终结果仍为失败并记录每次 attempt。隔离测试必须有关联问题、owner、原因和到期时间；安全、权限、ledger、termination、provenance、publication、正文密钥、永久删除与数据迁移场景不得隔离后发布。

Harness 不得自动接受新 golden、删除失败断言、创建永远通过的 placeholder，或在重跑成功后覆盖首次失败证据。Golden 变化、场景隔离和 required/optional 状态变化都必须由对应产品/架构变更解释并接受审查；报告始终保留每次 attempt 和最终 gate decision。

代码覆盖率、状态/错误枚举覆盖率和场景覆盖率分别报告。代码覆盖率用于发现遗漏，不充当功能完成证明；禁止为了数字执行不可观察代码而缺少领域断言。

## 5. Phase 0 Required 场景

首个纵向切片至少实现以下场景，全部通过后才能进入 Phase 1：

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-RUN-001` | `RUN-001`, `RUN-003`, `RUN-010`, `RUN-015`, `ART-013` | TUI 提交文本，fake model 无 Tool 完成；恰好一个 termination，published deliverable origin coverage 完整 |
| `E2E-RUN-002` | `RUN-004`, `TOOL-002`, `TOOL-006`, `RUN-006` | model 连续一轮或多轮提议合法 ToolCall；每轮参数、result、observation、下一次 model call 和 deliverable 可追踪，重启后从已提交轮次恢复而不改写模型输入 |
| `E2E-RUN-003` | `RUN-005`, `RUN-017`, `RUN-019` | 用户在 model wait 时取消；Run 为 user-requested termination，不发布伪完成结果 |
| `E2E-RUN-004` | `RUN-005`, `RUN-017`, `RUN-020`, `TOOL-005`, `REC-006` | 用户在 Tool 执行时取消；记录 side-effect 状态，结果未知时阻止自动继续/重试，Thread 保持可用 |
| `E2E-FAIL-001` | `TOOL-002`, `TOOL-005`, `TOOL-007` | Tool 参数 schema 无效；Tool 不执行，typed failure 可见 |
| `E2E-FAIL-002` | `TOOL-005`, `TOOL-007`, `RUN-016` | Tool 返回失败；失败不能成为 plausible success observation |
| `E2E-FAIL-003` | `MODEL-004`, `MODEL-005`, `MODEL-007`, `RUN-018` | provider 流中失败；transient token 不能补造结果，durable delta 可重放，Message 显式 aborted，并保留 attempt/request reference 和最后有效 checkpoint |
| `E2E-FAIL-004` | `SES-017`, `CHAT-015` | event storage commit 失败；客户端不得确认未提交 command |
| `E2E-PROV-001` | `PROV-004`, `PROV-006`, `ART-013` | 输出引用未知 origin；publication 被拒绝并给出 typed provenance error |
| `E2E-PROV-002` | `PROV-005`, `PROV-006`, `ART-013` | 输出存在 origin coverage 缺口；不得发布部分覆盖 deliverable |
| `E2E-PROV-003` | `PROV-009`, `PROV-031`, `PROV-032`, `PROV-033` | 单 Tool Run 的 deliverable 经 Observation、Tool 输入和 Message contribution 逐层回到合法 roots；节点、边、range mapping、producer Trace 与 content hash 精确匹配 fixture |
| `E2E-PROV-004` | `PROV-020`, `PROV-033`, `INV-016` | 未知 parent、指向未来 commit 的 parent、self-edge、cycle 或非法 root 任一出现时，原子事件批和 publication 均失败且不留下部分 lineage |
| `E2E-REC-001` | `SES-015`, `SES-017`, `SES-020`, `SES-021` | commit 后、客户端确认前杀进程；重启 replay 不重复领域效果 |
| `E2E-REC-002` | `SES-015`, `SES-025`, `RUN-015`, `RUN-020`, `REC-003`, `REC-005`, `REC-006` | model/Tool 边界杀进程；旧 active Run 得到唯一终态且不自动变回 running；用户确认后只从 hash、Unicode 长度和 lineage 均可验证的输入/checkpoint 创建带 predecessor 和新 immutable Snapshot 的 recovery Run，重复 continue command 不重复模型效果；outcome_unknown 阻止新 Run/调用，只能查询、补录带来源结果或放弃 |
| `E2E-REC-003` | `EVT-003`, `EVT-004`, `SES-015`, `SES-025`, `REC-002`, `REC-003`, `REC-008` | 删除全部可重建 projection/checkpoint 后只从 Ledger replay，领域投影与原 state hash 一致；分别注入 checkpoint 损坏、reducer version 不兼容和 hash mismatch，store 明确 blocked 且不能从 recovery database、客户端缓存或旧投影继续写；中断的旧 Run 仍只有一个真实终态，继续操作创建新 run ID/Snapshot，未知外部结果保持 outcome_unknown |
| `E2E-KEY-001` | `KEY-001`, `KEY-002`, `KEY-003`, `STORE-002`, `STORE-004`, `OBS-004` | 对当前切片已经启用的每种受保护 payload 类型参数化运行；Phase 0 至少覆盖 Message、UserInput 和 Tool result，后续 Source、Context、Artifact、Voice 各自在启用前加入同一矩阵。获权操作可解包且跨 Session/purpose 请求被拒绝；SQLite、Ledger、blob metadata、迁移备份、普通 RPC、环境、日志、诊断和测试报告只出现 opaque ref。secure store locked/corrupt 明确失败且不生成替代 key；在销毁与 receipt 前后杀进程后操作幂等收敛，密文不可再解密，旧 migration/rollback backup 不能复活已销毁 key |
| `E2E-MIGRATE-001` | `STORE-001`, `STORE-002`, `STORE-004`, `KEY-002`, `KEY-003`, `EVT-003`, `REC-002` | 从冻结的 prior-schema fixture 升级；首次稳定发布后，矩阵必须覆盖声明支持的每个旧 release fixture。先锁住写入并生成只含 Ledger、密文和 opaque key refs 的加密备份，再运行领域版本化解码/重建和完整性检查；成功后 ledger/projection/payload hash 与预期一致。分别在 backup、schema/data migration、rebuild、integrity 和切换版本前后故障注入，必须回滚或保持 blocked，所有写命令失败且无半迁移事实；恢复备份也不能恢复测试中已销毁的 key |
| `E2E-REPLAY-001` | `SES-018`, `SES-020`, `SES-021` | 同一 ledger 重放多次产生相同 Run、Message 和 Artifact projection hash |
| `E2E-CMD-001` | `SES-016`, `SES-021` | 重复 command ID/payload 返回同一 committed result；同 ID 不同 payload 硬失败 |
| `E2E-OBS-001` | `OBS-001`, `OBS-002`, `OBS-004` | 每个失败诊断包含 scenario、thread、run、turn 和相关 call/resource ID，且不泄露 secret/body |
| `E2E-OBS-002` | `OBS-005`, `OBS-006`, `TOOL-005`, `MODEL-007` | Tool 与 Model 的每次 attempt 均有 `started -> terminal` 诊断；失败树可由 call ID 查询，包含 stage、stable error code、cause、Ledger/Trace refs 和安全摘要 |
| `E2E-OBS-003` | `OBS-007`, `OBS-008`, `DIAG-005` | 进程内 SDK/async 边界保留 DiagnosticContext；导出器、schema 或 redaction 失败形成可查询 health/typed failure，不静默丢失；被清除 payload 显示 retention tombstone 而非伪造内容 |

新增 Phase 0 行为或 typed failure 时，必须在同一变更中更新此表和覆盖账本。后续 Phase 在激活前必须先补齐对应 required 场景矩阵，不能等实现结束后补测试。

`E2E-KEY-001` 的 scenario ID 和断言保持不变，但 payload-type matrix 随纵向切片只增不减。尚未启用的类型不创建 placeholder；某类型启用时没有加入矩阵，该切片和 `KEY-001` 都不能标记为已验证。

## 6. Phase 1 可靠重试、Tool 外部影响与人工确认场景

Phase 1 激活自动重试或 Runtime 人工确认前，下列场景成为 required。没有对应门禁时不得上线后台自动重试，也不得把状态改变型 Tool 暴露成可直接执行或可恢复的确认流程。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-RETRY-001` | `MODEL-006`, `TOOL-005`, `TOOL-010` | eligible 的 Model/只读 Tool 第一次返回暂时失败、后续成功；重试复用相同 request/call/snapshot/input 或 Tool idempotency key，使用不同 attempt ID，每次都有 started/terminal/usage 并计入预算，最终成功不覆盖先前失败；已有 durable 模型输出、错误不在白名单、达到次数/deadline/budget 或受约束用量未知时，下一次 dispatch 前立即停止 |
| `E2E-RETRY-002` | `TOOL-005`, `TOOL-010`, `RUN-020`, `REC-006` | 状态改变型请求 dispatch 后在响应前断线；attempt/call/Run 保留 outcome_unknown，provider 调用次数保持 1，不能换 provider、参数、call ID 或自动启动依赖它的 queued Run；可靠 status query 或带来源的外部结果以新事件解决状态，原 attempt 不被改写 |
| `E2E-HITL-001` | `HITL-001`, `HITL-003`, `HITL-008`, `HITL-009` | 默认策略只直接允许没有额外资源目标的只读 Tool；状态改变型 Tool，或声明文件、网络、Thread Context、Sandbox 目标的只读 Tool 返回 ask。Runtime 在 Tool dispatch 前解析字符串/数组参数里的全部精确目标，把它们和受保护参数一起纳入持久 PendingInteraction 与 request hash；projection 显示等待且不存在 Tool attempt。进程重启保留同一 Run、checkpoint 和目标；allow 重新校验 hash/schema/scope 后原子消费 interaction 并开始首次 attempt，重复同一响应命令返回同一结果，不同命令不能再次消费或执行 Tool |
| `E2E-HITL-002` | `HITL-005`, `HITL-006` | request hash 错误或 responder identity 不匹配在消费前失败；deny、cancel、Runtime expire 和等待期间 stop 各自产生准确且唯一的 interaction/Tool/Run 终态，均不 dispatch Tool；Runtime policy deny 或自身求值失败都不创建 interaction/attempt，并闭合 Run 与诊断；批准时 Tool 注册 schema、影响类型、资源目标、动作、用途或风险已变化，则消费本次响应并在 dispatch 前明确失败 |
| `E2E-HITL-003` | `HITL-004` | TUI 把待确认请求显示为可操作状态，逐项列出 Tool、影响类型、参数 hash，以及每个精确目标的种类、动作、值、用途和风险，并在等待期间锁定 Composer；重启后从当前 Thread 恢复同一请求，不伪造用户消息。allow 恢复同一 Run 且只执行一次 Tool；deny/cancel 使用各自命令；提交失败保留待处理状态与错误，不能显示成空成功或丢失请求 |
| `E2E-TOOL-001` | `TOOL-002`, `TOOL-006`, `TOOL-011`, `MODEL-005`, `PROV-009` | 一个 Model 响应按固定顺序返回两个 ToolCall；Runtime 在 dispatch 前校验整批名称和参数，任一无效时全部保持未执行。合法批次为每项保留独立 provider call ID、逻辑 call ref、attempt、result 和 Observation，完成后把两份一一对应的结果共同交给下一次 Model 请求，并让最终 lineage 覆盖两份 Observation；后项执行失败或被停止时，Run 终止仍汇总并引用前项已经发生的影响，不能把部分成功写成整批未生效；批量批准后停止当前项时，所有已写入但尚未 dispatch 的后续 ToolCall 都以 `not_dispatched` 闭合 |
| `E2E-HITL-004` | `HITL-003`, `HITL-006`, `HITL-008`, `HITL-009`, `HITL-015`, `TOOL-011` | 同一 Model 响应的两个同风险状态改变型 ToolCall 在 dispatch 前形成一个持久确认，逐项保存 Tool、参数 hash、provider/call ref 和影响类型；进程重启仍恢复同一批次。allow 只消费一次确认，重新校验整批后每项恰好执行一次，并把全部结果共同交给下一次 Model；未批准、任一项失效或 request hash 不符时不得部分 dispatch |
| `E2E-ART-002` | `ART-003`, `ART-004`, `ART-005`, `ART-013` | 最终文本同时形成独立加密 Artifact payload 和 Message payload，两个 purpose/ref 不可互换；`artifact.sealed` 固定 payload、media type、长度、hash、role、audience、lineage 和 producer，随后显式经过 `validating -> validated -> published`。Canonical commit 在同一事务核对 payload descriptor 存在、purpose 为 Artifact 且 media type、长度和 hash 完全一致；未知引用、借用其他用途 payload、descriptor 不一致、跳过 validating、重复封存、发布 hash 不匹配、intermediate 或非 user audience 发布都整批拒绝且不留下 command receipt。Ledger 与 projection 使用同一状态机；Phase 0 旧事件仍可重放但不能让新事件走旧兼容路径 |

## 7. Phase 2 Helper 与强隔离启用场景

Desktop/helper 和 Apple Containerization strong Sandbox 切片启用时，下列场景成为 required；在此之前不得创建永远通过的占位测试。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-PROTO-001` | `MAC-006`, `PARITY-001`, `OBS-005` | 使用真实 helper 子进程运行与 TUI 进程内相同 fixture；command result、事件顺序、projection hash、Artifact hash 和 DiagnosticContext 一致 |
| `E2E-PROTO-002` | `REC-001`, `REC-003`, `DIAG-001` | 在 command commit 前后和 active Run 中杀掉 helper；未提交操作不出现，已提交操作可 replay，旧 active Run 得到唯一终态，安全恢复创建新 Run |
| `E2E-CLIENT-001` | `TUI-011`, `MAC-010`, `PARITY-004`, `EVT-006` | 分别注入 event gap、hash mutation、未知必需事件和 projection version mismatch；TUI/Desktop 都先进入未同步并禁用 mutation，不把旧 success/idle 当成 current；从最后可信 ACK replay/rebuild 后，只有 state hash 与相同水位 oracle 一致才恢复写入，重放仍失败时保持明确 invalid/incompatible |
| `E2E-CLIENT-002` | `CHAT-017`, `TUI-008`, `TUI-011`, `MAC-010`, `OBS-004` | 默认关闭时杀客户端不保存草稿；明确开启恢复后，输入含中文、组合字符和 emoji 的未发送草稿并 resize、切页、杀客户端，重启只从独立加密 client-state store 恢复当前草稿，磁盘无明文，Ledger/search/diagnostics/model request/Provenance 均无正文；发送成功、明确丢弃和 Session 永久删除分别验证清除，控制租约转移不复制或自动发送草稿 |
| `E2E-HELPER-001` | `MAC-006`, `MAC-011`, `PARITY-001`, `STORE-005` | 已有兼容 owner 时 Desktop/TUI 都连接它且只有一个 SQLite writer；没有 owner 时 Desktop 仅在 OS 签名、runtime/schema hash 和 protocol version 全部匹配后启动 helper；签名/hash/版本错误、伪 stale PID 和 owner 不兼容均明确失败，不直接打开数据库、不删除活 owner lock、不启动第二 writer |
| `E2E-HELPER-002` | `MAC-005`, `MAC-011`, `REC-001`, `REC-003`, `VOICE-025` | 在 active Run、录音和播放期间断开 helper；客户端立即禁写并停止真实 capture/playback，缓存标为未同步；supervisor 按固定上限重启且每次有诊断，超过上限明确失败；重连先 handshake/replay/hash 校验，不自动 resume/continue Run、不恢复录音播放，也不把旧缓存或收到的音频冒充完成 |
| `E2E-CLIENT-003` | `MAC-008`, `MAC-012`, `SES-016`, `SES-021` | 两窗口和 TUI 并发 transfer/submit；transfer transaction 只产生一个新 generation，旧 generation 在 transfer 前已 commit 的命令保留，尚未 commit、迟到和重试命令均以稳定 lease error 拒绝且不产生领域事件；新 owner 才能写入，其他客户端仍可实时只读，active Run/Snapshot 不改变，旧草稿留在原客户端 |
| `E2E-CLIENT-004` | `TUI-010`, `A11Y-001`, `A11Y-002`, `A11Y-003`, `PARITY-004` | 对 running、waiting、failed、unsupported、published、stale 和 read-only fixture，在相同水位比较 TUI/Desktop 的对象状态、可用/禁用动作及原因、typed error、PendingInteraction、Artifact 和 Provenance refs；VoiceOver 树、键盘路径、TUI 纯文本/JSON 和无颜色终端都能取得相同语义，颜色、动画和指针不承载唯一信息或操作 |
| `E2E-SBX-001` | `SBX-001`, `SBX-002`, `SBX-005`, `SBX-010`, `SBX-016` | 同一 Run 的两次命令按顺序共享 workdir；并行调用创建 child lease 且不能合并可变目录，只能采用已导入的 hash refs；Run 终止后 lease 销毁，continuation 使用新 lease 且只能采用已封存输入 |
| `E2E-SBX-002` | `SBX-002`, `SBX-011`, `SBX-013`, `INV-008` | strong Sandbox 不可用、profile 无法落实或审计中断时明确失败；Runtime、TUI 和 Desktop 都不能创建或回退到 host execution |
| `E2E-SBX-003` | `SBX-004`, `SBX-005`, `SBX-009`, `SBX-014`, `SBX-015`, `ART-002` | guest 只能读取不可变 `/in` 并在独立 `/out/<call>` 产生候选；importer 拒绝越界路径、链接、特殊文件、未声明/超限/导入中变化的文件，成功导入固定 payload ref/byte length/hash；之后修改 staged path 不改变 candidate；内置写回检查 base hash、授权和 provenance，冲突时不覆盖用户内容 |
| `E2E-SBX-004` | `SBX-006`, `HITL-002`, `STORE-003`, `OBS-004` | 未授权网络被拒绝，授权只开放列出的目标；credential 仅由 broker 注入单次请求，guest 文件/环境/命令行、Ledger、日志和诊断包均不存在秘密值 |

## 8. Phase 3 Provenance、Artifact 与可选分析投影场景

Phase 3 激活完整 Provenance、Artifact revision、export 和 lineage query contract 时，下列场景成为 required。`E2E-LINEAGE-004` 只有在依赖清单和 Runtime 配置正式启用 DuckDB 后才进入门禁；未启用时不得创建假实现或永远通过的 placeholder。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-LINEAGE-001` | `PROV-034` | 对同一 `as_of_commit_position` 查询 ancestors、descendants、paths 和 selection-level explain；重复查询与 Ledger replay 后的节点、边、顺序、state hash 完全一致 |
| `E2E-LINEAGE-002` | `PROV-011`, `PROV-032`, `PROV-034` | 混合中文、组合字符和多 code-point emoji 的 exact text 使用半开 range；UTF-8/UTF-16/TUI 转换结果一致，规范化副本 hash 不匹配；多 parent mapping 精确，`Whole` 不被伪装成更细范围 |
| `E2E-LINEAGE-003` | `PROV-035` | 查询超过 depth/row/byte budget 时返回 `complete: false` 和 continuation；无权 Source 返回 opaque node 并保持链连续，且不泄露 locator/title/selector/body |
| `E2E-LINEAGE-004` | `STORE-006`, `STORE-007`, `INV-016` | 在任意 projector commit 前后杀进程；DuckDB 从 watermark 幂等追平或全量重建，与 SQLite 在相同水位的结果/顺序/hash/redaction 一致，失败或 lag 不影响 Ledger 和 publication |
| `E2E-SOURCE-001` | `PROV-004`, `PROV-005`, `PROV-019` | 捕获本地文件和网页后修改原内容；旧 Message/Evidence/Artifact 仍打开旧 revision，新采用创建新 revision，路径或 URL 不会把旧引用重定向到当前内容 |
| `E2E-SOURCE-002` | `PROV-003`, `PROV-004`, `PROV-019`, `PROV-036`, `CHAT-015`, `OBS-005` | UserInput、本地文件、Tool result 和网页/API adapter 都只能返回原始 bytes/metadata，尝试直接提交 canonical Source 被拒绝；分别在读取中变更内容、复制、hash、加密封存、权限校验和原子提交处失败或杀进程，不能出现 Source revision 或可寻址半成品。成功重试只产生一个 immutable revision，并精确固定 bytes hash、Unicode code-point 长度、capture time、访问策略和 adapter Trace |
| `E2E-PUB-001` | `PROV-016`, `PROV-017`, `PROV-018`, `PROV-027`, `PROV-028` | 同一 unsupported factual claim 在普通 Expert 下以持久醒目标记发布，在证据型 Expert 下拒绝；任一 Origin 缺口或非法 ref 在两种模式都拒绝，且事件批不存在部分 published 状态 |
| `E2E-ART-001` | `ART-002`, `ART-007`, `ART-008`, `ART-009`, `PROV-021`, `PROV-022` | staging/stream 无 Artifact ID；封存后 revision 不可变，intermediate 晋级和 published correction 都创建新 revision、重新校验并保留旧内容/状态/来源及 supersedes 链 |
| `E2E-EXPORT-001` | `ART-011`, `PROV-029`, `SES-029` | 导出包含 readable report、canonical manifest、digest 和逐文件 hash；修改、删除、重复路径或替换任一 entry 后验证失败；unsigned 显示 self-consistent/not-authenticated，包内测试公钥只能 valid-untrusted，加入调用方 trust store 后才是 valid-trusted |
| `E2E-EXPORT-002` | `PROV-019`, `PROV-029`, `SES-029`, `OBS-004` | 无权、已删除、未选择和已脱敏内容以明确 omission/tombstone 进入 manifest 且不泄露标题/地址/selector/正文；Source payload、raw audio、诊断和 credential 不会越过用户选择或权限进入包 |
| `E2E-EXPORT-003` | `PROV-029`, `PROV-037`, `SES-029`, `EVT-007`, `OBS-004` | 固定对象、exact revisions、Ledger 水位、权限、脱敏和 payload inclusion 得到不可变 plan hash；随后改变选择、权限、revision 或脱敏策略时旧 plan 失效并要求重新确认，客户端提交自制 report/manifest/digest 被拒绝。对目标写入、rename 和 completed event 前后故障注入不得留下可被识别为成功的半包；新进程中的公共独立 verifier 不信任生成端，能发现 report/manifest 范围不一致、entry/closure/digest/signature 任一篡改 |

## 9. 长期记忆与模型输入启用场景

Thread Context 和 Model Context 切片启用时，下列场景成为 required。当前已有可运行的 Runtime 纵向基础测试，并已覆盖每次 Model Call 在 dispatch 前绑定已提交 snapshot、重试复用、Tool 后续轮换新 snapshot、Ledger 防伪，以及已采用 Context 与基础输入共同形成完整 request hash；但 Expert 合同驱动的自动 recall 尚未接入 Agent Loop，也未覆盖客户端交互、撤权、持久索引、压缩/移存和永久删除，所以这些场景仍为 planned。局部测试不能充当完整场景证据，也不能把清单标为已验证。不得创建假摘要器或永远通过的占位测试。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-CTX-001` | `CTX-001`, `CTX-002`, `CTX-003`, `CTX-005`, `CTX-006`, `CTX-007` | 创建、修订和删除同一 key 均追加 revision；两个写入使用相同 expected revision 时只有一个成功，另一方得到包含当前 revision ref 的 conflict；分支首次改写指回继承 revision 且父子互不污染；Ledger replay 得到相同 snapshot hash |
| `E2E-CTX-002` | `CTX-004`, `CTX-009`, `CTX-011`, `CTX-013`, `CTX-015`, `OBS-004` | 未授权 namespace 和 secret 正文写入都在提交前拒绝，用户确认不能绕过；安全存储不透明引用可以按授权保存，但不会进入 Model Context、provider request、日志或诊断包，只能由获准 Tool 的 broker 在单次调用中解析；标为不交给模型的 entry 同样不可被摘要器读取 |
| `E2E-CTX-003` | `CTX-008`, `CTX-016`, `CTX-017`, `MCTX-013`, `SEARCH-006`, `SEARCH-007`, `SEARCH-008`, `PROV-024`, `PROV-038` | 从含中文、组合字符和 emoji 的已提交消息抽取记忆候选，候选准确指向原 revision/range 并记录抽取资源与 input hash；确认后只产生一个正式 Context revision，Search 在明确水位索引并可重建。后续 recall 返回前复核当前 revision/权限/model-use，Runtime 先保存 adopted/omitted 再固定 Model Context，最终输出可沿链回到原文且 Context 不冒充 Evidence。索引落后/失败时空结果标为不完整，Required recall 阻止 provider、Optional 留下省略原因；修改、删除、分支、撤权后旧候选不能被采用；后台反思只能提出新 revision 建议，不能原地改写 |
| `E2E-MCTX-001` | `MCTX-001`, `MCTX-002`, `MCTX-003`, `MCTX-004`, `MCTX-007`, `MCTX-010`, `MCTX-011`, `INV-005` | 固定 Run/Thread Context/input revisions、assembly policy、token estimator 和预算重复装配，在不同客户端及 Ledger replay 后得到相同 segment 顺序、处置、request hash 和 snapshot hash；Sandbox 临时文件、未采用 ctx 和未封存文件不会混入 snapshot 或成为 Artifact |
| `E2E-MCTX-002` | `MCTX-005`, `MCTX-006`, `MCTX-008`, `MCTX-009`, `PROV-025` | 大 Tool result 和旧消息按合同生成可见摘要并 offload exact payload；摘要逐项指回原 revision/range、生成调用和内容 hash，原 Ledger/Context/Artifact 未被覆盖，摘要本身不是 Evidence 或 Artifact；无权内容不被 compactor 读取 |
| `E2E-MCTX-003` | `MCTX-008`, `MCTX-010`, `MCTX-012`, `MODEL-004`, `REC-003` | Optional segment 超预算时以 revision/hash/token/reason 记录省略；RequiredExact 被裁剪、RequiredCompressible 摘要失败、offload 失败或 lineage 缺失时提交 typed assembly failure 且 provider 收到零次请求；在 assembly commit 前后注入崩溃不会留下部分可调用 snapshot，恢复只采用已提交的相同 snapshot hash |

## 10. Phase 4 实时语音场景

Phase 4 激活 Voice 前，下列场景全部成为 required。产品只有同时通过语音输入和阶段播报两条流程，才能标记 Voice 已交付。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-VOICE-001` | `VOICE-001`, `VOICE-002`, `VOICE-020`, `VOICE-025`, `RUN-019` | 用户显式开启 Voice，input/output/Voice Session/Run 状态分别迁移；停止播放、停止 Voice、停止 Run 互不伪造；权限撤回、device loss、adapter disconnect 和 Runtime shutdown 都立即停止 capture/playback，并形成唯一且原因准确的 Voice termination；无后台 capture 或 wake word |
| `E2E-VOICE-002` | `VOICE-003`, `VOICE-004`, `VOICE-026` | 固定 PCM fixture 通过不同 frame chunk 边界产生相同 segment hash/final transcript；Ledger 不含逐帧 payload，只含 descriptor、sequence range、format、duration、bytes、hash、retention 和终态；sequence gap、重复/超限帧、format/generation 漂移、buffer overrun 或 channel disconnect 均明确失败且不生成伪完整 transcript |
| `E2E-VOICE-003` | `VOICE-005`, `VOICE-006`, `VOICE-007`, `VOICE-008`, `VOICE-016`, `VOICE-018`, `VOICE-019`, `VOICE-021`, `PROV-014` | partial 只走 transient UI 且不会创建 Turn/Tool/Context；final 默认等待确认，auto-submit 只对 final 生效，重复 final/confirm/auto-submit 只创建一个 Message/Turn；HumanEdit 保留原 transcript/audio lineage；默认模式在提交 Message/Turn 的同一 transaction 销毁 raw segment key 并写 hash/deletion receipt，commit 后密文不可解密，保留模式只保存 Session 加密 payload |
| `E2E-VOICE-004` | `VOICE-009`, `VOICE-010`, `VOICE-020`, `VOICE-022`, `VOICE-027`, `PROV-026` | 已提交的重要步骤/等待/失败/取消/最终结果产生 eligible milestone；相邻事件按固定窗口合并且重复 event 不重复播报；Brief 是 validated intermediate Artifact，Origin/Evidence 缺口阻止 TTS；Desktop/adapter 尝试提交或播放未记录摘要被拒绝，Brief 不含私密思考、原始日志或未授权 Source |
| `E2E-VOICE-005` | `VOICE-011`, `VOICE-012`, `VOICE-013`, `VOICE-016`, `PROV-026` | TTS 请求使用 exact SpokenBriefText revision/hash；真实 provider alignment 验证 range/hash/时长，无 alignment 时只生成 WholeSegment，合同要求精细 alignment 时明确失败；收到音频不算已播放，完成/中断/失败 acknowledgement 保存实际 offset，已听范围可回到 Brief、milestone、Origin/Evidence 和 TTS call |
| `E2E-VOICE-006` | `VOICE-014`, `VOICE-015`, `VOICE-017`, `VOICE-023` | echo control 不满足时只能 half-duplex 或启动失败，扬声器回声 fixture 不触发用户输入；满足时用户说话先立即停播并记录 offset，再形成 final transcript；停止播放不改变 Run/Tool，清楚的“停止任务”走与按钮相同的 stop request，含糊表达不猜测取消或回滚 |
| `E2E-VOICE-007` | `VOICE-020`, `VOICE-025`, `REC-001`, `REC-003` | 在 STT final、Brief validation、TTS stream 和 playback acknowledgement 前后分别杀 helper；重启后每个 segment/transcript/Brief/playback 有唯一明确终态，不重发已提交 Turn、不把收到音频冒充已播放、不自动继续 capture，也不静默切换 STT/TTS provider |

## 11. Phase 5A ExpertTeam 场景

ExpertTeam 切片启用前，下列场景全部成为 required。只完成团队清单、多个角色提示词或并排进度界面，不算团队能力已经交付。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-TEAM-001` | `TEAM-004`, `TEAM-005`, `TEAM-006`, `TEAM-007`, `TEAM-015`, `TEAM-032` | 使用固定 snapshot 分别运行 sequential、parallel 和 coordinator fixture；拓扑、成员、required/optional、handoff graph 和 synthesizer 在启动前固定，重复执行及 Ledger replay 得到相同成员调度、事件关系和最终投影 hash；运行中新增成员或改拓扑被拒绝 |
| `E2E-TEAM-002` | `TEAM-015`, `TEAM-016`, `TEAM-017`, `TEAM-018`, `BOUND-004`, `BOUND-005` | 并行成员分别拥有 Run state、Event stream、Model Context、ToolCall、预算、错误和 Sandbox lease；一个成员不能读取或修改另一个成员的私有状态/工作目录，只能采用获准 handoff、Team Memory 或不可变 Source/Artifact ref |
| `E2E-TEAM-003` | `TEAM-008`, `TEAM-019`, `TEAM-020`, `TEAM-021`, `TEAM-022` | Handoff 按 offered、accepted、processing、acknowledged 推进，并覆盖拒绝、失败和取消；Team Memory 写入校验 Team Run scope、writer ACL、schema、previous revision 和 lineage，并发冲突不覆盖；重启和重复投递后 lifecycle、revision、顺序和 projection hash 不变 |
| `E2E-TEAM-004` | `TEAM-014`, `TEAM-033`, `RUN-007` | 并行成员、失败重试、重复 handoff 和 synthesis 同时消耗固定团队总预算；dispatch 前原子预留，结算后 usage 可核对，达到成员上限只停止该成员，达到团队上限停止新调度，任何路径都不能超出总上限 |
| `E2E-TEAM-005` | `TEAM-010`, `TEAM-011`, `TEAM-024`, `TEAM-025`, `TEAM-026` | required member 失败默认使 synthesis eligibility 为 false；optional member 失败不伪装为成功；只有 snapshot 预先固定不完整结果合同时才允许 incomplete synthesis，并持久显示缺失/失败成员、未完成任务和受影响结论，运行中放宽规则被拒绝 |
| `E2E-TEAM-006` | `TEAM-025`, `TEAM-035`, `RUN-020`, `REC-006` | 分别停止 optional member、required member 和整个 Team；Team 保持 stopping 直到受影响成员各有真实 termination，completed/failed/cancelled/aborted 不被批量改写；任一 unresolved outcome_unknown 保留 call ref 并阻止 synthesis、自动重试和依赖调度 |
| `E2E-TEAM-007` | `TEAM-012`, `TEAM-013`, `TEAM-023`, `TEAM-027`, `TEAM-028`, `TEAM-029`, `TEAM-030`, `PROV-023`, `BOUND-006`, `BOUND-007`, `BOUND-008`, `BOUND-009` | 普通成员只能封存 intermediate；指定 synthesizer 固定实际采用的成员 Artifact、Handoff、Team Memory 和缺失/失败成员，生成新的 deliverable；缺少任一 adopted lineage、Origin/Evidence coverage 或 required-member 说明时 publication 原子拒绝，成员产物不会原地变成 published |
| `E2E-TEAM-008` | `PKG-002`, `BIZ-003`, `BIZ-005`, `BOUND-001`, `BOUND-002`, `BOUND-003`, `BOUND-010` | 同一 Expert fixture 可独立运行并被公开/私有 Team package 引用；两类 Team 通过相同 resolver、Agent Loop、Team events、状态、权限、Provenance 和 publication conformance，私有包不能携带第二 Runtime 或改变公共结果语义 |

## 12. Phase 5B 能力包与商业授权场景

能力包和商业授权切片启用前，下列场景成为 required。在线商店尚未启用时，可以用本地测试 Registry 和签名 fixture 验证公共合同，但不能在产品中显示不可用的商店入口。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-PKG-001` | `PKG-004`, `PKG-011` | 对 canonical manifest、entry path/size/media type/hash 和完整 content digest 使用固定 fixture；相同 PackageId/version 的相同内容幂等，相同版本异内容、重复/越界/Unicode 或大小写冲突路径、链接、特殊文件、未声明/超限/校验中变化内容均在安装提交前拒绝且没有半安装记录 |
| `E2E-PKG-002` | `PKG-004`, `PKG-012`, `RUN-002` | 固定 roots、Registry snapshot 和解析规则重复解析得到相同 exact lock 与 graph hash；分别注入 missing、cycle、SemVer conflict、pre-release 未显式允许和同版本异 hash，返回包含依赖路径的 typed failure；一个 graph 每 PackageId 只有一个版本，Run 开始后 provider/Registry 调用次数保持 0 |
| `E2E-PKG-003` | `PKG-006`, `PKG-013` | trusted signed 可正常激活；valid-untrusted 必须先独立信任 publisher；unsigned local 只有开发模式逐次确认后可用并持续标记；invalid signature、错误 key/digest/算法在开发模式也拒绝，不能移除坏签名后降级；关闭开发模式阻止 unsigned package 新 Run |
| `E2E-PKG-004` | `PKG-007`, `PKG-014`, `REC-001`, `OBS-005` | TUF fixture 覆盖可信 root/delegation 正常更新及 rollback、freeze/expired metadata、mix-and-match、错误 threshold/hash/length 和未知 delegation 拒绝；在 download、校验、staging 与 Workspace commit 前后杀进程，只有完整 committed version 可解析，旧版本和 selection 不变，失败诊断不泄露私有 Registry credential |
| `E2E-PKG-005` | `PKG-008`, `PKG-014`, `EXP-013`, `RUN-002` | 自动更新只接受相同 identity 的兼容 patch，且 effective 权限、依赖边界、Tool effect、Sandbox/network/credential、output/Evidence/Provenance contract 均未扩大或降低；任一变化/不确定转为用户确认；更新成功只影响新 Run，失败、active、queued 和历史 Run 的 exact lock 均不改写 |
| `E2E-PKG-006` | `PKG-005`, `PKG-009`, `PKG-015`, `RUN-002` | 只有 publisher 或安装时获准管理该 namespace 的 Registry revocation 才被接受，其他 Registry 的同名撤销拒绝；接受后在线、离线、回拨系统时间和切换 Registry 都不能激活 exact package，旧 metadata replay 不能降低本机水位；active Run 保留原 snapshot 并继续到真实终态，之后的新 Run 被阻止，历史仍显示 exact ref、撤销原因和本机获知时间 |
| `E2E-PKG-007` | `PKG-010`, `BIZ-007` | 导出/导入 exact lock 时逐项验证 PackageId、version、manifest/content digest、publisher、source、trust、revocation、dependency 和 compatibility；缺少内容或授权明确列出，不能替换相近版本；离线包不含 credential、authorization proof 或无权分发的商业内容 |
| `E2E-BIZ-001` | `BIZ-003`, `BIZ-006`, `BIZ-008`, `RUN-002`, `OBS-004` | 测试 issuer 签发的 proof 只覆盖 exact package refs、opaque subject 和最多 30 天 offline_until；签名/issuer/hash/time 任一错误阻止对应商业能力新 Run；Run 中到期不改变 snapshot 并可正常结束，之后新 Run 被阻止；解析后立即丢弃完整 proof，Ledger/Run Snapshot/Trace/日志/诊断包只有最小校验结果和 digest，不含账号、支付、商店 token、private Registry credential、proof 签名或 bearer 内容 |

## 13. Phase 5C 搜索、设置、通知与诊断场景

搜索、设置、通知或诊断导出切片启用前，对应场景成为 required。测试必须同时检查 Runtime 返回合同与 TUI/Desktop 展示，不得只验证数据库中存在一行记录。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-SEARCH-001` | `SEARCH-001`, `SEARCH-002`, `SEARCH-003`, `SEARCH-004`, `SEARCH-005`, `SEARCH-007`, `REC-002` | 默认可搜索 Message/Artifact 正文、Source metadata 和公开能力 metadata，Source 正文不命中；按 Workspace 开启后仅获权正文命中，关闭、撤权和永久删除后进入 cleaning 并可验证词项清除；杀进程后从 Ledger 水位幂等重建，索引不含明文受保护词项、可逆 token dictionary 或能绕过 Session key 的 snippet |
| `E2E-SEARCH-002` | `SEARCH-005`, `SEARCH-006`, `SEARCH-007`, `TUI-005`, `MAC-002`, `PARITY-001` | 在投影落后、重建、清理、损坏和失败状态查询空结果；Runtime、TUI 与 Desktop 都显示目标/已索引水位、readiness、complete 和相同 state hash，不能显示为确定无结果；候选产生后撤销权限或替换 revision，返回前的原文/权限复核阻止标题、摘要和 snippet 泄露，同一权限下两端对象集合一致 |
| `E2E-SET-001` | `SET-001`, `SET-002`, `SET-003`, `SET-004`, `SET-005`, `SET-006`, `SET-007`, `RUN-002` | 固定 Runtime/Expert 必要条件、单次任务、Workspace、Profile 和 Expert 建议，重复解析得到相同最终值、来源、覆盖项、冲突和 settings hash；两个客户端用同一 expected revision 并发写设置时只有一个成功；blocking conflict 阻止启动，Run 激活后修改 Profile/Workspace 只影响新 Run，active 与历史 snapshot/hash 不变 |
| `E2E-NOTIFY-001` | `NOTIFY-001`, `NOTIFY-002`, `NOTIFY-003`, `NOTIFY-004`, `NOTIFY-005`, `OBS-004`, `REC-002` | committed 等待/失败/取消/最终完成事件各生成一个符合策略的持久 intent；重复 event delivery、Ledger replay、adapter 重启和 Runtime 重启仍保持同一 deduplication ID，支持幂等 ID 的测试 adapter 最终只显示一条通知；accepted/failed/unknown checkpoint 均可恢复，未知结果不冒充成功；投递失败或未知形成关联诊断但 Run/Team/Artifact projection hash 不变，默认锁屏内容不含用户正文、Source 标题、Tool 参数、私有能力名或 secret |
| `E2E-DIAG-001` | `DIAG-004`, `DIAG-006`, `DIAG-007`, `DIAG-008`, `OBS-007`, `OBS-008` | 从 ToolCall 预览时固定对象、时间、required/optional 类别、数量、大小、Ledger/诊断水位、权限和脱敏规则；按 plan hash 执行的 manifest 与预览一致且不包含预览后新增记录；分别改变选择、权限、正文 revision 和脱敏 policy 都使旧 plan 失效并要求重新预览，required 类别缺失、脱敏失败或范围扩张不生成 bundle |
| `E2E-DIAG-002` | `DIAG-005`, `DIAG-009`, `OBS-004`, `OBS-007`, `OBS-008`, `PARITY-001` | TUI/Desktop 对同一主体显示相同诊断树和 tombstone；retention 清除受保护 payload 后仍保留 ID、时间、错误码、hash、关系和删除记录，搜索/cache/导出不能恢复正文；生成本地 bundle 不触发网络调用，远程发送必须显式绑定 exact bundle digest、目标和一次用途，拒绝、digest 变化或复用 consent 时不发送；搜索/诊断 projection failure 不改变 Run 终态 |
| `E2E-DELETE-001` | `SES-002`, `SES-030`, `CTX-014`, `ART-012`, `SEARCH-005`, `KEY-003`, `REC-002`, `REC-007`, `OBS-004` | 建立包含 Message/Context/Source/Artifact/candidate/search/projection/checkpoint/cache、迁移备份引用和已启用客户端草稿的 Session，并保留一个跨 Session 引用与一个用户导出文件。删除先固定完整 plan hash；在 key、payload、Search、Artifact、projection、草稿清理及各 receipt 前后逐点杀进程，重启只能继续同一计划且任何缺失/失败都显示“正文已不可读取，清理未完成”，不能提交 completed。全部 owner receipt 齐全后 Ledger 只保留 opaque ID、plan/receipt hash、actor/time/result 和必要 tombstone，找不到 title/locator/selector/body/key；跨 Session 只显示来源已删除，用户导出仍存在且确认界面已明确说明外部副本不受影响 |

## 14. 可执行扩展启用场景

第三方或商业可执行 Tool 启用时，下列场景成为 required。声明式 Expert/Skill 包不需要因此预建执行宿主。

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-EXT-001` | `SKILL-002`, `TOOL-009`, `SBX-002`, `SBX-011` | Skill 包含脚本、安装命令和 hook 时只作为不可执行资源处理；动态库 Tool 包在解析阶段拒绝；测试 WIT/WASI 与独立进程 Tool 都由 Sandbox worker 启动，只获得声明并获准的 handles，Sandbox 不可用时没有 Runtime 内或 host fallback |
| `E2E-EXT-002` | `TOOL-002`, `TOOL-007`, `TOOL-009`, `OBS-005` | 扩展崩溃、超时、协议/schema 错误、返回未知 Source/Artifact ref 或尝试访问未授权 handle 均得到 typed failure；Runtime reducer/SQLite/credential 不可访问，不产生成功 Observation/Artifact，也不切换到缓存或高权限实现；诊断包含 extension/call/attempt ID 且无正文或 secret |

## 15. 维护规则

- 产品需求变更必须同时更新功能清单、场景定义和架构影响；
- 修复线上或 E2E 缺陷时先添加可复现失败场景，再修复根因；
- golden 变化必须由语义变更解释并审查，测试不得自动接受新 golden；
- 场景删除必须证明需求已删除或被等价场景取代，并保留历史映射；
- 自动化无法稳定观察的行为视为产品可观测性缺陷，先补事件、Trace 或诊断接口；
- secrets、完整用户 Source body 和私有 eval 数据不得进入测试报告或 CI Artifact。
