# 取证：SPAMAP 分支树成员目录几何集包围盒（MBXCAT GMRE/GMSE 与 BEND MBXGML）

日期：2026-11-30
任务：write-path-phase-4-branch-spamap D1 备选 A（Issue #3）
规则：spamap.branch.member_box

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1、需求 3 第 1 与第 6 条，以及 `tools/ida/EVIDENCE_TEMPLATE.md` 编写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-30-spamap-branch-gmse-aabb.md` 与 `powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1 docs/evidence/2026-11-30-spamap-branch-gmse-aabb.md`。

## 环境

本轮对 `Core_IDB` 与 `Core3D_IDB` 首末各跑一次 `tools/ida/ib.ps1 env`。两个 IDB 首末 SHA-256 逐位一致，只读取证未修改 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | `9.2` |
| HEAD | `99cff4ec104749c20b1a4139ff6db454e049d793` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮引用的全部子例程地址交叉引用核对（`tools/ida/check_xrefs.ps1`）全部 PASS（`helper = sql`，complete）：

| IDB | 地址 | IDB 符号 | 例程称呼 | `check_xrefs.ps1` |
|---|---|---|---|---|
| Core3D_IDB | `0x102FC293` | `sub_102FC293` | `mapboxlib/MPBXBR` | PASS，2 = 2 |
| Core3D_IDB | `0x102FD2BC` | `sub_102FD2BC` | `mapboxlib/MBXCOM` | PASS，1 = 1 |
| Core3D_IDB | `0x10341D2E` | `GTGEOM` | `cachegml/GTGEOM` | PASS，16 = 16 |
| Core3D_IDB | `0x10342683` | `sub_10342683` | `cachegml/MBXGML` | PASS，6 = 6 |
| Core3D_IDB | `0x1036CC5C` | `sub_1036CC5C` | `dbboxlib/MBXCAT` | PASS，9 = 9 |
| Core3D_IDB | `0x10370AF4` | `sub_10370AF4` | `dbboxlib/MBXCPR` | PASS，2 = 2 |
| Core3D_IDB | `0x10375CB8` | `sub_10375CB8` | `dbboxlib/MBXVER` | PASS，2 = 2 |
| Core3D_IDB | `0x10376088` | `sub_10376088` | `dbboxlib/MBXSXT` | PASS，3 = 3 |
| Core3D_IDB | `0x103B7FCC` | `sub_103B7FCC` | `pplib/QSSEXT` | PASS，4 = 4 |
| Core3D_IDB | `0x103B81CC` | `sub_103B81CC` | `pplib/QSSREV` | PASS，3 = 3 |
| Core3D_IDB | `0x103B8410` | `sub_103B8410` | `pplib/QSPROF` | PASS，6 = 6 |
| Core3D_IDB | `0x103B8834` | `sub_103B8834` | `pplib/YPARAM` | PASS，124 = 124 |
| Core3D_IDB | `0x103B88BC` | `sub_103B88BC` | `pplib/QSRECT` | PASS，6 = 6 |
| Core3D_IDB | `0x103B8E70` | `sub_103B8E70` | `pplib/QSANNU` | PASS，7 = 7 |
| Core3D_IDB | `0x103BAC30` | `sub_103BAC30` | `pplib/DPARAM` | —（`NAXIS` 内部点向读取，`0x103BB4F4` 已核） |
| Core3D_IDB | `0x103BADAC` | `sub_103BADAC` | `pplib/PPARAM` | —（`NAXIS` 内部点位读取，`0x103BB4F4` 已核） |
| Core3D_IDB | `0x103BB4F4` | `sub_103BB4F4` | `pplib/NAXIS` | PASS，24 = 24 |
| Core3D_IDB | `0x103BF3FC` | `sub_103BF3FC` | `pplib/QSCYLI` | PASS，4 = 4 |
| Core3D_IDB | `0x103BF5C0` | `sub_103BF5C0` | `pplib/QTUBE` | PASS，4 = 4 |
| Core3D_IDB | `0x103BF6D8` | `sub_103BF6D8` | `pplib/QBOXI` | PASS，6 = 6 |
| Core3D_IDB | `0x103BFCEC` | `sub_103BFCEC` | `pplib/QSBOX` | PASS，3 = 3 |
| Core3D_IDB | `0x103BFE40` | `sub_103BFE40` | `pplib/QSCONE` | PASS，3 = 3 |
| Core3D_IDB | `0x103BFFC4` | `sub_103BFFC4` | `pplib/QLSNOU` | PASS，3 = 3 |
| Core3D_IDB | `0x103C0374` | `sub_103C0374` | `pplib/QLCYLI` | PASS，3 = 3 |
| Core3D_IDB | `0x103C0514` | `sub_103C0514` | `pplib/QSSLCY` | PASS，3 = 3 |
| Core3D_IDB | `0x103C07B4` | `sub_103C07B4` | `pplib/QLPYRA` | PASS，3 = 3 |
| Core3D_IDB | `0x103C0CBC` | `sub_103C0CBC` | `pplib/QSDISH` | PASS，3 = 3 |
| Core3D_IDB | `0x103C0E84` | `sub_103C0E84` | `pplib/QCTORU` | PASS，3 = 3 |
| Core3D_IDB | `0x103C0FA0` | `sub_103C0FA0` | `pplib/QRTORU` | PASS，3 = 3 |
| Core3D_IDB | `0x103C2480` | `sub_103C2480` | `pplib/QSSPHE` | PASS，2 = 2 |
| Core3D_IDB | `0x103C453C` | `sub_103C453C` | `pplib/YPARUN` | PASS，2 = 2 |
| Core3D_IDB | `0x103C4BB4` | `sub_103C4BB4` | `pplib/SPARAM` | PASS，2 = 2 |
| Core3D_IDB | `0x103C56B4` | `sub_103C56B4` | `pplib/HCHECK` | PASS，6 = 6 |
| Core3D_IDB | `0x103C577C` | `sub_103C577C` | `pplib/APARAM` | PASS，4 = 4 |
| Core3D_IDB | `0x103C5960` | `sub_103C5960` | `pplib/QTORUS` | PASS，2 = 2 |
| Core3D_IDB | `0x104025A0` | `GMQLIM` | `GMQLIM` | PASS，9 = 9 |
| Core3D_IDB | `0x107223D0` | `sub_107223D0` | `DB_Item` 复合几何扫描 | PASS，12 = 12 |
| Core3D_IDB | `0x1072D8F0` | `sub_1072D8F0` | 无 `GMRE` 的 `BEND` 几何构造 | PASS，1 = 1 |
| Core3D_IDB | `0x108EB156` | `MBXPOI` | `boxlib/MBXPOI` 跳板 | PASS，79 = 79 |
| Core_IDB | `0x526B878` | `ORTHOG` | `mathlib/ORTHOG` | PASS，3 = 3 |
| Core_IDB | `0x526D674` | `ORIMAT` | `mathlib/ORIMAT` | PASS，2 = 2 |
| Core_IDB | `0x55FAB78` | `MBXADD` | `boxlib/MBXADD` | PASS，2 = 2 |
| Core_IDB | `0x55FACE8` | `MBXBOX` | `boxlib/MBXBOX` | PASS，1 = 1 |
| Core_IDB | `0x55FB004` | `MBXCIR` | `boxlib/MBXCIR` | PASS，4 = 4 |
| Core_IDB | `0x55FB1F8` | `MBXDSH` | `boxlib/MBXDSH` | PASS，1 = 1 |
| Core_IDB | `0x55FB7B4` | `MBXPOI` | `boxlib/MBXPOI` | PASS，27 = 27 |
| Core_IDB | `0x55FBAB4` | `MBXPYR` | `boxlib/MBXPYR` | PASS，1 = 1 |
| Core_IDB | `0x55FC01C` | `MBXSAN` | `boxlib/MBXSAN` | PASS，1 = 1 |
| Core_IDB | `0x55FC5D4` | `MBXSLC` | `boxlib/MBXSLC` | PASS，1 = 1 |
| Core_IDB | `0x55FCA18` | `MBXSNO` | `boxlib/MBXSNO` | PASS，1 = 1 |
| Core_IDB | `0x55FCC40` | `MBXSPH` | `boxlib/MBXSPH` | PASS，1 = 1 |
| Core_IDB | `0x55FCD3C` | `MBXSRE` | `boxlib/MBXSRE` | PASS，1 = 1 |
| Core_IDB | `0x55FD2D8` | `MBXTOR` | `boxlib/MBXTOR` | PASS，1 = 1 |
| Core_IDB | `0x55FD83C` | `sub_55FD83C` | `boxlib/MBXARC` | PASS，2 = 2 |
| Core_IDB | `0x55FDD68` | `sub_55FDD68` | `boxlib/MBXELL` | PASS，2 = 2 |
| Core_IDB | `0x55FE03C` | `sub_55FE03C` | `boxlib/MBXSEC` | PASS，3 = 3 |
| Core_IDB | `0x560AD30` | `CSRTAX` | `mathlib/CSRTAX` | PASS，1 = 1 |
| Core_IDB | `0x5611B5C` | `sub_5611B5C` | `mathlib/MTPOSE` | PASS，2 = 2 |

## 结论

### `spamap.branch.member_box`

- 状态：坐实（D1 备选 A 扩展）
- 例程：`mapboxlib/MBXCOM` @ `0x102FD2BC`（`pseudocode.n` = 71–128）、`dbboxlib/MBXCAT` @ `0x1036CC5C`（`pseudocode.n` = 18–62，指令 @ `0x1036CCA9`–`0x1036CE0C`）、`dbboxlib/MBXCPR` @ `0x10370AF4`（`pseudocode.n` = 55–287，指令 @ `0x10371B40`–`0x10371BEF`）、`dbboxlib/MBXSXT` @ `0x10376088`（`pseudocode.n` = 25–78）、`dbboxlib/MBXVER` @ `0x10375CB8`（`pseudocode.n` = 13–38）、`cachegml/MBXGML` @ `0x10342683`（`pseudocode.n` = 18–45）、`cachegml/GTGEOM` @ `0x10341D2E`、`sub_107223D0` @ `0x107223D0`（`pseudocode.n` = 52–57）、`sub_1072D8F0` @ `0x1072D8F0`（`pseudocode.n` = 87–126）、`GMQLIM` @ `0x104025A0`（以上 Core3D_IDB）；以及 `boxlib/MBXADD` @ `0x55FAB78`、`boxlib/MBXBOX` @ `0x55FACE8`、`boxlib/MBXCIR` @ `0x55FB004`、`boxlib/MBXDSH` @ `0x55FB1F8`、`boxlib/MBXPOI` @ `0x55FB7B4`、`boxlib/MBXPYR` @ `0x55FBAB4`、`boxlib/MBXSLC` @ `0x55FC5D4`、`boxlib/MBXSNO` @ `0x55FCA18`、`boxlib/MBXSPH` @ `0x55FCC40`、`boxlib/MBXTOR` @ `0x55FD2D8`、`boxlib/MBXELL` @ `0x55FDD68`、`boxlib/MBXSEC` @ `0x55FE03C`、`mathlib/ORTHOG` @ `0x526B878`、`mathlib/ORIMAT` @ `0x526D674`、`mathlib/CSRTAX` @ `0x560AD30`、`mathlib/MTPOSE` @ `0x5611B5C`（以上 Core_IDB）。
- Corpus 核对：四库标准目录集（`ams5052_0001`、`ams5053_0001`、`ams5054_0001`、`ams7351_0001`）最新会话 `member_built_in` 一致数 / 总数 = `7 076` / `7 076`（`ams8000_0001` 会话 1155：`2 309 / 2 309`；`ams7999_0001` 会话 236：`4 767 / 4 767`；`ams251142_0001`：`0 / 0`；`TES023`：`0 / 0`），`member_given` = `0 / 0`，`waiting` = `0`，反例 `0`；`ams8000_0001` 会话 640 `member_built_in` = `2 309 / 2 309`，`member_given` = `0 / 0`，反例 `0`。

#### 1. `dbboxlib/MBXCAT`（`sub_1036CC5C` @ `0x1036CC5C`）两趟 `OBST` 扫描规则

1. 入口清零保温标志 `GTSINS`，置空框标志 `v9 = -1`（指令 @ `0x1036CCB0`）与趟号 `[ebp+var_28] = 1`（指令 @ `0x1036CCA9`）。
2. 遍历 `GMSE` 直接子元素 `DFIND(NEXT=942746, 1)`，对每个子原语读取 `OBST`（`939021`）：`OBST == 1` 置 `a4[0] = -1`（flags 位 0），`OBST == 2` 置 `a4[1] = -1`（flags 位 1）。
3. 第一趟（`[ebp+var_28] == 1`，指令 @ `0x1036CD7B`–`0x1036CD8F`）仅对 `OBST != 0` 的子原语调用 `dbboxlib/MBXCPR` @ `0x10370AF4`；`OBST == 0` 的原语直接 `DRETUR` 跳过。
4. 第一趟结束后若 `(v9 & 1) != 0`（没有任何 `OBST != 0` 原语产出包围盒），指令 @ `0x1036CDE0`–`0x1036CDEC` 调 `DBEFOR` 回到 `GMSE` 首部、置 `[ebp+var_28] = 2` 进入第二趟，对全部子原语（含 `OBST == 0`）调用 `MBXCPR`。
5. 第二趟结束后若 `v9` 仍为 `-1`（空 `GMSE` 或仅含曲线原语 `LINE` 等），置 `*a5 = -1`（指令 @ `0x1036CDF4`），`mapboxlib/MBXCOM` @ `0x102FD2BC` `pseudocode.n` = 123–127 据此置 `*a12 = 0`，`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 131–135 回退到 `boxlib/MBXPOI` @ `0x108EB156` 写出成员世界原点点框（flags = 0）。
6. `MBXCAT` 只遍历 `GMSE` 的直接子元素，不下探正体原语名下的负体成员；若负体原语（`NLCY`、`NSCY`、`NSBO`、`NSDS`、`NSCO`、`NLSN`、`NLPY`、`NSCT`、`NSRT`、`NSSL`、`NSSP`、`NSEX`、`NSRE`）作为 `GMSE` 直接子元素出现且通过趟过滤，`MBXCPR` 与对应正体走同一分支并通过 `boxlib/MBXADD` @ `0x55FAB78` 并入总框（不做 CSG 差集求框）。

