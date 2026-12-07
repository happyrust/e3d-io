# 取证：E3D 3.1 什么时候提高一个 primary 的 CLAIM 会话号（AF-2）

日期：2026-12-03
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` AF-2
规则：无。本文不涉及 `src/core_rules.rs`。没有开 IDA，证据都来自真 E3D 写出的文件。

## 环境

| 项 | 值 |
|---|---|
| E3D | `E:/reverse/e3d/shadow_e3d31_gen_model_test/des.exe`，经 `gen-model/target/debug/l3_suite.exe --check-driver` 驱动 |
| 起点 | 冻结样本 `D:/work/plant-code/e3d-io-samples/AvevaMarineSample/ams000/ams8000_0001`，最新会话 1214，SHA-256 `B866295A…CD56`，与 `tools/mission/sample-freeze.json` 一致 |
| 驱动 | `tools/e3d/claim_probe.ps1`，场景在 `tools/e3d/claim_probe_scenarios.json`，宏模板 `tools/e3d/claim_probe.mac.template` |
| 做法 | 每个场景从冻结样本重置一份副本，E3D 执行场景的 PML 后 `SAVEWORK`，再用 `e3d-descriptor session-diff --content` 比较 E3D 那份文件自己的会话 1214 与 1215 |
| 真机运行 | 2026-12-03 23:05 至 23:07，9 个场景各一次；22:58 另跑过一次 a |
| 输出 | `D:/e3dio-claim-probe/`：每个场景的 `.diff.json`、E3D 写完的库副本、`run-all-2.out.txt` |

## 结论

E3D 3.1 提高一个已有 primary 的 CLAIM 会话号，看的是这个 primary 自己的记录内容变没变。只有成员表变了（加、删、移入移出、重排一个成员），会话号不动。

| 场景 | PML | 被重写的 primary 记录 | 会话号提到 1215 的 primary | 不动的 primary |
|---|---|---|---|---|
| a | ZONE `/1RX03-MSUP` 改 `DESC` | ZONE（自己的属性） | ZONE `24384/47`（19→1215） | |
| b | `DELETE STRU` `24384/48` | ZONE（成员少一个） | 无 | ZONE |
| c | EQUI `24384/24776` 下 `NEW BOX` | EQUI（成员多一个，`CACHID` 174→175） | EQUI（1214→1215） | |
| d | BOX `24384/24777` 改 `XLEN` | EQUI（`CACHID` 174→175） | EQUI | |
| e | EQUI 改 `DESC` | EQUI（自己的属性） | EQUI | 它的属主 ZONE |
| f | ZONE `24384/24775` `INCLUDE` STRU `24384/48` | 两个 ZONE（成员表），STRU（属主字） | STRU（19→1215） | 两个 ZONE |
| g | `REORDER` STRU `24384/63` 到首位 | ZONE（成员顺序） | STRU `24384/63`（19→1215） | ZONE |
| h | `DELETE BOX` `24384/24777` | EQUI（成员少一个，`CACHID` 174→175） | EQUI | |
| i | ZONE `/1RX03-MSUP` 下 `NEW EQUI` | ZONE（成员多一个） | 新 EQUI 得到 `[0, 1215]` | ZONE |

b、f、g、i 四个场景里，属主 ZONE 的记录都被重写了，变的只有成员表，它的会话号都没动。a 和 e 里 primary 自己的属性变了，会话号提高。i 就是 A1 的对拍场景，ZONE 留在 19，与 `docs/evidence/2026-12-03-parity-content-first-run.md` §3 相同。

c、d、h 分不出「非 primary 子元素被写，所以提高最近的 primary」与「primary 自己的 `CACHID` 变了，所以提高」：E3D 在这三个场景里都把 EQUI 的 `CACHID` 加了 1。

## e3d-io 的改法

`src/write/claim.rs` 的 `TouchKind` 加一种 `MembersOnly`：被重写的已有元素，除成员表外与已提交的记录相同（`RecordDraft::own_content_eq`：名词、属主、头之后的隐式区、显式属性、hunk）。`plan_claim_edits` 对 `MembersOnly` 的 primary 不发编辑。新元素、删除、自己内容变了的 primary、被写的非 primary 往上最近的 primary，照旧。

## 没有覆盖的，与看到但没改的

- **在两个 primary 之间移动一个非 primary。** 没有真机场景。在 E3D 里这样移动 BOX，两个 EQUI 的 `CACHID` 都会变，看不出单纯的规则。e3d-io 现在的行为：旧属主只少一个成员，不提高；BOX 往上最近的 primary（新属主）提高。`tests/write_stage6_transaction.rs` 的 `move_to_reparents_the_box_and_rewrites_exactly_both_owners` 按这个写。
- **`REORDER` 时被挪动的成员。** g 里 E3D 提高了被挪动的 STRU，它的记录在会话 1215 被重写，内容没变。e3d-io 的 `reorder` 不重写成员的记录，所以不提高它。没有改。
- **移动 primary 时它的 primary 后代。** f 里 STRU 的 12 个 primary 后代，CLAIM 第一个字（认领者）由 E3D 的写入者编号变成 0，会话号不变。e3d-io 不碰它们，留着原来的 0，两边落盘一样。见下一条。
- **E3D 会话开着时在原地写认领者。** 同一场景两次运行，会话 1214 一侧 ZONE 的 CLAIM 第一个字一次是 4、一次是 8，跟着那次运行的写入者编号走。E3D 认领一个元素时，把自己的编号写进了起点会话的 CLAIM 树页。本文只用第二个字（会话号）下结论。
- **`CACHID`。** E3D 改动 EQUI 下的几何（c、d、h）时给 EQUI 的 `CACHID` 加 1。e3d-io 不维护它。这是一处新的写入差异，不在 `NEW EQUI` 场景里，留给 A3 / A7 的场景族。
- `docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md` 记的 `sub_5B06C40`（「是否真的变了」那道门）也比较成员表，与 b、f、g、i 的实测不符。没有回到 IDA 查原因。
