# 写出恢复与验收复核

本轮仅用于隔离工程。**正式发布仍受阻。** 两套原厂环境各有 74 项业务比较未运行。旧版回放、合成反例和本地工程测试分别计数。

## 恢复命令的修复

对上一版发布程序实际替换刚发布的 SCB 通信文件。替换前后内容相同，文件身份已改变，旧程序仍返回成功。另一次在参与库发布后改动数据库末尾一个字节，旧程序报告了发布前拒绝。

新版在创建副本时按相对路径记录每个文件的身份。发布前和发布后都打开工程，核对预演清单、参与库会话及全部文件身份。只导出参与库时同时核对数据库和回执。写出计划原有的设计库身份格式保持不变。

| 恢复时刻 | 退出码 | 处理方式 |
|---|---:|---|
| 输出已核实 | 0 | 在隔离目录检查连接和历史会话，保留原现场 |
| 发布前拒绝 | 1 | 根据原因核查输入和新输出目录 |
| 已发布但复核失败 | 2 | 保留原现场和新输出，人工核查日志，禁止自动重放 |

两次旧版故障均在当前发布版返回 2 和 `indeterminate`。额外文件反例同样返回 2。三个反例均检查原目录、双库待恢复标记、备份目录和日志未变。测试内还验证了发布后用相同字节替换 `restore.json`。检查覆盖到发布后复核完成为止，不能防止用户随后修改输出。

## 实测结果

| 检查 | 结果 | 验证包中的文件 |
|---|---|---|
| Release 回归 | 195 组，1,583 项正常返回，0 失败，7 项缺输入提前返回，实际完成 1,576 项 | `checks/release.log` |
| 默认忽略的 44 项 | 42 项另跑通过，2 项缺输入。包含 34 项扩展、2 项 COMM、5 项工程专项和 1 项中断测试 | `checks/ignored-final.json` |
| 平移 | 跨库 52/52，同库 49/49。两者只有 7997 和 8000 变化。同库使用独立固定的起始会话 531 | `checks/cross/summary.json` 和 `checks/same/summary.json` |
| 原像恢复 | 40/40 个切点。未提交 16、部分提交 6、无法判定 16、完整确认 2。恢复 16 组参与库，完整工程恢复两次 | `checks/final-recovery.json` |
| 独立命令行演练 | 恢复完整工程 2,499 个文件，7997、8000 回到 532、1215。重新预演成功。四种已有或重叠路径均拒绝 | `checks/standalone-full.json` |
| 工程写入 | 8 个案例全部提交并读回。另核实旧版本合并、SPAMAP、写锁拒绝与原库摘要 | `checks/ams-offline/summary.json` 和 `checks/project-gate-actual.log` |
| 恢复异常 | 11 种日志与数据库状态，1 个正常对照及 31 个重算校验和的矛盾记录。另拒绝 13 个中断日志变异 | `checks/journal-replay.log` 和 `checks/proof-negatives.json` |
| 真实集合 | APS、ZDJ 各 6 库，合计 527 个集合和 2,352 个索引键。9 组不相交、12 组同键并发 | `checks/extra-logs/write_stage2_tables.log` |
| 管嘴改接 | 本地新建工程分别构造首尾偏移。短段拒绝且源库不变，合法旋转保存并撤销 | `checks/rotate-local.log` |
| 验收工具 | 50 项任务检查、54 项写出证据检查、29 个 PowerShell 预检反例。严格 Clippy 和库文档通过 | `checks/mission-complete.log`、`checks/tools-complete.log`、`checks/preflight-final.log` |
| 工作会话 | SDK 5、C ABI 2、安装后 Python 6、NuGet 3，均通过。231 个 v2 导出在头文件、P/Invoke 和 DLL 一致 | `checks/test-zip.log` 和 `checks/bindings18-exit.txt` |
| 能力核对 | 70 对例程中有 31 对局部实现、18 对关联、21 对待实现。43 个定向测试都在新日志中。能力矩阵复核 68 行和 93 个历史案例 | `checks/inventory-current.json` 和 `checks/matrix-status.log` |

以上数字包含不同测试入口及重复覆盖，不能相加作为通过率。补跑的独立 429 库有 789,770 个键，历史记录有 789,831 个键。两个批次不能互换。图集往返对 881 个 Plant 和 1,885 个 Marine 文件通过，不能代替独立导出清单的比较。编码诊断要求 `E3DIO_ENCODING_REPORT_DIR` 指向新的空目录，使用新建文件方式写入四份 TSV。

## 两种 SDK 输入

原始 12 个业务场景在现有数据库上，Rust、Python 和 C# 各有 10 个通过。S03 的预期回执为 1198 和 1199，实际为 1214 和 1215。S04 原始历史截至 1198，现有历史截至 1214。原始文件、原库与比较容差均未改动。C# 消费项目运行文档测试时用 `-p:CopyDocumentationFilesFromPackages=true`。实测 XML 与 NuGet 内文件逐字节一致。原始结果见 `checks/conf-rust.log`、`checks/conf-python.log` 和 `checks/conf-csharp-recheck.log`。