#### 2. `dbboxlib/MBXCPR`（`sub_10370AF4` @ `0x10370AF4`）原语分派与 `boxlib` 闭式公式

每个原语读取 `TYPE`（`642215`），经 `pplib` 求局部标架 `(R_local, t_local)` 与尺寸参数，以 `CONCAT(&v46, a2, &v44)` 组合到成员世界系 `a2`，求得原语框 `v47` 后由 `boxlib/MBXADD` @ `0x55FAB78` 并入 `a3`（首次直接复制并清零 `v9`，后续逐轴取 `min` / `max`）。`pplib/YPARAM` @ `0x103B8834` 调 `pplib/YPARUN` @ `0x103C453C`（及四词元组 `pplib/SPARAM` @ `0x103C4BB4`），表达式求值失败时 `YPARUN` `pseudocode.n` = 90、118 返回 `0.0`；轴解析 `pplib/NAXIS` @ `0x103BB4F4` 对 `Pn` / `-Pn`（`1000 + n`）调点集位置与方向，未设或求值失败的 `PTCD` 回落到 `+Y = [0, 1, 0]`。

1. `LCYL`（`785955`）/ `NLCY`（`1026041`）：`pplib/QLCYLI` @ `0x103C0374` 读 `PBDI`、`PTDI`、`|PDIA|` 与 `PAXI`，高 `|PTDI - PBDI|`，中心沿单位化 `PAXI` 平移 `(PTDI + PBDI) / 2`，`mathlib/ORIMAT` @ `0x526D674` 定向，直接调 `boxlib/MBXSNO` @ `0x55FCA18`（无 `0.5` 下限钳制）。
2. `SCYL`（`785962`）/ `NSCY`（`1026230`）：`pplib/QSCYLI` @ `0x103BF3FC` 读 `PDIS`、`PHEI`、`|PDIA|` 与 `PAXI`；`PHEI <= 0` 时经 `pplib/HCHECK` @ `0x103C56B4` 将 `PHEI`、`PAXI` 与 `PDIS` 同步取反；中心沿单位化 `PAXI` 平移 `PDIS + PHEI / 2`，`ORIMAT` 定向，调 `MBXSNO`（无 `0.5` 下限钳制）。
3. `SBOX`（`1014841`）/ `NSBO`（`828671`）：`pplib/QSBOX` @ `0x103BFCEC` 读 `|PXLE|`、`|PYLE|`、`|PZLE|` 与 `(PX, PY, PZ)`，旋转为单位阵；三边长各自小于 `0.5` 时钳制到 `0.5`，调 `boxlib/MBXBOX` @ `0x55FACE8`。
4. `SDSH`（`702883`）/ `NSDS`（`908861`）：`pplib/QSDISH` @ `0x103C0CBC` 读 `PDIS`、`PHEI`、`|PDIA|`、`|PRAD|` 与 `PAXI`（`PHEI <= 0` 走 `HCHECK`），`PHEI` 与 `PDIA` 小于 `0.5` 时钳制到 `0.5`，`ORIMAT` 定向后调 `boxlib/MBXDSH` @ `0x55FB1F8`：先由 `boxlib/MBXCIR` @ `0x55FB004` 求底圆框；`PRAD <= 0` 按球冠半径 `R = (r^2 + h^2) / (2h)` 经 `mathlib/MTPOSE` @ `0x5611B5C` 检验世界三轴正负向极值点是否落在冠高内并调 `boxlib/MBXPOI` @ `0x55FB7B4`；`PRAD > 0` 按半椭球半轴 `(r, r, h)` 取单侧外扩 `sqrt((R_{i,x}^2 + R_{i,y}^2) r^2 + R_{i,z}^2 h^2)`。
5. `SCON`（`818038`）/ `NSCO`（`829400`）：`pplib/QSCONE` @ `0x103BFE40` 读 `PDIS`、`|PDIA|` 与 `PAXI`（经 `HCHECK`），中心沿单位化 `PAXI` 平移 `|PDIS| / 2`，`ORIMAT` 定向，`|PDIS|` 小于 `0.5` 钳制到 `0.5`，调 `MBXSNO`（顶径 `|PDIA|` 在 `+h/2`，底径 `0` 在 `-h/2`）。
6. `LSNO`（`837417`）/ `NLSN`（`821192`）：`pplib/QLSNOU` @ `0x103BFFC4` 读 `PTDI`、`PBDI`、`|PTDM|`、`|PBDM|`、`POFF`、`PAAX`、`PBAX`；`PTDI - PBDI < 0` 时对 `PBAX` 走 `HCHECK` 并互换顶底径；经 `mathlib/ORTHOG` @ `0x526B878` 正交化得标架，局部平移 `[POFF / 2, 0, (PTDI + PBDI) / 2]` 旋入 `PAAX` 原点；高度小于 `0.5` 钳制到 `0.5`，调 `MBXSNO`。
7. `LPYR`（`904404`）/ `NLPY`（`1035518`）：`pplib/QLPYRA` @ `0x103C07B4` 读 `|PBTP|`、`|PCTP|`、`|PBBT|`、`|PCBT|`、`PTDI`、`PBDI`、`PBOF`、`PCOF` 与 `PAAX`、`PBAX`、`PCAX`；`PTDI - PBDI <= 0` 时对 `PBAX` 走 `HCHECK` 并互换顶底边长；`ORTHOG` 后若 `PCAX · Y < 0` 则将 `PCOF` 取反（且 `NAXIS(PCAX)` 覆盖 `ORTHOG` 的退化错号）；高度小于 `0.5` 钳制到 `0.5`，调 `boxlib/MBXPYR` @ `0x55FBAB4` 对八个顶点做 `MBXPOI`。
8. `SCTO`（`841366`）/ `NSCT`（`927815`）/ `SRTO`（`841771`）/ `NSRT`（`938750`）：`pplib/QCTORU` @ `0x103C0E84` 与 `pplib/QRTORU` @ `0x103C0FA0` 调 `pplib/QTORUS` @ `0x103C5960` 由 `PAAX`、`PBAX` 解出环心、环半径 `R` 与扫角（弧度乘 `57.29577951308232` 转度）；`SCTO` 取 `r_in = R - |PDIA| / 2`、`r_out = R + |PDIA| / 2`、`h = max(r_out - r_in, 0.5)`，`SRTO` 取 `r_in = max(R - |PDIA| / 2, 0)`、`r_out = R + |PDIA| / 2`、`h = max(|PHEI|, 0.5)`。`boxlib/MBXTOR` @ `0x55FD2D8` 在 `0`、`|sweep|` 以及世界三轴经 `MTPOSE` 投到环局部 XY 平面的 `atan2(Y, X)` 极值角（折入 `[0, 180]` 且满足 `0.5 < deg < |sweep| - 0.5`）处调用 `boxlib/MBXSEC` @ `0x55FE03C` 投影截面矩形四角 `(r_out cos, r_out sin, ±h/2)` 与 `(r_in cos, r_in sin, ±h/2)`。
9. `SSLC`（`599770`）/ `NSSL`（`782015`）：`pplib/QSSLCY` @ `0x103C0514` 读 `PDIS`、`PHEI`、`|PDIA|`，经 `pplib/APARAM` @ `0x103C577C` 读四斜切角 `PXTS`、`PYTS`、`PXBS`、`PYBS`（度乘 `0.0174532925199433` 得弧度），`PHEI <= 0` 时连同四角一并取反；标架由 `mathlib/CSRTAX` @ `0x560AD30`（第三参 `3`）构造；`PHEI` 与 `PDIA` 小于 `0.5` 钳制到 `0.5`；`boxlib/MBXSLC` @ `0x55FC5D4` 将四角弧度钳制在 `[-1.48352986419518, 1.48352986419518]`，对上下两个端面椭圆调 `boxlib/MBXELL` @ `0x55FDD68`。
10. `SSPH`（`701101`）/ `NSSP`（`860747`）：`pplib/QSSPHE` @ `0x103C2480` 读 `|PDIA|`、`PDIS` 与 `PAXI`，中心沿单位化 `PAXI` 平移 `PDIS`，调 `boxlib/MBXSPH` @ `0x55FCC40` 取球心 `±|PDIA| / 2`（无 `0.5` 下限钳制）。
11. `SEXT`（`942751`）/ `NSEX`（`1008005`）与 `SREV`（`968617`）/ `NSRE`（`643505`）：分别经 `pplib/QSSEXT` @ `0x103B7FCC`（`origin = PAAX.origin + R · [PX, PY, PZ]`）与 `pplib/QSSREV` @ `0x103B81CC`（`|PANG| < 0.001` 作 `360`，钳制到 `[-360, 360]`，`origin = PAAX.origin + [PX, PY, PZ]`）求标架，再调 `dbboxlib/MBXSXT` @ `0x10376088` 遍历 `SLOO`（`837964`）下的 `SVER`（`889993`）/ `SPVE`（`646345`），只读 `(PX, PY)` 顶点（不离散 `PRAD` 圆角），由 `dbboxlib/MBXVER` @ `0x10375CB8` 投影上下端顶点（`SEXT`：`z = 0` 与 `z = |PHEI|`）或回转起止及 `90` / `180` / `270` 度象限极值点（`SREV`）。
12. `BOXI`（`726491`）与 `TUBE`（`631901`）：`pplib/QBOXI` @ `0x103BF6D8` 调 `MBXBOX(|PXLE|, 1.0, |PZLE|)`；`pplib/QTUBE` @ `0x103BF5C0` 在指令 @ `0x10371BEF` 直接将成员世界矩阵 `a2` 传给 `MBXSNO(a2, 1.0, 0.0, 0.0, |PDIA|, |PDIA|)`。
13. 二维型材截面原语 `SREC`（`594640`、`pplib/QSRECT` @ `0x103B88BC` / `boxlib/MBXSRE` @ `0x55FCD3C`）、`SANN`（`817255`、`pplib/QSANNU` @ `0x103B8E70` / `boxlib/MBXSAN` @ `0x55FC01C` / `boxlib/MBXARC` @ `0x55FD83C`）、`SPRO`（`840259`、`pplib/QSPROF` @ `0x103B8410`）仅用于结构型材目录，不在管道/风管/支吊架 `SCOM` 中出现，保留回退 `NeedsCaller`（`MemberBoxNeeded`）。

