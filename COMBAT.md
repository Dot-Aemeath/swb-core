# 攻击结算核查

## 结算顺序与原目标追踪

- [combat.blood](combat.blood) 在触发任何攻击声明能力之前记录攻击方与防守方的座位及入场序号，不以槽位或同名随从替代原目标。
- 声明期间目标被摧毁时，经 [target.blood](target.blood) 完成场面压缩与摧毁记录后，按原目标标识触发超进化追加伤害（每次攻击至多 1 点，致胜时停止后续治疗），消耗本次攻击次数且不再发生互击。
- 交战时能力的双方来源在交战开始时捕获；防守方在交战期间离场时，已捕获的防守方能力仍正常结算。

## 验证覆盖

在仓库根目录执行 `PYTHONPATH=python python3 -B oracle/frozen.py` 可重放 7 组固定战斗指令；双引擎全量对照见 `bash verify.sh`。

- **原生单元测试**（[combat_tests.blood](combat_tests.blood)、[search_tests.blood](search_tests.blood)）：覆盖多次攻击、潜行解除、原目标识别、必杀、屏障、吸血、终局、谢幕曲、回合刷新与公开斩杀序列化。
- **Python 双引擎对照**（[python/test_public.py](python/test_public.py)）：覆盖 9 张攻击/交战相关卡牌在双方座位与超进化组合下的 36 组对局，以及 7 组固定回放的掩码、事件与 V3/V4 观察。
- **攻击配对矩阵**（[oracle/combat_matrix.py](oracle/combat_matrix.py)）：覆盖 22 张含攻击时或交战时能力的卡牌，含双模式、条件触发与连续攻击专项，共 1,936 组，逐步核对双方 V3/V4 观察、事件与动作掩码，全部与 Rust 一致。

| 固定回放 | 覆盖场景 |
| --- | --- |
| [1841](oracle/fixtures/combat_1841.json) | 温厚的树精攻击并治疗，誓言干部摧毁指定目标并追加 1 点敌方主战者伤害 |
| [110](oracle/fixtures/combat_110.json) | 超进化两次治疗与两次白狐召唤的结算顺序 |
| [1864](oracle/fixtures/combat_1864.json) | 进化监听与超进化治疗分别恢复 1 点和 4 点生命 |
| [20197](oracle/fixtures/combat_20197.json) | 带选择的入场曲致胜后不再授予突进 |
| [2630](oracle/fixtures/combat_2630.json) | 维多利亚目标被效果伤害摧毁，谢幕曲致胜时攻击次数已消耗 |
| [1001298](oracle/fixtures/combat_1001298.json) | 双方随从同时死亡时，先结算己方召唤触发的治疗，再结算对方伤害 |
| [20758](oracle/fixtures/combat_20758.json) | 交战时防守方被摧毁，已触发的防守方能力仍造成 1 点伤害 |
