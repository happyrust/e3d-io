# 写入校审记录 · 2026-12-17

检查范围为 `wp/project-write-next` 的 `6140393..7e3d319`，运行环境为 Windows。以下是代码核对与隔离实验结果。后续工作见[写入开发计划](../plans/2026-12-17-write-recovery-plan.md)。

**后续状态**　以下失败记录保留校审时的基线。报告保护、连接冲突、几何检查、跨库读回、批内名称和同批撤销的复验见[写入验收记录](2026-12-17-write-validation.md)。

## 已交付的行为

| 方向 | 已验证结果 | 回归入口 |
|---|---|---|
| 文件尾部 | 显式回滚与追加失败可恢复被覆盖的完整页和短尾。最新会话页号或分卷变化时停止改写 | [页写入](../../src/write/pages.rs)、[会话测试](../../tests/write_stage1_empty_session.rs) |
| 多库清理 | 对端回滚报错后继续清理其余库，保留原始错误及每个失败。两种对端策略都不能吞掉恢复错误 | [暂存与提交](../../src/write/project/staged.rs)、[故障注入](../../src/write/project/staged/tests.rs) |
| 报告与读回 | 报告区分主库结果待核实、部分提交和回滚失败。历史基线发号冲突时，按最终 BRAN `24383/101744` 读回名称，未沿用已占用的 `24383/101743` | [项目 CLI 测试](../../tests/project_write_cli.rs)、[人工核对步骤](2026-12-15-partial-commit-not-atomic.md) |

