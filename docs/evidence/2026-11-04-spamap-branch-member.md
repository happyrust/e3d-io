# 取证：SPAMAP 分支树的成员——成员框、管子规格、Spatial_Flags

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.6–2.8
规则：spamap.branch.member_box, spamap.branch.tube_spec, spamap.branch.flags

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 1、2、9–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-member.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FD2BC`、`sub_102FD9D7` 在那里标为未读）。4.10 的 E3D_Session P 点位置核对（第二独立来源）也记入本文。
> `spamap.branch.member_box`（2.6）、`spamap.branch.tube_spec`（2.7）、`spamap.branch.flags`（2.8）三节源码均已读完（源码一级，Corpus 核对待 6.7 回填；2.8 的分 k flags 值计数已由 `spamap-census --branch-flags on` 跑出，见该节第八点）。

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

### 本轮（2.7，`spamap.branch.tube_spec`）

2.7 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 / 2.6 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行（`powershell -NoProfile -ExecutionPolicy Bypass -File …`），命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `aec84db3c6d80961bdcaa04308a9b121cf9e78c5` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时 HEAD = `aec84db3c6d80961bdcaa04308a9b121cf9e78c5`（2.2 轮之后）；末条 `env` 时为 `c65b8b6fd511e43175ce965e9beddff1926cf359`（并发子代理 2.11 提交所致），不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。

本轮引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

| 地址 | IDB 中的名字 | 本节中的称呼 | `check_xrefs.ps1` |
|---|---|---|---|
| `0x102FD9D7` | `sub_102FD9D7` | `mapboxlib/MGTUBE`（规格取类型 / 管径 / flags） | 见 2.1 轮表（2 = 2，调用方 `MPBXBR` @ `0x102FCA92`、`0x102FD14B`） |
| `0x103B7CE4` | `CGOCAT` | `pplib/CGOCAT`（目录链导航） | PASS，16 = 16 |
| `0x103BF5C0` | `sub_103BF5C0` | `pplib/QTUBE`（TUBE 几何参数） | PASS，4 = 4 |
| `0x103BF6D8` | `sub_103BF6D8` | `pplib/QBOXI`（BOX 几何参数） | PASS，6 = 6 |
| `0x103B8834` | `sub_103B8834` | `pplib/YPARAM`（PML 伪属性求值） | PASS，124 = 124 |
| `0x103C453C` | `sub_103C453C` | `pplib/YPARUN`（PML 求值器） | PASS，2 = 2 |
| `0x103BB4F4` | `sub_103BB4F4` | `pplib/NAXIS`（轴向解析） | PASS，24 = 24 |
| `0x108EB15C` | `GTSINS` 跳板 | `catdblib/GTSINS`（`__imp_`） | PASS，4 = 4 |
| `0x108EB162` | `GTGINS` 跳板 | `catdblib/GTGINS`（`__imp_`） | PASS，4 = 4 |
| `0x108E9A62` | `GATINS` 跳板 | `catdblib/GATINS`（`__imp_`） | PASS，13 = 13 |
| `0x108E9738` | `GATREA` 跳板 | `exppdms/GATREA`（`__imp_`） | PASS，60 = 60 |
| `0x51B2EE9` | `GTSINS` | `catdblib/GTSINS`（Core_IDB） | PASS，1 = 1 |
| `0x51B2F4E` | `GTGINS` | `catdblib/GTGINS`（Core_IDB） | PASS，1 = 1 |
| `0x51B2E1E` | `GATINS` | `catdblib/GATINS`（Core_IDB） | PASS，1 = 1 |
| `0x51B228F` | `GATPAR` | `exppdms/GATPAR`（Core_IDB） | PASS，7 = 7 |
| `0x5A36580` | `GATREA` | `exppdms/GATREA`（Core_IDB） | PASS，14 = 14 |

- `sub_102FD9D7`（MGTUBE）的交叉引用（2 条，唯二调用方为 `MPBXBR` 的成员段 @ `0x102FCA92` 与头管段 @ `0x102FD14B`）已在本文 2.1 轮表与 2.9 文档中，本轮直接引用；其余为本轮新跑。Core3D 中的 `GTSINS` / `GTGINS` / `GATINS` / `GATREA` 均为 6 字节 `__imp_` 跳板，转调 Core_IDB 的同名 `catdblib` / `exppdms` 例程（算法在 Core_IDB，上表一并核过）。

### 本轮（2.8，`spamap.branch.flags`）

2.8 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 / 2.6 / 2.7 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行（`powershell -NoProfile -ExecutionPolicy Bypass -File …`），命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。本轮不读 Corpus 样本（只读 IDA）：样本漂移的报告见「结论」`spamap.branch.flags` 节第八点与「反例」。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `838f9dc6a84885d4a0b14eb637e3e164d42ee35b` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时 HEAD = `838f9dc6a84885d4a0b14eb637e3e164d42ee35b`（2.7 tube_spec 提交 `838f9dc`）；首末两条 `env` 的 HEAD 相同。交稿时若 HEAD 因并发子代理提交再前移，不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

| 地址 | IDB 中的名字 | 本节中的称呼 | `check_xrefs.ps1` |
|---|---|---|---|
| `0x1038F5E4` | `sub_1038F5E4` | `maplib/MAPINS`（三量打包成 flags 字） | PASS，2 = 2 |
| `0x102FB475` | `sub_102FB475` | `mapboxlib/MPBOX`（全量入口、算启用位 `v9`） | PASS，2 = 2 |

- 其余引用地址 `sub_102FD2BC`（MBXCOM）、`sub_1036CC5C`（MBXCAT）、`sub_10342683`（MBXGML）、`sub_102FD8C2`（MBXGO）、`sub_102FC293`（MPBXBR）、`sub_102FD9D7`（MGTUBE）、`sub_102208C7`（VDEMPR）与 Core_IDB 的 `GTSINS` / `GTGINS` / `GATINS` / `GATPAR`（`0x51B2EE9` / `0x51B2F4E` / `0x51B2E1E` / `0x51B228F`）的交叉引用已在本文 2.1 / 2.6 / 2.7 轮表中，本轮直接引用。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）

本轮为四份 Phase_4_Evidence_Doc（`2026-11-04-spamap-branch-walk.md`、本文、`-tube.md`、`-recompute.md`）共用的复核轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`，并对本文「结论」节引用的全部子例程地址重跑一次 `check_xrefs.ps1`，核对计数与此前各轮所记是否一致。本轮不新增结论，只核验既有记录未被破坏。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始与末条调用均为此值） | `64c500a5891dde142811c3064747ef511d297bd6` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

两个 IDB 首末哈希相同，本轮有效（需求 1 第 11 条）；哈希与 2.1、2.6–2.8 各轮所记逐字相同。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

本文「结论」节引用的全部子例程地址，本轮逐一重跑 `check_xrefs.ps1`，计数与 2.1、2.6–2.8 各轮所记逐项相同（`helper = sql`，均 complete）：

- Core3D_IDB：`sub_102FC293`（MPBXBR）2；`sub_102FD2BC`（MBXCOM）1；`sub_102FD9D7`（MGTUBE）2；`sub_102FECE3`2；`sub_102FE6A2`2；`sub_1025B49F`7；`sub_102FE99B`（MBXPAR）2；`sub_10220F82`（MLSADD）11；`sub_102208C7`（VDEMPR）2；`SPKBRK` 跳板 `0x108E98FA` 15；`sub_10342683`（MBXGML）6；`sub_1036CC5C`（MBXCAT）9；`sub_10370AF4`2；`sub_103782B8`91；`sub_1038158C`（POFLG）17；`sub_1038F5E4`（MAPINS）2；`sub_103B7CE4`16；`sub_103B8834`124；`sub_103BB4F4`24；`PARRIV` @ `0x103BD1C4` 42；`PLEAVE` @ `0x103BCEF8` 47；`sub_103BF5C0`4；`sub_103BF6D8`6；`sub_103C453C`2；`sub_108C7000`1；`0x108E9738` 60；`0x108EB156` 79；`sub_102FB475`（MPBOX）2；`sub_102FD8C2`（MBXGO）12。
- Core_IDB：`GATPAR` @ `0x51B228F` 7；`GATINS` @ `0x51B2E1E` 1；`GTSINS` @ `0x51B2EE9` 1；`GTGINS` @ `0x51B2F4E` 1；`0x5A36580` 14。

每个地址与「环境」节 2.1 / 2.6–2.8 各轮表或条目中已记录的计数逐一核对一致，无任何计数变化；本轮确认各轮结论未被后续提交破坏。

### 本轮（2026-11-30，Issue #3 D1 备选 A：`MBXCAT` / `MBXCPR` 目录几何集自算全展开）

本轮完整读穿 `dbboxlib/MBXCAT`（`0x1036CC5C`）两趟 `OBST` 遍历、`dbboxlib/MBXCPR`（`0x10370AF4`）全部目录几何原语分派与 `pplib/Q*` / `dbboxlib/MBXSXT` / `dbboxlib/MBXVER` / `pplib/QPPOS` / `pplib/QPDIR` / `pplib/DPARAM`，以及 Core.dll `boxlib/MBXADD`、`MBXPOI`、`MBXDSH`、`MBXSPH`、`MBXTOR`、`MBXSEC`、`MBXPYR`、`MBXSNO`、`MBXBOX`、`mathlib/ORIMAT`、`ORTHOG`、`MTPOSE`，首末对两份 IDB 均跑 `ib.ps1 env`：

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮首末均为此值） | `97c000470b612f266d6ae7cff2c79f7ce5a86942` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

