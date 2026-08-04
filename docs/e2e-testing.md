# Arcwise 端到端自动化测试策略

状态：Normative v1.0  
日期：2026-07-28  
架构定义：[architecture.md](architecture.md)  
功能范围：[feature-checklist.md](feature-checklist.md)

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

覆盖账本必须能双向查询：功能 ID 能找到全部 required 场景，场景能找到其验证的功能 ID。CI 校验所有已激活功能都存在 required 场景，所有 `[x]` 功能的 required 场景都已通过；孤立、重复或引用未知功能 ID 的场景是硬错误。

组合覆盖采用显式风险模型，避免不可维护的全笛卡尔积：

- 每个独立状态迁移和 typed failure 必须至少单独覆盖；
- 跨边界组合使用 pairwise coverage；安全、权限、持久化、外部副作用和 provenance 不变量使用指定的高风险多维组合；
- 每个生产协议版本至少与其声明支持的最旧和最新客户端/Runtime 组合验证；
- 真实 provider 的非确定性质量不作为 PR 门禁，契约行为使用 deterministic fake；真实服务 smoke/eval 在隔离 CI 中运行且失败必须显式可见。

Rust 单元测试、property test、schema test、conformance test 和 UI component test 仍然必需。E2E 不替代较低层测试；低层测试负责穷举状态空间，E2E 负责证明真实产品边界可以贯通。

## 3. Harness 架构

公共仓库在首个实现切片中建立一个 Rust 驱动的黑盒 harness。它只通过与真实客户端相同的 public command/runtime contract 驱动系统，不直接写数据库、调用 reducer 私有 API 或篡改投影来制造前置状态。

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
- helper 使用真实子进程和版本化 wire protocol；
- macOS Desktop 使用 XCUITest/Swift Testing 驱动真实 App 与签名测试 helper，并额外覆盖权限、窗口、菜单、VoiceOver 标识和平台生命周期；
- Voice 使用固定 PCM/transcript/alignment fixture；少量设备级测试验证 AVFoundation 路径，不能用假波形替代真实 sample 断言；
- Sandbox 同时运行 hermetic mock conformance 与 Apple Silicon 上的真实 strong-vm suite。

## 4. CI 与发布门禁

| Tier | 触发 | 范围 | 门禁 |
| --- | --- | --- | --- |
| PR | 每次变更 | 受影响 required 场景、核心 happy/failure/recovery smoke | 必须通过 |
| Merge | 主分支提交 | 全部 hermetic required E2E、schema/conformance、覆盖账本校验 | 必须通过 |
| Nightly | 定时 | 平台矩阵、长时、故障注入、race/load、真实 sandbox/provider smoke | 失败告警且不得静默忽略 |
| Release | 候选发布 | 全部 required 场景、兼容矩阵、签名 bundle、迁移与升级/回滚 | 必须通过 |

Flaky test 是产品或 harness 缺陷。重试不得把失败变成成功；CI 可以重复执行以采集诊断，但最终结果仍为失败并记录每次 attempt。隔离测试必须有关联问题、owner、原因和到期时间；安全、权限、ledger、termination、provenance、publication 与数据迁移场景不得隔离后发布。

代码覆盖率、状态/错误枚举覆盖率和场景覆盖率分别报告。代码覆盖率用于发现遗漏，不充当功能完成证明；禁止为了数字执行不可观察代码而缺少领域断言。

## 5. Phase 0 Required 场景

首个纵向切片至少实现以下场景，全部通过后才能进入 Phase 1：

