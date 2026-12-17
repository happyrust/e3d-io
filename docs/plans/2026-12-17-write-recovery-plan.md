# 写入开发计划 · 2026-12-17

校审基线为 `wp/project-write-next` 的 `7e3d319`。本计划依据[基线复现](../evidence/2026-12-17-write-review.md)、[W5 复审](../evidence/2026-12-09-w5-independent-review.md)和[项目写入验收计划](2026-12-08-project-write-next-steps-plan.md)制定。实施与测试已推进至 `9099f42`。详见[本轮验收记录](../evidence/2026-12-17-write-validation.md)。

**工程 CLI 已在 AMS 副本上完成八例实际提交和读回。** 报告目标必须是新文件。若提交或保存报告报错，先按[恢复指南](../evidence/2026-12-15-partial-commit-not-atomic.md)核实各库，切勿直接重放 `create_branch`。E3D 3.1 的实机验收仍待完成。

## 保留的写入顺序

- 主库先提交，对端按库号升序提交。每个库需要抬高桶计数器时按 [ADR 0003](../adr/0003-page-1-in-place-bucket-write.md) 先写并同步 page 1，再写并同步 page 0。保留写锁和会话位置复核。
- 多库提交可能部分成功。第一次提交报错后，继续清理未尝试提交的对端，保留所有失败原因。已尝试发布 page 0 的库必须先读回。单向策略不能忽略恢复错误。
- 现有提交按原有次序保留。每项修复先复现，再以原输入复验。下表按校审工作项归类，提交号用于追踪实现。

## 已交付的开发项

| 优先级 | 工作项 | 交付 | 验收依据 |
|---|---|---|---|
| P0 | 暂存和回滚 | `7e3d319` 保存原始尾部，汇总主库与对端清理错误 | [尾部回滚](../../tests/write_stage1_empty_session.rs)、[跨库故障](../../src/write/project/staged/tests.rs) |
| P0 | R1 报告保护 | `b0df081`、`5059922`、`09ed39b`、`6c82a28` 独占新建、拒绝危险路径、隔离多次运行 | [报告入口](../../src/bin/e3d-write/report.rs)、[单库 CLI](../../tests/write_stage6_cli.rs) |
| P0 | R2 发布后的报告错误 | `dfe22e9`、`5dc55ed` 先同步报告，再打印摘要，区分报告失败与事务失败 | [CLI 与恢复结果](../../src/bin/e3d-write.rs)、[工程故障注入](../../tests/project_write_cli.rs) |
| P1 | G2 几何和空间检查 | `a0d2d84`、`5b7f75f`、`90253d2` 分区判定检查日志，按分支和会话核对 SPAMAP | [离线日志与统计测试](../../tools/e3d/test_project_write_gate.ps1) |
| P1 | R3 只读恢复核对 | `f2eddd1` 至 `5797f14` 核对各库真实会话、追加页、归属与两端引用 | [核对命令](../../src/bin/e3d-descriptor/verify_recovery/mod.rs)、[恢复测试](../../tests/write_recovery.rs) |
| P1 | 批次与连接正确性 | `ec8ce75` 至 `51c77ce`、`8fc738d`、`c60f6f7`、`8880448`、`8bd52d2`、`6df5a10` | [结构与排序](../../tests/write_structure.rs)、[工程 CLI](../../tests/project_write_cli.rs) |
| P1 | 可重复验收 | `d7b006e`、`61e4e07`、`f6301f9`、`689b03c`、`551cb69`、`9099f42` | [工程门禁](../../tools/e3d/project_write_gate.ps1)、[八例提交与读回](../../tools/e3d/test_project_write_offline.ps1) |

### 报告与恢复

- [x] **R1**　两个写入入口都在执行操作前申请新报告。覆盖预演、解析错误、主库、对端、ops、目录、路径别名、硬链接、Windows 设备和 NTFS 流、后续分卷以及并发争用。已经存在的报告不覆盖。
- [x] **R1 调用方**　同一 Scratch 下的带前置步骤用例将报告和操作放在当次目录。预演拒绝或缺少输出时不提供回放输入。旧结果保留原哈希。副本标记不符、复制未完成、目录联接和恢复目标硬链接均拒绝。
- [x] **R2**　保存失败时保留操作结论、库号、会话号和核对所需字段。验证错误发生在预演、提交后、部分提交和回滚失败时的结果，并检查标准输出提前关闭。没有为进程崩溃引入跨库日志。
- [x] **R3**　显式指定工程副本根目录。核对追加页 SHA-256、前驱索引和页边界、合并历史、最终 BRAN、父 PIPE、HREF/TREF 和请求回写的 CREF。区分允许单向、主动不回写、未尝试、缺失和冲突。没有最终编号时只列待核实库。
- [x] **R3 失败路径**　覆盖主库结果不确定、首个及后续对端失败、会话前进、错误副本、旧报告和重新发号。重复读回不改库，对证据不足的情况返回非零。