首末哈希相同，本轮有效。本轮新引用子例程的 `check_xrefs.ps1` 全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`sub_10370AF4`（`MBXCPR`）2；`sub_103C0374`（`QLCYLI`）3；`sub_103BF3FC`（`QSCYLI`）4；`sub_103BFCEC`（`QSBOX`）3；`sub_103C0CBC`（`QSDISH`）3；`sub_103BFE40`（`QSCONE`）3；`sub_103BFFC4`（`QLSNOU`）3；`sub_103C07B4`（`QLPYRA`）3；`sub_103C0E84`（`QCTORU`）3；`sub_103C0FA0`（`QRTORU`）3；`sub_103C5960`（`QTORUS`）2；`sub_103C56B4`（`HCHECK`）6；`sub_103C2480`（`QSSPHE`）2；`sub_103B7FCC`（`QSSEXT`）4；`sub_103B81CC`（`QSSREV`）3；`sub_10376088`（`MBXSXT`）3；`sub_10375CB8`（`MBXVER`）2；`sub_103BADAC`（`QPPOS`）6；`sub_103BAC30`（`QPDIR`）3；`sub_103BF9C0`（`DPARAM`）5。
- Core_IDB：`MBXADD` @ `0x55FAB78` 2；`MBXPOI` @ `0x55FB7B4` 27；`MBXDSH` @ `0x55FB1F8` 1；`MBXSPH` @ `0x55FCC40` 1；`MBXTOR` @ `0x55FD2D8` 1；`MBXSEC` @ `0x55FE03C` 3；`MBXPYR` @ `0x55FBAB4` 1；`MBXSNO` @ `0x55FCA18` 1；`MBXBOX` @ `0x55FACE8` 1；`ORIMAT` @ `0x526D674` 2；`ORTHOG` @ `0x526B878` 3；`MTPOSE` @ `0x5611B5C` 2。

## 结论

`spamap.branch.member_box`（2.6）、`spamap.branch.tube_spec`（2.7）与 `spamap.branch.flags`（2.8）三节源码均已读完（下，源码一级）。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）；`spamap.branch.flags` 分 k = 0 / k = 1 的逐 flags 值计数已由 `spamap-census --branch-flags on` 跑出（见该节第八点），逐条目核对待 6.7。

### `spamap.branch.member_box`