`7e3d319` 提交后在工作树根目录执行下列命令。6 组分别通过 754、9、13、10、8、3 项，共 797 通过，0 失败，2 项因需要已安装的 E3D 样本而忽略。随后在 `e4958fe` 执行 `cargo test --locked --offline`，179 组共 1,388 通过、0 失败、35 忽略，包含重新发号用例和文档测试。全量测试前后各校验了 575 份冻结样本，SHA-256 均与清单一致。下文的报告冲突和几何日志实验单独执行，未计入 Cargo 通过数。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline --lib --bin e3d-write --test project_write --test project_write_cli --test write_stage1_empty_session --test write_stage7_lock
```

## R1 · 报告会覆盖输入文件

[命令行入口](../../src/bin/e3d-write.rs) 的 `main` 在 `run` 或 `run_project` 返回后调用 `fs::write` 保存报告。这个调用在 `6140393` 已存在。数据库的暂存回滚已完成时，报告仍能再次截断同一文件。操作解析失败也会走这个出口。

下面每行使用新的临时库或重新复制的文件。测试前后比对 SHA-256，同时记录退出码和文件内容。JSON 长度会随临时路径变化。

| 隔离用例 | 退出码 | 观察 |
|---|---|---|
| `apply --dry-run`，独立报告 | 0 | 20,480 字节的库和 ops 均不变 |
| 同一预演，报告与数据库同路径 | 0 | 数据库变成 948 字节的 JSON |
| 同一预演，报告是数据库硬链接 | 0 | 原数据库也变成 JSON |
| 同一预演，报告与 ops 同路径 | 0 | 数据库不变，ops 被覆盖 |
| 无效 JSON，报告指向临时库 | 1 | `apply` 和 `project-apply` 均将临时库写成错误报告，后者甚至尚未打开工程 |
| 正式 `apply`，报告路径为已有目录 | 1 | 报告写入失败，但文件从 20,480 增至 32,768 字节。另用新库重跑，`e3d-descriptor sessions` 独立读回确认最新会话从 2 前进到 3。不能仅凭退出码重试 |

### 在临时目录复查单库预演

在工作树根目录用 PowerShell 7 执行。脚本只为本次探针新建数据库，不能将路径换成已有工程或原样本。校审基线会触发最后的保护断言。修复后独立报告应成功，冲突报告应拒绝，两个输入均应保持原哈希。

```powershell
$ErrorActionPreference = 'Stop'
cargo build --locked --offline --bin e3d-write
if ($LASTEXITCODE) { throw 'build failed' }
$target = (cargo metadata --format-version 1 --no-deps | ConvertFrom-Json).target_directory
$writer = Join-Path $target 'debug/e3d-write.exe'
$dir = (New-Item -ItemType Directory -Path (Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid().ToString('N')))).FullName
$db = Join-Path $dir 'scratch.db'
$ops = Join-Path $dir 'ops.json'
$report = Join-Path $dir 'result.json'
& $writer create --db $db --dbno 1234
if ($LASTEXITCODE) { throw 'create failed' }
[IO.File]::WriteAllText($ops, '[{"op":"insert","owner":"/*","noun":"SITE","name":"/PLAN-TEST"}]')
$before = (Get-FileHash -LiteralPath $db).Hash
$inputHash = (Get-FileHash -LiteralPath $ops).Hash
$flags = @('apply', '--db', $db, '--ops', $ops, '--no-dictionary', '--spatial', 'off', '--dry-run')
& $writer @flags --report $report
if ($LASTEXITCODE -or !(Test-Path -LiteralPath $report) -or (Get-FileHash -LiteralPath $db).Hash -ne $before) { throw 'control failed' }
& $writer @flags --report $db
$rc = $LASTEXITCODE
if ($rc -eq 0 -or (Get-FileHash -LiteralPath $db).Hash -ne $before -or (Get-FileHash -LiteralPath $ops).Hash -ne $inputHash) { throw 'unsafe report destination' }
```

在 `551cb69` 工作树上复跑上面的探针。正常预演退出 0，冲突报告退出 1，数据库仍为 20,480 字节。数据库和 ops 的 SHA-256 均未改变，另用 `e3d-descriptor sessions` 读回最新会话为 2。

### 多库交叉验证

AMS 的 15 个文件逐个复制到临时目录，确认副本与源文件身份不同，每轮还原主库和对端。`project-apply --dry-run` 在 PIPE `24383/66458` 下创建 BRAN，头端连接 NOZZ `24381/57710`，要求回写 CREF。三轮均返回 0，报告均为 `dry_run=true`、`error=null`。

| 报告位置 | 主库 7999 | 对端 7997 |
|---|---|---|
| 独立 JSON | 61,542,400 字节，哈希不变 | 79,020,032 字节，哈希不变 |
| 对端副本 | 哈希不变 | 2,386 字节的 JSON |
| 主库副本 | 2,386 字节的 JSON | 哈希不变 |

源文件未作为写入目标。实验后 `tools/mission/check-samples.ps1` 核对 575 个冻结文件全部通过，未发现额外文件。

## G2 · 连接几何诊断没有影响门禁结论

将 [project_write_gate.ps1](../../tools/e3d/project_write_gate.ps1) 中从 `foreach ($logText in $ttyLogs)` 到 Step 7 之前的现有判定逻辑单独运行。以包含预期名称、孔径、HREF、CREF、FBD、ELBO、LHEA、SAVEWORK 标记、预期的 `B 10` 和 NOZZ 清洁结论的模拟日志为对照，每次只改变一处。未启动 E3D。

| 模拟日志 | 校审基线判定 | 应有判定 |
|---|---|---|
| 对照组 | 通过 | 通过 |
| 增加 `D410 BAD ARRIVE GEOMETRY` | 通过 | 失败 |
| 增加 `E710 BAD LEAVE GEOMETRY` | 通过 | 失败 |
| 去掉 NOZZ 的 `NO DATA INCONSISTENCIES` | 通过 | 不可判通过 |
| 增加 `CHECK-CONN-ERR` 或 `NAV-NOZZ-ERR`，各一例 | 均失败 | 均失败 |
| 去掉 `Cref /GATE-CLI-CONN` | 失败 | 失败 |

[历史实测](2026-12-08-n5-project-write-gate.md)记录过这两条几何错误，也记录了几何修正后只剩预期的未接尾端提示。这里验证的是脚本能否识别回归，未对当前几何作实机判定。

## 其他校验

- `test_project_parity_fixtures.ps1` 的四组原型 A 夹具及七域判定检查通过。`status-matrix.ps1` 通过，68 行、93 个有结果的案例。`compare-doc-xrefs.ps1` 检查的四份地址证据均为 `missing=0`。
- 校审阶段八组 `-PrepareOnly` 的目标库预演前后哈希相同。默认对拍安装的 `des.exe` 签名为 `Valid`，`core.dll` 为 `HashMismatch`。校审阶段未启动 E3D。后续在隔离安装中进行的一次启动未完成初始化，详见[运行记录](2026-12-17-write-validation.md)。
