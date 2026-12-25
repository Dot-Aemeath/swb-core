# swb-core（`blood` 分支）

这是 `swb-core` 的独立 **Blood 语言实现分支**（Linux x86-64 / WSL2），与 Rust 版 `main` 分支分开维护。Blood 动态库不链接 Rust；如需与 Rust 参考实现做差分测试或从规则包重新生成规则表，可在并列目录检出 `main` 分支（`../swb-core`）。运行前请看[实测与限制](CHECKED.md)。

## 2026-12-24 移植进度

详见 [RESULTS.md](RESULTS.md) 与 [CHECKED.md](CHECKED.md)。下文早期测试数字仅用于追溯历史。

- 基础版 [supported.json](supported.json) 收录 982 个卡牌定义。星光冰雪节版在 out/winter 独立提供 1064 个定义。卡表覆盖和专项测试进度分开统计。
- [战斗](battle.blood)支持起手 4 张、先后手换牌、额外 PP、正常出牌、进化、超进化、随从互击、攻击主战者、回合交接、牌库耗尽和胜负。已支持部分抽牌、生成、召唤、治疗、伤害和增益效果。[生成器](tools/compile_rules.py)只针对锁定的规则包，把选中的规则编译成 Blood 分支。构建后推演无需 Python 解释规则。
- [攻击结算](combat.blood)区分攻击声明、交战时能力、双方伤害、摧毁、追加伤害、吸血与谢幕曲。按座位和入场序号跟踪原目标。额外攻击次数、临时增益和剩余屏障会影响后续动作。具体检查见[专项记录](COMBAT.md)。
- [Python 环境](python/swb_native.py)提供 `Game`、`BatchEnv`、`new_game`、`describe_action`，以及供调试使用的 `summary`。后者和训练的 oracle 观察含私有信息。公开策略只使用当前玩家可见输入。支持 V2/V3/V4 观察、V4 未知字段和 NumPy 批量输出。
- [多世界推演](worlds.blood)从公开场面和行动方已知信息构造搜索起点。`Game.search_worlds()` 对可用动作执行有限步随机推演并返回估值。该接口没有实现原版神经网络 M1 搜索。固定世界差分由 Rust 采样，双方使用相同的假设世界。另有独立测试检查改变隐藏手牌和牌序时公开搜索结果保持不变。
- [公开斩杀搜索](search.blood)只读取行动者的手牌、双方场面、公开资源和剩余张数。未知抽牌占用手牌位置，不会成为可打出的牌。深度上限 32，默认最多展开 512 个动作。返回空结果表示预算或已知信息下未找到路线。
- [套牌校验](deck.blood)使用全部 982 张卡的元数据。支持按职业、可收集性、同名最多三张和 40 张长度校验。[编辑器](draft.blood)支持显式卡池、添加、替换、移除和枚举候选。命令行只读取可信本地文件中的卡表字段。Python 加载器及代码生成器另核对原文件 SHA-256。
- [动作掩码](action.blood)和[估值](eval.blood)也可以独立消费外部传入的局面字段。默认估值输出为 tanh 前的原始分数。全卡池差分中，出牌、融合、激活可用性和部分能力由 Rust 提供。独立 Blood 对战不调用这些 Rust 接口。

## 运行

在 Linux / WSL2 的本仓库根目录执行（如使用独立工具链，可通过 `SWB_TOOLCHAIN` 指定目录，默认回退到 `~/swb-blood-local`）。构建产物默认输出到 `out/`（已加入 `.gitignore`）。重新构建需要 Blood 0.0.21 和 Clang 18；可选差分测试需要并列检出的 Rust `main` 分支（`../swb-core`）及本地 Cargo 缓存。

```bash
bash build.sh
bash verify.sh
```

`verify.sh` 在终端打印本次差分与单核吞吐结果。要保存新的单核基准到临时目录，可执行以下命令（用实际可用的 CPU 编号替换 `4`）：

```bash
set -eo pipefail
source ./env.sh
dest=$(mktemp -d)
taskset -c 4 bash verify.sh 2>&1 | tee "$dest/diff.log"
(cd ../swb-core && cargo build --offline --locked --release --example workloads)
for repeat in 1 2 3
do
    "$CARGO_TARGET_DIR/release/examples/workloads" ../swb-core/data/bundle.json 1
done > "$dest/rust-workloads.jsonl"
python3 tools/report.py "$dest"
```

### Python 差分与短训练

在 WSL 本目录运行。使用新的临时结果目录，方便比较不同版本。训练对照默认关闭，需本机 CUDA、PyTorch 和项目的训练依赖。模型随机初始化，输出在临时目录，训练脚本不加载或保存项目检查点。

```bash
set -eo pipefail
dest=$(mktemp -d)
bash build.sh 2>&1 | tee "$dest/build.log"
bash verify.sh 2>&1 | tee "$dest/diff.log"
SWB_TRAIN_COMPARE=1 SWB_GAMES=3500 bash verify_native.sh "$dest"
python3 -B tools/report.py "$dest"
```

### Python 使用示例

在 WSL 的本目录执行。使用两种职业的可用牌各构造一副通过校验的套牌。

```bash
PYTHONPATH=python python3 - <<'PY'
import json
from pathlib import Path
from swb_blood import Catalog, replay, battles

cards = json.loads(Path("supported.json").read_text())
decks = []
for leader in (1, 2):
    pool = [c["id"] for c in cards if c["collectible"] and c["class_id"] in (0, leader)]
    decks.append((leader, (pool * 3)[:40]))
assert all(Catalog().validate(decks))
ids = decks[0][1] + decks[1][1]
decision = replay(ids, seed=42, picks=(0, 0))
print(decision.seat, decision.hand, decision.legal, decision.lethal())
print(battles(ids, range(3)))
PY
```

`replay` 从种子和两个换牌位掩码开始，重放传入的动作序列，适用于诊断。批量模拟使用 `battles`，返回换牌后步数、胜者、轨迹摘要和双方剩余生命值。它使用按合法掩码抽样的固定随机策略。C 接口声明见 [swb.h](out/swb.h)。调用者须保证输入只读、输出独占，检查返回码和 `blood_last_trap_code()`。

## 仍缺少的能力

[覆盖报告](coverage.json)按卡号列出未实现的 683 张牌及七副样例牌组的缺口。`python3 -B tools/coverage_report.py --require-full` 在缺少任何规则时退出失败。未覆盖全部护符、融合、信仰、奥义、徽记、持续效果、嵌套选择、完整事件历史及各种变身和离场替代。独立 Python 模块只提供部分兼容接口，批量防循环、任意场景还原、通用神经网络搜索和完整训练入口都没有完成迁移。项目默认引擎仍为 Rust。
