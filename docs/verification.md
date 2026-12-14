# 如何复核一次内核变更

本文假设当前目录为 V2 源码目录，环境中已有可用的 Rust 工具链、依赖缓存和测试扩展。先跑无需模型的用例。正式比较使用两份固定源码和同一个数据包，各自构建后分开存放。不要让两次构建覆盖同一个 DLL，也不要在同一解释器进程切换版本。

## 验证范围与已知差异

「伽罗塔德 对 泽特」的回合结束减费修复见[回合结束测试](../tests/end_window.rs)与[复制牌测试](../tests/copy_candidates.rs)。复现旧轨迹时请同时记录提交哈希，修复前后的版本号相同。

本次减费修复前，2.1.0-rc.3 的 Windows 常规构建与 rc.2 对照了 283,367 行模拟轨迹记录，输出一致。记录包含摘要及抽样指纹，不能由此推断所有中间状态一致。下表是 2.0.0 的历史结果，未在 rc.3 重跑客户端回放与实战日志。

2026-12-13 的 Windows x64 验收使用 2.0.0 引擎和本版规则包。规则包文件 SHA-256 为 `8f297f859f1ab89114630ee6d5746dda75c7c5a6c74ab6dece2aab9a17a7b4d6`。

- 默认、Python 功能和 release 构建各通过同一组 779 项 Rust 测试。
- 与重构前的内部修复版比较，56,644 局固定模拟轨迹、5,400,539 次决策的记录一致。这个基线与公开版 0.1.0 不同。两版可能保留相同的规则偏差。
- 另用既有回放与实战日志对照。下表分母分别为可比较的动作掩码和状态迁移次数。两版在这批材料上的差异相同。

| 来源 | 对局数 | 掩码差异 | 迁移差异 |
| --- | ---: | ---: | ---: |
| 客户端回放 | 35 | 1 / 2,525 | 3 / 1,081 |
| 实战日志 | 78 | 83 / 3,792 | 24 / 2,149 |

客户端回放差异涉及一次随从攻击、两次「陶醉的才女」超进化和一次「天之守护神·埃忒耳」出牌。两次超进化在假设已融合时能单步对齐，仍按原始输入计差异。实战日志中有 21 个迁移窗口缺少事件，60 个掩码差异涉及无合法素材时的融合入口。仅凭这些记录无法把每项差异归因到引擎。

两类材料合计出现过 887 张可收集牌中的 300 张。原始回放和日志未随源码分发。下列命令用于复核仓库内的测试和模拟场景，不能重建上表，也不能据此推算全卡池准确率或策略胜率。

## 日常改动

```powershell
cargo fmt --all -- --check
cargo check --locked --offline --all-targets --no-default-features
cargo check --locked --offline --all-targets --no-default-features --features environment
cargo clippy --locked --offline --profile dev-search --all-targets --features python -- -D warnings
cargo test --locked --offline --profile dev-search --test architecture --test checked_commands --test turn_resume --test public_roundtrip
cargo test --locked --offline --profile dev-search --example compare_traces
cargo run --locked --offline --profile dev-search --example check_matches -- data/bundle.json 304072 49 full 1
```

先按[症状表](architecture.md)补上修改前能失败的回归。通过后再扩大种子范围。发现失败时固定包摘要、种子、决策步号、决策方、动作路径和第一处差异。只用正确的输入重放，保留原始失败记录。修改执行顺序时要同时检查本次动作后和下一选择后的事件、抽牌、支付和终局归属。

## 改动涉及公开信息

`mixed_public_roundtrip` 用可见局面重建对局，按相同公开证据采样，并逐个分支检查动作与后继。下面的环境变量只用于该类测试。建议在新 PowerShell 进程里运行。

```powershell
$env:SWB_AUDIT_SEED = "13159524"
$env:SWB_AUDIT_GAMES = "49"
$env:SWB_AUDIT_COPIES = "3"
$env:SWB_AUDIT_BOTH = "1"
cargo test --locked --offline --profile dev-search --test public_roundtrip mixed_public_roundtrip -- --nocapture
```

| 可选开关 | 作用 |
| --- | --- |
| `SWB_AUDIT_ROTATION` | 使用测试定义的轮换卡池与独立生成的先验牌组。 |
| `SWB_AUDIT_LIBRARY` | 在全卡池下也使用独立生成的牌组库。 |
| `SWB_AUDIT_BOTH` | 常规采样额外比较另一视角，并验证再次采样不会继承上次假设。 |
| `SWB_AUDIT_INTERVENE` | 用相同的人工隐藏牌和抽牌条件对照后继，先按可公开的相对顺序对齐不确定位次。只比较控制下的决策者后继。 |

这四个开关按是否存在判断。要关闭时移除相应环境变量，写入字符串 0 仍会启用。复制对方手牌等随机效果会用到实际抽中的卡，不同隐藏条件可以合法地产生不同结果。比较时区分「公开输入和采样不受真实暗牌影响」与「固定相同假设世界后执行结果相同」。