| 场景 | 功能 ID | 行为与关键断言 |
| --- | --- | --- |
| `E2E-RUN-001` | `RUN-001`, `RUN-003`, `RUN-010`, `RUN-015`, `ART-013` | TUI 提交文本，fake model 无 Tool 完成；恰好一个 termination，published deliverable origin coverage 完整 |
| `E2E-RUN-002` | `RUN-004`, `TOOL-002`, `TOOL-006`, `RUN-006` | model 提议一个合法 ToolCall；参数、result、observation、第二次 model call 和 deliverable 可追踪 |
| `E2E-RUN-003` | `RUN-005`, `RUN-017`, `RUN-019` | 用户在 model wait 时取消；Run 为 user-requested termination，不发布伪完成结果 |
| `E2E-RUN-004` | `RUN-005`, `RUN-017`, `RUN-020`, `TOOL-005` | 用户在 Tool 执行时取消；记录 side-effect 状态，Thread 保持可用 |
| `E2E-FAIL-001` | `TOOL-002`, `TOOL-005`, `TOOL-007` | Tool 参数 schema 无效；Tool 不执行，typed failure 可见 |
| `E2E-FAIL-002` | `TOOL-005`, `TOOL-007`, `RUN-016` | Tool 返回失败；失败不能成为 plausible success observation |
| `E2E-FAIL-003` | `MODEL-005`, `MODEL-007`, `RUN-018` | provider 失败；保留 attempt/request reference 和最后有效 checkpoint |
| `E2E-FAIL-004` | `SES-017`, `CHAT-015` | event storage commit 失败；客户端不得确认未提交 command |
| `E2E-PROV-001` | `PROV-004`, `PROV-006`, `ART-013` | 输出引用未知 origin；publication 被拒绝并给出 typed provenance error |
| `E2E-PROV-002` | `PROV-005`, `PROV-006`, `ART-013` | 输出存在 origin coverage 缺口；不得发布部分覆盖 deliverable |
| `E2E-REC-001` | `SES-015`, `SES-017`, `SES-020`, `SES-021` | commit 后、客户端确认前杀进程；重启 replay 不重复领域效果 |
| `E2E-REC-002` | `SES-015`, `SES-025`, `RUN-015`, `RUN-020` | model/Tool 边界杀进程；从 ledger 得到确定状态和 typed termination/recovery action |
| `E2E-REPLAY-001` | `SES-018`, `SES-020`, `SES-021` | 同一 ledger 重放多次产生相同 Run、Message 和 Artifact projection hash |
| `E2E-CMD-001` | `SES-016`, `SES-021` | 重复 command ID/payload 返回同一 committed result；同 ID 不同 payload 硬失败 |
| `E2E-OBS-001` | `INV-010`, `INV-011` | 每个失败诊断包含 scenario、thread、run、turn 和相关 call/resource ID，且不泄露 secret/body |
| `E2E-OBS-002` | `OBS-005`, `OBS-006`, `TOOL-005`, `MODEL-007` | Tool 与 Model 的每次 attempt 均有 `started -> terminal` 诊断；失败树可由 call ID 查询，包含 stage、stable error code、cause、Ledger/Trace refs 和安全摘要 |
| `E2E-OBS-003` | `OBS-007`, `OBS-008`, `DIAG-005` | helper/protocol 边界保留 DiagnosticContext；导出器、schema 或 redaction 失败形成可查询 health/typed failure，不静默丢失；被清除 payload 显示 retention tombstone 而非伪造内容 |

新增 Phase 0 行为或 typed failure 时，必须在同一变更中更新此表和覆盖账本。后续 Phase 在激活前必须先补齐对应 required 场景矩阵，不能等实现结束后补测试。

## 6. 维护规则

- 产品需求变更必须同时更新功能清单、场景定义和架构影响；
- 修复线上或 E2E 缺陷时先添加可复现失败场景，再修复根因；
- golden 变化必须由语义变更解释并审查，测试不得自动接受新 golden；
- 场景删除必须证明需求已删除或被等价场景取代，并保留历史映射；
- 自动化无法稳定观察的行为视为产品可观测性缺陷，先补事件、Trace 或诊断接口；
- secrets、完整用户 Source body 和私有 eval 数据不得进入测试报告或 CI Artifact。