### 写入与校验

- [x] **批次**　按实时事务解析 `attrs.NAME`、改名、撤销、排序锚点和层级。检查空 `set`、删除子树、二级引用和同批撤销。遇到 MDB 重名或候选库不可读时，拒绝按路由提示猜测目标。
- [x] **连接**　防止 `extra_attrs` 覆盖专用字段。在锁内核对最新会话，拒绝覆盖已占用的 CREF，首尾共用目标只回写一次。显式坐标、方向、孔径和直属管件位姿在预演及正式写入时都要校验。
- [x] **G2**　独立解析 BRAN 和 NOZZ 的 `CHECK CE` 区段，保留预期的未接尾端提示。错区段、重复、截断、几何诊断或缺少 NOZZ 清洁结论都不能通过。保留导航、CREF、SAVEWORK 和 SPAMAP 检查。
- [x] **X3 离线**　完成 A、B、D 八例，逐库核对会话、分支、连接和哈希。对拍要求两份基线相同，每库只有一次业务写入，允许 E3D 随后增加一次退出元数据。七域统计不完整或类型错误时判为不可判定。
- [x] **X5 离线**　在相同父管下核对五种批次和两种带 ELBO 的对照，记录显式 CACHID 和头字 10。结果见[实验记录第 9 节](../evidence/2026-12-14-x5-empty-bran-cachid-design.md)。
- [x] **离线回归**　`9099f42` 全量 180 组，1,437 项通过、0 项失败、35 项默认忽略。前后各 575 份样本哈希一致。另行执行的 AMS 缓存刷新测试、指定目标的严格 Clippy、优化版八例、故障对照及解压包单库写入均通过。
- [x] **下游**　用依赖树核实候选路径后检查 `e3d-model`、`e3d-sdk`、`e3d-studio` 和 `gen-model` 中的 `aios-database` 库。保留原有锁文件。

## 下一阶段与验收条件

按以下顺序补齐实机证据。每次实机检查前后都要核验冻结样本。启动失败、超时、标记缺失或证据不全的用例保留为不可判定。

1. [ ] **P0 · 验证 E3D 运行环境**。使用可正常初始化且已获授权的 E3D 3.1 原厂安装。先单独调用[运行时预检](../../tools/e3d/project_runtime.ps1)中的 `Assert-ProjectWriteRuntime` 检查 `des.exe`、`core.dll` 以及存在的 `Startup.dll`、`E3DNativeFixup.dll`，记录版本、签名和 SHA-256。核实 AMS 工程变量只指向本次副本，确认没有其他设计会话。
2. [ ] **P1 · 实机读回**。在空目录运行工程门禁，去掉 `-Offline`，用 `-E3dInstallDir` 指向已预检的安装目录。核对 BRAN、ELBO、NOZZ 导航与双向引用、各自的检查区段、SAVEWORK 后的描述和 SPAMAP。保留原始日志。若增加 GUI 路径，另用 `-IncludeGui` 在新副本执行。
3. [ ] **P1 · X3 七域对拍**。用 `-InstallDir` 指向同一安装目录。先运行 [A 的单成员场景](../../tools/e3d/parity_cases/project/a-wide-pipe-1-member/)，核实唯一运行标记、退出码和会话，再串行执行 A 的另外三例及 [B、D 四例](../../tools/e3d/project_parity_cases/)。每例用独立目录，记录两侧起止哈希以及 `session/page0/base/elements/record/table/page1` 的原始与未豁免差异。对 [X3-R1](../evidence/2026-12-09-x3-project-apply-parity.md) 先比较前置 PIPE 的属性顺序，再判断新建 BRAN 的差异。
4. [ ] **P2 · X5 实机触发条件**。取得 X3 空分支与带成员对照后，依次运行 V1、V2、V2h、V3a、V3b。若 V3a 和 V3b 均无显式 CACHID，再做跨会话删除。保留原始记录。仅在能重复触发且有反例约束时改变写入规则，禁止硬编码观测值或扩大豁免。
5. [ ] **合入前复核**。复查实机差异和未判项，确认跨库部分提交的恢复路径与下游匹配。版本发布、GUI 全流程与自动补写不在本轮交付范围内。

## 复验入口

在仓库根目录用 PowerShell 7 运行。[验收记录](../evidence/2026-12-17-write-validation.md)提供副本门禁、八例正式写入、恢复核对和全量回归的独立命令。

```powershell
$env:E3DIO_SAMPLES_AMS000 = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000'
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline --no-fail-fast
pwsh -NoProfile -File tools/e3d/test_project_write_gate.ps1
pwsh -NoProfile -File tools/e3d/test_project_parity_fixtures.ps1
pwsh -NoProfile -File tools/mission/status-matrix.ps1
pwsh -NoProfile -File tools/mission/compare-doc-xrefs.ps1
pwsh -NoProfile -File tools/mission/check-samples.ps1
git diff --check
```
