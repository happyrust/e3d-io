# 取证：N5 阶段 6 项目写门禁首跑（仅 CLI 默认路径）

日期：2026-12-09
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N5
脚本：`tools/e3d/project_write_gate.ps1`（默认仅 CLI；`-IncludeGui` 才跑 `e3d-studio`）

## 环境

| 项 | 值 |
|---|---|
| e3d-io HEAD（改前基线） | `f3aa55b`（`wp/project-write-next`） |
| 冻结样本 | `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`（575 文件前后校验一致） |
| 工作沙箱 | `D:\e3dio-ams-gate`（只向 `--root D:\e3dio-ams-gate` 运行 `project-apply`） |
| 真机 E3D 3.1 | `E:\reverse\e3d\shadow_e3d31_gen_model_test`，经 `run_ams_c_entrymacro.bat` 启动 |

## 1. 脚本重构要点（实测）

- 按决策 Q2 默认仅执行 CLI 链路；仅在传入 `-IncludeGui` 时才检查、编译与运行 `vendor/e3d-studio`。
- 将 `-OriginalProject` 默认指向冻结样本 `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`，跑前跑后各调用一次 `tools/mission/check-samples.ps1`（`575/575`），并把 `project-apply` 的 `--root` 收敛为仅 `$WorkRoot`。
- 自动优先使用 `E:\Rust\.forge\bin\forge.exe` 构建 `e3d-write` 与 `e3d-descriptor` 并通过 `cargo metadata` 解析输出目录。
- 修复 Step 2 基线会话查询（原 `e3d-descriptor header` 为无效子命令，改为 `sessions --db $db7999` 取最大 `sesno`）。
- 修复 Step 5 写入模式哨兵锁偏移：由原误填的 `0x7FFFFFF6FFFFFFFF`（`FHLOCK BRIEF`，按实证不阻写）改为 `0x7FFFFFF2FFFFFFFF`（`FHSWIT QXMO` 写锁）。
- 修复 Step 7 `spamap-check`：补齐 `/ALL` 全部 6 个 `CATA` 库，严格校验证顶层 `errors == 0`、`catalogue_unreachable == 0` 与各分支字段 `counterexamples == 0`。

## 2. 门禁各步实测结果

`pwsh -NoProfile -File tools/e3d/project_write_gate.ps1` 全程退出码 `0`：

| 步骤 | 内容与对象 | 实测结果 |
|---|---|---|
| 冻结样本前检 | `check-samples.ps1` | `575` 个文件校验通过（`23.3 s`） |
| Step 1 | CLI 新建空 `BRAN /GATE-CLI-EMPTY`（`24384/26731`，`ams8000` 会话 `1215`） | 退出 `0` |
| Step 2 | CLI 新建拟合 `ELBO` `BRAN /GATE-CLI-CONN`（`24383/101743`、`ELBO 24383/101744`，`ams7999` 会话 `243`）+ 跨库连接 `NOZZ =24381/57710`（`ams7997` 对端提交 `1` 笔） | 退出 `0` |
| Step 3 | CLI 旧基线并发合并 `BRAN /GATE-CLI-MERGED`（`24383/101745`，`ams7999` `--base 242` -> 会话 `244`，`merged_onto = 243`） | 退出 `0` |
| Step 4 | GUI `e3d-studio` | 按默认跳过（未传 `-IncludeGui`） |
| Step 5 | 写入模式哨兵锁 `0x7FFFFFF2FFFFFFFF` 拒写检查 | 拒绝写入，锁定前与释放后 `ams8000_0001` SHA-256 完全一致 |
| Step 6 | 真机 E3D 3.1 TTY（`des.exe`）回读、改属性 `DESC 'E3D-GATE-TOUCHED'`、`SAVEWORK` 与 `CHECK CE` | E3D 退出码 `0`；`NAV-*-ERR`/`CHECK-*-ERR` 为 `0`；`NOZZLE =24381/57710` 输出 `*--* NO DATA INCONSISTENCIES *--*` 与 `Cref /GATE-CLI-CONN`；`Hstube /UAC1/CPP00124:P,65`、`Hbore 65mm`、`Hconnect FBD`、`Lhead true`、`Spref /UAC1/CPE00508:EL,65,65`；`SAVEWORK` 成功写回 `Description E3D-GATE-TOUCHED` |
| Step 7 | `e3d-descriptor spamap-check --rules confirmed`（对 3 个新建 `BRAN`，挂 6 个 `CATA` 库） | 顶层错误 `0`、`catalogue_unreachable = 0`、所有反例数 `0` |
| 冻结样本后检 | 受保护 DB SHA-256 + `check-samples.ps1` | `575` 个文件全部无变更（`14.0 s`） |

