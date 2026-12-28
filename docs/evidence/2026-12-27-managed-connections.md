# 受管连接发布与恢复 · 2026-12-27

**结论：隔离工程的软件验证通过，G1 原厂验收仍为 BLOCKED。** 本次只扩展 Rust 和 CLI。发布不是跨库原子事务，不能据此批准生产写入。原来的 project-apply 及绑定未切换协议。使用说明与恢复步骤见[写出安全](../write-integrity.md)，采集变化见 [G1 证据准入](2026-12-27-g1-admission.md)。

## 范围与实现

| 工作项 | 结果和依据 |
| --- | --- |
| W01 基线 | write-develop 工作区，起点 d9d66cf0c04d0f50f22037349f6ded2589439a5e。旧版首、尾端改接都能复现主库重复参与。完整工程、输入、版本与本轮候选分开固定。 |
| W02 参与库 | [Participants](../../src/write/project/participants.rs) 把同库 CREF 放回主事务。原、新管嘴同在主库、主到外、同一外库、两个外库、外到主，首尾端各跑五种。主库只发布一次，多对端按 DBNO 递增。 |
| W03 兼容路径 | [旧发布器](../../src/write/project/staged.rs) 不再把日志异常报告成未尝试对端的提交错误。保留操作号、阶段、库号、路径及已提交与未尝试清单。最后确认失败仍属不确定。真实 Windows 锁阻断报告落盘后可从 stderr 取证，[测试](../../tests/project_report_fallback.rs)同时检查错误阶段与未确认回执。 |
| W04 连接预演 | [ProjectConnection](../../src/write/project/equipment_move/connection.rs) 与原入口共用新建、改接草案；原工程只读，在参与库副本执行并重开。锁内重算计划，校验依赖、会话、文件身份、目录库顺序及备份空间。 |
| W05 发布 | [CLI](../../src/bin/e3d-write/project_connection.rs) 和 [发布器](../../src/write/project/equipment_move/persistence.rs) 支持整管、支管及管嘴改接，每项都跑新副本与显式原地提交。新副本保留全部文件创建时的身份，暂存前和改名后复核。 |
| W06 恢复 | [计划校验](../../src/write/project/equipment_move/connection/receipt.rs)、[独立读回](../../src/write/project/equipment_move/connection/readback.rs) 和 [恢复](../../src/write/project/equipment_move/restore.rs) 共用 project/5 判定。核实前后端口、成员、实际引用、管段与空间记录。参与库恢复与完整工程恢复只写新目录。 |
| W07 证据与下游 | 离线准入、集成回归、绑定兼容和开销已核对。原始 SDK 两项失败；两套 E3D 原厂运行均未开始。 |

### 关键反例

- [两种发布与篡改测试](../../tests/managed_connection.rs)：旧计划遇依赖漂移时拒绝。分别改写改接端、端口、旧几何、预期读回、追加页数、备份字节数、工程字节数或目录库身份并重算文件名摘要，均在建日志、改源库之前拒绝。另覆盖重复 JSON 键、缺少原地确认、单向引用、重复提交、损坏备份、日志断尾、三通 P3。
- [同库和混合库](../../tests/reconnect_local.rs)：两种入口各实写 10 次改接，检查双方引用、会话只推进一次、非参与库不变。旧入口还通过报告和日志分别核验。
- [进程中断与 I/O 故障](../../src/write/project/equipment_move/interruption/managed.rs)：页 1 已同步但页 0 仍为旧会话时报告 bucket_synced。新目录已可见但最终确认未落盘、改名后 SCB 文件被同内容替换，两者都保留输出且不允许恢复或重放。日志缺尾时不得相信未确认的数据。

## 本轮结果

| 同一候选的测试 | 结果 |
| --- | --- |
| Rust release 默认 | 200 组，运行器 1,629 通过、0 失败、61 忽略。6 项 DRAFT 和 1 项 SPAMAP 缺输入后提前返回，实际通过 **1,622**。两份 TTY 抽样清单已放入隔离构建树。 |
| 单独补测默认忽略项 | 受管命令 5、混合库 1、连接保护 9、恢复与故障 3、其他工程与会话 6，共 24 项。另有默认已跑的参数和改接测试，不能重复累计。 |
| 联动 | 327 个检查点：复杂几何 30、多库 53、跨库 52，同库与跨库各 2/4/8 条支管共 126，嵌套同轴和异轴旋转各 33。目录库同内容替换仍按原诊断拒绝，未放宽断言。 |
| 离线工具 | 阶段工具 153、写出工具 117、PowerShell 运行控制 76、状态矩阵 68 行通过；Clippy 全目标 -D warnings 通过。 |
| 旧连接 | 57 个故障场景通过，分别覆盖支管、整管、改接。 |
| SDK 原始 | 默认 48 通过，补测 2 通过。S03 和 S04 **FAIL**，共 15 处差异，原始黄金值以 1198 为起点，实际为 1214。未修改黄金值。 |
| 绑定兼容 | 独立 1214 补充对照 13 通过；C ABI 10 通过且公开头不变；Python 35、C# 21 通过，绑定使用 1214 补充对照及同版原生库。不替代原始 SDK 或原厂验收。 |