本地补充对照仅适用于摘要 `885abaf1401f107e1ffee9b96ef3afcb7ba0b48c41c11f7e3cc841a2d41d9633`。用 [独立脚本](../../tools/mission/prepare_write_1214.py) 直接读取 2,048 字节大端页、会话链和最近六个 ELEMENT 索引根，未调用 SDK 或写入器生成期待值。仅按该数据库生成独立的本地 S03 回执会话与 S04 历史计数。其余断言与其他十个场景保持原样。最近五步逐项比对 9 条变更。1210 插入 24384/26729、24384/26730，1212 删除两者。每步还有一条修改。

本地三语言重跑的结果为 Rust 13/13、Python 13/13 和 C# 21/21。包含场景清单及 C# 附加测试，C# 的数字已含三项工作会话测试。详见 `checks/local-*.log`、`checks/verified-1214/LOCAL-ONLY.json`。本地库保留的 1198 个历史会话、设备原位置和最后五步符合两个原始对照的只读字段。原始 1198 独立库的写入验收仍缺输入。

## 复验

在 Windows 非系统盘使用独立工作目录和缓存。设置并核实 TEMP、TMP、TMPDIR、构建及包缓存路径。使用本轮版本的检查器，在解压目录执行以下命令。检查器将恢复回执的操作号、原像、工程清单和替换反例与日志交叉比对。旧日志的文件计数仅保留作历史信息。

```powershell
python -I -B tools/mission/check_write_recovery.py checks/interrupt.log --project-files 2499 --project-manifest checks/local-created-inputs.json
```

要复验本地 1214 基线，在源码仓库将 `$db` 指向上文固定摘要的库，`$source` 指向原始 `e3d-model/docs/sdk-examples/conformance`，`$out` 指向独立的新目录。把新目录仅用于本地对照，不能写回原始目录。不要开启 `E3D_CONFORMANCE_RECORD`。

```powershell
python -I -B tools/mission/prepare_write_1214.py --db $db --source $source --output $out
```

原厂复验沿用 [G1 场景表](2026-12-22-write-g1-audit.md)。本轮增加以下要求。

1. 只读预检额外提供 `runner.pid` 和 `runtime.jsonl`。后者按行提供 `pid` 与 `macro`、两个 `module` 与 `sha256`、最后提供 `exit`。预检宏为 `read.mac`。固定的安装、读写程序路径与预检相符。
2. 每条通过记录另附 `runtime_log` 和 `pid_file` 两个含 `file` 与 `sha256` 的相对路径对象。检查实际进程报告中的两份模块摘要和退出状态。独立创建的记录不得共用进程证明。双库操作允许同一次启动覆盖两库。连续会话可复用同一条续写序列的进程记录。不同环境不能共用工程操作号。相同会话下，单侧输入路径复用也会拒绝。
3. 只有两套清单一起通过才能判定该次 G1 原厂比较通过。日志证明依赖受控采集的真实性，离线工具无法独立认证启动器、授权或物理存储设施。原厂模块、数据库和授权信息不随验证包分发。

## 尚未完成

- 按原冻结清单核对 575 项，仅 544 项匹配。缺 30 个 AMS 文件和 phase3 的 MANIFEST.tsv。已有工程与原冻结工程的 30 个不同文件单独记录。
- 严格模式下还缺六项默认 DRAFT 对照、一个大图对照和 SPAMAP 4.20 的 BOX 库。现有两份库的会话 648 均未找到该 BOX。另缺管嘴改接原厂首尾偏移副本。默认 7 项缺输入和 44 项默认忽略中的 2 项需要分列。
- 本次预检时发现 5 个运行中的设计进程，原隔离启动器缺失。两套环境各 74 项未运行。历史 PREVSP 为 5/8，CACHID 新建 15/20、续写 3/10。保留确定性逻辑、真实页号和原豁免表。见[历史差异](2026-12-22-write-parity-followup.md)。
- 当前测试覆盖进程中断和文件变异。无可销毁的独立存储故障设施证明，未执行物理断电、真实介质故障、原厂接手保存或 GUI 验收。跨库提交仍非原子操作。G1、G2、G3 保持未通过。

## 版本

工作树基于 `6c54f6ffcc235ad691d9caafcc16758233702e07`，包含未提交改动。原始日志和运行路径仅供内部复核。检查清单见 `checks/software-inputs.json`，决策记录见 `checks/decisions.tsv`。

| 项目 | SHA-256 或候选编号 |
|---|---|
| 写出源码和采集工具 | `c6af153ba874fef18c8f2425985c4584ed43eb045665beb89965f641ce6a3d2d` |
| 写入器 | `0c3ee4ac840822fbcb54762f96e9f764549e996b1b99550d40e33c4250cf1326` |
| 读取器 | `a71f60c324babf4f409c37ea70e7a489f88fedc31db965d886f2d61a54bf6128` |
| 主环境受阻候选 | `de43b0d11917443004b0e329d794ba1072bf68af5d98450f4b1ec25be470a7d2` |
| 第二环境受阻候选 | `1be6d34daf1d776d1bfcf62f14819a65d65d44f7e6383debac34dd0065e950cb` |
| 工程相对路径及内容摘要清单 | `011df339089172e6f3d8bf06729178364f6d46260c609630e1a431cc34100084` |