## 发布前

1. 在两边分别执行 `cargo test --offline --locked`，按需要加入 `--features python` 和 `--release`。检查旧用例保留情况。用 `cargo build --offline --locked --release --features python --lib --example bench` 生成同配置的扩展和单局程序。
2. 在每个版本单独的输出目录放入 `native/swb_core.pyd`、`native/bundle.json`、`bench.exe`、`workloads.exe`。在 Linux 上使用可导入的 `swb_core.so` 与无后缀的可执行文件。扩展和单局程序应在后续无 Python 的构建之前复制。用 `Get-FileHash` 记录产物、源码清单与载入规则包。
3. 在对应的环境中用 `python -B -m unittest discover -s tests -p "test_*.py" -v` 检验回调。再运行 [selftest](../tools/selftest.py)。自检按 `--module-dir`、环境变量 `SWB_CORE_PYD`、当前解释器导入路径、本地 `python` 目录的顺序选择扩展。显式指定的目录缺少模块时会失败。脚本打印实际路径、版本和扩展摘要，校验 Cargo 版本及规则包文件摘要。可用 `--expected-sha256` 锁定常规或 PGO 二进制。
4. 两个版本运行同源 [diff_trace](../examples/diff_trace.rs) 和 [workloads](../examples/workloads.rs)。比较 V2 之前的旧版时，可从单独的 Cargo 项目把这两个文件各声明为 `[[bin]]`，依赖旧版 `swb-core` 和 `serde_json`，声明空的 `environment` 特性并保持关闭。[兼容层](../examples/support/status.rs)会使用旧版只读字段。编译选项和依赖版本与候选版对齐。每批 CSV 用 [compare_traces](../examples/compare_traces.rs) 核对，遇到首个差异按[复现步骤](architecture.md)定位。
5. 在没有其他编译和测试负载时，按固定顺序交错比较。下面的参数 `$ref`、`$candidate` 指向第 2 步的两个输出目录。四个结果目录须尚未存在。每次完整执行时都会先各预热一次，正式轮次保留慢样本。

```powershell
cargo build --locked --offline --profile dev-search --example compare
$compare = "target/dev-search/examples/compare.exe"
& $compare $ref $candidate target/pairs-rl1 rl1 12 1000
& $compare $ref $candidate target/pairs-rl16 rl16 12 1000
& $compare $ref $candidate target/pairs-single bench 12 5000
& $compare $ref $candidate target/pairs-work workloads 12 4
```

[比较器](../examples/compare.rs)在同一批次的任意计数或摘要不一致时中止。每个 RL 主指标按两版 `steps_per_sec` 的中位数计算，提升低于 5% 时返回退出码 2。克隆、掩码等耗时指标按时间减少计算。保留 `runs.jsonl`、`summary.json`，同时报告配对增幅、胜出次数、计数和运行环境。端到端吞吐受宿主与硬件影响，可移植的是比较方法。

## 结论范围

一致的轨迹有助于识别回归，不能证明同一版在所有规则交互上都正确。随机生成的完整对局、人为反例、既有真实回放应分别统计。相同卡号可能在同一套数据中重复出现。不要把重复布局或重复运行累加成独立对局数。训练环境吞吐、推演吞吐、构筑校验速度与模型强弱也应分别报告。

## 2.1 的异常与性能检查

```powershell
$env:CARGO_PROFILE_DEV_PANIC = "abort"
cargo run --locked --offline --no-default-features --example checked_host
$env:CARGO_PROFILE_DEV_PANIC = $null
python -B tools/rl_bench.py --module-dir python --obs-format v4 --envs 2048 --threads 16 --steps 3000
```

独立宿主覆盖输入拒绝、材料缺失、已失效的帧和结算预算耗尽。`abort=true` 表示这些错误在禁用栈展开时仍可返回。任意调用方自行触发的 panic 不在保证范围内。

吞吐测试同时报告全程与最后一步的错误码。使用已装有 `psutil` 的环境时可加 `--memory` 记录进程常驻内存，在单独进程里分别验证 2048 和 4096 行。CPU 计时仅在平台支持且取得有效采样时报告。请保留原始计数、运行顺序和中位数。

[可选的编译器 PGO 工具](../tools/pgo_build.py) 需要与 Rust 工具链匹配的 `llvm-profdata`。执行 `python -B tools/pgo_build.py --trace` 会在新的目录中先采集固定负载，再合并编译器计数，构建候选扩展并复验输出摘要。`--trace` 额外编译逐步差分工具。用常规发布版与候选版的 `diff_trace` 分别生成相同种子的轨迹后，继续用 `compare_traces` 对照。PGO 使用模拟输入和确定性回调，不加载模型。
