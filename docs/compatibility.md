# 兼容与迁移

V2 的 Rust 接口有破坏性变更。对外仍使用 `swb_core` 导入名、`action-112-v2` 动作编号和原观察布局。外部宿主需要独立验证载入的二进制、规则包、观察版本和搜索参数。推荐先用同一批固定输入在独立进程里对照，再切换调用方。

## 2.2.0 迁移要点

- 规则包增至 1,064 张卡。原有卡牌的索引不变，新卡接在其后。V4 词表随之变长，请用 `obs_v4_vocab_json()` 重新导出，并与模型一起保存。观察宽度与 112 维动作编号不变。
- `state_key` 与 `public_key` 的算法已更换，旧版保存的键不能继续使用。
- 结算顺序有修正，相同种子和动作在旧版中的轨迹可能不同。变化见 [README](../README.md#从-21-升级)。

## 2.1.0-rc.3 迁移要点

- Rust 调用方须重新编译。`Engine::reset`、`legal_commands`、`start_scenario_turn`、`cancel_extra_pp`、`live::view`、`determinize`、`fusion_material_records` 和各版观察写入函数都需处理 `Result`。内核内部的 `RuleResult<T>` 在失败时装箱，宿主返回 `EngineError` 时用 `?` 即可转换。参见[独立宿主示例](../examples/checked_host.rs)。
- 结算队列、帧栈和操作游标通过 `event_queue()`、`effect_stack()`、`next_index()` 只读访问。场景通过 `StartOpts` 提供初值。比较符由 `CompareOperator` 枚举表示，牌库排序索引使用 `u16`。随从缺少攻防、比较符非法、取负表达式参数个数错误时，规则包加载会失败。
- `Pool::try_new` 在线程创建失败时返回错误。`Pool::new` 允许串行回退。`with_slot` 返回 `Result<Option<T>, String>`，`each_slot`、`reconfigure_slot` 也要检查返回值。锁中毒表示应重建该批次。
- Python 的类名、动作编号与观察宽度保持不变。`NetServer` 和 `Teacher.set_evaluator` 接受 `obs_size=1792`。只在模型明确使用 V4 时传此值。网络输入使用公开观察，oracle 仍单独输出。

### 从 rc.1 和 rc.2 迁移

- `action-112-v2` 为每方预留 9 个手牌槽和 5 个场位。超出上限的配置会在 `Env::reset` 时被拒绝。场景编辑后，掩码、动作执行与 V4 编码也检查实际槽数。需要更大容量的自定义规则可直接调用 `Engine` 的命令接口。
- `PlayerState::banished`、`fusion_materials` 和 `GameState::listener_activation_counts`、`listener_once_per_turn_used` 自 rc.2 起使用 `Hist<T>`。读取可用 `.iter()`，写入用 `hist_mut(&mut history)`，从向量构造用 `.into()`。V4 按当前记录统计各方的公开历史、随从破坏、护符破坏和随从入场次数。修改场景后仍需调用 `env.invalidate_decision()`。
- `apply_deck_mods_to_hand`、`live_board`、`next_choice_request_id`、`next_fid`、`next_oid` 自 rc.2 起仅供内部使用。宿主应让引擎处理抽牌修正与标识分配，读取场上实体使用玩家的 `board`。
- `BatchEnv.game(i)` 对已隔离的故障行抛出 `RuntimeError`。先记录错误与输入，再重置该行。

## 从公开版 0.1.0 迁移

引擎版本、规则包格式、动作编号和观察版本分别演进。2.2.0 仍使用 `swb-core-bundle/1` 和 112 维动作空间。相同的动作编号在不同规则或局面下可能有不同的合法性。

1. **更新依赖**。把 Cargo 的 `talloc` 功能名换成 `thread-cache`。此前关闭默认功能仍使用环境或搜索的调用方，现在要显式启用 `environment` 或 `search`。若宿主已有全局分配器，请保持 `default-features = false`。Python 仍导入 `swb_core`。
2. **确认实际载入的版本**。在新进程中记录 `swb_core.__file__`、`version()` 和 `action_size()`。加载后用 `loaded_bundle_sha256()` 核对文件摘要。`load_bundle()` 返回值的第三项是规则内容摘要，两者用途不同。
3. **检查特征解码**。`obs_version()` 报告 Compact 版本。V3 的长度仍为 1,024 字节，但旧版保留的尾部已启用。V4 使用单独的编码器和词表，不能靠给 V3 补零来转换。导出 `obs_v4_schema_json()` 和加载规则包后的 `obs_v4_vocab_json()`，与模型使用的布局及卡号映射一起保存。
4. **复核调用方**。在不同进程重放相同种子、牌组和动作。遇到首处分歧先比较决策方、合法掩码和解码后的特征，再看终局。旧版和新版不保证逐步一致。

### V3 尾部的 40 字节

下表按从零开始的半开区间标注。详见[布局常量](../src/obs.rs)与[编码实现](../src/obs/compact.rs)。

| 字节区间 | 内容 |
| --- | --- |
| `[984, 993)` | 己方九个手牌槽的融合进度、本回合融合、公开、破坏免疫和选中标志 |
| `[993, 995)` | 确认和取消槽位，0 表示无 |
| `[995, 1013)` | 对方公开已知手牌，九个小端 u16，卡定义索引加一，0 表示未知或空 |
| `[1013, 1023)` | 双方各五个场上槽位的附加状态 |
| `[1023, 1024)` | 全局标志，包括对方本回合是否已超进化 |

## Rust 调用者

| 需求 | V2 用法 |
| --- | --- |
| 规则包预检 | `bundle::inspect_bundle(path)` 校验临时数据并返回报告，不改变当前规则。进程只安装一份规则包。安装后同一路径不会重新解析，换包需新进程。 |
| 玩家命令 | 首选 `Engine::try_apply(&Command)`。`apply`、`end_turn` 等入口均返回 `Result` 并执行完整结算。 |
| 读取状态 | `state.phase()`、`state.pending_choice()`、`state.winner()`、`state.active_player()`、`state.first_player()`、`state.turn()` 和 `state.mulligan_completed()`。 |
| 构造测试位置 | `set_scenario_order` 校验座位和回合。用 `install_scenario_choice` 安装测试请求。直接改底层字段后调用 `env.invalidate_decision()`。常规 `apply` 和 `step` 已负责失效。 |
| 实例与历史 | 手牌实体由 `HandCard` 持有。用 `PlayHistory::iter` 读取配对的卡定义和基础费用，也可用 `cards()`、`base_costs()` 和 `cost_mask()`。牌库用 `DrawPile`，克隆共享只读内容，修改时分离。 |
| 分支搜索 | `env.action_mask()`、`env.legal_commands_cached()` 和 `env.fork_step(action)` 共用当前决策。翻页也会改变可见动作。分支返回独立环境与这一步的结果。 |
| 整套与增量构筑 | `DeckPool::from_sets` 或 `from_ids` 明确指定职业与赛制卡池。从 `pool.draft()` 开始，`additions` 和 `replacements` 枚举可选牌，`push`、`remove` 和 `replace` 修改草稿，`finish` 完成校验。重印共享同名上限。 |
| 公开场面 | [LiveSpec](../src/search/live/schema.rs) 的观察者为 0 号位。[build](../src/search/live.rs) 接收观察者主阶段且无待选项的局面。直接构造 Rust 枚举时 `LiveBoard::Unit` 使用 `Box<LiveUnit>`。越界槽位、非法座位和无效回合应由调用者修正。 |
| 诊断 | `suspended_action()`、`suspended_phase()`、`suspended_event_count()` 定位暂停。`validate_boundary()` 只检查，不修复状态。离线精查用 `fingerprint::replay_fingerprint`。 |

[try_apply](../src/engine/commands.rs) 返回的 `Illegal` 表示输入被拒绝，调用者可重新选择。结算内部故障、循环和未支持操作应保留复现输入并丢弃故障分支，不能在中断的状态上重试。对局内的状态检查和校验器不提供任意代码的事务回滚。

## 观察和训练接口

所有观察和掩码按行连续排列，单位为字节。

| 观察 | 每行公开输入 | 可选的特权数据 | Python 批处理 |
| --- | ---: | ---: | --- |
| V2 Compact | 896 | 无 | `reset_into` / `step_into` |
| V3 | 1,024 | 256 | `reset_rl_into` / `step_rl_into` |
| V4 | 1,792 | 256 | `reset_rl_v4_into` / `step_rl_v4_into` |

- 掩码每行 112 字节。公开决策只使用该玩家可见的观察和合法动作。oracle 独立输出，仅供有权限的离线任务。禁止把完整模拟器状态、对手暗牌、真实牌库顺序、私有指纹或 oracle 用作公开策略的输入。
- [Rust Pool](../src/batch/pool.rs) 接受借用的 [Bufs 和 Step](../src/batch/buffers.rs)。用 `Layout::V2`、`Layout::V3`、`Layout::V4` 或显式布局。对 `start..end` 的切片调用，各列只提供该区间长度。各可写列必须互不重叠。Python 使用连续一维数组，动作 `int64`，奖励 `float32`，其他列 `uint8`。调用返回前不得在旁路修改数组。
- `done` 标记刚结束的那一局。自动重开后输出的观察、掩码和决策方属于新局。按槽位同时读 `errors()`、`truncations()` 和 `terminal_turns()`。错误码 0 表示成功，1 为非法输入，2 为未支持，3 为其余引擎错误。错误局和截断局都应从正常终局标签中区分出来。
- 单行写入失败会将该行的观察、掩码与奖励清零，并在步进时设置 `done=1`、`error=3`。这类故障行会持续拒绝步进，直到显式重置或重新配置。训练采样必须逐步排除错误行。
- V4 原生 `Engine` 编码与 `Env` 的特殊动作槽位改为共享枚举。旧版单独使用 `encode_v4_from_engine` 的调用者，可能看到过去缺失的特殊模式特征。核对时应分别记录直接调用、环境调用和批次调用。

## 搜索与策略

- 公开 M1 批量入口 [m1_search_batch](../src/search/rollout.rs) 接收决策方规范到 0 号位的根局面和基于公开信息的 `Belief::Arch` 或 `Belief::Pool`。如果有明确赛制约束，可以通过 `ArchPosterior::with_pool` 限制采样卡池。单局 `m1_search_game` 用于合成探针，需核对实验使用的信念类型。
- Rust 实现 [RolloutPolicy](../src/search/rollout/policy.rs) 即可接入策略。可选择 Compact、V3 或 V4。每次收到 `rows` 行公开观察和所请求的掩码。返回每行一个有限估值及 112 个有限动作分数，结果通过 `Result` 上报。Python 的 [NetServer](../src/py/teacher.rs) 支持相同三种宽度。
- 回调必须在每次请求中写完所需的行。不要依赖初始化值或上一批数据。未写满、长度错误、NaN 和无穷值都要按失败处理。分块请求只要求填满当前有效行。用 [策略测试](../tests/rollout_policy.rs) 和 [回调测试](../tests/test_eval_errors.py) 核实失败恢复。
- 需要获得错误原因时调用 [try_plan_many](../src/search/plan/beam.rs)。旧 `plan_many` 在失败时为每个根返回空列表，需查 `Stats::first_error`。无可行路线和搜索执行失败要分别统计。
- `M1Cfg::combo_prefixes` 及 Python 两个 M1 入口的同名关键字默认关闭。开启后尝试用一至两次前置出牌满足可见连击门槛，按卡牌实例和形态追踪手牌移动。新增的是有限的候选路线，仍需正常模拟和评估。对照实验应记录这个参数。

## 规则数据

规则包按字段和结构严格校验。拼写错误、摘要不符、重复键、未知被动和无效出牌模式会阻止安装。失败后可以在同一进程加载修正版本。请保留原始包和来源，不要直接修改正在被进程使用的文件。检验步骤见[维护指南](architecture.md)。
