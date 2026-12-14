# 规则维护与定位

所有生产路径都调用 Rust 内核。规则数据经校验后只读，单局状态归 `Engine` 所有。策略层选择命令，结算层决定命令会发生什么。[兼容与迁移](compatibility.md)列出了调用者需要改的地方。

## 先看第一个分歧

| 现象 | 从这里开始 | 对应回归 |
| --- | --- | --- |
| 回合结束事件被下一回合的保护挡住 | [回合驱动](../src/engine/turns.rs)与[结束阶段](../src/engine/turns/ending.rs) | [悬丝傀儡](../tests/turn_ended_super_evolve_destroy.rs)、[回合边界](../tests/turn_boundary.rs) |
| 对手选完目标后重复触发或跳过抽牌 | [挂起动作](../src/engine/continuation.rs)、[事件队列](../src/engine/events.rs)与[开始阶段](../src/engine/turns/opening.rs) | [暂停与恢复](../tests/turn_resume.rs)、[攻击中断](../tests/attack_continuations.rs) |
| 选过的目标失效，变身后旧效果仍能继续 | [效果调度](../src/engine/effects.rs)、[目标绑定](../src/state/bindings.rs)与[监听者](../src/engine/listeners.rs) | [目标绑定](../tests/target_bindings.rs)、[对象身份](../tests/replay_integrity.rs) |
| 死亡或谢幕曲少执行一次，位置不对 | [死亡处理](../src/engine/death.rs)与[结算窗口](../src/engine/death/window.rs) | [死亡一致性](../tests/death_consistency.rs)、[位置](../tests/death_positions.rs) |
| 原始费用、实付费用或出牌类型不符 | [出牌形态](../src/forms.rs)、[可出牌条件](../src/engine/offers.rs)与[出牌记录](../src/state/plays.rs) | [形态和费用](../tests/form_contract.rs) |
| 能点却不能执行，特殊模式槽位错误 | [规则枚举](../src/engine/decisions.rs)、[编号和缓存](../src/env/decision.rs)与[动作特征](../src/obs_v4/actions.rs) | [动作契约](../tests/action_contract.rs)、[缓存](../tests/decision_cache.rs) |
| 对手手牌变化影响了公开推理 | [公开投影](../src/projection.rs)、[公开局面还原](../src/search/live.rs)与[未知信息采样](../src/search/determinize.rs) | [双视角还原](../tests/public_roundtrip.rs)、[隐藏世界](../tests/public_worlds.rs) |
| 搜索少了一条路线，回调遗漏输出 | [搜索](../src/search/plan.rs)、[推演](../src/search/rollout.rs)与[网络适配](../src/search/serve.rs) | [策略接口](../tests/rollout_policy.rs)、[分值校验](../tests/teacher_contract.rs) |
| 重印牌超限，换牌候选不合法 | [卡池](../src/deck/pool.rs)与[按名称计数](../src/deck.rs) | [整套校验与逐槽替换](../tests/deck_pool.rs) |
| 数据拼写或规则摘要错误 | [加载器](../src/bundle/load.rs)、[结构校验](../src/bundle/validate.rs)和[类型](../src/types.rs) | [嵌套操作与装载](../tests/bundle_contract.rs) |

## 一条命令的生命周期

1. [commands](../src/engine/commands.rs) 先验证玩家、阶段和动作。出牌、进化、攻击、融合与选择在扣资源或消费请求前验证各自参数。外部直接命令和环境动作都走这条路径。
2. [frames](../src/engine/frames.rs) 管理效果栈。[effects](../src/engine/effects.rs) 维护当前指令。目标、条件或组处理器返回 `Boundary`，调度器决定是否消耗指令、何时处理事件和死亡。遇到选择时保留原指令。不同效果通过 [operations](../src/engine/operations/mod.rs) 的穷尽匹配进入命名模块。
3. [events](../src/engine/events.rs) 的阶段依次涉及来源、防守方、监听者、纹章和完成。无关阶段可跳过。中断时保存当前事件、下一阶段和剩余队列。恢复和首次处理使用相同驱动。快照沿用旧版的「上一步已完成」标签，运行时保存的是下一步。
4. [resolution](../src/engine/resolution.rs) 持有待处理任务。请求指向具体来源和效果帧。回合、攻击与进化的后续动作由 `Continuation` 表示。重复选择时，已完成的阶段不会重新结算。
5. 命令完成时统一结算。外部只会看到等待选择、可进行下一次决策或已终局的状态。请通过 [MatchStatus](../src/state/status.rs) 和 [TurnOrder](../src/state/order.rs) 的只读方法判断所处阶段。测试可对每一步调用 `Engine::validate_boundary()`。

### 回合交接

[run_turn](../src/engine/turns.rs) 每次推进前先判断终局，再判断是否需要选择。结束和开始窗口带有归属玩家。暂停要保存后继阶段及其数据，禁止从头重跑。下列顺序由 Rust 枚举驱动，文档不参与调度。

```text
End     Begin → Refund → Freeze → Records → LastWords → Invoke
        → TurnEnded → Expire → Switch
        finish_end_turn_switch
Start   Begin → Refresh → Countdowns → Tick → EmblemWords → Prepare
        → Scan → LastWords → Board → Invoked → Draw
```

