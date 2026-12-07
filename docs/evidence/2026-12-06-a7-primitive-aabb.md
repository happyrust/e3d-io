# 取证：七个基本体的 Built_In_AABB——aabb.dish、aabb.snout、aabb.torus、aabb.uncatalogued，与 CONE、PYRA 的自身框

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7（A3 被拒写的 CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ）
规则：aabb.dish, aabb.snout, aabb.torus, aabb.uncatalogued, aabb.cone, aabb.pyramid

> 按 `.kiro/specs/write-path-phase-3/requirements.md` 需求 1 第 7–9 条与需求 6 第 1、16 条写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-12-06-a7-primitive-aabb.md`。
> 接 `docs/evidence/2026-10-03-spamap-aabb.md` 与 `docs/evidence/2026-10-03-spamap-aabb-members.md`：那里读出的 `MPBOX2`、`WSTRAM`、`GTORI1`、`MBXSNO`、`MBXCIR`、`MBXPYR`、`MBXBOX` 本文只引用不重述。

## 环境

本轮首条与末条调用对两个 IDB 各跑一次 `ib.ps1 env`。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD | `6e2040af9b8d4566ea9dd59a9d6ffa54b0cde46c` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |

交叉引用核对（复现命令第 12–19、26、27 条），全部 PASS：Core3D_IDB `0x1036A31C` 13 条、`0x108E7A70` 2 条、`0x1037095C` 4 条、`0x1001897F` 9 条；Core_IDB `0x53A9A10` 7 条、`0x53A9AAC` 5 条、`0x55FB1F8` 1 条、`0x55FD2D8` 1 条、`0x55FB7B4` 27 条、`0x55FCA18` 1 条。

## 结论

A3 里 CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ 七个名词在默认的 `SpatialPolicy::Require` 下被拒写，原因是 `BUILT_IN_NOUNS` 只有 BOX、CYLI。Core3D 的 `dbboxlib/BOXELE` 按 `DB_Model::getBoxType` 给的 box type 分派，这七个名词的框都只由自身属性和位姿决定，不要目录：CONE 为 5、PYRA 为 7（规则已有，原先只用于负实体 NCON、NPYR），DISH 为 4、SNOU 为 6、CTOR 与 RTOR 为 8（本文新增 `aabb.dish`、`aabb.snout`、`aabb.torus`），NOZZ 为 24（按库引用判定，本文新增 `aabb.uncatalogued`，只覆盖没有目录的 NOZZ）。

`BUILT_IN_NOUNS` 扩为 BOX、CYLI、CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ。坐实集下 Built_In_AABB 与盘上条目逐字相同（复现命令第 20 条，`tests/spamap_aabb_real.rs`）：

| 库与会话 | BOX | CYLI | CONE | DISH | SNOU | PYRA | CTOR | RTOR |
|---|---|---|---|---|---|---|---|---|
| `ams7999_0001` 会话 242 | 275 / 275 | 1 035 / 1 035 | 91 / 92 | 7 / 7 | 7 / 7 | 9 / 9 | 14 / 14 | 15 / 15 |
| `TES023` 会话 109 | 64 / 64 | 137 / 137 | 20 / 20 | 8 / 8 | — | 47 / 47 | 9 / 9 | — |
| `ams8000_0001` 会话 640 与 1214 | 45 / 45、46 / 46 | 34 / 34 | — | — | — | — | — | — |

唯一未相符的 CONE `24383/79774` 是 waiting：它有一个 `BUILT_IN_MEMBER_NOUNS` 之外的负实体成员，给 `MissingInput`（需求 6 第 15 条），不是反例。flags 一并逐字相符（这几个名词都在 `FLAGS_BY_OBST_ALONE` 里）。`ams7999_0001` 里 48 个没有目录的 NOZZ 也逐字相符（`aabb.uncatalogued`，见该节），带 SPRE 的 NOZZ 是 waiting。

### `aabb.dish`

- 状态：坐实
- 例程：`BOXELE` @ `0x1036A31C`（Core3D_IDB）n = 127–136：box type 4（`getBoxType` @ `0x108E7A70` n = 152–157：DISH 与 NDIS 为 4）读 HEIG（@ `0x10B68EF8` = 675926）、DIAM（@ `0x10B68EFC` = 788296）、RADI（@ `0x10B68F0C` = 711549）；HEIG、DIAM 小于 0.5 取 0.5，RADI 不动；`MBXDSH(变换, HEIG, DIAM, RADI, 框)`。core `boxlib/MBXDSH` @ `0x55FB1F8`（Core_IDB）n = 35–90：先以 DIAM / 2 交 `MBXCIR` 得底圆框；HEIG 与 DIAM 都大于 0 时，RADI 不大于 0 为球冠：球半径 `(DIAM²/4 + HEIG²) / 2 / HEIG`，对每个世界轴取 `MTPOSE` 后的列，满足 n = 53、60 的条件时把球面极点经 `MBXPOI` 并入；RADI 大于 0 为椭圆封头：每个世界轴按 n = 73–88 只把朝外的一侧推到中心 ± √((r₀² + r₁²)·DIAM²/4 + r₂²·HEIG²)。
- 实现：`rules::dish_by_mbxdsh`，算式与目录原语 `SDSH` 共用 `branch::cat_box::mbxdsh`；HEIG、DIAM 的下限经 `aabb.degenerate`。
- Corpus 核对：DISH `ams7999_0001` 7 / 7、`TES023` 8 / 8。

### `aabb.snout`

- 状态：坐实
- 例程：`BOXELE` n = 149–162：box type 6（`getBoxType` n = 164–169：SNOU 与 NSNO 为 6）读 HEIG、XOFF（@ `0x10B68F18` = 654342）、YOFF（@ `0x10B68F1C` = 654343）、DTOP（@ `0x10B68F10` = 857848）、DBOT（@ `0x10B68F14` = 936094）；HEIG 小于 0.5 取 0.5，DTOP、DBOT 小于 0 取 0；`MBXSNO(变换, HEIG, XOFF, YOFF, DTOP, DBOT, 框)`。`MBXSNO` 的两个端圆见 `aabb.cone`：DTOP 一端的圆心在 (XOFF, YOFF, HEIG) / 2，DBOT 一端在其负值。
- 实现：`rules::snout_by_end_circles`，与 `cone_by_end_circles` 共用 `aabb::snout_aabb`。
- Corpus 核对：SNOU `ams7999_0001` 7 / 7。

### `aabb.torus`

- 状态：坐实
- 例程：`BOXELE` n = 175–187：box type 8（`getBoxType` n = 176–187：CTOR、RTOR、NCTO、NRTO 为 8）读 RINS（@ `0x10B68F30` = 915885）、ROUT（@ `0x10B68F34` = 940833）、ANGL（@ `0x10B68F38` = 773119）、HEIG；n = 180–181：读 HEIG 出错（CTOR 没有 HEIG）时取 ROUT − RINS；HEIG 小于 0.5 取 0.5；`MBXTOR(变换, RINS, ROUT, ANGL, HEIG, 框)`。core `boxlib/MBXTOR` @ `0x55FD2D8`（Core_IDB）n = 20–43：ANGL 取绝对值，截面 `MBXSEC` 先在 0 度、再在 ANGL 处各取四个角点（内外半径、±HEIG / 2）；再对 `MTPOSE` 后的每一列算 `atan2` 角（负加 360，超过 180 减 180），落在 (0.5, ANGL − 0.5) 内的角处再取一次截面。
- 实现：`rules::torus_by_mbxtor`，算式与目录原语 `SCTO`、`SRTO` 共用 `branch::cat_box::mbxtor`；`aabb.rs` 对没有 HEIG 的元素用 ROUT − RINS，再经 `aabb.degenerate`。
- Corpus 核对：CTOR `ams7999_0001` 14 / 14、`TES023` 9 / 9；RTOR `ams7999_0001` 15 / 15。

### `aabb.uncatalogued`

- 状态：坐实
- 例程：`getBoxType` n = 278–307：NOZZ 不在 n = 85–276 的任何名词表里；`nounlib/IPCOMP` @ `0x53A9A10`（Core_IDB，n = 10：`ATNINT(noun, PIPC)`，字段 hash @ `0x5D6785C` = 602413）与 `nounlib/IHCOMP` @ `0x53A9AAC`（`ATNINT(noun, HNGC)`，@ `0x5D67874` = 595979）对 NOZZ 都读出 0（`attlib.dat`，复现命令第 21 条的测试 `the_nozzle_is_neither_a_piping_nor_a_hanger_component`），所以不是 18、19；n = 300–307 的 `desgetattlib/ISCATA` @ `0x1001897F`（Core3D_IDB，n = 19–72：名词不是 PAVE、PANE、EQUI、SUBE 与五个 DT 名词时，元素能读出 CATR（@ `0x10AF2F3C` = 900345）即为真，否则看 SPRE（@ `0x10AF2F40` = 643429））对 NOZZ 为真，box type 24。`BOXELE` n = 86–88：分派之前先按 OBST 1–2 置 flags 的位；n = 344–359：box type 24（非 TUBI）先调 `dbboxlib/MBXCMP` @ `0x1037095C`（Core3D_IDB）找目录——n = 17–31 读 SPRE（@ `0x10B69434` = 643429），出错再读 CATR（@ `0x10B69438` = 900345），n = 32–42 `CGOCAT` 后读 GMRE（@ `0x10B69440` = 643336）并 `DGOTO`，任一步失败即置失败；失败时不调 `MBXCAT`，转 n = 236–238 的 `MBXPOI(变换, 0, 0, 0, 框)`，标志 −1 使第一点直接赋值。core `boxlib/MBXPOI` @ `0x55FB7B4` n = 22–35：`TRAVEC` 把局部点变到世界系，第一点 min = max = 该点。即没有目录的 NOZZ 的框是它自身原点这一个点，flags 只来自 OBST。
- 实现：`rules::point_at_the_origin`；`rules::mbxcmp_finds_no_catalogue` 在 SPRE 与 CATR 都没有引用（属性不存在或为 0/0）时答「找不到目录」，只要其中之一有引用就不说，`aabb.rs` 给 `MissingInput`（目录几何要 `MBXCAT`；写侧挂了目录库时由 `BranchGeometry::design_element_box` 计算，见 `docs/evidence/2026-12-06-a7-catalogued-nozzle.md`，没挂时按 D7 拒写）。`rules::flags_by_mpbox` 对这种 NOZZ 只取 OBST 1–2 的位。只覆盖 NOZZ（`UNCATALOGUED_POINT_NOUNS`），其余 box type 24 名词没有样本，不纳入。
- Corpus 核对：`ams7999_0001` 没有 SPRE / CATR 的 NOZZ 48 / 48 逐字相符（另 11 个带 SPRE，`TES023` 4 个带 SPRE，都是 waiting）；真机核对见 `docs/evidence/2026-12-06-a7-primitive-create.md`。
### `aabb.cone`

- 状态：坐实
- 例程：同 `docs/evidence/2026-10-03-spamap-aabb-members.md` 的 `aabb.cone`（`BOXELE` n = 137–148，box type 5 含 CONE）。
- 实现：`rules::cone_by_end_circles` 不变；`aabb.rs` 现在也对 CONE 自身调用它。
- Corpus 核对：CONE `ams7999_0001` 91 / 92（另 1 个 waiting，见上）、`TES023` 20 / 20。

### `aabb.pyramid`

- 状态：坐实
- 例程：同 `docs/evidence/2026-10-03-spamap-aabb-members.md` 的 `aabb.pyramid`（`BOXELE` n = 163–174，box type 7 含 PYRA）。
- 实现：`rules::pyramid_by_corners` 不变；`aabb.rs` 现在也对 PYRA 自身调用它。
- Corpus 核对：PYRA `ams7999_0001` 9 / 9、`TES023` 47 / 47。

## 复现命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036A31C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108E7A70
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1037095C
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B68EE8 AS a UNION ALL SELECT 0x10B68EEC UNION ALL SELECT 0x10B68EF8 UNION ALL SELECT 0x10B68EFC UNION ALL SELECT 0x10B68F0C UNION ALL SELECT 0x10B68F10 UNION ALL SELECT 0x10B68F14 UNION ALL SELECT 0x10B68F18 UNION ALL SELECT 0x10B68F1C UNION ALL SELECT 0x10B68F30 UNION ALL SELECT 0x10B68F34 UNION ALL SELECT 0x10B68F38 UNION ALL SELECT 0x10B69430 UNION ALL SELECT 0x10B69434 UNION ALL SELECT 0x10B69438 UNION ALL SELECT 0x10B69440)"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea FROM funcs WHERE name IN ('IPCOMP', 'IHCOMP', 'MBXDSH', 'MBXTOR', 'MBXPOI', 'MBXSNO')"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53A9A10
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x5D6785C AS a)"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FB1F8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FD2D8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1036A31C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E7A70 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1037095C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A9A10
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB1F8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FD2D8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB7B4
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FCA18
cargo test --release --test spamap_aabb_real -- --nocapture --test-threads 1
cargo test --release --test spamap_aabb_real the_nozzle_is_neither_a_piping_nor_a_hanger_component
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53A9AAC
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x5D67874 AS a)"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1001897F
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10AF2F3C AS a UNION ALL SELECT 0x10AF2F40)"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1001897F --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A9AAC
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

第 6 条读出 BOXTYP、OBST、HEIG、DIAM、RADI、DTOP、DBOT、XOFF、YOFF、RINS、ROUT、ANGL、LSTU、SPRE、CATR、GMRE 的名字 hash（减 531 441 后按 27 进制拆回名字）。第 20 条逐库逐名词打印一致数。

## 反例

无。`ams7999_0001` 的 CONE `24383/79774` 是 waiting（成员的框不在内建范围内），不是反例。
