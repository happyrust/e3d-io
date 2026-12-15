# 多库 `project-apply` 提交不是原子的（GitHub #27）

日期：2026-12-15
代码：`src/write/project.rs`，提交顺序 911 行（主库）→ 931 行（对端逐个）。

## 行为

`project-apply` 一次写多个库时的顺序是

1. 主库 `stage`；
2. 每个对端 `stage`（任一对端 stage 失败，`RequireBoth` 会回滚全部已 staged 的库，此时没有半提交）；
3. 主库 `commit()`，**此刻主库已经落盘**；
4. 对端逐个 `commit()`。

第 3 步之后，任何一次对端 `commit()` 失败都会返回
`ProjectWriteError::PartialCommit { primary_dbno, primary_sesno, committed_peers, failed_peer_dbno, detail }`。
错误是显式的，带足够的定位信息，但**已提交的库不回滚**。

## 为什么不做成原子

跨库两阶段提交需要一份能被后续进程发现的提交意图记录（恢复日志或会话标记），并在打开库时自动补齐或撤销。本期没有实现，原因是：

- 现有写入的提交点设计是“新页先落盘并同步，最后只写 page 0”（`mod.rs` `StagedSession::commit`）。多库场景下要把这个设计扩展到跨文件，需要一个新的恢复协议，风险远大于收益；
- 失败面很窄：staging 期间全程持哨兵锁，验证与写入之间没有 TOCTOU 窗口，剩下的只有 commit 阶段自身的 I/O 失败（磁盘满、外部占用、`Moved`）。

## 人工修复步骤

拿到 `PartialCommit` 之后：

1. 读 `primary_dbno` / `primary_sesno`：主库已经在这个会话里。用 `e3d-descriptor` 打开主库确认会话页存在、`CHECK` 通过。
2. 读 `committed_peers`：这些对端库也已经提交，不要重放。
3. 读 `failed_peer_dbno` / `detail`：只对这个库重放本次 ops。ops 由调用方持有（`project-apply --ops` 的输入文件），把 `--root` 指向该库所在工程、`--target` 换成对端目标元素即可。
4. 重放成功后再跑一次跨库一致性检查：主库的 `CREF`/`HREF`/`TREF` 与对端目标必须成对存在。

## 不要做的事

- 不要手工改 page 0 的 `LSPGNO` 去“撤销”主库提交：那会让主库会话页变成孤儿，且丢弃已成功的写入。
- 不要在没有重放对端之前让 E3D 打开这个工程：跨库引用会读到只有一端存在的数据。
