# 攻击结算核查

## 追加伤害

[原版攻击声明](../swb-core/src/engine/attack.rs)记录攻击者和目标。原版在[事件队列](../swb-core/src/engine/events.rs)处理交战前的目标摧毁，在[战斗死亡批次](../swb-core/src/engine/death.rs)处理互击死亡。两条路径都调用 `resolve_super_evolution_attack_bonus`。最初的 Blood 实现把追加伤害写在互击后，声明期间触发的摧毁会绕开该分支。原版 [combat_timing.rs](../swb-core/tests/combat_timing.rs) 已有维多利亚专项测试，早期 Blood 测试没有对应场景。

[Blood 攻击实现](combat.blood)在触发任何声明能力之前记录双方座位和入场序号。目标同名、同槽或对方以外的同序号对象都不能替代原目标。[统一死亡处理](target.blood)压缩场面并记录摧毁后，再用该座位及序号核验目标。一次攻击至多追加 1 点，致胜时停止后续治疗。声明效果消灭目标时仍会消费攻击次数，双方不互击。交战时能力的双方来源在交战开始时确定。已离场的防守方仍可触发已捕获的能力。

## 验证

在 WSL 的 `source/swb-core-blood` 目录运行 `PYTHONPATH=python python3 -B oracle/frozen.py`。该命令只加载 Blood 内核，重放七组固定指令并检查最后一步事件。完整双引擎验证使用 [README](README.md) 中的 `verify_native.sh`。

- [Blood 单元测试](combat_tests.blood)直接检查攻击次数、潜行解除、原目标识别、必杀与屏障、吸血、终局、谢幕曲与回合刷新。测试中的局面为手工构造。
- [搜索测试](search_tests.blood)检查公开局面序列化能保存三次攻击与额外屏障，能找到连续三次打脸的斩杀，已消费一次时同样血量无法斩杀。
- [Python 双引擎对照](python/test_public.py)从换牌起重放九张攻击或交战相关卡牌，覆盖双方座位和是否超进化共 36 组。另逐步检查七组冻结牌组的掩码、返回值、事件及双方 V3/V4 观察，并校验 Rust 最后一步的固定事件。自定义测试允许超出构筑限制。
- [卡牌配对测试](oracle/combat_matrix.py)从支持清单筛出带攻击时或交战时处理器的 12 张牌，以双方座位、是否超进化交叉测试。共 576 组，其中 528 组实际攻击，48 组因威慑不能选择守方。每步都比较双方 V3/V4 观察、事件和动作掩码，另检查回合结束时的临时增益到期。[实测输出](results/recheck/matrix.log)记录参与的卡号。
- 仍有 9 张含攻击或交战能力的牌未开放，分别是萝泽、欧文、阿尼耶丝、尤斯提斯、海雷姆哈妮、冲田总司、赛蕾丝、侦察龙人和桀骜半人马。缺少的机制包括条件选牌、奥义、临时攻击限制、唤灵和离场替代。
- 抽样未覆盖原版的任意嵌套攻击选择、变身和离场替代机制。未实现的牌在初始化阶段报错。原版通用测试仍需逐个迁入。

| 固定回放 | 检查内容 |
| --- | --- |
| [1841](oracle/fixtures/combat_1841.json) | 温厚的树精攻击并治疗，誓言干部摧毁指定目标，追加 1 点敌方主战者伤害 |
| [110](oracle/fixtures/combat_110.json) | 超进化的两次治疗和两次白狐召唤顺序 |
| [1864](oracle/fixtures/combat_1864.json) | 进化监听与超进化治疗分别请求恢复 1 点和 4 点 |
| [20197](oracle/fixtures/combat_20197.json) | 有选择的入场曲致胜后不再授予突进 |
| [2630](oracle/fixtures/combat_2630.json) | 维多利亚的目标因效果伤害被摧毁，谢幕曲致胜时攻击次数已经消耗 |
| [1001298](oracle/fixtures/combat_1001298.json) | 双方随从同时死亡，先完成己方召唤引发的治疗，再执行对方伤害 |
| [20758](oracle/fixtures/combat_20758.json) | 交战时防守方被摧毁，已触发的防守方能力仍造成 1 点伤害 |
