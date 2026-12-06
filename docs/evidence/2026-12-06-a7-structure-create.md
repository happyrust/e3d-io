# 取证：结构型材与 PANE、BRAN 的新建与移动，与 E3D 3.1 对拍（A7 第二单元）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7；解开 A3 的 SCTN、PANE、BRAN 与 A5 里 STRU 的移动、重排；修复 AF-11、AF-12、AF-13
场景：`tools/e3d/parity_cases/create/{sctn,pane,bran}`（由 `parity_cases_blocked/create/` 移回，该目录已空），新增 `tools/e3d/parity_cases/structure/{move-stru,reorder-stru}`；起点是冻结样本 `ams8000_0001` 的会话 1214

## 改动

- 包围盒：无目录 SCTN 按两端、PNOD 按 NPOS、SNOD 按其 SCTN 上 ZDIS 处一点（`aabb.section`、`aabb.node`，取证见 `docs/evidence/2026-12-06-a7-section-aabb.md`）。
- 写侧按已坐实的 `spamap.coverage` 处理 E3D 不给框的元素：box type 1 且 SPRE 为 0 的 SCOJ、SUBJ、PJOI 等，以及没有成员的 PANE，不登记条目（旧条目删去），不再因“没有框”拒写。没有成员的 PANE 一条来自真机探针：E3D 给新 PANE 不写条目。
- `tools/e3d/parity_matrix.ps1` 支持场景目录里的 `catalogues.txt`：列出的目录库按 `--catalogue` 挂给 e3d-io 的试跑与写入（E3D 经项目 MDB 读同样的库）。`create/bran` 挂上样本的四个目录库后，e3d-io 不再因 `NoCatalogue` 拒写；空 BRAN 的头管不成立，两边都不写条目。
- AF-11：新建的 SCTN 生来 `CACHID` 1。
- AF-12：移动或重排的元素，其子树里每个载体（SCTN、PNOD 等）`CACHID` 加 1；移动或重排的 STRU 自身也加 1（它对子孙的插入不是载体）。只因此被重写的子树载体，`CLAIM` 会话号不动；移动或重排的那个元素本身照旧提到新会话。
- AF-13：块跨页时，续块只剩 1 个数据字的，后面补一个 0 字，块长 7 字。

## 真机结果

| 族 | 结果 | 说明 |
|---|---|---|
| `create`（19 个） | 19/19 PASS | 新增 `sctn`、`pane`、`bran`；AF-11 修复后 `sctn` 转绿 |
| `structure`（7 个） | 7/7 PASS | 新增 `move-stru`、`reorder-stru`；AF-12、AF-13 修复后转绿 |
| `smoke`、`attrs` | 5/5、17/17 PASS | |

冻结样本 `ams8000_0001` 的 SHA-256 每次运行前后都是 `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56`，`tools/mission/check-samples.ps1` 前后 575 个文件全部一致。

E3D 侧探针（`tools/e3d/spamap_probes/a7/`，`spamap_probe.ps1` 只跑 E3D）：新 SCTN 有一条条目；新 PANE、新 BRAN（在 e3d-io 先建的 PIPE 下）都没有条目，整表 3 629 条不变。

## 查出的差异

### AF-11：新 SCTN 的 `CACHID`

`create/sctn` 第一次跑 FAIL：E3D 的新 SCTN 显式流末尾有 `CACHID` 1（类型字 `0x0C00`），记录头字 10 随之不同；e3d-io 没有。新 EQUI、SUBE 都不带（`create/equi`、`create/sube` PASS）。修法：`cachid::BORN_RAISED`（只有 SCTN，按实测）。

### AF-12：移动、重排 STRU 时的 `CACHID` 与 `CLAIM`

`structure/move-stru`（`INCLUDE` STRU 24384/48 到 ZONE 24384/24775）第一次跑 FAIL。E3D 会话 1215 里（`e3d-descriptor diff --content`）：STRU 48 新增 `CACHID` 1，3 个 SCTN（50、51、52）与 2 个 PNOD（59、61）各新增 `CACHID` 1，FRMW 49 与 SNOD、SCOJ、SUBJ、PJOI 不动。`structure/reorder-stru`（`REORDER` STRU 24384/63 到 48 前）一样：STRU 63 与其下 SCTN 65、66、67，PNOD 74、76。这推翻了 `src/write/cachid.rs` 原注释里“STRU 不是载体”在移动/重排上的推论（scenario p 只测过 STRU 下的插入）。

修好 `CACHID` 后第二次跑，剩 `CLAIM`：E3D 的 SCTN、PNOD 认领仍是 `[0, 3]`，e3d-io 提到了 `[0, 1215]`；被重排的 STRU 63 两边都是 1215。即只为 `CACHID` 被重写的子树载体不提高认领会话。修法：`Transaction` 把这些元素作为 `claim_kept` 传给暂存，`plan_side_tables` 对它们按“只改了成员表”处理。`tests/write_claim_members_only.rs` 两条测试按实测改写。

### AF-13：只剩 1 字的续块

`reorder-stru` 第二次跑还剩 SCTN 65 的 `explicit:slack`：它的显式流写到页尾，`CACHID` 的值（1 个字）落到下一页。E3D 的续块是 `[0x10007][24384][65][0][0][1][0]`，7 字；e3d-io 写的是 6 字，没有末尾的 0。Corpus 里 1 285 050 个尾块最短 7 字（`cargo run --example record_continuation_probe -- D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000 100`）。修法：`BlockCursor::place_block` 对只剩 1 个数据字的续块补一个 0。

## 测试的改动

- `tests/write_claim_members_only.rs`：重排、移动 STRU 两条测试按 AF-12 写明哪些元素提高认领、哪些不提高。
- `src/write/cachid.rs` 新增单测：新 SCTN 生来为 1、新 EQUI 不是；重定位的 STRU 及其子树载体。
- `src/spatial/aabb.rs` 新增单测：无目录 SCTN 的两端与 SNOD（含超出末端的 ZDIS）、带 SPRE 的 SCTN 为 `MissingInput`、PNOD。
- `tests/core_rules_registry.rs`：`RuleId::ALL` 为 47 条。
