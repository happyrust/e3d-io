# 多库 project-apply 的提交顺序与故障恢复（GitHub #27）

> 2026-12-20 补充。新版工程 CLI 的创建分支、整管和改接写入已增加[持久日志与逐库核对](../equipment-edit.md)。原报告恢复流程保留。下文关于没有持久化日志的描述仅适用于当时版本及未配置日志的旧调用。

2026-12-15 记录，2026-12-17 更新。适用于通过 `create_branch` 在主库创建 BRAN、同时向其他设计库回写 CREF 的操作。普通 `batch` 每次只写一个设计库。

**提交报错后先读回各库，切勿直接重放原来的 `create_branch`。** `--target` 指定新 BRAN 的父 PIPE。换成 NOZZ 或 TEE 会触发层级拒写，沿用原来的 PIPE 则可能重复创建 BRAN。

## 写入与回滚

1. 主库先暂存，合并时以重新发号后的 BRAN RefNo 为准。对端按库号升序分组，每个库暂存一次。
2. 默认 `RequireBoth` 遇到对端暂存失败时，先回滚已暂存的对端，再回滚主库。请求回写时先查最新可读会话，取得写锁后再次核对。已占用或无法确认空闲时拒写，旧基线、`AllowOneWay` 与 `writer-wins` 均不能接管原连接。`AllowOneWay` 在对端不可写且已确认空闲时可单向提交并记录 `one_way_notices`。取锁失败后会重读，无法保证其他写者在最后一次读取后不会改变目标。务必核对双端引用。追加失败且恢复也失败时，两种策略都报错。
3. `--dry-run` 在暂存后回滚。提交和回滚前都复核 `LSPGNO` 与分卷号，若有变化就停止改写该库。回滚会还原会话末页之后被覆盖的字节，按原始字节数截断并同步。某个库回滚失败时仍尝试其余库，最终返回失败。
4. 正式写入先提交主库，再按库号升序逐个提交对端。每个库按 [ADR 0003](../adr/0003-page-1-in-place-bucket-write.md) 在需要抬高桶计数器时先写并同步 page 1，再写并同步 page 0。page 1 成功后、page 0 写入前失败可能空出一段 RefNo。
5. 第一次提交报错后，只回滚还没尝试提交的对端。已提交的库保留新会话。出错库的 page 0 可能已写入，即使同步失败也可能读到新会话，不能截断该库。

跨库提交没有持久化的恢复日志。进程崩溃或报告文件写入失败时，可能拿不到完整报告。Windows 写入期间持有各自的哨兵锁。其他平台在暂存前获取非阻塞的整文件咨询锁，持有到提交或回滚结束。锁冲突返回 Locked，其他上锁错误按 I/O 错误退出。咨询锁只约束遵守同一锁协议的写入方。

## 保存报告与恢复输出

`apply` 和 `project-apply` 共用 [报告写入逻辑](../../src/bin/e3d-write/report.rs)。将报告放在工程目录外，提前创建父目录。每次运行都给一个全新的普通文件名，预演和提交也要分开。已有路径、硬链接、符号链接、目录和已存在数据库的后续分卷名都会被拒绝。Windows 还会拒绝设备路径和 NTFS 附加数据流。无法独占创建报告时退出 1，提示 `No database write attempted`，不会进入写库流程。

报告在原句柄写入、刷新并同步后才输出摘要。若保存失败，**丢弃这次的残缺报告，保留标准错误**。数据库操作原本成功时也会退出 1。标准错误中的 `e3d-write result JSON: ` 行保留核对所需字段，省略操作列表及完整页清单。进程崩溃或标准错误也丢失时仍需人工核查。

下面的 PowerShell 7 示例从**一次运行**保存的标准错误中提取结果。`$stderrFile` 指向原始日志，`$reportDir` 指向既有的独立报告目录。缺行、重复或 JSON 无效时停止，保留日志和副本。

```powershell
$ErrorActionPreference = 'Stop'
$prefix = 'e3d-write result JSON: '
$lines = @(Get-Content -LiteralPath $stderrFile -Encoding utf8 |
    Where-Object { $_.StartsWith($prefix, [StringComparison]::Ordinal) })
if ($lines.Count -ne 1) { throw 'Expected one complete result line' }
$raw = $lines[0].Substring($prefix.Length)
$null = $raw | ConvertFrom-Json -ErrorAction Stop
$report = Join-Path $reportDir ("recovery-" + [guid]::NewGuid().ToString('N') + ".json")
$stream = [IO.File]::Open($report, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write)
try {
    $bytes = [Text.Encoding]::UTF8.GetBytes($raw)
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Flush($true)
} finally { $stream.Dispose() }
```

单库 `apply` 或工程 `batch` 用 `commit.written.sesno`、`sessions` 和实际操作涉及的记录逐项核对。下文的自动核对针对 `create_branch`。

## 如何读报告

传入 `--report <path>` 时，错误仍在 `error.op` 和 `error.message`，以下情况还会有顶层 `recovery`。命令退出码为 1。

| `recovery.kind` | Rust 错误 | 应先检查什么 |
|---|---|---|
| `rollback_failed` | `ProjectWriteError::Rollback` | `cause` 保留原始错误。普通 dry-run 回滚失败时为 null。逐项检查 `rollback_failures` 的库号、文件路径和原因。 |
| `primary_commit_uncertain` | `ProjectWriteError::PrimaryCommitUncertain` | `primary_status` 为 `verify`。主库的 `primary_sesno` 是拟写入的会话号，尚需读回核实。此时还没有提交任何对端。 |
| `partial_commit` | `ProjectWriteError::PartialCommit` | `primary_status` 为 `committed`。主库已提交，先核对 `failed_peer`，再逐一检查 `unattempted_peers`。 |

