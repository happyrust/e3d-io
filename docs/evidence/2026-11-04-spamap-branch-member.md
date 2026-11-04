# 取证：SPAMAP 分支树的成员——成员框、管子规格、Spatial_Flags

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.6–2.8
规则：spamap.branch.member_box, spamap.branch.tube_spec, spamap.branch.flags

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 1、2、9–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-member.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FD2BC`、`sub_102FD9D7` 在那里标为未读）。4.10 的 E3D_Session P 点位置核对（第二独立来源）也记入本文。
> `spamap.branch.member_box` 节已由 2.6 读完（源码一级，Corpus 核对待 6.7 回填）；`spamap.branch.tube_spec`（2.7）、`spamap.branch.flags`（2.8）仍为骨架。

## 环境

本轮（2.1 首轮）由四份 Phase_4_Evidence_Doc 共用：`2026-11-04-spamap-branch-walk.md`、`2026-11-04-spamap-branch-member.md`、`2026-11-04-spamap-branch-tube.md`、`2026-11-04-spamap-branch-recompute.md`。首条调用前与末条调用后对 Core_IDB、Core3D_IDB 各跑一次 `ib.ps1 env`（复现命令第 1、2、14、15 条），输出抄入下表。两个 IDB 首末哈希相同，本轮有效（需求 1 第 11 条）。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD | `deaedda8a18cb72352960fba3e8efec19a62cdbe` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

两个哈希与第三期 `2026-10-03-spamap-branch-entries.md` 所记相同。前一次 2.1 在报告前中断，其输出未经核实，故本轮从首条 `env` 起整轮重跑，上表与下表均为重跑所得（与中断前所记逐项相同）。本轮开始时 bridge 上已有打开这两个 IDB 的实例，未另起实例。本机执行策略禁止运行脚本，本轮各命令在 `PSExecutionPolicyPreference = Bypass` 的进程环境下执行，命令本身与「复现命令」相同。

子例程地址（复现命令第 3 条，Core3D_IDB 的 `funcs` 表）与交叉引用核对（第 4–13 条，`check_xrefs.ps1`），全部 PASS：

| 地址 | IDB 中的名字 | 函数范围（`end_ea` 不含） | 需求 / 前期文档中的称呼 | `check_xrefs.ps1` |
|---|---|---|---|---|
| `0x102FC293` | `sub_102FC293` | `0x102FC293`–`0x102FD2BC` | `mapboxlib/MPBXBR` | PASS，helper 2 = SQL 2（complete） |
| `0x102FD2BC` | `sub_102FD2BC` | `0x102FD2BC`–`0x102FD8C2` | 成员框、两端点与 flags | PASS，1 = 1（complete） |
| `0x102FD9D7` | `sub_102FD9D7` | `0x102FD9D7`–`0x102FE6A2` | 管子规格取类型、管径、flags | PASS，2 = 2（complete） |
| `0x102FECE3` | `sub_102FECE3` | `0x102FECE3`–`0x102FEE44` | TUBE 圆管框 | PASS，2 = 2（complete） |
| `0x102FE6A2` | `sub_102FE6A2` | `0x102FE6A2`–`0x102FE99B` | 非 TUBE 框 | PASS，2 = 2（complete） |
| `0x1025B49F` | `sub_1025B49F` | `0x1025B49F`–`0x1025B8B3` | 连通判定 | PASS，7 = 7（complete） |
| `0x102FE99B` | `sub_102FE99B` | `0x102FE99B`–`0x102FECE3` | 队列模式下的成员判定 | PASS，2 = 2（complete） |
| `0x10220F82` | `sub_10220F82` | `0x10220F82`–`0x10221257` | `maplist/MLSADD` | PASS，11 = 11（complete） |
| `0x102208C7` | `sub_102208C7` | `0x102208C7`–`0x10220BF3` | `maplist/VDEMPR` | PASS，2 = 2（complete） |
| `0x108E98FA` | `SPKBRK` | `0x108E98FA`–`0x108E9900` | `SPKBRK` | PASS，15 = 15（complete） |

- `SPKBRK` 按名字在 `funcs` 中只查到这一个；它只有 6 字节，算法是否在别处（跳板指向的目标）留 2.3 读。
- `0x102FC293` 2 条、`0x102FD2BC` 1 条与第三期文档的核对数相同。

### 本轮（2.6，`spamap.branch.member_box`）

2.6 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行（`powershell -NoProfile -ExecutionPolicy Bypass -File …`），命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `7e8b4014ab42b689db74e123b7eaab3861eaccdf` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时 HEAD = `7e8b4014ab42b689db74e123b7eaab3861eaccdf`（2.1 轮的 `deaedda…` 之后由并发子代理前移）；首末两次 `env` 的 HEAD 相同。交稿时若 HEAD 因并发子代理再前移，不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。

本轮引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

| 地址 | IDB 中的名字 | 本节中的称呼 | `check_xrefs.ps1` |
|---|---|---|---|
| `0x102FD2BC` | `sub_102FD2BC` | `mapboxlib/MBXCOM`（成员框、两端点、flags） | 见 2.1 轮表（1 = 1） |
| `0x102FD8C2` | `sub_102FD8C2` | `mapboxlib/MBXGO`（写条目） | PASS，12 = 12 |
| `0x10342683` | `sub_10342683` | `cachegml/MBXGML`（GML 缓存几何框） | PASS，6 = 6 |
| `0x1036CC5C` | `sub_1036CC5C` | `dbboxlib/MBXCAT`（目录几何集框） | PASS，9 = 9 |
| `0x10370AF4` | `sub_10370AF4` | MBXCAT 的框累加 | PASS，2 = 2 |
| `0x103782B8` | `GETRAM` | `desdblib/GETRAM`（成员位姿） | PASS，91 = 91 |
| `0x1038158C` | `sub_1038158C` | `desdblib/POFLG`（POSF / ORIF） | PASS，17 = 17 |
| `0x103B7CE4` | `CGOCAT` | `pplib/CGOCAT`（SPRE → CATR → SCOM 导航） | PASS，16 = 16 |
| `0x103BCEF8` | `PLEAVE` | `pplib/PLEAVE`（LEAV 点） | PASS，47 = 47 |
| `0x103BD1C4` | `PARRIV` | `pplib/PARRIV`（ARRI 点） | PASS，42 = 42 |
| `0x108C7000` | `sub_108C7000` | 数 SUBCOM 成员 | PASS，1 = 1 |
| `0x108EB156` | `MBXPOI` | `boxlib/MBXPOI` 跳板（`__imp_MBXPOI`，点框） | PASS，79 = 79 |

- `sub_102FD2BC`（MBXCOM）的交叉引用（1 条，唯一调用方 `MPBXBR`）已在本文 2.1 轮表中，本轮直接引用；其余为本轮新跑。
- `MBXPOI` @ `0x108EB156` 是 6 字节跳板（`funcs` 范围 `0x108EB156`–`0x108EB15C`），转调 `__imp_MBXPOI`（core.dll 的 `boxlib/MBXPOI`），与 2.9 的 `MBXCIR` / `MBXBOX` 跳板同一形式。

## 结论

`spamap.branch.member_box` 已由 2.6 读完（下，源码一级，Corpus 核对待 6.7 回填）；`spamap.branch.tube_spec`（2.7）与 `spamap.branch.flags`（2.8）仍为骨架。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）。

### `spamap.branch.member_box`

- 状态：源码已读完，成员 k = 0 框、两端点与 flags 的来源全部读出、可下结论；最终坐实 / 未坐实待 6.7 Corpus 核对回填（需求 1 第 13 条）。本节另给出 D1 的 `BUILT_IN_MEMBER_CASES` 候选判断（见下「闭式可算与须目录几何集」），其确切集合也待 6.7 在 Corpus 上确认。
- 例程：`sub_102FD2BC`（`mapboxlib/MBXCOM`，MTRENT 串在 `pseudocode.n` = 47）@ `0x102FD2BC`、`sub_102FC293`（`mapboxlib/MPBXBR`）@ `0x102FC293`，均在 Core3D_IDB。MBXCOM 调 `pplib/PARRIV` @ `0x103BD1C4`、`pplib/PLEAVE` @ `0x103BCEF8` 取两端点，调 `pplib/CGOCAT` @ `0x103B7CE4` 导航目录，调 `cachegml/MBXGML` @ `0x10342683`、`dbboxlib/MBXCAT` @ `0x1036CC5C`（后者再调 `sub_10370AF4` @ `0x10370AF4`）取成员框，调 `sub_108C7000` @ `0x108C7000` 数 SUBCOM、`desdblib/GETRAM` @ `0x103782B8` 取子件位姿；MPBXBR 在框无效时调 `boxlib/MBXPOI`（跳板 @ `0x108EB156`）取点框，并以 `mapboxlib/MBXGO` @ `0x102FD8C2` 写成员 k = 0 条目。任务所列 `pseudocode.n` = 116–136 即 MPBXBR 中「调 MBXCOM、框无效回退 MBXPOI、写 k = 0」的几行；本轮实际行号为 MBXCOM 调用 n = 115–130、MBXPOI n = 131–135、MBXGO n = 136–137。

**入口与成员世界系（MPBXBR @ `0x102FC293`）**：MPBXBR 第二参 `a2` 为分支（Branch_Owner）的世界变换。走到一个成员后，n = 110 `GETRAM(&v53)` 取该成员相对 owner 的位姿矩阵，n = 111 `CONCAT(&v55, a2, &v53)` 得成员世界变换 `v55 = a2 ∘ v53`。这与第三期 `ChainComposer`（`aabb.compose` = `CONCAT`、`aabb.ori_form`）逐字一致：成员位姿由 owner 世界系接成员自身 `GETRAM`（ORI / POS）组合而成，`GETRAM` 即第三期 `docs/evidence/2026-10-03-spamap-aabb-members.md` 所用的同一例程。n = 115–130 以 `v55` 作第二参调 MBXCOM。

**成员 k = 0 框的来源（MBXCOM @ `0x102FD2BC`，`*a4` 分支 n = 69–128）**：MBXCOM 的 MTRENT 串为 `mapboxlib/MBXCOM`；第四参 `a4`（= MPBXBR 的 `v18`，「记该成员」标志）为真时算框。
- n = 71 `DGETF(REF, &v32)`（REF = 535968，@ `0x10B2FE78`）取成员的目录件引用；n = 72 `DGETI(TYPE, &v21)`（TYPE = 642215，@ `0x10B2FE7C`）取成员 noun；n = 73 `DGETF(SPRE, &v33)`（SPRE = 643429，@ `0x10B2FE80`）取规格引用。
- n = 74 `CGOCAT(&v33, …)`（@ `0x103B7CE4`）从 SPRE 沿目录链导航：CGOCAT n = 41 `DGETF(CATR, …)`（CATR = 900345）跳到目录件，n = 58 `DGETI(GTYP, &v11)`（GTYP = 865141）读几何类型，n = 59、62 校验 `GTYP == 631901`（TUBE）且 noun `== 798355`（SCOM）。即目录链 **成员 → SPRE(643429) → CATR(900345) → SCOM**。
- 导航成功（`!v23`）后 n = 77 `DGETF(GMRE, &v34)`（GMRE = 643336，@ `0x10B2FE88`；`schema/e3d31/catalog/noun_layout.json` 中类型 ELEMENT 的几何集引用），n = 78 `DGOTO(&v34)` 进入该 SCOM 的几何集。即链再接一跳 **SCOM → GMRE(643336) → 几何集**。
- 进入几何集成功时（n = 87 else 支）n = 89 `MBXCAT(a2, a11, a16, &v23)`（@ `0x1036CC5C`，MTRENT `dbboxlib/MBXCAT`）遍历几何集求框：MBXCAT n = 23 `DFIND(NEXT, 1)`（NEXT = 942746，@ `0x10B69064`）逐个几何原语，n = 26 `DGETF(REF, …)`（535968）、n = 28 `GATIN1(…, OBST, …)`（OBST = 939021，@ `0x10B69074`）读遮挡标志，n = 37 `sub_10370AF4` 把该原语的框并入 `a11`。成员框 `a11` 即 **几何集（GMRE / GMSE 原语）的 AABB**。
- 进入几何集失败（`DGOTO` 报错，n = 79–86）且成员 noun `v21 == 620516`（BEND）时，n = 84 `MBXGML(&v32, &v21, a2, a11, &v23)`（@ `0x10342683`，MTRENT `cachegml/MBXGML`）改以**缓存 GML 几何**求框：MBXGML n = 26 `*a3 == 710633`（TUBI）走 `GTTUBG`、否则 `GTGEOM` 取几何，n = 38 `GMQLIM` 取框限；n = 85 置 `a16[1] = -1`。noun 不是 BEND 时 n = 82–83 `goto LABEL_28`，`a11` 不填、框无效。
- n = 123–127 `*a12 = (v23 ? 0 : -1)`：成员框有效标志 = 导航 / 取框无出错。`a4`（记该成员）为假、或 CGOCAT 失败（`v23`）时 `*a12` 保持 n = 50 的初值 0，框无效。

**两端点（P_Point）**：MBXCOM 的 `*a3` 分支（成员可算管件时，n = 56–68）取两端点。
- n = 58 `PARRIV(…, a9, …, a13)`（@ `0x103BD1C4`，MTRENT `pplib/PARRIV`）取 **ARRI** 点：PARRIV n = 21 `DGETI(ARRI, …)`（ARRI = 722197），n = 38 `GATPOS(APOS, …)`（APOS = 916786）取局部位置到 `v30`，n = 41 `GATDIR(ADIR, …)`（ADIR = 892405）取方向到 `v31`，n = 44 `GATREA(ABOR, …)`（ABOR = 896725）取通径（double）到 `a9`，n = 49 `GATWR1(ACON, …)`（ACON = 818020）取连接字。
- n = 63 `PLEAVE(…)`（@ `0x103BCEF8`，MTRENT `pplib/PLEAVE`）取 **LEAV** 点：对应 LEAV = 965343、LPOS = 916797、LDIR = 892416、LBOR = 896736、LCON = 818031，读法与 PARRIV 对称。
- MBXCOM 把局部量变换到世界系：n = 59–60 `TRAVEC(a5, a2=v55, &v30)` 得 ARRI 世界位置（`v56`），n = 61–62 `MVMULT(a7, v55, &v31)` 得 ARRI 世界方向（`v58`）；n = 64–67 同法得 LEAV 世界位置（`v57`）、方向（`v54`）。即 **两端点取 ARRI 与 LEAV，各取位置、方向、通径三项**；连接字（ACON / LCON）只被 PARRIV / PLEAVE 读来定端点有效标志（`a13` / `a14`），不进 MBXCOM 的端点输出。P_Point 的局部坐标取在**成员自身的局部标架**，经成员世界变换 `v55`（= `CONCAT(分支世界, GETRAM)`）由 `TRAVEC`（位置）、`MVMULT`（方向）转到世界，与第三期 `ChainComposer` 一致。这两端点供 Tube_Entry（2.9 的 `spamap.branch.tube_box`）用，不进成员 k = 0 框。
- `POFLG`（MPBXBR n = 112–113，`v17` 为真即成员可算管件时 `POFLG(&v21, &v22)` @ `0x1038158C`，MTRENT `desdblib/POFLG`）读 POSF（722860）/ ORIF（774699）两逻辑，供后续段的连通判定（2.5 / 2.10），不进成员 k = 0 框。

**`MBXPOI` 点框条件（MPBXBR n = 131–135）**：MBXCOM 返回后，MPBXBR

```
131  if ( (v23 & 1) == 0 ) {           // v23 = MBXCOM 的 *a12，成员框有效标志
133    v26 = -1;
134    MBXPOI(&v55, &unk_10B2FE10, &unk_10B2FE10, &unk_10B2FE10, &v51, &v26);
135  }
```

即**框无效（`(v23 & 1) == 0`）时**，以成员世界变换 `v55` 与三个 0（`0x10B2FE10` = 0，x / y / z 半外扩均 0）调 `MBXPOI`，得一个**成员世界原点处的零外扩点框** `v51`。随后 n = 136–137 `if ((v18 & 1) != 0)` 时 `MBXGO(&v51, &v52, tube = 0（`0x10B2FE38` = 0）, 有效 = -1（`0x10B2FE3C` = -1）, a5)`：成员 k = 0 条目用框 `v51`（真目录框或点框）、flags `v52` 写出，有效恒为 -1（框有效与否都写，与 branch-entries 文档「成员 k = 0 有效 = −1」一致）。

**「框无效」时 Member_Entry 7 个值字**：框无效时 `v51` = `MBXPOI` 点框（min = max = 成员世界原点、零外扩），`v52` = flags；flags 在 MBXCOM 只于取框成功路径置位（见下），无效路径保持 n = 53–55 的初值 0。`MBXGO` → `MAPINS` 以有效 = -1 写入这条 k = 0：7 个值字按第三期 `spamap.encoding`（`docs/evidence/2026-10-03-spamap-encoding.md`）编码一个零外扩 AABB——Key0 / bucket 取自成员世界原点（按 `spamap.rounding` 取整），三轴外扩为 0（`zero_extent` 路径），flags 字为 0。确切字位是否与 Corpus 相符待 6.7 回填。

**flags 出口（供 2.8）**：成员 k = 0 的 Spatial_Flags = MBXCOM 的 `a16`（= MPBXBR 的 `v52`）。出口为：MBXCOM n = 53–55 清零；MBXGML 路径 n = 85 置 `a16[1] = -1`；MBXCAT 路径由 `sub_1036CC5C` 置位——MBXCAT n = 31–34（`v13 == 1` 置 `a4[0]`、`v13 == 2` 置 `a4[1]`，`v13` 来自 `GATIN1(OBST)`）、n = 58–59（几何集嵌套时置 `a4[2]`）。逐位语义与常数归 2.8（`spamap.branch.flags`）。

**闭式可算与须目录几何集（D1）**：成员 k = 0 框**恒**来自目录几何集（GMRE / GMSE 原语，经 MBXCAT）或 BEND 的缓存 GML 几何（MBXGML），二者都要读目录几何、非元素属性闭式可算；唯一不依赖目录几何的是框无效时的 `MBXPOI` 点框，它只用成员世界原点（`v55` 的平移列）即可闭式算出。因此 D1 的 `BUILT_IN_MEMBER_CASES` 候选**只有点框一种**（成员世界原点、零外扩）；凡目录件与几何集解析得到的成员，其 k = 0 框都须由调用方给出（D1 推荐项的「须用到目录几何集的由调用方给出」）。这意味着按推荐默认，几乎所有成员的 k = 0 框都落在「调用方给框」一侧，Built_In 仅兜底点框——这点可能影响 D1 取舍，已在交回报告中标出；确切的闭式 / 须目录几何集成员分布待 6.7 在 Corpus 上统计。

**位姿组合与 PARRIV 两处取值**：位姿组合为 `CONCAT(分支世界 a2, 成员 GETRAM 位姿)`（MPBXBR n = 110–111），P_Point 局部坐标在成员局部标架，经 `v55` 以 `TRAVEC` / `MVMULT` 转世界——与第三期 `ChainComposer` 同。MBXCOM 的 ARRI 点由 n = 58 的 `PARRIV` 取；全量模式下 MPBXBR n = 203–219 把 MBXCOM 的 ARRI 世界输出（`v56` 位置、`v58` 方向、`v38` 通径）原样复制为下一段的「上一点」（`v50` / `v49` / `v36`），所以全量模式「上一点」与 MBXCOM 的 ARRI 点**逐值相同**（同一次 `PARRIV` 输出的复制）。队列模式的「上一点」由 `sub_102FE99B` 重取（2.11 的 `spamap.branch.queue`），据 2.11 线索其亦调 `PARRIV`；两处既是同一 `pplib/PARRIV`，给同一元素与同一变换时取值相同，队列侧的变换 / 标架与最终一致性由 2.11 合并确认。

**SUBCOM 子件（caveat）**：MBXCOM n = 90–120 在目录件有 SUBCOM 子件（`sub_108C7000` 数得 `v25 > 0`）时，对每个子件 `GETRAM` + `CONCAT`（n = 113–114）求世界变换、`MBXCAT`（n = 116）求框，并以 `MBXGO(&v39, a16, 0, -1, a17)`（n = 118）写入——用第十七参 `a17` 作目标表。但 MBXCOM 唯一调用方 MPBXBR（交叉引用 1 条）在 n = 115–130 只传 15 个实参（a2–a16），未传 a17；故该 SUBCOM 子写路径在 MPBXBR 语境下 `a17` 未绑定，是否对 Branch_Member 真写出额外 k = 0 条目**未坐实**（或目录 SCOM 无 SUBCOM 子件故不入此路径，或为反编译参数计数误差）。成员的主 k = 0 框（`a11`，由 n = 89 的 MBXCAT 求得、经 MPBXBR n = 137 写出）不受影响。此点与下探后代一并待 2.2（`spamap.branch.walk`）与 6.7 Corpus 确认。

- Corpus 核对：待 6.7 回填（本任务不跑 Corpus）。
- 依赖与范围：成员 k = 0 框依赖目录几何集的读取与 `spamap.branch.tube_spec`（2.7，管径 / 类型，影响 MBXGML 的 TUBI 分支）；两端点依赖目录 P_Point 求值（设计需求 2 的 `catalogue_pml` / `axis_spec`）。本节读到的来源与 Corpus 中 E3D 写的成员 k = 0 条目是否逐字相符待 6.7 回填；不符则按需求 1 第 13 条改记未坐实，并列不符个数与至少 1 个 refno。
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」。
- 属性名与 hash：本节的属性名由 `e3d_attlib::db1_dehash`（base-27）解码，并与 `schema/e3d31/catalog/noun_attr_fields.json`（ARRI 722197、LEAV 965343、POSF 722860、ORIF 774699、GTYP 865141）、`schema/e3d31/catalog/noun_layout.json`（GMRE 643336、CATR 900345）、`src/spatial/rules.rs`（OBST 939021）及第三期文档（SPRE 643429、TYPE 642215、REF 535968；aabb-members 的 GETRAM）对上；APOS / ADIR / ABOR / ACON、LPOS / LDIR / LBOR / LCON、TUBI（710633）、SCOM（798355）、BEND（620516）为 `db1_dehash` 解码（与上列已命名项同一 base-27 方案）。

### `spamap.branch.tube_spec`

- 状态：待取证（任务 2.7）
- 例程：`sub_102FD9D7` @ `0x102FD9D7`（Core3D_IDB）
- 须写出（需求 1 第 2 条）：由 LSTU / LSRO / HSTU / HSRO 取类型、管径、flags 的方法；管径取外径还是通径、取自哪个元素的哪个属性或目录参数（属性名与 hash，或参数序号）；规格元素到该元素的目录链；类型值（如 TUBE = 631901）读自哪个属性
- Corpus 核对：待 6.7 回填
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」

### `spamap.branch.flags`

- 状态：待取证（任务 2.8）
- 例程：`sub_102FD2BC` @ `0x102FD2BC` 与 `sub_102FD9D7` @ `0x102FD9D7` 的 flags 出口（行号待读）
- 须写出（需求 1 第 9 条，需求 3 第 4 条）：分支树条目 Spatial_Flags 每一位的来源（反编译行与所读属性或常数）；按 Corpus 各库最新会话中 Branch_Element 条目实际出现的每个 Spatial_Flags 值，分 k = 0 与 k = 1 给出条目个数（`e3d-descriptor spamap-census`，命令写入「复现命令」）
- Corpus 核对：待 2.8 计数与 6.7 回填
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」

## 复现命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 14、15 条为末条调用后的 `env`；第 3 条查子例程地址与 `SPKBRK`；第 4–13 条为交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x102FC293, 0x102FD2BC, 0x102FD9D7, 0x102FECE3, 0x102FE6A2, 0x1025B49F, 0x102FE99B, 0x10220F82, 0x102208C7) OR name LIKE '%SPKBRK%' ORDER BY start_ea"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FC293 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD2BC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD9D7 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FECE3 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FE6A2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1025B49F --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FE99B --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220F82 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102208C7 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E98FA --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

第 4–13 条各输出一行 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，数字即「环境」节表中所列。

### 本轮（2.6）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 MBXCOM 及其被调例程、MPBXBR 成员段的反编译，字段字读取（`pseudo.ps1` 的行号即「结论」所引 `pseudocode.n`），及新引用地址的交叉引用核对。`0x108EB156` 为 6 字节跳板，`pseudo.ps1` 输出 `thunk` 转调 `__imp_MBXPOI`。属性名由 `e3d_attlib::db1_dehash`（base-27）解码，并与 `schema/e3d31/catalog/noun_attr_fields.json`、`schema/e3d31/catalog/noun_layout.json`、`src/spatial/rules.rs` 的已命名项对上（见「结论」末「属性名与 hash」条）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD2BC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 105 140
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 200 220
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BD1C4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BCEF8
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B7CE4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036CC5C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10342683
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108C7000
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1038158C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108EB156
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FE10 AS a UNION ALL SELECT 0x10B2FE34 UNION ALL SELECT 0x10B2FE38 UNION ALL SELECT 0x10B2FE3C UNION ALL SELECT 0x10B2FE78 UNION ALL SELECT 0x10B2FE7C UNION ALL SELECT 0x10B2FE80 UNION ALL SELECT 0x10B2FE84 UNION ALL SELECT 0x10B2FE88 UNION ALL SELECT 0x10B2FE8C UNION ALL SELECT 0x10B2FE90 UNION ALL SELECT 0x10B6F118 UNION ALL SELECT 0x10B6F11C UNION ALL SELECT 0x10B6F120 UNION ALL SELECT 0x10B6F124 UNION ALL SELECT 0x10B6F128 UNION ALL SELECT 0x10B6F12C UNION ALL SELECT 0x10B6F130 UNION ALL SELECT 0x10B6F134 UNION ALL SELECT 0x10B6F138 UNION ALL SELECT 0x10B6F0E0 UNION ALL SELECT 0x10B6F0E4 UNION ALL SELECT 0x10B6F0E8 UNION ALL SELECT 0x10B6F0EC UNION ALL SELECT 0x10B6F0F0 UNION ALL SELECT 0x10B6F0F4 UNION ALL SELECT 0x10B6F0F8 UNION ALL SELECT 0x10B6F0FC UNION ALL SELECT 0x10B6F100 UNION ALL SELECT 0x10B6EB84 UNION ALL SELECT 0x10B6EB88 UNION ALL SELECT 0x10B6EB8C UNION ALL SELECT 0x10B6EB90 UNION ALL SELECT 0x10B6EB94 UNION ALL SELECT 0x10B6EB98 UNION ALL SELECT 0x10B6EB9C UNION ALL SELECT 0x10B6EBA0 UNION ALL SELECT 0x10B6EBA4 UNION ALL SELECT 0x10B69DA8 UNION ALL SELECT 0x10B69DAC UNION ALL SELECT 0x10B69064 UNION ALL SELECT 0x10B69068 UNION ALL SELECT 0x10B6906C UNION ALL SELECT 0x10B69070 UNION ALL SELECT 0x10B69074)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x102FD2BC, 0x102FC293, 0x103BD1C4, 0x103BCEF8, 0x103B7CE4, 0x1036CC5C, 0x10342683, 0x108C7000, 0x1038158C, 0x108EB156, 0x10370AF4, 0x103782B8) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD8C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10342683 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1036CC5C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10370AF4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103782B8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038158C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B7CE4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BCEF8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BD1C4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C7000 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB156 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

字段字读取两条的 `(ea, v)` 即「结论」中各属性名后的十进制 hash；交叉引用 11 条各输出 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，`helper = sql`（本轮结果：`0x102FD8C2` 12、`0x10342683` 6、`0x1036CC5C` 9、`0x10370AF4` 2、`0x103782B8` 91、`0x1038158C` 17、`0x103B7CE4` 16、`0x103BCEF8` 47、`0x103BD1C4` 42、`0x108C7000` 1、`0x108EB156` 79）。

## 反例

待取证；各节的 Corpus 反例在 6.7 用候选跑出后回填。

