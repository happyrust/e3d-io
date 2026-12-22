# G1 逐项登记与复核

运行记录格式、各场景宏名和旧候选的重新冻结流程见[运行证据核验](2026-12-23-write-runtime-evidence.md)。

此检查只决定结果能否进入候选清单。工程验收仍须核对原件、原厂会话、接手保存及几何结果。

## 准备候选

在两个独立且空闲的授权环境分别使用 [tools/mission/check_write_g1.py](../../tools/mission/check_write_g1.py) 的 `freeze` 命令。Windows 临时目录、缓存和输出须位于独立非系统盘目录。输入清单、写入器、读取器、schema 包与豁免表按采集批次固定。命令和 74 项场景见[原厂复验清单](2026-12-22-write-g1-audit.md)。

清单的 `g1_environment` 参与候选编号计算。验收规则也固定 `write_g1_policy.py`、`write_evidence.py`、`write_candidate.py` 与 `check_write_g1.py` 的文件摘要。续写核验另固定 `write_g1_x5.py`、`compare_edits.py`、`verify_cache_steps.py` 和 `compare_demo_pipe.py`。新建轮次验证固定 `write_g1_create.py` 及 `parity_cases/project/x5-v2` 下的 `project.json`、`e3d.pml`、`dbs.txt`，请保留相对目录和原始文件字节。旧版清单使用原配检查器复算，不能直接升级已冻结的候选。预检声明包含 `inputs.json`、`preflight.json`、`read.log`、`runtime.jsonl` 及 `runner.pid`，即使尚未登记结果也会复核这些文件。没有预检的候选只能保留未运行、受阻或失败状态。

### 工程变更的起始会话

在执行 `freeze` 前，将每种准备工程的实际会话填入 `--inputs` 指向的 JSON 的 `change_bases` 对象。按 `disconnect-head`、`disconnect-tail`、`delete-branch`、`delete-pipe`、`move-multi` 五个键逐项记录。每个值是一个包含 `"7997"`、`"8000"` 的对象，值为从对应库读回的正整数。两种写入模式和两个环境共用这份输入。保留起点库的独立记录。冻结值只能核对后续报告是否一致，不能替代实际读库。

缺少整个对象时可以冻结待采集清单，但不能登记工程变更通过。部分填写或格式错误会在创建候选目录前被拒绝。若新证据需要增补起点，使用全新目录重新冻结。

### 设备平移的双库原件

从准备完成的工程根目录（内含 `AvevaMarineSample`）运行 `python -s -B tools/mission/check_write_g1.py move-source --source $prepared`。先将输出的 `move_source_sha256` 放入两套 `--inputs` 共用的 JSON，再冻结候选。它按完整相对路径和文件摘要固定输入。原厂比较要求准备后 7997/524、8000/1215。重建库 7997/532 仅用于软件回归。

每套分别使用本次预检运行 `verify_equipment_move.ps1`。第一次保存后，在任何导出前独立保存脚本输出的 SHA-256。完成全部四轮采集后执行以下命令。`$reference` 是原始输出目录，`$archive` 是同批次的 first-save 目录，可独立存放。不能从待验收记录自行取值替代外部摘要。

```powershell
python -s -B tools/mission/check_write_g1.py collect-move --folder $folder --expected-id $id --source $reference --archive $archive --first-save-sha256 $sha
```

结果的 `rows` 以场景名为键。将相应字段并入每条登记请求，保留 `move_sha256`、`first_save_sha256` 和各轮比较与进程证明。完整八项按同一批次复核，逐项登记。导入不替操作者声明通过。0 表示八项专项均通过，1 表示保留已确认的严格差异，2 表示资料不齐或矛盾。未成功导入不占用登记位置。已确认的 PREVSP 差异在报告中分侧列出。没有独立原件的旧报告仍可用原版脚本诊断。

候选的 `move/first-save` 内含私有数据库。只允许在授权的非系统盘目录内保存或迁移，禁止加入 Git、公开报告或分发包。复验只读取清单指定的证据，不调用其中的任何程序。

### X5 新建的 20 轮

在通过原厂预检的隔离环境用 `repeat_x5_v2.ps1 -Repeat 20 -Preflight $preflight` 采集。其余参数按专项脚本指定。每轮开始前脚本会复原同一对工作路径，输出各轮独立的 `e3d.mac`、`e3d.log`、`runtime.jsonl`、`runner-<本轮标记>.pid`、操作、提交回执、双侧 BRAN 和七域比较。`$scratch` 是包含 `inputs.json`、`round-1.json` 至 `round-20.json` 和 `live` 的根目录。