以下按独立核验脚本复算。列数表示预期的故障后状态，**不是**将故障当作保存成功。原像恢复列按一次双库输出算一对。完整恢复另外逐文件比对，受管整管部分发布、断连部分发布、设备平移部分发布各还原 503 个文件。

| 场景 | 总数 | not_committed | partial | indeterminate | verified | 原像恢复对 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 断连与平移中断 | 40 | 16 | 6 | 16 | 2 | 16 |
| 返回的存储错误 | 12 | 4 | 4 | 4 | 0 | 8 |
| 受管连接，含副本可见窗口 | 20 | 5 | 4 | 10 | 1 | 9 |

所有状态均禁止自动重放。受管 5 个未发布场景中，有 1 个在主库备份后中断，备份集尚未确认，因此也不能恢复。其余 4 个、4 个部分发布以及 1 个完整确认场景可恢复。状态不明只允许只读诊断。

## 开销

同一份 503 文件工程，每次新建独立副本，尾端从 24381/57801 改接到 24381/57803。两种路径交错各 3 次，每次独立核验，检查源工程不变且仅两个参与库发生变化。剔除测试搭建，以下分别取进程耗时、峰值工作集与 Windows 进程读取字节数的中位数。另有并行磁盘任务，读取量包含缓存及其他 I/O，不能视为物理读盘量或性能承诺。

| 步骤 | 秒 | 峰值工作集 MiB | 进程读取 GB |
| --- | ---: | ---: | ---: |
| 旧 project-apply | 5.734 | 173.7 | 3.54 |
| 旧日志独立核验 | 2.196 | 177.1 | 3.07 |
| 受管预演 | 9.914 | 186.3 | 11.03 |
| 受管原地提交（含重新预演） | 15.555 | 186.2 | 18.08 |
| 受管独立核验 | 5.876 | 183.6 | 7.51 |

工程输入 4,191,350,784 字节，参与库备份 135,243,776 字节，计划约 119 KB。预演、提交、核验的耗时不能当作单次提交耗时直接比较。后续优化应先量化重复读取，不能以放弃身份核对、独立读回或备份换取速度。

## 输入与可复验性

- 历史 575 项冻结为 **BLOCKED**：当前 544 项匹配，AMS 30 项不同，phase3/MANIFEST.tsv 缺失。用独立本地输入验证，未重录冻结。前后差异列表相同；另核对 619 个输入文件、453 个原始 AMS 工程文件、503 个准备工程文件，摘要均未变化，三组范围有重合。原始 7997/8000 会话 531/1214；准备工程 532/1215。
- 候选以未提交工作区构建。write_candidate.source_state 摘要 `c6614d855040c77d6938383d1eae4b4723830e7b2bf323e504dff61bf500ad87`。验收清单含 1,112 个输入，含构建后补充复验的两个恢复核验脚本，SHA-256 `da30e386b5d90c0b3dc4f540d6939540f40a7c618ce03f70c8a0144be8c6f50a`。
- e3d-write.exe `a3191ca2edf97bbd148e007bfe24240a5f2ca12ea2b7e0cf22a440fe955e1e2b`；e3d-descriptor.exe `c13f81219105411451e450862d42608ea43c7d6629cdb6ddcc0fe48c7adfd17e`。准备工程规范清单 `4194e0c7c002797f77613efea2f8abf2a466d24cbfa6175cb71cdecc7a3265d2`。
- 邻仓基线：attlib e1fc4e58adb2、model f622b4499694、sdk 5b2164b11dea、ffi 6c374a4a016d、bindings 2d92c9faf3f3。私有证据包 write-local-evidence-20261227.zip，SHA-256 `3abb701fc38136831b44d91975b5774926da000c85190779dcb0bbe721413e57`，含本机路径和测试数据标识，不应对外发布。

复验前在非系统盘隔离工程、临时目录、构建、用户目录、缓存和日志，显式设置 E3DIO_SAMPLES_AMS000、E3DIO_SAMPLES_TES000、E3DIO_WRITE_FIXTURES、E3DIO_EQUIPMENT_MOVE_ROOT 和 CARGO_TARGET_DIR。完整工程需含已建立的 /IO-EQUIP-065/B1 及 AMS、ACP、SCB。下面的最后一条命令用解包目录中的三个单测原始日志和预先固定的工程清单复算，不要传入拼接的多组日志。

```powershell
cargo test --release --locked --offline --no-fail-fast -- --nocapture --test-threads=2
python -I -B tools/ci/write_tests.py connections
python -I -B tools/ci/write_tests.py managed
python -I -B tools/ci/write_tests.py evidence
python -I -B tools/mission/check_write_recovery.py "$logs/final3-interrupted_project_publication.log" --storage-log "$logs/final3-publication_storage_faults.log" --managed-log "$logs/final3-interrupted_managed_connections.log" --project-manifest "$logs/prepared-manifest.json"
```

## 尚未验收

[原厂准备条件](2026-12-23-write-readiness.md)只做了只读检查。7997 要求原始会话 523，所给目录实际为 531；未提供受控启动器和独立 X5 基线、变体；WER ReportArchive 仍在系统盘。未启动原厂、未确认许可，两套各 74 项共 148 项 NOT_RUN。历史 CACHID / PREVSP 差异保留。物理断电、实际介质故障和在线并发不属于本轮验证。