后两种报告列出主库文件、库号、会话号、最终分配的 `branch`、`parent_pipe`、`head_connection`、`tail_connection`、主库摘要、错误详情 `detail` 和这些分组。

| 字段 | 含义 |
|---|---|
| `committed_peers` | 已提交对端的库号、路径、目标 RefNo、前后会话号。保留这些提交。 |
| `failed_peer` | 提交报错的对端及其目标，主库报错时为 null。`staged_sesno` 只表示暂存时的会话号。 |
| `unattempted_peers` | 还没尝试提交的对端及其全部目标。即使回滚成功，对端也没有收到本次 CREF 更新。 |
| `rollback_failures` | 清理出错的库。先核实其会话和文件状态，再判断后续动作。 |
| `one_way_notices` | 按策略允许单向连接的目标和原因。与意外缺失的回写分开核对。 |

## 只读核对工程副本

先暂停并发写入。保留原始 ops、报告、标准错误以及各库副本。在下一次写入之前运行，`$copyRoot` 只指向本次工程副本，`$report` 取本次正常保存的报告或上面的恢复输出。以下假定在仓库根目录，工具在 PATH 中。

```powershell
e3d-descriptor verify-recovery --root $copyRoot --report $report --schema schema/e3d31
$verifyExit = $LASTEXITCODE
```

- **退出 0，`verified`** 表示当前可读副本与本次写入证据相符。核对器只读文件，不补写或重放。同步曾报错时仍需核对存储故障和备份，不能据此保证断电后的持久性。
- **退出 2，`unverified` 或 `indeterminate`** 表示存在差异或证据不足。保留 JSON 中每个库和目标的原因。预演、普通批次、残缺报告和仅有回滚故障的记录不能证明 BRAN 已发布。
- 核对器只按报告里的文件名在指定目录内查找唯一的单分卷 DESI 库，跳过链接和 Windows 重解析点，复核库号。不要把多份同名工程放进同一个核对目录。
- `session_status` 标明最新会话相同、落后或已前进。主库 `primary_appended_sha256` 和各对端 `appended_sha256` 对应前一次会话末页之后、截至本次会话末页的完整页，按页号升序计算。摘要不含 page 0、page 1、历史页和物理尾部残留。旧报告缺少摘要时 `content_status` 为 `not_recorded`，可以查看逻辑证据，整体无法确认。
- 核对器从实际会话页找到前驱，比较前后会话号、页边界，以及报告中提供的 `appended_pages`、`base_sesno` 和 `merged_onto`。基线要与会话尾部的 `BASESN` 一致。标准错误中的精简结果省略长页表，核对器仍会按实际边界计算摘要。
- 主库还检查最终 BRAN 在前一会话索引中不存在、其记录在本次追加范围内、父 PIPE 确实列出它，且 HREF、TREF 方向与报告相符。对请求回写的每个同库和跨库目标，核对报告提供的名词、实际 CREF 和目标记录是否由本次会话写入。报告缺少父管或端部方向时，不能凭编号确认。
- 核对输出的 `one_way_notices` 中，`allowed_one_way` 表示策略允许且有跳过原因，`not_requested` 表示调用方显式设置 `write_peer_cref=false`。两端共用一个目标时，任一端要求回写就要核对一次。旧版报告允许在这种情况下重复列出同一目标。未尝试提交的对端和回滚失败都阻止整体确认。

核对结果依赖受信的原始报告和稳定的工程副本。摘要用于发现错配，无法验证报告来源。案例和会话号见[本轮离线验收](2026-12-17-write-validation.md)。

## 人工核对与修复

1. 暂停该工程的并发写入，保留原始 ops、报告、错误输出和各相关库的副本。先在副本上检查。不要直接改写 `LSPGNO` 或手工截断。
2. 用 `e3d-descriptor sessions --db <primary_path>` 或 `DbView` 读回主库会话，按报告里的 `recovery.branch` 核对实际 BRAN、父 PIPE 以及 HREF / TREF。合并后编号可能已变。若主库结果待核实且未找到对应 BRAN，不要向对端补写这个 RefNo。
3. 逐库核对目标的 CREF。已经指向相应 BRAN 的目标无需重放。若已指向其他元素、文件不可读或会话与报告不符，停止自动处理，交由工程管理员核对历史及备份。
4. 仅在主库 BRAN 已确认、对端目标和连接关系也已确认时，使用工程认可的连接修复流程补齐缺少的 CREF。逐个读回 BRAN 和对端，检查双向引用与工程一致性后再恢复写入。

## 回归依据

- [恢复核验测试](../../tests/write_recovery.rs)覆盖错误副本、会话前进、旧 BRAN 和旧 CREF、方向互换、缺失证据和同目标两端、前驱和合并历史不符、错误追加页清单和目标名词不符。
- `src/write/project/staged/tests.rs` 用临时 DESI 库模拟会话指针变更与同步失败，覆盖第一个或后续对端失败、回滚失败后继续清理及已发布会话保留。
- `tests/project_write_cli.rs` 中的 `phase3_refusals` 在 Windows 的冻结 AMS 副本上分别阻止主库和对端写入 page 0，核对 CLI 报告、会话号、BRAN 的 HREF 与目标的 CREF。另一个用例阻止写入和还原对端尾页，核对两种策略都报告回滚失败，且主库恢复原状。
- `tests/write_stage1_empty_session.rs::rollback_preserves_bytes_past_the_last_session` 检查整页、短尾和多页残留。
- `phase3_refusals::failed_peer_reports_the_reminted_branch_from_a_historical_base` 在临时副本上制造旧会话的发号冲突，比较正常结果和部分提交报告中的最终 BRAN，并按报告里的编号读回名称。
