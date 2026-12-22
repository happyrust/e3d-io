# G1 逐项登记与复核

此检查只决定结果能否进入候选清单。工程验收仍须核对原件、原厂会话、接手保存及几何结果。

## 准备候选

在两个独立且空闲的授权环境分别使用 [tools/mission/check_write_g1.py](../../tools/mission/check_write_g1.py) 的 `freeze` 命令。Windows 临时目录、缓存和输出须位于独立非系统盘目录。输入清单、写入器、读取器、schema 包与豁免表按采集批次固定。命令和 74 项场景见[原厂复验清单](2026-12-22-write-g1-audit.md)。

清单的 `g1_environment` 参与候选编号计算。验收规则也固定 `write_g1_policy.py`、`write_evidence.py`、`write_candidate.py` 与 `check_write_g1.py` 的文件摘要。使用同一版本的四个文件并保留相对目录。预检声明包含 `inputs.json`、`preflight.json`、`read.log`、`runtime.jsonl` 及 `runner.pid`，即使尚未登记结果也会复核这些文件。没有预检的候选只能保留未运行、受阻或失败状态。

## 登记结果

```powershell
python -B tools/e3d/write_candidate.py record --bundle $folder --result $record
python -B tools/e3d/write_candidate.py verify --bundle $folder
python -B tools/e3d/write_evidence.py --manifest "$folder/manifest.json"
```

一条 PASS 必须同时满足运行日志、进程号、原厂模块、场景、库号、会话及七域明细要求。`record` 成功退出表示登记完成。剩余场景仍未运行时，整体仍为 BLOCKED。规则冲突返回 2，清单不变，不占用本次结果位置。修正证据后可重新登记，已登记的结果不得覆盖。已确认的严格差异应原样登记为 FAIL。

| 比较 | 共同基准 | 结果会话 |
|---|---|---|
| X5 新建 | 242 | 243 |
| X5 续写 | 243 | 244 至 248 |
| 设备平移 | 7997 用 523，8000 用 1214 | 分别为 525 至 528、1216 至 1219 |
| 首尾偏移与换向 | 同一对库各自的共同基准 | 由动作和步骤决定 |
| 工程变更 | 各自已记录的 prior_session | 起始会话加一 |

单侧校验检查同环境内的重复采集。必须使用两套独立的候选编号执行双环境 `verify`，才能核对跨环境的重复比较、操作号、输入和运行库。单套候选通过不代表 G1 通过。没有新环境标识的历史受阻清单可用单侧入口查看，不得通过改标签补入成功结果。

## 复现与回归

旧版单条登记会先保存某些无效 PASS，双环境汇总才拒绝。回归覆盖错误基准、库号、结果会话、缺失运行记录、进程号冲突、预检损坏、去掉环境标记、重复采集，以及拒绝后使用同一结果位置补交正确证据。

```powershell
python -B -m unittest discover -s tools/mission -p 'test_check_write_g1.py'
python -B -m unittest discover -s tools/e3d -p 'test_write_*.py'
```

合成记录只验证检查器。PREVSP 仍应指向本侧真实的上一会话，CACHID 仍逐条比较，不增加豁免。