#### 3. 无 `GMRE` 的 `BEND` 回退路径（`cachegml/MBXGML` @ `0x10342683`）

当 `SCOM` 的 `GMRE` 为空且成员 noun 为 `BEND`（`620516`）时，`MBXCOM` `pseudocode.n` = 82–85 调 `cachegml/MBXGML` @ `0x10342683` → `cachegml/GTGEOM` @ `0x10341D2E` → `sub_107223D0` @ `0x107223D0` `pseudocode.n` = 52–57 → `sub_1072D8F0` @ `0x1072D8F0`：对光滑弯管（`NCUTS <= 0`、`RADI > 0`、`|ANGL| > 0`），由到达/离开端点与 `LSTU` 管子规格外径构造圆环（内径 `max(RADI - OD/2, 0.01)`、外径 `RADI + OD/2`）并经 `GMQLIM` @ `0x104025A0` 取世界框，同时置 `a16[1] = -1`（flags 位 1）；斜接弯头（`NCUTS > 0`）或缺少 `RADI` / `LSTU` 的退化情形回退 `NeedsCaller`。

## 复现命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD2BC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036CC5C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10370AF4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10376088
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10375CB8
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10342683
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x107223D0
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1072D8F0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FAB78
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FB004
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FB1F8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FC5D4
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FCA18
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FCC40
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FD2D8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FDD68
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FE03C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1036CC5C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10370AF4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10376088 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10375CB8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10342683 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1072D8F0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FD2D8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FE03C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB1F8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FC5D4
cargo test --release --test spamap_branch_codec_real -- --nocapture
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