`Records` 等阶段可以多次推进。场上监听在 `Freeze` 确定，随后依次处理。手牌监听仍在旧回合收到 `TurnEnded`，结算后再处理到期效果。只有 `finish_end_turn_switch` 能在正常对局中交接。它在发布构建也检查归属、终局、选择和未完成任务。这样，悬丝傀儡的自毁发生在对手回合的结算环境内。若到期过程引发选择并导致败北，驱动直接停止。

排查时同时看 `current_player()`、`decision_player()` 和 `suspended_phase()`。一个人负责选择，并不意味着他的回合已经开始。仅凭终局快照也看不出某次刷新是否重复。

### 费用与出牌身份

| 形态 | 结算类型 | 出牌记录的基础费用 | 支付 PP |
| --- | --- | --- | --- |
| 普通 | 印刷类型 | 印刷费用 | 当前手牌费用 |
| 爆能强化 | 印刷类型 | 印刷费用 | 强化费用 |
| 激奏 | 法术 | 激奏费用 | 激奏费用 |
| 结晶 | 护符 | 结晶费用 | 结晶费用 |

检索明确指向印刷卡时读取卡定义。查询已经打出的牌时使用 `PlayedForm` 和对应历史。检查可支付性时复用 `PlayOptions`。新增形态同步覆盖扣费、事件、历史、公开观察和可选目标，特别测试正好足够、少 1 PP 和减费后原始费用不变。

## 做一个最小复现

在项目目录用 PowerShell 7 执行。四个位置参数为起始种子、局数、卡池、检查间隔。下例先检查 49 组职业配对，再复查单个种子。工具只从合法掩码和独立随机流选择动作。

```powershell
cargo build --offline --locked --profile dev-search --example check_matches --example diff_trace --example compare_traces
$bin = "target/dev-search/examples"
& "$bin/check_matches.exe" data/bundle.json 304072 49 full 1
& "$bin/diff_trace.exe" data/bundle.json 304074 1 full 1 > target/trial.csv
```

- `check_matches` 的间隔为 0 时只检查每步状态。非零时按间隔对每个合法动作比较 `fork_step` 和克隆后 `step`，同时检查父局仍未改变。
- `diff_trace` 的间隔控制额外结构指纹。0 关闭指纹，正数还会在选择与终局取指纹。每行记录执行动作前的状态、上一步产生的事件和接下来将执行的动作。比较同一工具链、同一格式、同一种子和相同间隔的两份文件。
- `full` 使用本包可收集牌。`rotation` 使用[测试卡池](../examples/support/pool.rs)中明确列出的系列，换包后应核实。覆盖张数仅说明牌被使用过。
- `validate_boundary()` 是可选的只读检查。[BoundaryError](../src/engine/diagnostics.rs) 给出首个违反的约束、回合、玩家、挂起阶段、请求、栈顶帧、游标和队列情况。

有对应参考文件时，用以下命令输出首个差异。示例选择第 46 步，复查时替换为实际种子和步号。私有指纹仅供离线定位，不能作为公开搜索输入。

```powershell
& "$bin/compare_traces.exe" target/reference.csv target/trial.csv
$env:SWB_TRACE_STEP = "46"
try {
    & "$bin/diff_trace.exe" data/bundle.json 304074 1 full 1 1> target/repro.csv 2> target/detail.json
} finally {
    Remove-Item Env:SWB_TRACE_STEP
}
```

先比较合法动作、决策方、事件和 RNG 的首个差异，再查上一动作具体执行了什么。两个版本一致只说明没有观察到回归。判定规则对错需要独立依据，如可还原的实际对局、卡面文本或单独构造的反例。缺少手牌、目标和融合信息时保留不确定性。

## 增加规则的顺序

1. 用失败的最小用例定下期望行为。写清楚起始玩家、不可见信息来源、输入动作和断言。对时序规则至少测试直接完成、暂停后继续和中途终局。
2. 优先复用已有操作。新增操作时更新 [EffectKind](../src/types/operations.rs) 对应声明和类型，给操作所属模块添加处理函数，并在 [mod.rs](../src/engine/operations/mod.rs) 显式分发。如果操作含分支，也要由 `Op::branches` 访问到。
3. 规则内容变化时更新包内 `rules_sha256`。算法见[加载器](../src/bundle/load.rs)，去除顶层 `format`、`upstream`、`upstream_commit`、`rules_sha256`，递归排序对象键，保留数组次序，按紧凑 JSON 字节计算 SHA-256。另保留原始文件哈希。用 `check_bundle` 核对节点种类和深度。
4. 涉及状态变化时核对指纹、公开投影、还原、观察和搜索键。涉及隐藏信息时固定同一公开局面并改变对手真实手牌或牌库，比较公开输入与决策。对身份敏感的触发器区分卡号、实体和对象代次，补一条同名变身回归。
5. 运行定向测试、[架构约束](../tests/architecture.rs)、完整 Rust 测试和固定负载对照。架构测试约束关键写入位置和直接依赖，不能证明任意 Rust 代码的等价性。提交前用 `cargo fmt --all -- --check` 和 `cargo clippy --offline --locked --all-targets --features python -- -D warnings` 检查。
