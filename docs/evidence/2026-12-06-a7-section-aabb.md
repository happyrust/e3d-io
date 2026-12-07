# 取证：无目录 SCTN、PNOD 与 SNOD 的 Built_In_AABB——aabb.section、aabb.node

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7（结构型材；解开 A5 里 STRU 的移动与重排）
规则：aabb.section, aabb.node

> 按 `.kiro/specs/write-path-phase-3/requirements.md` 需求 1 第 7–9 条与需求 6 第 1、16 条写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-12-06-a7-section-aabb.md`。
> 接 `docs/evidence/2026-12-06-a7-primitive-aabb.md`：那里读出的 `BOXELE`、`getBoxType`、`MBXPOI` 本文只引用不重述。

## 环境

本轮首条与末条调用对两个 IDB 各跑一次 `ib.ps1 env`。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD | `3140f970917a562c563b7ed9dad2aa1f4807f41f` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |

交叉引用核对（复现命令第 11–16 条），全部 PASS：Core3D_IDB `0x10368418` 4 条、`0x103A121C` 10 条、`0x103B1388` 4 条、`0x1039EBEC` 12 条、`0x103A4060` 4 条；Core_IDB `0x526C804` 10 条。

## 结论

SCTN 是 `getBoxType` 的 box type 1，`BOXELE` n = 100–101 交 `dbboxlib/MBXSTL`。SPRE 为 0 时 `GTSTDT` 没有几何集，`MBXSTL` 对 SCTN 改用两端：世界系下 POSS 与 POSE 两点的框，flags 只来自 OBST（这条路不碰三个逻辑量）。SCTN 的 IMAP 为 5，它的 IMAP 3 成员 SNOD（box type 16）并入：SNOD 的 FRMC 为 1，`MPBOX2` 直接用 SCTN 的变换，点是 SCTN 线上从 POSS 沿 POSE − POSS 方向 ZDIS 处。PNOD 是 box type 15：NPOS 一点。样本里 STRU `24384/48` 下的 3 个 SCTN 都没有目录，正是这一类。

坐实集下 Built_In_AABB 与盘上条目逐字相同（复现命令第 17 条，`tests/spamap_aabb_real.rs`）：

| 库与会话 | SCTN（无目录相符 / 全部） | PNOD |
|---|---|---|
| `ams8000_0001` 会话 640 | 500 / 528 | 248 / 248 |
| `ams8000_0001` 会话 1214 | 500 / 528 | 248 / 248 |
| `ams7999_0001` 会话 242 | 681 / 3 285 | 1 870 / 1 870 |

没有相符的 SCTN 全部带 SPRE，是 waiting（`MissingInput`：目录型材要 `MBXSTL` 沿 SCTN 扫掠目录截面，未实现），不是反例。这次 Corpus 也覆盖了 SNOD 并入：凡有 SNOD 成员的无目录 SCTN 都在相符之列。

### `aabb.section`

- 状态：坐实
- 例程：`BOXELE` @ `0x1036A31C` n = 100–101：box type 1 调 `MBXSTL` @ `0x10368418`（Core3D_IDB）。`MBXSTL` n = 112–113：`DGETF(REF)` 后 `GTSTDT` 取几何集；n = 115–116：不是 GENSEC 即转 n = 213；n = 214–222：几何集取不到或 `MDBTYP` 不为 2 时，n = 224–236：SCTN（821683）与 WLJOIN 以 `GATPS1` 读 POSS（@ `0x10B68E34` = 919690）、POSE（@ `0x10B68E38` = 644128），各经 `MBXPOI(元素变换, …)`，第一点赋值、第二点取并。flags 的三个量（`MBXSTL` 第四参）在这条路上不动，只有 `BOXELE` n = 86–88 的 OBST 位。
- 实现：`rules::section_by_its_two_ends`；`rules::spre_is_unset`（SPRE 不存在或为 0/0）；`aabb.rs` 对 SPRE 非 0 的 SCTN 给 `MissingInput`。`rules::flags_by_mpbox` 把无目录 SCTN 当作只看 OBST 的 box type，IMAP 5 的成员循环照旧并入 SNOD 的 OBST 位。
- Corpus 核对：无目录 SCTN `ams8000_0001` 500 / 500、`ams7999_0001` 681 / 681（flags 一并相符）。

### `aabb.node`

- 状态：坐实
- 例程：PNOD：`getBoxType` n = 270–271 为 15；`BOXELE` n = 249–254：`DGETRA(NPOS)`（@ `0x10B68F50` = 916799）后 `MBXPOI`。SNOD：`getBoxType` n = 272–274 为 16；`BOXELE` n = 255–263 调 `pllib/PISNPS` @ `0x103A121C` → `pllib/GSNPOS` @ `0x103B1388`（n = 32–41：元素为 SNOD（621505）时读 ZDIS（@ `0x10B6E6F0` = 912113），转到 OWNER（@ `0x10B6E6F4`），`pllib/GTPSPE` @ `0x1039EBEC`（n = 30–40：SCTN 以 `GATPS1` 读 POSS、POSE）与 `pllib/GTDIRS` @ `0x103A4060`（n = 93–110：方向为 POSE − POSS，长度大于 0.001 时 `VNORM`），再 `mathlib/PTONLN` @ `0x526C804`（Core_IDB，n = 7–9：点 + 距离 × 方向）），然后 `MBXPOI`。SNOD 的 FRMC 为 1（`attlib.dat`，复现命令第 18 条），`MPBOX2` n = 52–61 不取它自己的位姿，直接用 SCTN 的变换。
- 实现：`rules::node_at_its_point`；SNOD 的点由 `rules::snod_on_its_section` 给出，SCTN 短于 0.001 mm（`GTDIRS` 改用 DRNS）或属主不是 SCTN 时没有内建框（`MissingInput`）。SNOD 加入 `BUILT_IN_MEMBER_NOUNS`；成员循环对它不读 POS / ORI。
- Corpus 核对：PNOD `ams8000_0001` 248 / 248、`ams7999_0001` 1 870 / 1 870；SNOD 作为成员随无目录 SCTN 一并相符。单测另含 ZDIS 超出 SCTN 末端、使框伸长的情形。

## 复现命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10368418
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A121C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B1388
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1039EBEC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A4060
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C804
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B68E14 AS a UNION ALL SELECT 0x10B68E18 UNION ALL SELECT 0x10B68E1C UNION ALL SELECT 0x10B68E34 UNION ALL SELECT 0x10B68E38 UNION ALL SELECT 0x10B68F50)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B6E6EC AS a UNION ALL SELECT 0x10B6E6F0 UNION ALL SELECT 0x10B6E6F4)"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10368418 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103A121C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B1388 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1039EBEC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103A4060 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C804
cargo test --release --test spamap_aabb_real -- --nocapture --test-threads 1
cargo test --release --test spamap_aabb_real the_member_nouns_have_a_frmc_of_0
cargo run --release --example spatial_subtree -- D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams8000_0001 24384/48
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

第 19 条打印 STRU `24384/48` 的子树：3 个 SCTN 的 SPRE 都是 0/0，POSS / POSE 与 E3D 存的条目逐字对上（例如 `24384/50`：POSS (285, 0, −40)、POSE (−275, 0, −40)，经 STRU 的位姿 (−11187.34, 18790.26, 2400)、绕 z 122.4791° 到世界系，存的值是 x [−11340.4, −11039.7]、y [18558.3, 19030.7]、z 2360）。

## 反例

无。带 SPRE 的 SCTN 是 waiting。
