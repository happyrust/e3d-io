# 多库 project-apply 的提交顺序与故障恢复（GitHub #27）

2026-12-15 记录，2026-12-17 更新。适用于通过 `create_branch` 在主库创建 BRAN、同时向其他设计库回写 CREF 的操作。普通 `batch` 每次只写一个设计库。

**提交报错后先读回各库，切勿直接重放原来的 `create_branch`。** `--target` 指定新 BRAN 的父 PIPE。换成 NOZZ 或 TEE 会触发层级拒写，沿用原来的 PIPE 则可能重复创建 BRAN。

## 写入与回滚

1. 主库先暂存，合并时以重新发号后的 BRAN RefNo 为准。对端按库号升序分组，每个库暂存一次。
2. 默认 `RequireBoth` 遇到对端暂存失败时，先回滚已暂存的对端，再回滚主库。`AllowOneWay` 可跳过普通的对端拒写并记录 `one_way_notices`。追加失败且恢复也失败时，两种策略都报错。
3. `--dry-run` 在暂存后回滚。提交和回滚前都复核 `LSPGNO` 与分卷号，若有变化就停止改写该库。回滚会还原会话末页之后被覆盖的字节，按原始字节数截断并同步。某个库回滚失败时仍尝试其余库，最终返回失败。
4. 正式写入先提交主库，再按库号升序逐个提交对端。每个库按 [ADR 0003](../adr/0003-page-1-in-place-bucket-write.md) 在需要抬高桶计数器时先写并同步 page 1，再写并同步 page 0。page 1 成功后、page 0 写入前失败可能空出一段 RefNo。
5. 第一次提交报错后，只回滚还没尝试提交的对端。已提交的库保留新会话。出错库的 page 0 可能已写入，即使同步失败也可能读到新会话，不能截断该库。

跨库提交没有持久化的恢复日志。进程崩溃或报告文件写入失败时，可能拿不到完整报告。Windows 写入期间持有各自的哨兵锁。其他平台需要调用方自行串行化写入。

## 如何读报告

传入 `--report <path>` 时，错误仍在 `error.op` 和 `error.message`，以下情况还会有顶层 `recovery`。命令退出码为 1。

| `recovery.kind` | Rust 错误 | 应先检查什么 |
|---|---|---|
| `rollback_failed` | `ProjectWriteError::Rollback` | `cause` 保留原始错误。普通 dry-run 回滚失败时为 null。逐项检查 `rollback_failures` 的库号、文件路径和原因。 |
| `primary_commit_uncertain` | `ProjectWriteError::PrimaryCommitUncertain` | `primary_status` 为 `verify`。主库的 `primary_sesno` 是拟写入的会话号，尚需读回核实。此时还没有提交任何对端。 |
| `partial_commit` | `ProjectWriteError::PartialCommit` | `primary_status` 为 `committed`。主库已提交，先核对 `failed_peer`，再逐一检查 `unattempted_peers`。 |

后两种报告列出主库文件、库号、会话号、最终分配的 `branch`、错误详情 `detail` 和这些分组。

| 字段 | 含义 |
|---|---|
| `committed_peers` | 已提交对端的库号、路径、目标 RefNo、前后会话号。保留这些提交。 |
| `failed_peer` | 提交报错的对端及其目标，主库报错时为 null。`staged_sesno` 只表示暂存时的会话号。 |
| `unattempted_peers` | 还没尝试提交的对端及其全部目标。即使回滚成功，对端也没有收到本次 CREF 更新。 |
| `rollback_failures` | 清理出错的库。先核实其会话和文件状态，再判断后续动作。 |
| `one_way_notices` | 按策略允许单向连接的目标和原因。与意外缺失的回写分开核对。 |

## 人工核对与修复

1. 暂停该工程的并发写入，保留原始 ops、报告、错误输出和各相关库的副本。先在副本上检查。不要直接改写 `LSPGNO` 或手工截断。
2. 用 `e3d-descriptor sessions --db <primary_path>` 或 `DbView` 读回主库会话，按报告里的 `recovery.branch` 核对实际 BRAN、父 PIPE 以及 HREF / TREF。合并后编号可能已变。若主库结果待核实且未找到对应 BRAN，不要向对端补写这个 RefNo。
3. 逐库核对目标的 CREF。已经指向相应 BRAN 的目标无需重放。若已指向其他元素、文件不可读或会话与报告不符，停止自动处理，交由工程管理员核对历史及备份。
4. 仅在主库 BRAN 已确认、对端目标和连接关系也已确认时，使用工程认可的连接修复流程补齐缺少的 CREF。逐个读回 BRAN 和对端，检查双向引用与工程一致性后再恢复写入。

## 回归依据

- `src/write/project/staged/tests.rs` 用临时 DESI 库模拟会话指针变更与同步失败，覆盖第一个或后续对端失败、回滚失败后继续清理及已发布会话保留。
- `tests/project_write_cli.rs` 中的 `phase3_refusals` 在 Windows 的冻结 AMS 副本上分别阻止主库和对端写入 page 0，核对 CLI 报告、会话号、BRAN 的 HREF 与目标的 CREF。另一个用例阻止写入和还原对端尾页，核对两种策略都报告回滚失败，且主库恢复原状。
- `tests/write_stage1_empty_session.rs::rollback_preserves_bytes_past_the_last_session` 检查整页、短尾和多页残留。
- `phase3_refusals::failed_peer_reports_the_reminted_branch_from_a_historical_base` 在临时副本上制造旧会话的发号冲突，比较正常结果和部分提交报告中的最终 BRAN，并按报告里的编号读回名称。
