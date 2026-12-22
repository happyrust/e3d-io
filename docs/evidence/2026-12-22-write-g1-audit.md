# G1 逐库清单与本地写出例程核对

**两套环境预检均为 BLOCKED。每套 74 项业务比较均为 NOT_RUN。** 当前仍有 5 个设计进程，原受控启动器缺失，第二套环境未取得独立授权预检记录。没有接管设计会话，也没有对正式工程执行写入。

## 清单与版本

本次使用[集成验证](2026-12-22-write-integration.md)的同版写入器和读取器，两套环境共用 Rust 源码、schema、原始输入和比较规则。新的检查器在 tools/mission，它与两份采集工具的摘要另行绑定。原清单与历史比较结果单独保留。

原清单每环境包含一项预检和 53 项业务场景。此次将预检单列，将换向及改回的六个快照拆到两个库，将五种工程操作按两种输出模式和两个库拆开。每环境业务比较由 53 项增加到 74 项。原清单的结果不转入新清单。两套环境分别固定不同的核心库，不能把两份原厂结果合并为一份完整运行。

| 场景 | 每环境份数 | 独立比较单位 |
|---|---:|---|
| 空 BRAN 新建 | 20 | 7999 从 242 保存至 243，每轮独立副本 |
| 新建后续写 | 10 | 基准和变体各五次，分别为 244–248 |
| 设备平移 | 8 | 累计 50、100、25、0 mm，7997 为 525–528，8000 为 1216–1219 |
| 改接偏移 | 4 | 首尾各一次，7997 为 525，8000 为 1216 |
| 换向和改回 | 12 | 两端各创建、换向、改回，7997 为 524–526，8000 为 1215–1217 |
| 工程操作 | 20 | 首尾断连、删除支管、删除管道、多支管移动，各做副本和隔离原地提交，分别核对两库 |
| 合计 | 74 | 预检独立记录。两套环境共 148 份业务比较 |

本次只固定磁盘文件并核对结果可迁移性。下列两个编号属于预检受阻的清单。环境可用后带上真实预检输出，重新冻结并保存新的候选编号。不能修改已有清单补录预检。

| 环境 | 逐库清单编号 | core.dll SHA-256 |
|---|---|---|
| 主环境 | `01d5efcc04dd3c83f2a2324d24a29ab5a36f0e617680281bc963fc1bc4815caf` | `a6cf7129eace0d277ed877804109cd60322bdd7d0c62bb39ec94a05e97953c4f` |
| 第二环境 | `a5b10c21a510ae3c0a10aa78f4749659a7766beb907e87bfd79e174febb03e81` | `55a6d2e5733c2b325b5effb3a1bba72a40010f13f41add4013a15d00d83e10ee` |

## 复核步骤

全部命令在仓库根目录执行。按[运行约束](../../tasks/plan.md)确认临时目录、缓存、日志和所有输出均位于独立非系统盘目录，确认没有映射、联接或回退。各次冻结使用全新目录。目录包含私有原厂组件，保留在授权机器上。仅传递脱敏结果、脚本及摘要。

1. 先在空闲的授权环境执行 `tools/e3d/test_x5_runtime.ps1`，使用隔离的崩溃报告目录和受控启动器。调用原有 `Assert-X5Preflight` 逐项核对原始文件。核对 `preflight.json`、`inputs.json` 和 `read.log` 中的非重复标记、会话 242、对象 24383/66458、PIPE 及退出码。保存实际加载模块的独立证明。原厂安装一次只能运行一组操作。
2. 以下示例的 `$inputs` 和 `$schema` 为本次冻结的两个 JSON 清单，`$bin` 为两条 CLI 所在目录。省略 `--preflight` 时只能准备受阻清单。对两个环境分别执行，固定各自的候选编号。带预检的清单只允许使用这次预检的程序和输入。

```powershell
python -B tools/mission/check_write_g1.py freeze --env primary --folder $primary --install $installA --writer "$bin/e3d-write.exe" --reader "$bin/e3d-descriptor.exe" --schema $schema --inputs $inputs --preflight $preflightA
python -B tools/mission/check_write_g1.py freeze --env secondary --folder $secondary --install $installB --writer "$bin/e3d-write.exe" --reader "$bin/e3d-descriptor.exe" --schema $schema --inputs $inputs --preflight $preflightB
```

3. 严格按 `manifest.json` 中的 `expected` 逐项采集。先由各专项核对原厂重开、接手保存、工程检查、对照来源和原始会话，再用 `python -B tools/e3d/write_candidate.py record --bundle $folder --result $record` 登记。每条 PASS 除[通用证据字段](../write-integrity.md)外，提供整数 `dbno`，比较文件中的两份输入均须保留原库文件名。工程变更另附 `operation_id` 和整数 `prior_session`。同一操作两库共用操作号，副本和隔离原地操作号不同，起始会话逐库相同。平移必须比较 CLAIM 和 SPAMAP。单独保留工程状态、现场原件和授权记录。
4. 在可迁移目录中重算，候选编号取自冻结时的独立记录。返回 0 表示两套清单的原厂比较都通过，1 表示已确认失败，2 表示证据不足或矛盾。重复比较、同一路径自比、错版本、错会话、漏库或整套缺轮都会阻断。需要同时复核两份清单，不能只看单份 `write_candidate.py verify` 的输出。

```powershell
python -B tools/mission/check_write_g1.py verify --primary $primary --primary-id $idA --secondary $secondary --secondary-id $idB
python -B -m unittest discover -s tools/mission -p 'test_check_write_*.py'
python -B -m unittest discover -s tools/e3d -p 'test_write_*.py'
```

这一步检查覆盖范围、摘要与已登记的证据。它不会启动原厂程序，无法凭声明证明原厂身份或取代工程检查、恢复演练和实际存储故障验证。合成输入只用于检验工具。G1–G3 与正式交付条件继续见[阶段任务](../../tasks/todo.md)。

## 例程和安装验证

[例程索引](../write-routine-coverage.md)与主环境的 70 对名称逐行匹配。31 对存在局部实现，18 对仅找到相邻机制，21 对没有已确认的等价入口或未开放。43 个不同的定向测试均在同一份完整 release 日志中找到，并核实了测试文件、函数和 1–23 各存储类型的矩阵条目。类型 14 的 UDA 表单独列出。各项历史证据保留原状态。不能把这个统计换算成原厂接口的完成率。

上轮软件包 42ce20cbb035 的双库接续记录单独保留。新版包的 SHA-256 见同目录 archive.sha256，解压后各入口重开、提交和双库恢复的外部报告分别见 smoke.json 和 project-interop.json。只有报告中的包摘要、候选编号和实际文件相符时，才可归于本次运行。恢复副本仅含参与库。
