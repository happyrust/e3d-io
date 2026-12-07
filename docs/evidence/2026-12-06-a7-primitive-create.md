# 取证：七个基本体新建元素与 E3D 3.1 对拍（A7 第一单元）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7；解开 A3 被拒写的 CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ
场景：`tools/e3d/parity_cases/create/{cone,ctor,dish,nozz,pyra,rtor,snou}`（原在 `tools/e3d/parity_cases_blocked/create/`，原样移回），起点是冻结样本 `ams8000_0001` 的会话 1214

## 改动

`BUILT_IN_NOUNS` 由 BOX、CYLI 扩为 BOX、CYLI、CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ；规则取证与 Corpus 核对见 `docs/evidence/2026-12-06-a7-primitive-aabb.md`。新增规则 `aabb.dish`、`aabb.snout`、`aabb.torus`、`aabb.uncatalogued`（`RuleId::ALL` 由 41 条追加到 45 条），CONE、PYRA 复用已有的 `aabb.cone`、`aabb.pyramid`。默认的 `SpatialPolicy::Require` 下这七个名词不再拒写。没有放宽 `SpatialPolicy`，也没有加豁免。

## 真机结果

`pwsh -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/create -Only cone,dish,snou,pyra,ctor,rtor,nozz -Scratch D:\e3dio-a7-parity`（2026-12-06 17:02–17:04，持 `D:/work/plant-code/e3d-live.lock`）：

| 场景 | 新元素 | e3d-io 登记的 SPAMAP 条目（键；值） | 结果 |
|---|---|---|---|
| `cone`、`ctor`、`pyra`、`rtor`、`snou` | `24384/26731` | `[700080040, 24384, 26731, 0]`；`[−33210, 80040, 13998, −33210, 80040, 14003, 2]` | PASS |
| `dish` | `24384/26731` | `[1300013995, 24384, 26731, 0]`；`[−33213, 80037, 13995, −33207, 80043, 14000, 2]` | PASS |
| `nozz` | `24384/26731` | `[1300014000, 24384, 26731, 0]`；`[−33210, 80040, 14000, −33210, 80040, 14000, 0]` | PASS |

7 / 7 PASS，E3D 每次都自己退出（退出会话 1216，原因 15）。每个场景剩下的差异全在豁免表或分类内：会话页 8 处、页 0 四处（时间戳、引擎标记、`RUNUM` 等）、基础页 1 处（写者的 claim 字）、表 2 处（`SPAMAP` 根页号），`elements`、`record`、`page1` 为 0。即新元素的记录、`NAME`、`TYPEX`、`CLAIM` 与 `SPAMAP` 条目两边逐字相同。

几点说明：

- 只设 `NAME` 的新基本体，尺寸都是缺省值 0。CONE、CTOR、PYRA、RTOR、SNOU 的框由 `aabb.degenerate` 把高度量成 0.5 mm，其余尺寸为 0，所以五个条目相同：一个 0.5 mm 高的点框。DISH 的 HEIG、DIAM 都量成 0.5 mm，框是 0.5 mm 的底圆。非零尺寸、旋转与偏心的算式由 Corpus 的 227 个元素（CONE 111、PYRA 56、CTOR 23、DISH 15、RTOR 15、SNOU 7）逐字核对（`docs/evidence/2026-12-06-a7-primitive-aabb.md`）。
- NOZZ 的条目与 `aabb.uncatalogued` 一致：没有 SPRE / CATR 的 NOZZ，E3D 的框是它自身原点一个点，flags 0（新 NOZZ 的 `OBST` 为 0）。Corpus `ams7999_0001` 另有 48 个这样的 NOZZ 逐字相符。带 SPRE 的 NOZZ 仍拒写（`MissingInput`，要 `MBXCAT` 的目录几何）。
- 七个场景没有查出新的写出差异，没有开 AF 项。

冻结样本 `ams8000_0001` 的 SHA-256 运行前后都是 `B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56`；`tools/mission/check-samples.ps1` 前后都是 575 个文件全部一致。

## 测试的改动

- `tests/write_stage8_spamap_{refuse,merge,cli}.rs` 用 PYRA 代表「没有内建框的名词」。PYRA 现在有内建框，改用同样没有内建框的 EXTR（box type 9）。`tests/golden/off_compat_phase4.json` 里 `write_stage8_spamap_merge::invalidated_non_builtin_boxes_refuse_or_skip_with_the_reason#0`、`#1` 两条随之重录：长度不变，只有 `sha256` 变（记录里的名词由 PYRA 变成 EXTR），两次录制一致。
- `tests/core_rules_registry.rs`：`RuleId::ALL` 为 45 条，后 4 条是新规则且都已坐实。
- 新单测：`spatial::aabb` 的 CTOR 无 HEIG 时取 ROUT − RINS、NOZZ 无目录为原点一点、带 SPRE 时为 `MissingInput`；`tests/spamap_aabb_real.rs` 的 `the_nozzle_is_neither_a_piping_nor_a_hanger_component`。