关于 Step 6 中 E3D `CHECK CE` 对三个实验分支的几何提示（实测输出）：

- `/GATE-CLI-EMPTY` 与 `/GATE-CLI-MERGED` 无成员、无连接引用，E3D 输出预期的 `A 10` / `B 10` / `C540`。
- `/GATE-CLI-CONN` 尾端未连接输出预期的 `B 10`；其 `ELBO =24383/101744` 因脚本初版写死的示例位置 `(10800, 9341.29, -4004.8)` 与朝向 `ori=(0, 0, 0)` 未与 `NOZZ =24381/57710`（实际夹角 `124.000` 度）及尾端对齐，E3D 输出 `D410 BAD ARRIVE GEOMETRY` 与 `E710 BAD LEAVE GEOMETRY`。对端 `NOZZLE =24381/57710` 本身为 `*--* NO DATA INCONSISTENCIES *--*`。

## 3. W5 审查加固与四门控全量回归（实测）

基于审查意见（`H1`–`L3`）与 Option B 几何对齐修改后，补充以下实测：

- **Step 2 `cli_conn`（`/GATE-CLI-CONN`、`24383/101743`）几何与 `SPAMAP` 收口**：
  - 将 `ELBO =24383/101744` 对齐到 `NOZZ =24381/57710` P1 出管方向（`pos = [9206.157046952863, 10170.327880591003, -4004.8]`、`ori = [0, 0, 124.0]`、`tail = [8377.119474397821, 9611.134977120256, -4004.8]`、`dir = [0.8290375725550416, 0.5591929034707469, 0]`）。
  - E3D `CHECK CE` 不再输出 `D410`/`E710`（仅余显式尾端预期的 `B 10 TAIL REFERENCE NOT SET`，对端 `NOZZLE =24381/57710` 仍为 `*--* NO DATA INCONSISTENCIES *--*`）。
  - `cli_conn.report.json` 记录写入 `3` 条 `SPAMAP` 记录（`authored_elements = 2`）：`BRAN 24383/101743`（`k=1` Head `FTUB`）与 `ELBO 24383/101744`（`k=0` 与 `k=1` Leave `FTUB`），严格通过 Step 7 的 `entries >= 2` 与 `spamap-check --rules confirmed`（所有分支与顶层项 `waiting = 0`、`counterexamples = 0`）。
- **四项真机 E3D 3.1 门控顺序实测（均退出码 `0`）**：
  - `tools/e3d/project_write_gate.ps1`：`[gate] PASS: CLI-only + E3D 3.1 readback/CHECK/SAVEWORK + SPAMAP + Lock + Original SHA-256 unchanged`（前后 `check-samples.ps1` 均 `575/575`）。
  - `tools/e3d/project_parity.ps1 -Case tools/e3d/project_parity_cases/b-fitted-bran-spamap -Scratch D:\e3dio-parity-w5-b`：`ams7999_0001` 会话 `243/243`，`base 0/0`、`elements 0/0`、`record 0/0`、`table 0/0`、`page1 0/0`。
  - `tools/e3d/write_gate.ps1 -Project D:\work\plant-code\e3d-io-samples\AvevaMarineSample -L3Exe D:\work\plant-code\incr-live-20261203\tools\bin\l3_suite.exe -RefreshCopy`：`all PASS`（`Q0`–`Q16e`，总计 `285.99 s`）。
  - `tools/e3d/alternate_write_gate.ps1 -Rounds 3 -Project D:\work\plant-code\e3d-io-samples\AvevaMarineSample -L3Exe D:\work\plant-code\incr-live-20261203\tools\bin\l3_suite.exe`：`all PASS`（`T4a`/`T4b`/`T4c` `11` 个连续会话 `1214..1224` + `Q15`）。
- **离线全量与仓库一致性校验（实测）**：
  - `forge.exe test -- --test-threads=4`：`178` 组测试、`1348` 通过、`0` 失败、`35` 忽略。
  - `cargo +stable clippy --lib --tests --bins --examples`：退出码 `0`（无本分支新增告警）。
  - `tools/mission/status-matrix.ps1`：`PASS status matrix`（`68 rows, 93 cases`）；`tools/mission/compare-doc-xrefs.ps1`：`missing=0`（4 份文档）；`tools/mission/check-samples.ps1`：`575/575` 完整无改。