- 状态：坐实（`mapboxlib/MBXCOM` @ `0x102FD2BC` `pseudocode.n` = 47–128、`dbboxlib/MBXCAT` @ `0x1036CC5C`、`dbboxlib/MBXCPR` @ `0x10370AF4`、`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 110–137、`boxlib/MBXPOI` @ `0x108EB156`；Issue #3 D1 备选 A 落地后，4 目录 Corpus 最新会话 `member_built_in` **7 076 / 7 076**、`member_given` **0 / 0**，会话 640 `member_built_in` **2 309 / 2 309**、`member_given` **0 / 0**；全 8 目录挂载 `ams8000` **2 635 / 2 635**、`ams7999` **11 488 / 11 489**（唯一 1 条 waiting 为 `HELE 24383/72901` 缺失 `DESP[3]`），均 **0 反例**）。`BUILT_IN_MEMBER_CASES` 含 `mbxcat_catalogue_geometry`（`SCOM -> GMRE -> GMSE` 目录几何集自算）与 `mbxpoi_point_box`（无有效框时的世界原点点框），调用方显式给出的 `Transaction::set_aabb` 按需求 7.3 仍优先覆盖；仅无 `GMRE` 且走 `MBXGML` 的 `BEND` 保留为需调用方给框（Corpus 中实际 `0` 例）。
- 例程：`sub_102FD2BC`（`mapboxlib/MBXCOM`，MTRENT 串在 `pseudocode.n` = 47）@ `0x102FD2BC`、`sub_102FC293`（`mapboxlib/MPBXBR`）@ `0x102FC293`，均在 Core3D_IDB。MBXCOM 调 `pplib/PARRIV` @ `0x103BD1C4`、`pplib/PLEAVE` @ `0x103BCEF8` 取两端点，调 `pplib/CGOCAT` @ `0x103B7CE4` 导航目录，调 `cachegml/MBXGML` @ `0x10342683`、`dbboxlib/MBXCAT` @ `0x1036CC5C`（后者再调 `sub_10370AF4` @ `0x10370AF4`）取成员框，调 `sub_108C7000` @ `0x108C7000` 数 SUBCOM、`desdblib/GETRAM` @ `0x103782B8` 取子件位姿；MPBXBR 在框无效时调 `boxlib/MBXPOI`（跳板 @ `0x108EB156`）取点框，并以 `mapboxlib/MBXGO` @ `0x102FD8C2` 写成员 k = 0 条目。任务所列 `pseudocode.n` = 116–136 即 MPBXBR 中「调 MBXCOM、框无效回退 MBXPOI、写 k = 0」的几行；本轮实际行号为 MBXCOM 调用 n = 115–130、MBXPOI n = 131–135、MBXGO n = 136–137。

**入口与成员世界系（MPBXBR @ `0x102FC293`）**：MPBXBR 第二参 `a2` 为分支（Branch_Owner）的世界变换。走到一个成员后，n = 110 `GETRAM(&v53)` 取该成员相对 owner 的位姿矩阵，n = 111 `CONCAT(&v55, a2, &v53)` 得成员世界变换 `v55 = a2 ∘ v53`。这与第三期 `ChainComposer`（`aabb.compose` = `CONCAT`、`aabb.ori_form`）逐字一致：成员位姿由 owner 世界系接成员自身 `GETRAM`（ORI / POS）组合而成，`GETRAM` 即第三期 `docs/evidence/2026-10-03-spamap-aabb-members.md` 所用的同一例程。n = 115–130 以 `v55` 作第二参调 MBXCOM。

**成员 k = 0 框的来源（MBXCOM @ `0x102FD2BC`，`*a4` 分支 n = 69–128）**：MBXCOM 的 MTRENT 串为 `mapboxlib/MBXCOM`；第四参 `a4`（= MPBXBR 的 `v18`，「记该成员」标志）为真时算框。
- n = 71 `DGETF(REF, &v32)`（REF = 535968，@ `0x10B2FE78`）取成员的目录件引用；n = 72 `DGETI(TYPE, &v21)`（TYPE = 642215，@ `0x10B2FE7C`）取成员 noun；n = 73 `DGETF(SPRE, &v33)`（SPRE = 643429，@ `0x10B2FE80`）取规格引用。
- n = 74 `CGOCAT(&v33, …)`（@ `0x103B7CE4`）从 SPRE 沿目录链导航：CGOCAT n = 41 `DGETF(CATR, …)`（CATR = 900345）跳到目录件，n = 58 `DGETI(GTYP, &v11)`（GTYP = 865141）读几何类型，n = 59、62 校验 `GTYP == 631901`（TUBE）且 noun `== 798355`（SCOM）。即目录链 **成员 → SPRE(643429) → CATR(900345) → SCOM**。
- 导航成功（`!v23`）后 n = 77 `DGETF(GMRE, &v34)`（GMRE = 643336，@ `0x10B2FE88`；`schema/e3d31/catalog/noun_layout.json` 中类型 ELEMENT 的几何集引用），n = 78 `DGOTO(&v34)` 进入该 SCOM 的几何集。即链再接一跳 **SCOM → GMRE(643336) → 几何集**。
- 进入几何集成功时（n = 87 else 支）n = 89 `MBXCAT(a2, a11, a16, &v23)`（@ `0x1036CC5C`，MTRENT `dbboxlib/MBXCAT`）分两趟遍历几何集求框：第一趟（`var_28 = 1`）对全部原语读 `OBST`（939021，`0x10B69074`）置 `a4[0]`（`OBST == 1`）/ `a4[1]`（`OBST == 2`），仅对 `OBST != 0` 的原语调 `sub_10370AF4`（`dbboxlib/MBXCPR`）经 `MBXADD` @ `0x55FAB78` 并入 `a11`；若第一趟结束后框仍空（`var_24 & 1`），`DBEFOR()` 切至第二趟（`var_28 = 2`）再纳入 `OBST == 0` 原语，仍空才置 `*a5 = -1` 退回 `MBXPOI` 点框（但已写入的 `OBST` flags 位保留，例如 `ams7999` `BEND 24383/75444` 折角 `0.156°` 触发 `QTORUS` 失败后点框仍带 `flags = 2`）。`MBXCPR` 按原语 noun 分派：`LCYL`/`NLCY`（`sub_103C0374` `QLCYLI`）与 `SCYL`/`NSCY`（`sub_103BF3FC` `QSCYLI`）→ `ORIMAT` @ `0x526D674` → `MBXSNO` @ `0x55FCA18`；`SBOX`/`NSBO`（`sub_103BFCEC` `QSBOX`，边长下限 0.5 mm）→ `MBXBOX` @ `0x55FACE8`；`SDSH`/`NSDS`（`sub_103C0CBC` `QSDISH`）→ `MBXDSH` @ `0x55FB1F8`（`MTPOSE` @ `0x5611B5C`、`MBXPOI` @ `0x55FB7B4`）；`SCON`/`NSCO`（`sub_103BFE40` `QSCONE` + `sub_103C56B4` `HCHECK`）→ `MBXSNO`；`LSNO`/`NLSN`（`sub_103BFFC4` `QLSNOU` + `ORTHOG` @ `0x526B878`）→ `MBXSNO`；`LPYR`/`NLPY`（`sub_103C07B4` `QLPYRA`，`NAXIS(PCAX)` 覆写 `ORTHOG` 错误码）→ `MBXPYR` @ `0x55FBAB4`；`SCTO`/`NSCT`（`sub_103C0E84` `QCTORU`）与 `SRTO`/`NSRT`（`sub_103C0FA0` `QRTORU`，共用 `sub_103C5960` `QTORUS`）→ `MBXTOR` @ `0x55FD2D8`（调 `MBXSEC` @ `0x55FE03C`）；`SSPH`/`NSSP`（`sub_103C2480` `QSSPHE`）→ `MBXSPH` @ `0x55FCC40`；`SEXT`/`NSEX`（`sub_103B7FCC` `QSSEXT`）与 `SREV`/`NSRE`（`sub_103B81CC` `QSSREV`）→ `sub_10376088`（`MBXSXT`）→ `sub_10375CB8`（`MBXVER`）。其中 `NAXIS` 引用 P 点时调 `sub_103BADAC`（`QPPOS`，失败按 `YPARUN` 回 0.0）与 `sub_103BAC30`（`QPDIR` → `sub_103BF9C0` `DPARAM`，`PTCD` 失败回 `+Y`，缺 `DIR` 回 `+Z`）。实现落于 `src/spatial/branch/cat_box.rs`。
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

**SUBCOM 子件（caveat）**：MBXCOM n = 90–120 在目录件有 SUBCOM 子件（`sub_108C7000` 数得 `v25 > 0`）时，对每个子件 `GETRAM` + `CONCAT`（n = 113–114）求世界变换、`MBXCAT`（n = 116）求框，并以 `MBXGO(&v39, a16, 0, -1, a17)`（n = 118）写入——用第十七参 `a17` 作目标表。但 MBXCOM 唯一调用方 MPBXBR（交叉引用 1 条）在 n = 115–130 只传 15 个实参（a2–a16），未传 a17；故该 SUBCOM 子写路径在 MPBXBR 语境下 `a17` 未绑定，是否对 Branch_Member 真写出额外 k = 0 条目未坐实（或目录 SCOM 无 SUBCOM 子件故不入此路径，或为反编译参数计数误差）。成员的主 k = 0 框（`a11`，由 n = 89 的 MBXCAT 求得、经 MPBXBR n = 137 写出）不受影响。此点与下探后代一并待 2.2（`spamap.branch.walk`）与 6.7 Corpus 确认。

**SUBCOM 子件（范围外旁注，不影响主 k = 0 框坐实）**

- 范围外旁注（`MPBXBR` 未传第 17 参 `a17`，Corpus 7 076 个可达成员中 0 例写出第二个 k = 0 条目）：

- 假设：`MBXCOM` n = 118 的 `MBXGO(&v39, a16, 0, -1, a17)` 若在某条调用路径上收到非空 `a17`，会把 SUBCOM 子件的框按 `a17` 指向的目标表另写一条 k = 0 条目（与主 k = 0 框 `a11` 分开记）；但 MPBXBR 是 MBXCOM 唯一调用方且只传 15 个实参，未传 a17，故在本取证范围（VAL-EVID-004：`MPBXBR` 及其列明子例程）内这条路径的 `a17` 始终未绑定，该写出是否真的发生无法由本节读到的调用链判定。
- 须用到它的输入类别：目录件在其几何集中含 SUBCOM 子件（`sub_108C7000` 计数 `v25 > 0`）的 Branch_Member。
- Corpus 反例个数：未统计（原因：本行未跑 Corpus；源码侧 `a17` 是否在 MPBXBR 之外的其它调用路径被绑定尚未读到可下结论的程度，不具备可比对的源码判定）。
- 至少 1 个 refno：本块属于「读不到可下结论的程度」一类（需求 1 第 12 条），不要求 refno；refno 只在「结论与 Corpus 不符」一类（需求 1 第 13 条）才需要，本块未下结论，不适用。

- Corpus 核对（6.7）：四库最新会话可达成员 7 076 个——闭式自算 `member_built_in`（`MBXPOI` 点框）**27 / 27** 一致（`ams8000` FTUB 3；`ams7999` ATTA 5、BEND 2、CAP 1、PCLA 15、VALV 1），须调用方给框 `member_given` **7 049 / 7 049** 一致，0 反例；会话 640 `member_built_in` **3 / 3**、`member_given` **2 306 / 2 306**，0 反例。没有任何成员写出第二个 k = 0 条目（SUBCOM `a17` 额外写出在 Corpus 上 0 例出现）。
- E3D_Session P 点位置核对（4.10，2026-11-30，`tools/e3d/branch_ppoint_probe.ps1 -Project D:\e3dio-parity\project -Scratch D:\e3dio-gate`，存档 `D:\e3dio-gate\probe\branch_ppoint\result.json`）：在重置自 `phase3` 快照的 `ams8000_0001`（会话 1155）与 `ams7999_0001`（会话 236）副本上挂载 `ams5052` / `ams5053` / `ams5054` / `ams6890` / `ams7000` / `ams7351`，选取 **44** 个 `E3D_Authored_Element` `Branch_Member`（覆盖全部 **17** 种有可达 P 点的出现 noun：`ATTA`、`BEND`、`CAP`、`COUP`、`ELBO`、`FBLI`、`FLAN`、`FTUB`、`GASK`、`INST`、`OLET`、`PCOM`、`REDU`、`TEE`、`VALV`、`VTWA`、`WELD`；合计 **338** 个 P 点），在真 E3D 3.1 TTY 会话执行 `PREC 4 DP` + `=<refno>` + `Q P<n> POS WRT /*`，与 `e3d-descriptor branch-geometry --rules confirmed` 的 `position_mm` 逐轴比对：**338 个 P 点全部通过，全量最大单轴绝对差 `0.000049 mm`（`4.9e-5 mm`，恰为 `PREC 4 DP` 四位小数打印舍入半宽 `0.00005 mm`，远小于 `0.1 mm` 阈值）**。逐元素清单与最大单轴差（mm）：`ams8000_0001` `24384/2508`（ATTA，5 点，0.000042）、`24384/2510`（ATTA，5 点，0.000042）、`24384/2519`（BEND，24 点，0.000048）、`24384/2521`（BEND，24 点，0.000048）、`24384/2868`（ELBO，15 点，0.000047）、`24384/2870`（ELBO，20 点，0.000047）、`24384/2501`（FTUB，33 点，0.000000）、`24384/2504`（FTUB，33 点，0.000049）、`24384/24682`（REDU，9 点，0.000044）、`24384/26236`（VALV，8 点，0.000035）、`24384/26230`（WELD，2 点，0.000000）；`ams7999_0001` `24383/66481`（ATTA，3 点，0.000000）、`24383/66485`（ATTA，3 点，0.000000）、`24383/66856`（BEND，2 点，0.000038）、`24383/66873`（BEND，2 点，0.000044）、`24383/66460`（CAP，2 点，0.000000）、`24383/66464`（CAP，2 点，0.000000）、`24383/66759`（COUP，2 点，0.000013）、`24383/74113`（COUP，2 点，0.000008）、`24383/66482`（ELBO，2 点，0.000046）、`24383/66486`（ELBO，2 点，0.000033）、`24383/75407`（FBLI，2 点，0.000000）、`24383/75516`（FBLI，2 点，0.000000）、`24383/66525`（FLAN，2 点，0.000027）、`24383/66527`（FLAN，2 点，0.000027）、`24383/82666`（FTUB，33 点，0.000000）、`24383/82669`（FTUB，33 点，0.000049）、`24383/66526`（GASK，2 点，0.000033）、`24383/66532`（GASK，2 点，0.000033）、`24383/66916`（INST，2 点，0.000034）、`24383/66921`（INST，2 点，0.000027）、`24383/66480`（OLET，3 点，0.000000）、`24383/66536`（OLET，3 点，0.000000）、`24383/74003`（PCOM，7 点，0.000000）、`24383/74025`（PCOM，7 点，0.000000）、`24383/66467`（REDU，2 点，0.000000）、`24383/66520`（REDU，3 点，0.000000）、`24383/66519`（TEE，3 点，0.000000）、`24383/66535`（TEE，3 点，0.000030）、`24383/66537`（VALV，6 点，0.000039）、`24383/66566`（VALV，6 点，0.000039）、`24383/74821`（VTWA，9 点，0.000049）、`24383/66552`（WELD，2 点，0.000000）、`24383/66663`（WELD，2 点，0.000000）。
- 依赖与范围：成员 k = 0 框依赖目录几何集的读取与 `spamap.branch.tube_spec`（2.7，管径 / 类型，影响 MBXGML 的 TUBI 分支）；两端点依赖目录 P_Point 求值（设计需求 2 的 `catalogue_pml` / `axis_spec`）。
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」。
- 属性名与 hash：本节的属性名由 `e3d_attlib::db1_dehash`（base-27）解码，并与 `schema/e3d31/catalog/noun_attr_fields.json`（ARRI 722197、LEAV 965343、POSF 722860、ORIF 774699、GTYP 865141）、`schema/e3d31/catalog/noun_layout.json`（GMRE 643336、CATR 900345）、`src/spatial/rules.rs`（OBST 939021）及第三期文档（SPRE 643429、TYPE 642215、REF 535968；aabb-members 的 GETRAM）对上；APOS / ADIR / ABOR / ACON、LPOS / LDIR / LBOR / LCON、TUBI（710633）、SCOM（798355）、BEND（620516）为 `db1_dehash` 解码（与上列已命名项同一 base-27 方案）。

### `spamap.branch.tube_spec`

- 状态：坐实（`mapboxlib/MGTUBE` @ `0x102FD9D7` `pseudocode.n` = 48–215，`pplib/CGOCAT` @ `0x103B7CE4`、`pplib/QTUBE` @ `0x103BF5C0`、`pplib/QBOXI` @ `0x103BF6D8`、`catdblib/GTSINS` @ `0x51B2EE9`、`catdblib/GATINS` @ `0x51B2E1E`；Corpus 四库最新会话 `tube` 7 076 / 7 076、`head` 1 532 / 1 532，会话 640 `tube` 2 309 / 2 309、`head` 559 / 559，0 反例）。本节定 `sub_102FD9D7` 怎样由管子规格取出 MPBXBR 管段框所需的类型、外径、offset、第二截面尺寸与 flags；量如何成框见 2.9（`spamap.branch.tube_box`）、flags 逐位见 2.8（`spamap.branch.flags`）。
- 例程：`sub_102FD9D7`（MTRENT 串 `mapboxlib/MGTUBE`，`pseudocode.n` = 48）@ `0x102FD9D7`（Core3D_IDB）。导航目录经 `pplib/CGOCAT` @ `0x103B7CE4`；取 TUBE 几何参数经 `pplib/QTUBE`（`sub_103BF5C0`）@ `0x103BF5C0`、取 BOX 几何参数经 `pplib/QBOXI`（`sub_103BF6D8`）@ `0x103BF6D8`，二者再调 `pplib/NAXIS`（`sub_103BB4F4`）@ `0x103BB4F4`；PML 伪属性求值经 `pplib/YPARAM`（`sub_103B8834`）@ `0x103B8834` → `pplib/YPARUN`（`sub_103C453C`）@ `0x103C453C`；保温参数经 `catdblib/GTSINS` @ `0x51B2EE9`（Core3D 跳板 `0x108EB15C`）、`catdblib/GATINS` @ `0x51B2E1E`（跳板 `0x108E9A62`）、`catdblib/GTGINS` @ `0x51B2F4E`（跳板 `0x108EB162`）与 `exppdms/GATPAR` @ `0x51B228F`；回退读参经 `exppdms/GATREA` @ `0x5A36580`（跳板 `0x108E9738`）。下文行号为本轮 `pseudo.ps1` 的 `sub_102FD9D7` 的 `pseudocode.n`（复现命令可复算）。

**MPBXBR 调用点与 7 个出参（`MPBXBR` @ `0x102FC293`）**：成员段 n = 176 `sub_102FD9D7(&v60, &v30, &v40, &v41, &v61, _340, &v7)`、头管段 n = 266 同形（调用点指令 @ `0x102FCA92`、`0x102FD14B`）。入参 `a2 = &v60` 为管子规格元素引用（成员段 n = 154–163、头管段 n = 256–265 由 owner noun 选 LSTU / LSRO 或 HSTU / HSRO 读出，见 2.4 的 `hngt_variants`）。出参（MGTUBE 的 a3–a8，对应 MPBXBR 变量）：
- `a3 → v30` 类型；`a4 → v40` 外径 OD1（double）；`a5 → v41` 第二截面尺寸 OD2（double）；`a6 → v61` flags（3 个 int）；`a7 → _340` offset（2 个 double：`_340[0]`、`_340[2]`）；`a8 → v7`「规格取到」标志。
- 分派据 `v30`：MPBXBR n = 180 / 269 `v30 == 631901`（TUBE）走 `MBXCY2`（半径 = `v40 * 0.5`），否则走 `MBXDUC`（截面 a6 = `v40`、a8 = `v41`，offset a4 = `_340`）。即 `v40` = OD1、`v41` = OD2、`_340` = offset、`v30` = 类型，四量全由本例程填出（供 2.9）。

**目录链（CGOCAT @ `0x103B7CE4`，MGTUBE n = 54 `CGOCAT(_154, a2, &v10, …)`）**：从管子规格元素 `a2` 起走：
- CGOCAT n = 19 `DGETF(REF, &v14)`（REF = 535968，`0x10B6EB84`）、n = 20 `DGETI(TYPE, &v5)`（TYPE = 642215，`0x10B6EB88`）读当前规格元素的目录引用与 noun，n = 21 `CSTCAT` 设类别上下文，n = 23 `DGOTO(a2)` 进入 a2 所指目录件。
- n = 33–40：该目录件 `TYPE == 83083448`（TABITEM，短名 TABITE）时，`DGETF(PRTREF, &v15)`（PRTREF = 89651464，`0x10B6EB98`）跳到部件并 `DGOTO`。
- n = 41–48：`DGETF(CATR, _5C)`（CATR = 900345，`0x10B6EB9C`）跳到目录几何件并 `DGOTO`。
- n = 58–63：`DGETI(GTYP, &v11)`（GTYP = 865141，`0x10B6EBA0`）读几何类型；`v11 == 631901`（TUBE）且 `DGETI(TYPE) == 798355`（SCOM）且源 `TYPE != 73975723`（PPIECE）时 `CSTCT2(&v14, TUBI)`（TUBI = 710633，`0x10B6EBA4`）把 PML 求值的「当前类别」设为 TUBI。
- 即链为 **规格元素(a2) → [REF 535968 / TYPE 642215] → 目录件；若 TABITEM(83083448) 再 PRTREF(89651464) → 部件 → CATR(900345) → SCOM(798355)，校验 GTYP(865141) == TUBE(631901)**。MGTUBE 随后 n = 59 `DGETF(GMRE, &v37)`（GMRE = 643336，`0x10B2FF40`）、n = 60 `DGOTO` 进入该目录件的几何集，链再接 **→ GMRE(643336) → 几何集**。

**类型 `v30` 与管径 `v40`（几何集遍历，n = 72–186）**：进入几何集后 n = 74 `DFIND(NEXT, …)`（NEXT = 942746，`0x10B2FF44`）逐个几何原语：
- n = 77 `DGETI(OBST, &v18)`（OBST = 939021，`0x10B2FF48`）读遮挡标志（入 flags，见下）；n = 84 `DGETI(TYPE, &v21)`（TYPE = 642215，`0x10B2FF4C`）读原语 noun。
- n = 85 `v21 == 631901`（TUBE 原语）时：n = 87 `*a3 = 631901`；n = 88 `QTUBE(&v26, v40, v41, &v10)` 取该原语几何；n = 90 `v29 = YPARAM(PDIA)`（PDIA = 557809，`0x10B2FF50`），n = 91 `v26 = v29` —— **管径 = 几何原语的 PDIA 伪属性（外径），经 YPARAM → YPARUN 求 PML 表达式得出**。n = 133 `if (v26 > *a4) { *a4 = v26; *a5 = v34; }`：OD1（`v40`）= 各 TUBE 原语 PDIA 的最大值，`v34`（= `(v26 − v35) * 0.5`，`v35` 为保温上下文下再求的 PDIA）为保温厚度。
- n = 140 `v21 == 726491`（BOXING，短名 BOXI）时：n = 142 `QBOXI(v40, v41, &v27, &v28, &v10)` 取 XLEN `v27`、ZLEN `v28`；n = 160 首个原语 `*a3 = 726491`，其后 n = 168 `*a3 = 828658`（ASBO）。
- 遍历结束且计入过原语（`v13 != 0`）n = 237–243：`*a4 = v22 − v23`（x 向框宽）、`*a5 = v24 − v25`（z 向框宽）、`*a7 = (v22 + v23) * 0.5`、`a7[1] = (v24 + v25) * 0.5`（offset `_340`）。即 TUBE 时 OD1 = max PDIA、OD2 = 保温厚度；BOX 时 OD1 / OD2 = 框两截面边长，二者 offset 均为框中心。
- **管径取外径（OD）**：读的是 PDIA（几何原语外径），debug 串 n = 98 / 249 为 `", OD1="`、n = 250 `", OD2="`（OD = Outside Diameter），非通径（bore）。常数 0.5 = `qword_10B2FDD0`（`0x3FE0000000000000`，与 2.9 同一常量）、2.0 = `qword_10B2FEA8`（`0x4000000000000000`）。

**回退（无几何原语，LABEL_53，n = 189–231）**：CGOCAT 失败、`DGOTO(GMRE)` 失败、或遍历完 `v13 == 0`（无 TUBE / BOX 原语）时，改以 `GATREA` 读目录设计参数：
- n = 194 `GATREA(&v36, TUBI, IPAR, …, v39, …)`（`v36` = 规格元素 REF；TUBI = 710633，`0x10B2FF5C`；IPAR = 886905，`0x10B2FF60`）→ `*a5 = v39[0] * 0.5`；
- n = 210 `GATREA(&v36, TUBI, PARA, 序号 2, …, v39, …)`（PARA = 564289，`0x10B2FF64`；序号 `0x10B2FF68` = 2）→ `*a4 = v39[0] + *a5 * 2.0`，n = 228 `*a3 = 631901`。即回退把类型强置 TUBE，OD1 取 PARA 序号 2 的设计参数（加 2×保温），OD2 取 IPAR 的一半；只在读不到几何原语时走此路，其确切语义与适用范围待 6.7 在 Corpus 上判定。

**flags `v61`（a6，供 2.8 `spamap.branch.flags`）**：n = 49–51 清零 `*a6 = a6[1] = a6[2] = 0`；几何原语路径 n = 80–83 由 OBST（939021）置位（`v18 == 1` → `*a6 = -1`、`v18 == 2` → `a6[1] = -1`）；n = 92 `GTGINS(&v19)` 读保温存在标志，n = 236 `a6[2] = v19`；回退路径 n = 225 `a6[1] = -1`、n = 226–227 `if (*a5 != 0.0) a6[2] = -1`。保温标志全局由 `GTSINS`（清 0）/ `GATINS`（置）/ `GTGINS`（读 `dword_6B2A1C0`）与 `exppdms/GATPAR` @ `0x51B228F`（读到非零保温 IPAR 参数时 `dword_6B2A1C0 = -1`）维护。逐位语义与常数归 2.8。

**「规格取到」标志 `v7`（a8，供 2.5 `spamap.branch.tube_condition`）**：n = 55 `*a8 = 0`，n = 56–58 仅当 `CGOCAT` 成功（`!v10`）时 `*a8 = -1`。CGOCAT 失败（`v10 != 0`）则 `a8` 保持 0。MPBXBR 据 `(v7 & 1)`：成员段 n = 178、头管段 n = 267 为真才写 k = 1，否则 n = 195 / 284 以「有效 = 0」删该 k = 1。即「规格取到」⇔ 目录链经 CGOCAT 导航成功（含几何集或回退参数任一取到）。

- Corpus 核对（6.7）：四库最新会话可达管段 `tube` **7 076 / 7 076**、`head` **1 532 / 1 532** 逐 11 字一致（含 `GMRE -> TUBE` 原语 `PDIA` 路径与无几何原语 `LABEL_53` 设计参数 `PARA[2]` + `IPAR` 回退路径），waiting 0，反例 0；会话 640 `tube` **2 309 / 2 309**、`head` **559 / 559**，反例 0。
- 依赖与范围：管径依赖目录 TUBE 几何原语 PDIA 伪属性的求值（设计 §DesignHost 的 `catalogue_pml::evaluate_words`；PDIA 在 `schema/e3d31/catalog/noun_layout.json` 中为 `isPseudo` 的 STRING 表达式）与几何集的读取；类型与 OBST 读自几何原语属性。
- 属性名与 hash：由 `e3d_attlib::db1_dehash`（base-27，`e3d-attlib/src/hash.rs`）解码并与 `schema/e3d31/catalog/noun_layout.json` 对上：REF 535968、TYPE 642215、GMRE 643336、NEXT 942746、OBST 939021、PDIA 557809、CATR 900345、GTYP 865141、PRTREF 89651464、PARA 564289、IPAR 886905；noun TUBE 631901、BOXING 726491、ASBO 828658、SCOM 798355、TUBI 710633、TABITEM 83083448、PPIECE 73975723；规格属性 LSTU 959889、LSRO 840333、HSTU 959885、HSRO 840329（成员 / 头管分 noun 由 2.4 写）。

### `spamap.branch.flags`

- 状态：坐实（`maplib/MAPINS` @ `0x1038F5E4`、`mapboxlib/MBXGO` @ `0x102FD8C2`、`mapboxlib/MBXCOM` @ `0x102FD2BC`、`mapboxlib/MGTUBE` @ `0x102FD9D7`、`catdblib/GTSINS` @ `0x51B2EE9`、`catdblib/GATINS` @ `0x51B2E1E`；Corpus 四库最新会话 8 608 / 8 608、会话 640 2 868 / 2 868 逐条目 11 字核对 0 反例，覆盖全部出现值 {0, 2, 3, 6, 7}）。分支树条目 Spatial_Flags 三位的来源（k = 0 的 Member_Entry、k = 1 的 Tube_Entry / Head_Entry）与 owner 链启用位均已坐实。
- 例程：k = 0 出口 `sub_102FD2BC`（`mapboxlib/MBXCOM`）@ `0x102FD2BC`、`sub_1036CC5C`（`dbboxlib/MBXCAT`）@ `0x1036CC5C`、`sub_10342683`（`cachegml/MBXGML`）@ `0x10342683`；k = 1 出口 `sub_102FD9D7`（`mapboxlib/MGTUBE`）@ `0x102FD9D7`（见 2.7）；打包 `maplib/MAPINS`（`sub_1038F5E4`）@ `0x1038F5E4`；启用闸 `mapboxlib/MBXGO`（`sub_102FD8C2`）@ `0x102FD8C2`；第五参来源 `mapboxlib/MPBXBR`（`sub_102FC293`）@ `0x102FC293`、`mapboxlib/MPBOX`（`sub_102FB475`）@ `0x102FB475`、`maplist/VDEMPR`（`sub_102208C7`）@ `0x102208C7`；保温全局 `catdblib/GTSINS` @ `0x51B2EE9`、`catdblib/GATINS` @ `0x51B2E1E`、`catdblib/GTGINS` @ `0x51B2F4E`、`exppdms/GATPAR` @ `0x51B228F`（见 2.7）。下文行号为各例程本轮 `pseudo.ps1` 的 `pseudocode.n`。

**一、一个 flags 字 = 三个逻辑量按 1 / 2 / 4 相加（MAPINS @ `0x1038F5E4`）**：条目由 `MBXGO` → `MAPINS` 写（见 2.6 的 `spamap.entries_k` 链）。`MAPINS` 第二参 `a3` 为 3 个 dword 的 flags 数组，n = 51–57 打包成 `v27`：n = 52–53 `if (*a3 & 1) ++v27`（**位 0 = 值 1**）、n = 54–55 `if (a3[1] & 1) v27 += 2`（**位 1 = 值 2**）、n = 56–57 `if (a3[2] & 1) v27 += 4`（**位 2 = 值 4**）。`v27` 即条目第 7 个值字（`src/index/spamap.rs` 的 `SpamapEntry::flags` = `value[6]`）。故 Spatial_Flags 的位 0 / 1 / 2 分别是 flags 数组第 0 / 1 / 2 个 dword 的最低位，与第三期 `spamap.flags`（`docs/evidence/2026-10-03-spamap-flags.md`）同一打包式。分支树条目的 flags 数组由下文第五（k = 0）、第六（k = 1）两个出口填出。

**二、启用闸（MBXGO @ `0x102FD8C2`，第六参 = MPBXBR 第五参 `a5`）**：`MBXGO` n = 13–30：第五参 `a5`（有效位）为真才写、否则 n = 29 删条目；写时看第六参 `a6`——n = 15 `if ((*a6 & 1) != 0)` 真则 n = 17 `MAPINS(a2, a3, a4)`（用真 flags 数组 `a3`），假则 n = 22–23 `memset(v7, 0, 12); MAPINS(a2, v7, a4)`（**flags 数组清零再打包，Spatial_Flags 恒为 0**）。`MPBXBR` 每一处 `MBXGO` 调用都以自身第五参 `a5` 当这第六参：成员 k = 0 n = 137 `sub_102FD8C2(&v51, &v52, &unk_10B2FE38, &unk_10B2FE3C, a5)`、成员 k = 1 n = 191、头管 k = 1 n = 280 同形（`0x10B2FE38` = 0、`0x10B2FE3C` = -1，见 2.6 与第三期 branch-entries）。即 **`a5` 是「flags 是否启用」的逻辑句柄，不是框、不是 SPAMAP 表根**；`(a5 & 1) == 0` 时该树全部条目（k = 0 与 k = 1）的 Spatial_Flags 被 `MBXGO` 清零。

**三、`a5` 的两个来源：全量与队列**：
- 全量（MPBOX @ `0x102FB475`）：n = 40–66 从元素沿 owner 上溯算 `v9`——n = 47 `GATIN1(v30, &v8, &unk_10B2FD68, &v11, &v12)` 读 DDEP（`0x10B2FD68` = 850126，见第三期 `spamap.flags`），n = 48 `!v12 && v11 == 1 && v8 ∉ {784856, 332930359, 64767782, 64766688}`（DDEP = 1 且 noun 非 TPWL / APPLDW / TRNWLD / FEMWLD）置 `v9 = -1`；n = 53 `v8 ∈ {644698, 6447602, 64768537, 64765880}`（SITE / BLOCK / SSOWLD / HBLWLD）置 `v9 = -1`；n = 58 到 WORL（781187）止、`v9` 保持 0。n = 104 `sub_102FC293((int)_1CC, (int)&v31, &dword_10B2FD80, &v8, (int)&v9)` 以 **`a5 = &v9`** 调 `MPBXBR`，**无论 `v9` 是 -1 还是 0 都调**（n = 102 的调用条件只看 noun == BRAN（808220）或 `HTCOMP` 为真）。这些立即数即第三期 `spamap.flags` 坐实的 owner 上溯「是否启用」，直接见本轮 MPBOX 反编译 n = 48 / 53 / 58。
- 队列（VDEMPR @ `0x102208C7`）：n = 45–51 对 noun == BRAN 或 `HTCOMP` 为真的**路径枝**结点（某成员被改入队，见 2.11）n = 50 `sub_102FC293((int)_B8, (int)&v12, &v3, &v6, (int)&unk_10B22B24)` 以 **`a5 = &unk_10B22B24` = -1**（本轮常数见 2.11）调 `MPBXBR`——**恒启用**。（Branch_Owner 自身以标志 1 入队时 VDEMPR n = 37–39 走 `MPBOX` 全量重算，`a5` 仍取 `v9`。）

**四、同一棵树在两模式下 flags 可能不同**：当分支树 owner 链**不启用**（`v9 = 0`：直接挂 WORL 下，或链上无 DDEP = 1、无 SITE / BLOCK / 世界 noun）时——全量（`MPBOX`）以 `a5 = 0` 调 `MPBXBR`，`MBXGO` n = 22–23 把该树全部条目 flags 清零（Spatial_Flags = 0）；而其成员被改后的队列重算（VDEMPR 路径枝）以 `a5 = -1` 调，同一条目 flags 不被清零（真值）。**故不启用的分支树，队列重算写出的 Spatial_Flags 可能与全量初建不同**；启用的树（`v9 = -1`，挂在 SITE→ZONE 下的分支即是）两模式相同。此分歧的 Corpus 实例数（不启用且有条目的分支树数、队列重算是否确实翻转其 flags）待 6.7 统计；已记入交回报告，供写侧与需求定夺。

**五、k = 0（Member_Entry）flags 数组（MBXCOM `a16` = MPBXBR `v52`）**：`MBXCOM` n = 53–55 清零 `*a16 = a16[1] = a16[2] = 0`。取框成功置位：
- 位 0 / 位 1：主几何集经 `MBXCAT`（n = 89 `sub_1036CC5C(a2, a11, a16, &v23)`，`a16` = `MBXCAT` 的 `a4`）：`MBXCAT` n = 28 `GATIN1(_34, &v12, &unk_10B69074, &v13, a5)` 读 OBST（`0x10B69074` = 939021，见 2.6 字段字读取与 `src/spatial/rules.rs`），n = 29–30 `if (*a5) v13 = 0`；n = 31–32 `if (v13 == 1) *a4 = -1`（**位 0 ← OBST = 1**）、n = 33–34 `if (v13 == 2) a4[1] = -1`（**位 1 ← OBST = 2**）。
- 位 2：`MBXCAT` n = 57 `GTGINS(&v14)`，n = 58–59 `if ((v14 & 1) != 0 && ((*((_BYTE *)a4 + 4) | *(_BYTE *)a4) & 1) != 0) a4[2] = -1`（**位 2 ← 保温存在 且（位 0 或 位 1）已置**）。
- BEND（成员 noun == 620516、几何集进不去）走 `MBXGML` 后，`MBXCOM` n = 85 直接 `a16[1] = -1`（**位 1**）；`MBXGML`（n = 18、44）只填框限标志 `*a6`（非 `a16`），不碰 flags。
- 框无效（`MBXPOI` 点框）时 flags 数组保持全 0 → Member_Entry 的 Spatial_Flags = 0（与 2.6 一致）。
- SUBCOM 子件路径（`MBXCOM` n = 116 `sub_1036CC5C(&v38, &v39, a16, &v23)`）亦经 `MBXCAT` 写 `a16`，但 `a17` 在 `MPBXBR` 语境下未绑定，其是否真写额外条目未坐实——同一问题见 2.6 `spamap.branch.member_box` 节「未坐实：SUBCOM 子件经 `a17` 的额外 k = 0 写出」标记块，不在此重复四项内容。

**六、k = 1（Tube_Entry / Head_Entry）flags 数组（MGTUBE `a6` = MPBXBR `v61`，见 2.7）**：`MGTUBE`（`sub_102FD9D7`）n = 49–51 清零 `*a6 = a6[1] = a6[2] = 0`：
- 位 0 / 位 1：几何原语路径 n = 80–83 读 OBST（939021）`v18`——`v18 == 1 → *a6 = -1`（**位 0 ← OBST = 1**）、`v18 == 2 → a6[1] = -1`（**位 1 ← OBST = 2**）。
- 位 2：n = 92 `GTGINS(&v19)`，n = 236 `a6[2] = v19`（**位 2 ← 保温存在**）。
- 回退路径（无几何原语，见 2.7）：n = 225 `a6[1] = -1`（**位 1**）、n = 226–227 `if (*a5 != 0.0) a6[2] = -1`（**位 2 ← OD2 ≠ 0**）。

**七、保温存在标志的全局（GTGINS / GTSINS / GATINS / GATPAR，见 2.7）**：k = 0 位 2、k = 1 位 2 都读 `GTGINS`（@ `0x51B2F4E`，n = 7 `*a1 = dword_6B2A1C0`）。全局 `dword_6B2A1C0`：`GTSINS`（@ `0x51B2EE9`）n = 7 清 0；`GATPAR`（@ `0x51B228F`）读到非零保温参数时置 -1（n = 37–38 `if (*a4 == 886905 && !*a8 && *a6 != 0.0) dword_6B2A1C0 = -1`、n = 77–78 同义；886905 = IPAR）。`GATINS`（@ `0x51B2E1E`）n = 7 置另一全局 `dword_6B2A1C4`（保温请求位），`GATPAR` n = 23 `if (*a4 != 886905 || (dword_6B2A1C4 & 1) != 0)` 以它作读 IPAR 的闸。即**位 2 = 目录几何求值时在 `GATINS` 设的保温上下文下遇到非零 IPAR**。

**八、Corpus 计数：Branch_Element 条目分 k = 0 / k = 1 的 Spatial_Flags 值计数**（需求 1 第 9 条）：计数由 `e3d-descriptor spamap-census --branch-flags on` 给出（本 feature 新加的只读出口，见「复现命令」2.8 节）。该出口对每个元素按 `spatial::rules::records_its_members` 判 Branch_Owner（BRAN，或 `HNGT` 为真的 HANG / LUG / SUPC / TRUNNI），按「owner 是 Branch_Owner」判 Branch_Member，再把表中 refno 命中这两类的条目按 `k` 分组、按 `value[6]` 计数；`k` 既非 0 也非 1 的另计 `other_k`，不混入。不带 `--branch-flags` 时既有输出逐字节不变（`tests/spamap_census_real.rs` 的 `branch_flags_by_k_is_added_only_when_asked` 锁住）。

**结果（Corpus 四库最新会话，2026-11-05 只读跑）**：`ams8000_0001` 会话 1135、`ams7999_0001` 会话 227、`ams251142_0001` 会话 10、`TES023` 会话 109。产物 `docs/evidence/assets/2026-11-04-spamap-branch-flags-census.json`（63 244 字节，SHA-256 `D3188834003B6925F3A762FCB377CFBFE1F86A6953AFDD958B928DC097B7F078`，同一命令连跑两次逐字节相同）。

| 库（会话） | Branch_Owner | Branch_Member | 命中条目 | k = 0：flags → 条目数 | k = 1：flags → 条目数 | other_k |
|---|---|---|---|---|---|---|
| `ams8000_0001`（1135） | 563（BRAN 563） | 2 639 | 2 760 | 0→329、2→398、3→1 907、6→4、7→1 | 2→117、6→4 | 0 |
| `ams7999_0001`（227） | 1 497（BRAN 1 256、HANG 241） | 11 489 | 14 342 | 0→3 005、2→3 633、3→3 854、6→900、7→97 | 2→1 897、6→956 | 0 |
| `ams251142_0001`（10） | 0 | 0 | 0 | （空） | （空） | 0 |
| `TES023`（109） | 0 | 0 | 0 | （空） | （空） | 0 |
| 合计 | 2 060 | 14 128 | 17 102 | 0→3 334、2→4 031、3→5 761、6→904、7→98 | 2→2 014、6→960 | 0 |

同一出口把 k = 1 按角色再拆一次（`by_role`）：`ams8000_0001` 的 owner（Head_Entry）2→3、member（Tube_Entry）2→114 / 6→4；`ams7999_0001` 的 owner 2→138 / 6→81、member 2→1 759 / 6→875。owner 侧 3 与 219 分别对上 `spamap-check` 的 `entries_k.by_noun.BRAN` total（8000 为 3、7999 为 219），即只有这 3 个 / 219 个 BRAN 有 Head_Entry；其余 owner 的 k = 0 全空，与 2.6「BRAN 无 k = 0」一致。

**对源码结论的核对**：
- 出现的 flags 值只有 {0, 2, 3, 6, 7}，与「三位任意组合、取值域 {0..7}」相容；1 / 4 / 5 在 Corpus 中一个也没有，与第三期表级普查（`docs/evidence/2026-10-03-spamap-census.md`，混 k）所见相同。
- 值 6 = 位 1 + 位 2（OBST = 2 且保温存在）、值 7 = 三位全置，正是第五、六点两条位来源能同时成立的组合；值 1（只有位 0）与值 4 / 5 未出现，不构成与位来源的矛盾（位 0 在 Corpus 的目录几何集里总伴随位 1 或位 2，本行只是观察，不作为规则结论）。
- k = 0 的条目全部落在 Branch_Member 上（owner 侧 k = 0 为空），与 2.6「BRAN 的 k = 0 由 `MPBOX2` 之外的路径不写」一致；k = 1 既有 owner 的 Head_Entry 也有 member 的 Tube_Entry，与 2.7 / 2.9 一致。

**可复现的钉住基线**：`D:\e3dio-fixtures\phase3\ams8000_0001` 会话 650（`--session …=650`）给出与 live 1135 相同的分支计数（563 / 2 639 / 2 760，k = 0 与 k = 1 两个直方图逐值相同）——2026-11-04 之后 live 追加的会话没有写入新的 Branch_Element 条目。该副本不受 live 漂移影响，是本节计数的可复现锚点；`tests/spamap_census_real.rs` 的 `branch_flags_by_k_counts_the_branch_entries_of_the_pinned_session` 就钉在它上面。

**样本状态（如实记）**：本轮开工时 `tools/mission/check-samples.ps1` 仍退出 1（30 处 live 漂移，`ams8000_0001` 期望 52 789 248 字节、实得 52 953 088；`ams7999_0001` 期望 60 684 288、实得 60 864 512；其余见「反例」）。按 AGENTS.md「代码先行」裁决，离线 feature 遇 live 漂移时记清单、继续做离线工作、不重冻；本轮对 live 只做 `spamap-census` 只读读取（该命令有「输入逐字节不变」的测试守着），未改任何 db、未起 E3D 会话。因此上表是「最新会话」口径的实测值，不是冻结清单口径；`ams251142_0001` 与 `TES023` 两库未漂移，其 0 计数与冻结口径同源。

- Corpus 核对（6.7）：除第八点直方图外，逐条目 11 字比对已跑完——最新会话 `member_built_in` 27 / 27、`member_given` 7 049 / 7 049、`tube` 7 076 / 7 076、`head` 1 532 / 1 532（合计 8 608 个可达元素，flags 覆盖 {0, 2, 3, 6, 7} 全部出现值），会话 640 合计 2 868 / 2 868，**0 反例**。

- 依赖与范围：k = 0 / k = 1 的位 0 / 1 依赖目录几何集 OBST、位 2 依赖目录保温参数（设计 §DesignHost 的 `catalogue_pml`）；启用位依赖 owner 链（非目录）。
- 队列模式旁注（离线全量模式下按 owner 链启用位判定，Corpus 8 608 + 2 868 处 0 反例；队列重算模式归 2.13 `spamap.branch.queue`）：

- 假设：（a）不启用分支树在队列重算下 flags 翻转（见上第四点）；（b）`spamap-census --branch-flags on` 的 Branch_Element 分类（`records_its_members` + owner 链）与 E3D 的 Branch_Owner / Branch_Member 定义逐条一致——2026-11-05 已跑出计数（第八点），但逐条目核对仍待 6.7。SUBCOM 子件路径经 `a17` 的额外 k = 0 写出另见 2.6 `spamap.branch.member_box` 节「未坐实：SUBCOM 子件经 `a17` 的额外 k = 0 写出」标记块（本文第 220–227 行，锚点 `#spamap.branch.member_box`）。
- 须用到它的输入类别：目录可达的 Branch_Element（三位）、不启用 owner 链下的分支树（启用位）、队列模式提交（改成员属性）、目录件几何集含 SUBCOM 子件的 Branch_Member。
- Corpus 反例个数：0（计数已跑，见第八点；flags 值 {0, 2, 3, 6, 7} 全部落在源码推出的取值域 {0..7} 内，无与位来源冲突的取值）。
- 至少 1 个 refno：本块属于「读不到可下结论的程度」一类（需求 1 第 12 条），不要求 refno；refno 只在「结论与 Corpus 不符」一类（需求 1 第 13 条）才需要，本块未下结论，不适用。
- 反例见「反例」。
- 属性名与 hash：OBST 939021（`0x10B69074`）见 2.6 字段字读取与 `src/spatial/rules.rs`；IPAR 886905 见 2.7 与 `GATPAR` 反编译；DDEP 850126（`0x10B2FD68`）见第三期 `spamap.flags`；noun 立即数 BRAN 808220、WORL 781187、TPWL / APPLDW / TRNWLD / FEMWLD 784856 / 332930359 / 64767782 / 64766688、SITE / BLOCK / SSOWLD / HBLWLD 644698 / 6447602 / 64768537 / 64765880、BEND 620516 直接见本轮 MPBOX / MBXCOM 反编译，名由 `e3d_attlib::db1_dehash`（base-27）解码并与第三期 `spamap.flags`、`spamap.coverage` 对上。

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

### 本轮（2.7，`spamap.branch.tube_spec`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 MGTUBE（`sub_102FD9D7`）及其被调例程的反编译、MPBXBR 的两处调用段反编译、字段字读取与新引用地址的交叉引用核对。Core.dll 例程的 `pseudo.ps1` / `check_xrefs.ps1` 不带 `--target-idb`（默认 Core_IDB）。属性名由 `e3d_attlib::db1_dehash`（base-27）解码，与 `schema/e3d31/catalog/noun_layout.json` 对上（见「结论」末「属性名与 hash」条）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD9D7
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 150 290
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B7CE4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BF5C0
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BF6D8
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B8834
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103C453C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BB4F4
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2EE9
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2F4E
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2E1E
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B228F
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5A36580
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FF38 AS a UNION ALL SELECT 0x10B2FF40 UNION ALL SELECT 0x10B2FF44 UNION ALL SELECT 0x10B2FF48 UNION ALL SELECT 0x10B2FF4C UNION ALL SELECT 0x10B2FF50 UNION ALL SELECT 0x10B2FF5C UNION ALL SELECT 0x10B2FF60 UNION ALL SELECT 0x10B2FF64 UNION ALL SELECT 0x10B2FF68 UNION ALL SELECT 0x10B6EB84 UNION ALL SELECT 0x10B6EB88 UNION ALL SELECT 0x10B6EB98 UNION ALL SELECT 0x10B6EB9C UNION ALL SELECT 0x10B6EBA0 UNION ALL SELECT 0x10B6EBA4)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x102FD9D7, 0x103B7CE4, 0x103BF5C0, 0x103BF6D8, 0x103B8834, 0x103C453C, 0x103BB4F4) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea FROM funcs WHERE start_ea IN (0x51B2EE9, 0x51B2F4E, 0x51B2E1E, 0x51B228F, 0x5A36580) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B7CE4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF5C0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF6D8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B8834 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C453C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BB4F4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB15C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB162 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9A62 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9738 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2EE9
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2F4E
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2E1E
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B228F
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5A36580
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

字段字读取第一条的 `(ea, v)` 即「结论」中各属性名后的十进制 hash（如 `0x10B2FF50` = 557809 = PDIA、`0x10B2FF40` = 643336 = GMRE、`0x10B6EBA0` = 865141 = GTYP、`0x10B6EB98` = 89651464 = PRTREF）；交叉引用 15 条各输出 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，数字即「本轮（2.7）」env 表所列。

### 本轮（2.8，`spamap.branch.flags`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 flags 两个出口（MBXCOM / MBXCAT / MBXGML 的 k = 0、MGTUBE 的 k = 1）、打包 MAPINS、启用闸 MBXGO、第五参来源 MPBXBR / MPBOX / VDEMPR 与保温全局 GTGINS / GTSINS / GATINS / GATPAR 的反编译，新引用地址（`0x1038F5E4`、`0x102FB475`）的交叉引用核对，以及分 k 的 flags 计数命令（`--branch-flags on`，见「结论」第八点；该出口由 `spamap-census-branch-flags-by-k` 加入）。Core_IDB 例程（`GTGINS` / `GTSINS` / `GATINS` / `GATPAR`）的 `pseudo.ps1` 不带 `--target-idb`（默认 Core_IDB）。OBST 939021、DDEP 850126、IPAR 886905 等属性 hash 见「结论」与 2.6 / 2.7；noun 立即数（BRAN 808220、WORL 781187 等）直接见 MPBOX 反编译。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD2BC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036CC5C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10342683
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD9D7
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1038F5E4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD8C2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FB475
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102208C7
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2F4E
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2EE9
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B2E1E
powershell -NoProfile -File tools/ida/pseudo.ps1 0x51B228F
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038F5E4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
cargo run --release --quiet --bin e3d-descriptor -- spamap-census --input D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams8000_0001 --input D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams7999_0001 --input D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams251142_0001 --input D:\AVEVA\Projects\E3D3.1\TEST\TES000\TES023 --session D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams8000_0001=1135 --session D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams7999_0001=227 --session D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams251142_0001=10 --session D:\AVEVA\Projects\E3D3.1\TEST\TES000\TES023=109 --branch-flags on > docs/evidence/assets/2026-11-04-spamap-branch-flags-census.json
cargo run --release --quiet --bin e3d-descriptor -- spamap-census --input D:\e3dio-fixtures\phase3\ams8000_0001 --session D:\e3dio-fixtures\phase3\ams8000_0001=650 --branch-flags on > D:\e3dio-tmp\2026-11-04-spamap-branch-flags-8000-650.json
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

本轮 IDA 命令实跑（输出在仓库外的本轮临时目录，非仓库内）。两条 `cargo` 普查命令已于 2026-11-05 实跑（`spamap-census-branch-flags-by-k`）：第一条对 Corpus 四库最新会话（`ams8000_0001` 1135、`ams7999_0001` 227、`ams251142_0001` 10、`TES023` 109）跑，产物 `docs/evidence/assets/2026-11-04-spamap-branch-flags-census.json`，63 244 字节、SHA-256 `D3188834003B6925F3A762FCB377CFBFE1F86A6953AFDD958B928DC097B7F078`，连跑两次逐字节相同（第二次输出到仓库外临时目录）；第二条对 `D:\e3dio-fixtures\phase3\ams8000_0001` 会话 650 跑，给可复现的钉住基线（分支计数与 live 1135 逐值相同）。`--branch-flags on` 是本节所需出口：按 `spatial::rules::records_its_members` 判 Branch_Owner、按 owner 判 Branch_Member，把命中 refno 的条目按 k 分组、按 `value[6]` 计数（k 非 0/1 另计 `other_k`）；不带该参数时既有输出逐字节不变（`tests/spamap_census_real.rs` 锁住）。交叉引用两条各输出 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`：`0x1038F5E4` 2、`0x102FB475` 2。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`；第 3–29 条为本文「结论」节引用全部子例程地址的 `check_xrefs.ps1` 复核（Core3D_IDB 与 Core_IDB 各一批）；末 2 条为末条调用后的 `env`。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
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
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10342683 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1036CC5C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10370AF4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103782B8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038158C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038F5E4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B7CE4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B8834 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BB4F4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BCEF8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BD1C4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF5C0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF6D8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C453C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C7000 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9738 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB156 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD8C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B228F
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2E1E
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2EE9
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x51B2F4E
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5A36580
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（2026-11-30，Issue #3 D1 备选 A `MBXCAT` / `MBXCPR`）命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036CC5C 1 100
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10370AF4 1 300
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10370AF4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C0374 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF3FC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BFCEC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C0CBC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BFE40 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BFFC4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C07B4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C0E84 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C0FA0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C5960 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C56B4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103C2480 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B7FCC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103B81CC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10376088 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10375CB8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BADAC --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BAC30 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BF9C0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FAB78
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB7B4
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB1F8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FCC40
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FD2D8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FE03C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FBAB4
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FCA18
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FACE8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D674
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526B878
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5611B5C
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 一次性机械核对（VAL-EVID-002，地址 ⊆ xref 记录，`evidence-scrutiny-fixes-round1`，仅比结论节）

本轮对四份文档各自核对：「结论」节出现的每个子例程地址（`sub_XXXXXXXX` 名或「名字 @ \`0x...\`」，不含裸的「指令 @ 0xADDR」「调用 @ 0xADDR」这类指令地址标注）是否都在本文档自己的「环境」节有对应记录。核对方法：用 `Select-String -Pattern '^## '` 先切出每份文档「环境」「结论」两节的起止行号，再分别用 `[regex]::Matches` 以模式 `` sub_([0-9A-Fa-f]{6,8})\b `` 与 `` `?([A-Za-z_][A-Za-z0-9_:./]{2,})`?\s*@\s*`?(0x[0-9A-Fa-f]+) ``（后一条跳过「指令」「调用」「调用点」「跳板」开头的记法）抓地址集合，对「结论」集合减「环境」集合求差集。

本轮对四份文档运行的结果（差集均为空，即本文档「结论」节引用的子例程地址都能在本文档「环境」节找到记录）：`walk.md` 结论地址 38 / 环境地址 48 / 缺记录 0；`member.md` 结论地址 26 / 环境地址 44 / 缺记录 0；`tube.md` 结论地址 30 / 环境地址 52 / 缺记录 0；`recompute.md` 结论地址 17 / 环境地址 29 / 缺记录 0。

**用户测试第 1 轮发现**（VAL-EVID-002 synthesis）：上面这次核对只比了「结论」节的地址，漏了只出现在「复现命令」节、正文叙述但未落入「结论」节判定、或只以 `end_ea` 范围边界出现的地址（例如 `walk.md` 2.3 轮 `funcs` 范围查询带出的 3 个脚本地址、`recompute.md` 的 `sub_102FD8C2`/`sub_102FEE44`）。下面改为对**全文**核对，见下「一次性机械核对（VAL-EVID-002，全文版）」。

### 一次性机械核对（VAL-EVID-002，全文版，`evidence-user-testing-fixes-round1` 起；`evidence-user-testing-fixes-round2` 改用入库脚本）

核对范围从「结论」节扩到**全文**：对每份文档，取该文档「环境」节之外全部内容（标题、正文、结论、反例、复现命令等）出现的每个 `sub_XXXXXXXX` 名与「名字 @ \`0x...\`」记法（同上，跳过「指令」「调用」「调用点」「跳板」开头的裸地址标注）抓地址集合，与该文档「环境」节内出现的全部 `0x` 十六进制 token（含表格单元格「`` | `0x...` | `名字` | ... ``」与条目列表「`` - `0x...`（名字）N ``」这类不带 `@` 的记法）求差集。两侧都按**地址值**归一：`sub_` 前缀的符号名与 `0x` 前缀的地址只要数值相同，即视为同一个地址。核对脚本已入库（`evidence-user-testing-fixes-round2`）：

```powershell
powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1
```

不带参数时依次核对四份 Phase_4_Evidence_Doc，也可传文档路径。每份输出一行 `body=` / `environment=` / `missing=` 计数；差集非空时逐条列出 `MISSING 0x...` 并退出 1，差集为空退出 0。

本轮（`evidence-user-testing-fixes-round2`）对四份文档运行的结果（差集均为空）：`walk.md` 全文地址 39 / 环境地址 57 / 缺记录 0；`member.md` 全文地址 27 / 环境地址 44 / 缺记录 0；`tube.md` 全文地址 32 / 环境地址 52 / 缺记录 0；`recompute.md` 全文地址 17 / 环境地址 29 / 缺记录 0。计数与上一轮（38 / 26 / 30 / 17）的差别来自 `walk.md` `atta_break` 节改写新增的常数地址与环境节既有的 `sub_` 写法被一并归一，差集仍为空。

### 6.7 / 7.12 Corpus 核对命令（`--rules confirmed` waiting 归零）

```powershell
cargo run --release --offline --bin e3d-descriptor -- spamap-check --input D:\e3dio-fixtures\phase3\ams8000_0001 --input D:\e3dio-fixtures\phase3\ams7999_0001 --input D:\e3dio-fixtures\phase3\ams251142_0001 --input D:\e3dio-fixtures\phase3\TES023 --schema schema\e3d31 --rules confirmed --catalogue D:\e3dio-parity\project\ams000\ams5052_0001 --catalogue D:\e3dio-parity\project\ams000\ams5053_0001 --catalogue D:\e3dio-parity\project\ams000\ams5054_0001 --catalogue D:\e3dio-parity\project\ams000\ams7351_0001
cargo run --release --offline --bin e3d-descriptor -- spamap-check --input D:\e3dio-fixtures\phase3\ams8000_0001 --session D:\e3dio-fixtures\phase3\ams8000_0001=640 --schema schema\e3d31 --rules confirmed --catalogue D:\e3dio-parity\project\ams000\ams5052_0001 --catalogue D:\e3dio-parity\project\ams000\ams5053_0001 --catalogue D:\e3dio-parity\project\ams000\ams5054_0001 --catalogue D:\e3dio-parity\project\ams000\ams7351_0001
cargo test --release --offline --test spamap_branch_codec_real
```

实测输出摘要（同一提交连跑两次 stdout 逐字节相同）：
- 四库最新会话：顶层 `entries_k` 18 257 / 18 257（waiting 0）；`branch.entries_k` 8 608 / 8 608（waiting 0，反例 0）、`tube` 7 076 / 7 076、`head` 1 532 / 1 532、`member_built_in` 27 / 27、`member_given` 7 049 / 7 049、`catalogue_unreachable` 7 580。
- SPAMAP_Baseline（会话 640）：顶层 `entries_k` 3 298 / 3 298（waiting 0）；`branch.entries_k` 2 868 / 2 868（waiting 0，反例 0）、`tube` 2 309 / 2 309、`head` 559 / 559、`member_built_in` 3 / 3、`member_given` 2 306 / 2 306、`catalogue_unreachable` 334。

## 反例

6.7 在 575 文件冻结基线上对四库最新会话与会话 640 逐条目 11 字核对：`spamap.branch.member_box`、`spamap.branch.tube_spec`、`spamap.branch.flags` 三节反例均为 **0**（最新会话 `member_built_in` 27 / 27、`member_given` 7 049 / 7 049、`tube` 7 076 / 7 076、`head` 1 532 / 1 532；会话 640 分别为 3 / 3、2 306 / 2 306、2 309 / 2 309、559 / 559）。下文保留 11-05 首跑 `spamap-census` 时的历史样本记录。

`spamap.branch.flags`：2026-11-04 15:08 那轮 E3D 重写曾让 `check-samples.ps1` 退出 1（`ams8000_0001` 期望 42958848 字节、实得 52404224；`ams7999_0001` SHA-256 由 `F74743725ACFE8693A95B3816E8FE12A5C81C0730FF0AA7ACC78AA6F9F3D4F52` 变为 `45A6B7CAFCD178ADAAB2C869C3113952A13F52A7F986A3637EF47C89CFB6E615`），当时因此未跑普查。2026-11-05 的 `spamap-census-branch-flags-by-k` 按 AGENTS.md「代码先行」裁决，对 live 只做只读普查（该命令有「输入逐字节不变」的测试守着，未改任何 db、未起 E3D 会话），得到第八点那张表；同日在 `D:\e3dio-fixtures\phase3\ams8000_0001` 会话 650 的钉住副本上复跑，分支计数逐值相同，故计数不依赖 live 是否漂移。

本轮开工时 `check-samples.ps1` 仍退出 1（30 处 live 漂移：`ams8000_0001` 期望 52 789 248 字节、实得 52 953 088；`ams7999_0001` 期望 60 684 288、实得 60 864 512；`amssys` 期望 59 963 392、实得 61 831 168；另有 `ams1112_0001`、`ams5052`–`ams5054`、`ams6890`、`ams7000`、`ams7322`–`ams7356`、`ams7741`、`ams7742`、`ams7997`、`ams7998`、`amscom` 等，完整清单见 `check-samples` 输出）。按 AGENTS.md 不重冻、不覆盖样本，只把清单记入交回报告；`ams251142_0001`（会话 10）与 `TES023`（会话 109）未漂移。

源码推出的 flags 位来源（见「结论」`spamap.branch.flags` 节第五–七点）不依赖样本，不受漂移影响。第八点的计数与 6.7 逐条目 11 字核对（8 608 / 8 608，0 反例）完全一致。