## 反例

标准四目录库 Corpus（`ams8000_0001` 会话 1155 与会话 640、`ams7999_0001` 会话 236、`ams251142_0001` 会话 10、`TES023` 会话 109）：无（`7 076 / 7 076` 及会话 640 `2 309 / 2 309` 逐条目 11 字完全一致，反例 0）。

扩展六目录库附加核查（额外挂载 `ams6890_0001` 与 `ams7000_0001`，共 `9 569` 个可达成员，涵盖 18 种 noun）：`9 565 / 9 569` 逐条目 11 字一致，`flags` 全部一致；仅 `ams7999_0001` 引用 `ams7000_0001` 的 4 个 `SCTO` 构件（`24383/68034`、`24383/68036`、`24383/74145`、`24383/75548`）因坐标恰落在 `0.05 mm`（半个 `0.1 mm` 格点）中点上，32 位 x86 `msvcr120.dll` 与 64 位 x86_64 `ucrtbase.dll` 的 `sin` / `cos` 存在 1 ULP（`2^-53`）差异，使 `DNINT` 舍入相差 `1`（`0.1 mm`）。该 4 例已由 `tests/spamap_branch_codec_real.rs::six_catalogue_corpus_gmse_member_boxes_agree_within_crt_ulp` 钉住上界（`|delta| <= 1`、`flags` 严格相等）。
