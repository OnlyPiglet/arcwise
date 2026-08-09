# Arcwise

<img src="assets/brand/arcwise-icon-v3.svg" alt="Arcwise icon" width="144">

Arcwise 是一个 provenance-first 专家工作框架。名称中的 **Arc** 代表连接结论、过程与证据的来源弧线，**wise** 代表由可版本化能力组合出的专家判断。它通过 Expert 组合 LLM、Tool、Skill、策略和输出契约，并把输入、模型调用、工具观察、推导过程与最终输出连接成可查询的来源图谱。每条对话 Thread 还拥有版本化、可分支且可审计的持久 `ctx`，用于保存该 Thread 范围内跨 Turn 和 Run 的结构化状态。

Tool 和代码执行通过公共 Sandbox contract 隔离。沙箱输出先封存为不可变中间 Artifact，再由 Runtime 按输出契约合成、校验并发布最终 deliverable；产物使用 `role`、`status`、`audience` 三个独立字段，避免用含义模糊的 `isFinal`。

Arcwise 的公共执行底座使用 Rust 2024 从头实现，包括 Agent Loop、Canonical Event Ledger、Model Context、TUI、Runtime helper、Tool/LLM 协议、Session/Thread Context、Sandbox supervisor、Artifact 与 Provenance。`pi` 与 AgentScope 仅作为设计对照，不是运行时依赖、兼容目标或架构蓝图。macOS 商业客户端继续使用 SwiftUI；Apple Containerization 通过不含领域逻辑的窄 Swift 平台桥接入 Rust Sandbox supervisor。

Runtime 明确分离事件历史、每次模型调用的 Model Context、Thread 持久 `ctx`、Sandbox Workspace 与不可变 Artifact Store。流式消息、暂停授权、外部执行和团队协作都先写入可重放事件账本，再投影给 TUI 或 Desktop；上下文压缩不能切断原始来源链。

每份可寻址数据还进入 Canonical Data Lineage Graph：不可变 node 通过带类型的 derivation edge 和范围映射连接到实际采用的上游数据，并可递归查询到合法源头。SQLite 保存权威 Ledger 和默认查询投影；DuckDB 只在真实 benchmark 证明必要后作为可删除、可重建的跨 Run 分析投影，不能参与业务双写或发布校验。

Agent 支持可显式开启的实时语音会话：麦克风输入进行 streaming STT，final transcript 进入正常 Thread；每完成一个已确认的执行阶段，Agent 额外生成一段“已完成内容、关键结果、下一步”短总结，经来源校验后交给 TTS 播放。语音文字、milestone、TTS call 和音频时间范围保持关联，用户打断会立即停播，但不会伪造正在执行的 Tool 已取消。

**Expert work, evidence attached. / 专业结论，证据随附。**

项目采用开放核心、双产品面的架构：

- **Arcwise OSS**：公开 Agent Runtime、Expert/ExpertTeam/Voice/STT/TTS 扩展协议、Provenance、Session、SDK 和唯一开源最终用户客户端 TUI，并提供开源专家与团队模板。
- **Arcwise Desktop**：闭源商业产品；当前开发 macOS 26+ / Apple Silicon 原生 SwiftUI 客户端，未来提供 Windows 原生客户端。
- **Arcwise Commercial Capabilities**：独立闭源能力仓库与 Registry，提供部分专有 Expert、ExpertTeam、Skill、Tool 和评测集。

两种产品面及所有公开/闭源专家团队使用同一套公开 Runtime Contract、Team orchestration protocol 和 Provenance 不变量。商业桌面端与闭源团队都不得维护私有分叉的 Agent Loop、Tool/Skill/LLM 协议或来源逻辑。

## 当前重点

当前阶段优先完成最小公共 Runtime 纵向闭环，而不是同时铺开所有产品能力：

- TUI 文本输入和单 Agent Run；
- 一个 LLM provider、类型化 Tool call 和显式失败；
- append-only Event Ledger 与崩溃后确定性重建；
- 每段文本输出具备 origin coverage，校验后才能成为 published deliverable；
- 首版只建立 4 个 crate，Voice、Team、Desktop helper 和 Sandbox 按后续纵向切片引入。

macOS 26+ SwiftUI Desktop 仍是当前商业产品方向，但建立在已验证的公共 Runtime 协议之上；不会先于 Runtime 闭环复制或模拟执行语义。

## 文档

- 架构单一事实源：[docs/architecture.md](docs/architecture.md)
- 完整产品能力目录：[docs/product-capabilities.md](docs/product-capabilities.md)
- 分能力功能规格：[docs/specs/README.md](docs/specs/README.md)
- 产品功能实施清单：[docs/feature-checklist.md](docs/feature-checklist.md)
- 会话投递与摘要同步：[docs/session-delivery-reliability.md](docs/session-delivery-reliability.md)
- 端到端自动化测试策略：[docs/e2e-testing.md](docs/e2e-testing.md)
- 全部模块详细定义：[docs/modules.md](docs/modules.md)
- 工程约束：[AGENTS.md](AGENTS.md)
- Runtime Agent 基础契约：[policies/base-agent-policy.md](policies/base-agent-policy.md)
- 品牌与图标：[assets/brand/README.md](assets/brand/README.md)

当前 `LICENSE` 仍为 Unlicense。正式对外发布前必须单独完成开源许可证、商标和贡献策略决策；本次架构调整不自动变更许可证。
