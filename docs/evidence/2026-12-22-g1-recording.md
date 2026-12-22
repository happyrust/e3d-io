# G1 逐项登记与复核

此检查只决定结果能否进入候选清单。工程验收仍须核对原件、原厂会话、接手保存及几何结果。

## 准备候选

在两个独立且空闲的授权环境分别使用 [tools/mission/check_write_g1.py](../../tools/mission/check_write_g1.py) 的 `freeze` 命令。Windows 临时目录、缓存和输出须位于独立非系统盘目录。输入清单、写入器、读取器、schema 包与豁免表按采集批次固定。命令和 74 项场景见[原厂复验清单](2026-12-22-write-g1-audit.md)。

清单的 `g1_environment` 参与候选编号计算。验收规则也固定 `write_g1_policy.py`、`write_evidence.py`、`write_candidate.py` 与 `check_write_g1.py` 的文件摘要。本次还固定 `write_g1_x5.py`、`compare_edits.py`、`verify_cache_steps.py` 和 `compare_demo_pipe.py`。八个 Python 文件使用同一版本并保留相对目录。旧版清单使用原配检查器复算，不能直接升级已冻结的候选。预检声明包含 `inputs.json`、`preflight.json`、`read.log`、`runtime.jsonl` 及 `runner.pid`，即使尚未登记结果也会复核这些文件。没有预检的候选只能保留未运行、受阻或失败状态。

### 工程变更的起始会话

在执行 `freeze` 前，将每种准备工程的实际会话填入 `--inputs` 指向的 JSON 的 `change_bases` 对象。按 `disconnect-head`、`disconnect-tail`、`delete-branch`、`delete-pipe`、`move-multi` 五个键逐项记录。每个值是一个包含 `"7997"`、`"8000"` 的对象，值为从对应库读回的正整数。两种写入模式和两个环境共用这份输入。保留起点库的独立记录。冻结值只能核对后续报告是否一致，不能替代实际读库。

缺少整个对象时可以冻结待采集清单，但不能登记工程变更通过。部分填写或格式错误会在创建候选目录前被拒绝。若新证据需要增补起点，使用全新目录重新冻结。

### X5 续写的原始证据

只在独立授权、空闲且所有输出已隔离的环境采集。运行 `tools/e3d/verify_cache_edits.ps1` 时同时传入 `-Preflight` 和 `-PreflightProject`，后者为预检使用的初始工程。采集器在每次调用原厂前后核对预检与进程，保存 `preflight-sha256.json`。旧资料可以按原入口诊断，缺少标识不能用于新 G1。

在非系统盘的私有候选目录中分别导入两组完整的续写采集。`$edits` 为采集输出的根目录，`$id` 为独立保留的候选编号。`baseline` 对应 `first-0`，`variant` 对应 `first-1`。分别采集时按组传入各自的根目录。缺少变体时保留未执行状态，不得复制基准组凑数。

```powershell
python -s -B tools/mission/check_write_g1.py collect-x5 --folder $folder --expected-id $id --source $edits --start baseline
python -s -B tools/mission/check_write_g1.py collect-x5 --folder $folder --expected-id $id --source $edits --start variant
```

导入固定 243 至 248 的两侧会话、BRAN 属性、空间检查、预演与提交、五份比较及八次原厂运行的进程记录和日志。只复制列明的证据，不复制工程库和启动器。要求来源文件独立，禁止硬链接和目录联接。导入不新增结果，不能覆盖已有组。文件缺失、错误版本、预检不符或会话矛盾时返回 2。完整的严格差异或 CHECK CE 告警返回 1 并保留失败现场。返回 0 只表示本组专项复算通过。

按输出中的 `steps` 逐项记录。每个续写结果加上同组的 `x5_sha256` 和 `files` 中对应会话的 `comparison`、`runtime_log`、`pid_file` 三个对象。确认异常时使用 `status="FAIL"`，几何失败可如实填写 `engineering=false`。提供上述证据的失败记录仍复核候选身份、运行模块和会话。即使填了 PASS，若 246 报出 E710，中间态仍判 FAIL，诊断保留在 JSON、Markdown 与 HTML 中。不能凭删除弯头后的导出判为通过。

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
| 工程变更 | 冻结输入中的 change_bases 与逐库 prior_session 一致 | 起始会话加一 |

单侧校验检查同环境内的重复采集。必须使用两套独立的候选编号执行双环境 `verify`，才能核对跨环境的重复比较、操作号、输入和运行库。单套候选通过不代表 G1 通过。没有新环境标识的历史受阻清单可用单侧入口查看，不得通过改标签补入成功结果。

## 复现与回归

旧版单条登记会先保存某些无效 PASS，双环境汇总才拒绝。回归覆盖错误基准、库号、结果会话、缺失运行记录、进程号冲突、预检损坏、去掉环境标记、重复采集，以及拒绝后使用同一结果位置补交正确证据。

```powershell
python -B -m unittest discover -s tools/mission -p 'test_check_write_g1.py'
python -B -m unittest discover -s tools/e3d -p 'test_write_*.py'
```

合成记录曾复现两类误放行。两套环境对同一操作从不同会话起步，或在 246 的 CHECK CE 报出 E710 后仍声明工程通过，旧汇总仍可能两套各报 74 项通过。现在分别拒绝起点冲突和保留几何失败。合成记录只验证检查器。PREVSP 仍应指向本侧真实的上一会话，CACHID 仍逐条比较，不增加豁免。
