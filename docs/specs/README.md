# Arcwise 功能规格索引

状态：架构层、组件分工与交付门禁已确认（`CO1-CO48`、`QA1-QA6` 已确认），全局一致性与 E2E 覆盖审查完成
日期：2026-08-11
产品能力总目录：[product-capabilities.md](../product-capabilities.md)
功能验收清单：[feature-checklist.md](../feature-checklist.md)
架构单一事实源：[architecture.md](../architecture.md)

## 1. 规格目的

Arcwise 是一个 provenance-first 专家工作框架。Provenance、Expert、Artifact、可靠恢复、原生 Desktop 和 Voice 共同构成产品能力，不互相排斥，也不通过选择一个“唯一主价值”删除其他能力。

实施仍按一条条完整可用的工作流程排序。排序只表示何时启用和验证能力，不改变目标产品范围。任何能力在必须通过的自动化场景完成前都保持“待实现”，不得以文档、演示界面或占位模块声称已经完成。

## 2. 文档层级

1. `product-capabilities.md` 定义完整产品范围和跨能力不变量。
2. 本目录中的功能规格定义用户能看到和操作什么、失败时如何表现、怎样才算完成，以及仍待确认的产品问题。
3. `feature-checklist.md` 提供稳定需求 ID 和实现状态。
4. `architecture.md` 定义领域语义、技术边界、协议和持久化规则。
5. `modules.md` 定义组件所有权、依赖方向和禁止职责。
6. `e2e-testing.md` 定义必须通过的完整流程测试、测试证据和交付门槛。

功能层逐项确认完成前，不从待决问题推导架构或组件分工。功能决定被接受后，必须同步检查总目录、功能清单和完整流程测试的对应关系。

## 3. 当前规格

| 能力 | 功能规格 | 当前状态 | 对应清单 |
| --- | --- | --- | --- |
| Provenance | [provenance.md](provenance.md) | 架构已确认（`AR19-AR24`） | `PROV-*` |
| Expert | [experts.md](experts.md) | 架构已确认（`AR43-AR48`） | `EXP-*`, `MODEL-*`, `SKILL-*` |
| Artifact | [artifacts.md](artifacts.md) | 架构已确认（`AR19-AR24`） | `ART-*` |
| 可靠恢复 | [reliability.md](reliability.md) | 架构已确认（`AR13-AR18`） | `SES-*`, `RUN-015..020`, `OBS-*` |
| macOS Desktop | [macos-desktop.md](macos-desktop.md) | 架构已确认（`AR61-AR66`） | `MAC-*`, `WS-*`, `CHAT-*` |
| Voice | [voice.md](voice.md) | 架构已确认（`AR37-AR42`） | `VOICE-*` |
| ExpertTeam | [expert-teams.md](expert-teams.md) | 架构已确认（`AR43-AR48`） | `TEAM-*` |
| 工作区、会话与输入 | [workspaces-sessions.md](workspaces-sessions.md) | 架构已确认（`AR7-AR12`） | `WS-*`, `SES-*`, `CHAT-*` |
| 任务执行 | [agent-execution.md](agent-execution.md) | 架构已确认（`AR1-AR6`） | `RUN-*`, `MODEL-*` |
| 工具、技能、权限与隔离运行 | [tools-skills-sandbox.md](tools-skills-sandbox.md) | 架构已确认（`AR31-AR36`） | `TOOL-*`, `SKILL-*`, `HITL-*`, `SBX-*` |
| 长期记忆与模型输入 | [context.md](context.md) | 架构已确认；Runtime 基础链已实现，产品未启用 | `CTX-*`, `MCTX-*` |
| TUI | [tui.md](tui.md) | 架构已确认（`AR61-AR66`） | `TUI-*`, `A11Y-*`, `PARITY-*` |
| 能力安装与商业服务 | [capability-packages.md](capability-packages.md) | 架构已确认（`AR49-AR54`） | `PKG-*`, `BIZ-*` |
| 搜索、通知、设置与诊断 | [product-operations.md](product-operations.md) | 架构已确认（`AR55-AR60`） | `SEARCH-*`, `NOTIFY-*`, `SET-*`, `OBS-*`, `DIAG-*` |

功能层的全部规格都达到“功能已确认”后，才进入架构层讨论。

## 4. 状态规则

- `功能待确认`：产品问题仍在逐项确认，不能作为实现基线。
- `功能已确认`：用户行为、失败表现、范围和验收已经确认，可以进入架构层讨论。
- `架构已确认`：对应架构决定已写入 `architecture.md` 并完成一致性检查。
- `组件分工已确认`：组件归属已写入 `modules.md`，可以拆分实现任务。
- `已验证`：必须通过的自动化场景已经运行成功，并保存了程序可读取的测试证据。

状态必须逐层推进，不能因为下游已有草案而跳过上游确认。