```powershell
python -s -B tools/mission/check_write_g1.py collect-x5 --folder $folder --expected-id $id --source $scratch --start create
```

导入核对整个批次的输入、预检摘要、不同进程和运行标记、宏与回执、共同基准、会话 243、支管及 CACHID。只保留复算需要的文件，不读取报告记录的外部路径。将输出 `rounds["1"]` 的四个字段合入 `x5/primary/create/01` 的结果，依次对应到第 20 轮。副环境使用 `secondary`。`observations` 给出每轮的标记、两侧缓存值和判定。一次导入不会替操作者声明工程通过。单轮严格失败必须如实登记。返回 1 时保留完整批次，不能挑选成功轮次重组。

复核时只允许核对过的整批记录复用工作路径，并按各自原始标记区分。仍可使用逐轮独立路径的采集。两种来源不得在同一套环境混用。旧版采集没有本次预检或加载记录时仍可单独复算，无法补作本次 20 轮证据。

### 在正式采集前冻结两个续写起点

先阅读[起点与出口复验](2026-12-23-x5-start-and-spamap.md)。准备批次同时保留第一个严格匹配样本和第一个差异样本。下方的 prepare 命令加 --baseline 得到普通样本回执，写入共用输入清单的 x5_baseline。未加该参数时生成新版变体回执，写入 x5_variant。两组缺失的输入不得登记为通过。

### 在正式采集前固定非 1 变体

在独立、空闲且已通过只读预检的授权环境执行一次准备批次。`repeat_x5_v2.ps1` 使用 `-PrepareVariant -Repeat 20 -Preflight $preparePreflight` 和全新 `-Scratch $preparation`。保存第一次不一致时的原厂工程及运行记录。准备批次不占用正式新建轮次。返回 1 时保留全部原始差异。专用校验器会核对所有轮次，要求首次差异为可核验的原厂显式非 1 缓存，写出侧为 1，数据库会话为 243。

```powershell
python -s -B tools/e3d/write_x5_seed.py prepare --source $preparation --preflight $preparePreflight
```

仅当该命令成功时才将输出 JSON 独立保存为 `$variantPin`，并在两套候选的共同输入清单中以 `x5_variant` 键保存同一对象。保留准备批次、原厂工程和摘要，重新进行两套正式预检和冻结。若准备批次没有合法变体，变体续写继续受阻。不能从正式轮次抽样、复制基准组、手工改写属性或沿用旧结果。

正式新建仍要独立采集 20 轮。即使 20 轮全部通过，续写也可以用 `-VariantSource $variantProject -VariantPin $variantPin` 指定准备批次的 `first-1/e3d/AvevaMarineSample`。采集前及复制后都重新核对工程文件、数据库与索引中的目标 BRAN。两套环境可共用原始准备工程，各自从同一输入创建独立副本并采集新的运行证据。

### X5 续写的原始证据

只在独立授权、空闲且所有输出已隔离的环境采集。运行 `tools/e3d/verify_cache_edits.ps1` 时同时传入 `-Preflight` 和 `-PreflightProject`，后者为预检使用的初始工程。普通组另传 -BaselinePin 并将 -Source 指向准备批次根目录，变体组另传 -VariantSource 和 -VariantPin。采集器在每次调用原厂前后核对预检与进程，保存 `preflight-sha256.json`。旧资料可以按原入口诊断，缺少标识不能用于新 G1。

在非系统盘的私有候选目录中分别导入两组完整的续写采集。`$edits` 为采集输出的根目录，`$id` 为独立保留的候选编号。`baseline` 对应 `first-0`，`variant` 对应 `first-1`。分别采集时按组传入各自的根目录。默认动作在 246 插入弯头前同步修改 TPOS 和 TDIR，247 删除后恢复原管尾。246 的正常状态有两个对象、三条空间记录，分别是支管键 1、弯头本体键 0 和出口管段键 1。在 245、247、248 核对弯头空间键已清空。`-OriginalGeometry` 用于重现原断连，不可作为正式 G1 正例。缺少变体时保留未执行状态，不得复制基准组凑数。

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
python -B -m unittest discover -s tools/mission -p 'test_check_write_*.py'
python -B -m unittest discover -s tools/e3d -p 'test_write_*.py'
```

合成记录曾复现两类误放行。两套环境对同一操作从不同会话起步，或在 246 的 CHECK CE 报出 E710 后仍声明工程通过，旧汇总仍可能两套各报 74 项通过。现在分别拒绝起点冲突和保留几何失败。合成记录只验证检查器。PREVSP 仍应指向本侧真实的上一会话，CACHID 仍逐条比较，不增加豁免。
