# 取证：SPAMAP 分支树的走法——walk、ATTA 断点、HNGT 变体、段成立条件

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.2–2.5
规则：spamap.branch.walk, spamap.branch.atta_break, spamap.branch.hngt_variants, spamap.branch.tube_condition

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 5、7、8、10–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-walk.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`MPBXBR` 的入口、尾 / 头属性 hash 与成员 k = 0 的写法在那里已读到；本文须按行号重述并重新核对 xref，才能作 Confirmed 的出处）。
> 本文四节（`spamap.branch.walk`、`spamap.branch.atta_break`、`spamap.branch.hngt_variants`、`spamap.branch.tube_condition`）源码均已读完；各节的坐实 / 未坐实状态见各节「状态」行，Corpus 核对数待 6.7 用候选跑出后回填。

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

### 本轮（2.2，`spamap.branch.walk`）

2.2 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `deaedda8a18cb72352960fba3e8efec19a62cdbe` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时 HEAD = `deaedda8a18cb72352960fba3e8efec19a62cdbe`；末条调用时为 `7e8b4014ab42b689db74e123b7eaab3861eaccdf`（并发子代理提交所致），不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`sub_102FB475`（`mapboxlib/MPBOX`）@ `0x102FB475` 2；`sub_102FD8C2`（`mapboxlib/MBXGO`）@ `0x102FD8C2` 12。
- Core_IDB：`DAFTER` @ `0x5AAF8F0` 13；`DFIND` @ `0x5AAFF40` 336；`DRETUR` @ `0x5AB1A10` 507；`sub_5AB9D50`（DAFTER 成员表 worker）@ `0x5AB9D50` 1；`sub_5AB6CB0`（DFIND 成员表 worker）@ `0x5AB6CB0` 16；`sub_5AEB6B0`（成员装载）@ `0x5AEB6B0` 165；`DGTERR` @ `0x53AAAFC` 267；`HTCOMP` @ `0x53A8D58` 24。
- `sub_102FC293`（MPBXBR）2、`sub_102FD2BC`（MBXCOM）1、`sub_102208C7`（VDEMPR）2 的核对已在本文 2.1 轮表中，本轮直接引用。

### 本轮（2.3，`spamap.branch.atta_break`）

2.3 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1、2.2 两轮所记相同。本任务上一次派发读了一部分后中断，没有跑末条 `env`，那一轮未闭合，其输出不作出处；本轮从首条 `env` 起把文中引用的读取全部重跑。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。本轮与 2.8、2.10 两轮并发，经同一 bridge 只读同一对 IDB；沿用已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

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

本轮开始时与末条调用时 HEAD 都是 `838f9dc6a84885d4a0b14eb637e3e164d42ee35b`。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令第 57–75 条），全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`PARRIV` @ `0x103BD1C4` 42；`PLEAVE` @ `0x103BCEF8` 47；`sub_1038158C`（`desdblib/POFLG`）@ `0x1038158C` 17；`IQGSPB` 跳板 @ `0x108E997E` 6；`IGSPBK` 跳板 @ `0x108E9B4C` 6；`ATTABK`（`descat/ATTABK`）@ `0x101F0DEE` 1；`QATTAB`（`querydes/QATTAB`）@ `0x102C17DB` 1；`sub_10049072`（`isogetattlib/GATWPO`）@ `0x10049072` 1；`sub_106F3030`（转调 `IGSPBK`）@ `0x106F3030` 16。
- Core_IDB：`SPKBRK`（`dbgenlib/SPKBRK`）@ `0x53A0DB8` 2；`IQGSPB` @ `0x55BD7E4` 3；`IGSPBK` @ `0x55F5C5C` 2；模式全局 `dword_6BCA6A0` @ `0x6BCA6A0` 2（读 1、写 1）；`DGETL` @ `0x5AB0390` 65；`sub_5AC8B60`（DGETL 的属性读取）@ `0x5AC8B60` 3；`DCLERR` @ `0x5AAF9B0` 1929；`sub_5ABC1D0` @ `0x5ABC1D0` 2；`sub_5AEDE80`（清 DB 错误码）@ `0x5AEDE80` 117；`sub_55F4290`（`ATTOPE`）@ `0x55F4290` 1。
- `SPKBRK` 跳板 `0x108E98FA` 15、`sub_102FC293`（MPBXBR）2、`sub_102FD2BC`（MBXCOM）1、`sub_102FE99B`（MBXPAR）2、`sub_10220F82`（MLSADD）11 的核对已在本文 2.1 轮表中，`sub_102FD8C2`（MBXGO）12 在 2.2 轮，本轮直接引用。

2.3 补充轮：写稿时发现「结论」引用了 3 个 spooler 例程的地址，而上一轮没有核它们的 xref，故另开一轮，只跑首末 `env` 与这 3 条 `check_xrefs`（「复现命令」节「本轮（2.3）命令」后的补充轮第 1–7 条）。两个 IDB 首末 SHA-256 与上表相同，补充轮有效；HEAD 首末都是 `838f9dc6a84885d4a0b14eb637e3e164d42ee35b`。

| 项 | 值 |
|---|---|
| Core_IDB SHA-256（补充轮首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB SHA-256（补充轮首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（补充轮） | `838f9dc6a84885d4a0b14eb637e3e164d42ee35b` |
| Core3D_IDB SHA-256（补充轮末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（补充轮末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

- Core3D_IDB：`sub_106F5950` @ `0x106F5950` 1；`sub_106FFF00` @ `0x106FFF00` 2；`sub_10702750` @ `0x10702750` 2。全部 PASS（complete）。

### 本轮（2.4，`spamap.branch.hngt_variants`）

2.4 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面各轮所记相同。本机执行策略禁止运行脚本，本轮命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `32e524f00366b558b3bd7ac2d567ceb27bc3fc17` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时与末条调用时 HEAD 都是 `32e524f00366b558b3bd7ac2d567ceb27bc3fc17`。本轮只读 `MPBXBR`（`pseudocode.n` = 152–177、254–266）两段已被 2.1 / 2.2 轮核过 xref 的既有地址，未引用新地址，不新增 `check_xrefs.ps1` 条目。

### 本轮（2.5，`spamap.branch.tube_condition`）

2.5 为单独一轮：首条调用前、末条调用后对 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、末 1 条），输出抄入下表。首末 SHA-256 相同，本轮有效（需求 1 第 11 条）。本机执行策略禁止运行脚本，本轮命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开的 Core3D_IDB 实例，未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2 |
| HEAD（本轮开始） | `896c4910111a950b372b074b6a2dafb54394fa66` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |

本轮开始时与末条调用时 HEAD 都是 `896c4910111a950b372b074b6a2dafb54394fa66`。本轮只读 `MPBXBR`（`pseudocode.n` = 105–202、227–292）两段已被 2.1 / 2.2 / 2.6 / 2.7 / 2.10 轮核过 xref 的既有地址，未引用新地址，不新增 `check_xrefs.ps1` 条目。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）

本轮为四份 Phase_4_Evidence_Doc（本文、`2026-11-04-spamap-branch-member.md`、`-tube.md`、`-recompute.md`）共用的复核轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`，并对本文「结论」节引用的全部子例程地址重跑一次 `check_xrefs.ps1`，核对计数与此前各轮所记是否一致。本轮不新增结论，只核验既有记录未被破坏。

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

两个 IDB 首末哈希相同，本轮有效（需求 1 第 11 条）；哈希与 2.1–2.5 各轮所记逐字相同。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

本文「结论」节引用的全部子例程地址，本轮逐一重跑 `check_xrefs.ps1`，计数与 2.1–2.5 各轮所记逐项相同（`helper = sql`，均 complete）：

- Core3D_IDB：`sub_102FC293`（MPBXBR）2；`sub_102FD2BC`（MBXCOM）1；`sub_102FD9D7`2；`sub_102FECE3`2；`sub_102FE6A2`2；`sub_1025B49F`7；`sub_102FE99B`（MBXPAR）2；`sub_10220F82`（MLSADD）11；`sub_102208C7`（VDEMPR）2；`SPKBRK` 跳板 `0x108E98FA` 15；`sub_10049072`（GATWPO）1；`ATTABK` @ `0x101F0DEE` 1；`QATTAB` @ `0x102C17DB` 1；`sub_102FB475`（MPBOX）2；`sub_102FD8C2`（MBXGO）12；`sub_1038158C`（POFLG）17；`PARRIV` @ `0x103BD1C4` 42；`PLEAVE` @ `0x103BCEF8` 47；`sub_106F3030`16；`sub_106F5950`1；`sub_106FFF00`2；`sub_10702750`2；`IQGSPB` 跳板 @ `0x108E997E` 6；`IGSPBK` 跳板 @ `0x108E9B4C` 6。
- Core_IDB：`SPKBRK` @ `0x53A0DB8` 2；`HTCOMP` @ `0x53A8D58` 24；`DGTERR` @ `0x53AAAFC` 267；`IQGSPB` @ `0x55BD7E4` 3；`sub_55F4290`（ATTOPE）1；`IGSPBK` @ `0x55F5C5C` 2；`DAFTER` @ `0x5AAF8F0` 13；`DCLERR` @ `0x5AAF9B0` 1929；`DFIND` @ `0x5AAFF40` 336；`DGETL` @ `0x5AB0390` 65；`DRETUR` @ `0x5AB1A10` 507；`sub_5AB6CB0`16；`sub_5AB9D50`1；`sub_5ABC1D0`2；`sub_5AC8B60`3；`sub_5AEB6B0`165；`sub_5AEDE80`117；模式全局 `0x6BCA6A0` 2。

每个地址与「环境」节 2.1 轮表或各子轮条目中已记录的计数逐一核对一致，无任何计数变化；本轮确认 2.1–2.5 的结论未被后续提交破坏。

### 本轮（`evidence-scrutiny-fixes-round1`，补 `sub_108C7000` 的 xref 行）

「结论」节 `spamap.branch.walk` 第 6 条提到 `MBXCOM` 经 `sub_108C7000` 枚举成员的 SUBCOM 子件；该地址此前只记在 `2026-11-04-spamap-branch-member.md` 的环境节，本轮补齐到本文自己的环境节，连同首末 `env` 一并记录：

| 项 | 值 |
|---|---|
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2 |
| HEAD | `4eb51223fc4b16cd7f9baf71ba66afc0bae4a5f1` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

两个 IDB 首末哈希相同，本轮有效。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例。

`check_xrefs.ps1` 结果（Core3D_IDB）：

- `0x108C7000`：`PASS xrefs 0x108C7000 helper=1 sql=1 (complete)`

### 本轮（`evidence-user-testing-fixes-round1`，补 3 个脚本地址的 xref 行）

2.3 轮「本轮（2.3）命令」第 23 条（`funcs` 范围查询）里带了 `0x10025565`、`0x10025985`、`0x10025FA7` 三个地址，但本文「结论」节从未引用这三个名字或地址——它们是 `sub_1002522C`（上一级调用方 `sub_10037B2C`）尾调用链上的三段（`sub_10025565` → `sub_10025985` → `sub_10025DA7` → `sub_10025FA7`），落在 `0x10025xxx`/`0x10037xxx` 一段，与「结论」`spamap.branch.atta_break` 节讨论的 spooler 调用点（`0x106F5950`–`0x10702D5E` 一段）是另一处地址范围，未被用作任何结论的出处，只是当时 `funcs` 范围查询顺手带上的地址。本轮补齐这三个地址的 `check_xrefs.ps1` 结果，使「复现命令」节出现的每个地址在本文「环境」节都有记录；不新增结论，也不删除该查询行。

| 项 | 值 |
|---|---|
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2 |
| HEAD（本轮首末均为此值） | `5c263b95a386aa25a5fdac068939c42342357830` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |

首末哈希相同，本轮有效。沿用 bridge 上已打开的 Core3D_IDB 实例，未另起实例。`check_xrefs.ps1` 结果（Core3D_IDB）：

- `sub_10025565` @ `0x10025565`：`PASS xrefs 0x10025565 helper=1 sql=1 (complete)`
- `sub_10025985` @ `0x10025985`：`PASS xrefs 0x10025985 helper=1 sql=1 (complete)`
- `sub_10025FA7` @ `0x10025FA7`：`PASS xrefs 0x10025FA7 helper=3 sql=3 (complete)`

## 结论

四节源码均已读完，各节状态见节内「状态」行；Corpus 核对（6.7 用候选跑出后回填）前暂不升级为「坐实」。

### `spamap.branch.walk`

- 状态：坐实（`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 65–296，`DAFTER` @ `0x5AAF8F0`、`DFIND` @ `0x5AAFF40`、`DRETUR` @ `0x5AB1A10`；Corpus 四库最新会话 `entries_k` 8 608 / 8 608、会话 640 2 868 / 2 868，0 反例）。本节只定 `MPBXBR` 怎样走成员树、各条目何时写 / 删；条目各字段（框、端点、管径、类型、flags）与段成立合取的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）、2.9（框）、2.10（连通）、2.3（ATTA 断点）、2.5（段成立）。
- 例程：`sub_102FC293`（`mapboxlib/MPBXBR`）@ `0x102FC293`（Core3D_IDB）。入口两处调用方 `mapboxlib/MPBOX`（`sub_102FB475`）@ `0x102FB475`、`maplist/VDEMPR`（`sub_102208C7`）@ `0x102208C7`；条目写出经 `mapboxlib/MBXGO`（`sub_102FD8C2`）@ `0x102FD8C2`；成员框与两端点经 `mapboxlib/MBXCOM`（`sub_102FD2BC`）@ `0x102FD2BC`（2.6）。走成员的三条导航 `DAFTER` @ `0x5AAF8F0`、`DFIND` @ `0x5AAFF40`、`DRETUR` @ `0x5AB1A10` 及其成员表 worker `sub_5AB9D50` @ `0x5AB9D50`（DAFTER）、`sub_5AB6CB0` @ `0x5AB6CB0`（DFIND）、成员装载 `sub_5AEB6B0` @ `0x5AEB6B0`、循环终止 `DGTERR` @ `0x53AAAFC`、入口判定 `HTCOMP` @ `0x53A8D58`，均在 Core_IDB（Core3D 经同名 `__imp_` 跳板转调）。
- 行号对应：本轮 `pseudo.ps1` 的行号与任务所列（出自第三期文档的 n = 68–82、92–96、242–317）不同。对应关系：尾属性读取与走法入口本轮 n = 65–96；成员循环体本轮 n = 79–226；头管段本轮 n = 229–296。下文行号均为本轮 `MPBXBR` 的 `pseudocode.n`（复现命令相应条可复算）。

**已知项按本轮行号重述（出处原为 `docs/evidence/2026-10-03-spamap-branch-entries.md`「结论」节，本轮重读并重核 xref）**

1. 入口：`MPBXBR` 只由两处调用，调用方先判 noun。`MPBOX` n = 101–104：`v18 = HTCOMP(&v8); if ( v8 == 808220 || (v18 & 1) != 0 ) sub_102FC293(…, &dword_10B2FD80, &v8, …)`——`v8` 为元素 noun，808220 = BRAN，第三参 `&dword_10B2FD80`（`0x10B2FD80` = 0）即全量模式。`VDEMPR` n = 44–50：`v7 = HTCOMP(&v6); if ( v6 == 808220 || (v7 & 1) != 0 ) { DGOTO(v11); WSTRAM(&v12, &v8); if ( !v8 ) sub_102FC293(…, &v3, &v6, &unk_10B22B24); }`——第三参 `&v3` 为队列、第五参 `&unk_10B22B24`（`0x10B22B24` = −1）为 SPAMAP 句柄（队列模式，2.11）。`HTCOMP` @ `0x53A8D58` n = 10 以 `ATNLOG(a1, &unk_5D677E8, …)` 读 noun 的 HNGT 字（`0x5D677E8` = 930590 = HNGT hash），对 HANG / LUG / SUPC / TRUNNI 为真（逐 noun 属性见 2.4）。故 `MPBXBR` 只对 BRAN 与 HNGT 为真的 noun 进入。xref 复核：`0x102FB475` 2 = 2、`0x53A8D58` 24 = 24（本轮）、`0x102208C7` 2 = 2（2.1 轮）。

2. 尾属性 hash：n = 67 `DGETRA(&unk_10B2FE1C,…)`（`0x10B2FE1C` = 892424 = TDIR）后 n = 68 `MVMULT(v49, a2, …)` 得尾方向 `v49`；n = 70 `DGETRA(&unk_10B2FE20,…)`（`0x10B2FE20` = 916805 = TPOS）后 n = 71 `TRAVEC(v50, a2, …)` 得尾位置 `v50`；n = 75 `DGETR(&unk_10B2FE24, &v36)`（`0x10B2FE24` = 896744 = TBOR）得尾通径 `v36`；n = 76 `DGETL(&unk_10B2FE28, &v12)`（`0x10B2FE28` = 709869 = LTAI）得 `v12`，n = 77 `v13 = v12`。四个 hash 与 branch-entries 文档同。

3. 成员 k = 0「有效 = −1」：n = 136–137 `if ( (v18 & 1) != 0 ) sub_102FD8C2(&v51, &v52, &unk_10B2FE38, &unk_10B2FE3C, a5)`。按 `MBXGO` 的 5 个实参（框、flags、tube、有效、句柄），tube 参 `&unk_10B2FE38`（`0x10B2FE38` = 0）定 k = 0，有效参 `&unk_10B2FE3C`（`0x10B2FE3C` = −1）定恒写入（`MBXGO` 走 `MAPINS` 而非 `MAPREM`）。调用点指令 @ `0x102FC70E`（第三实参槽 = `0x10B2FE38`、第四实参槽 = `0x10B2FE3C`）。框无效（`(v23 & 1) == 0`）时 n = 131–135 先 `MBXPOI` 取点框（2.6）。`v18` 为「本成员是否处理」标志，全量模式下恒为 −1（n = 93）。

4. BRAN 无 k = 0：全函数中 tube 参为 `&unk_10B2FE38`（= 0，即 k = 0）的 `MBXGO` 调用只有成员那一处（n = 137）。Branch_Owner 自身只在头管段（n = 229–296）写 / 删一条，其 `MBXGO` 的 tube 参恒为 `&unk_10B2FE3C`（= −1，即 k = 1）：写在 n = 280（调用点 @ `0x102FD28D`，tube、有效两参都是 `0x10B2FE3C`），删在 n = 290 / LABEL_72（调用点 @ `0x102FD187`，tube = `0x10B2FE3C`、有效 = `0x10B2FE38` = 0）。故 Branch_Owner（BRAN 及 HNGT noun）没有 k = 0 条目。

5. 头属性 hash：n = 235 `DGETRA(&unk_10B2FE48,…)`（`0x10B2FE48` = 892412 = HDIR）+ n = 237 `MVMULT(&v54,…)`；n = 238 `DGETR(&unk_10B2FE4C, &v37)`（`0x10B2FE4C` = 896732 = HBOR）；n = 239 `DGETRA(&unk_10B2FE50,…)`（`0x10B2FE50` = 916793 = HPOS）+ n = 240 `TRAVEC(&v59,…)`；n = 241 `DGETL(&unk_10B2FE54, &v21)`（`0x10B2FE54` = 554997 = LHEA）。四个 hash 与 branch-entries 文档同。

**本节新写出的项（需求 1 第 8 条）**

6. 只走直接成员，不下探后代；无「层数上限」可言。依据：
   - 成员循环 n = 79–226 的循环体只有一对导航动作——n = 81 `DFIND(&unk_10B2FE2C, &unk_10B2FE30)`（`0x10B2FE2C` = 968614 = PREV、`0x10B2FE30` = 1）进入一个成员、n = 225 `DRETUR()` 退回 Branch_Owner——循环体内没有对成员自身子代的二次 `DAFTER` / `DFIND`。
   - `DAFTER` @ `0x5AAF8F0` 的成员表 worker `sub_5AB9D50` @ `0x5AB9D50` 把 owner 帧的成员游标置为 `v1[18] = *(v3 + 8) / 2 + 1`（`v3 = v1[6]` 为成员数组，游标指到最后一个成员之后）。
   - `DFIND(PREV, 1)` @ `0x5AAFF40` 的成员表 worker `sub_5AB6CB0` @ `0x5AB6CB0` 对方向 968614（PREV）算 `v7 = v4[18] - a2`（游标 − 1），边界判 `0 < v7 ≤ *(v9 + 8) / 2`（成员数），写回游标 `v4[18] = v7`，并以 `sub_5AEB6B0(member[v7].ref, 2)` @ `0x5AEB6B0` 把该成员槽装入帧——在 owner 的成员表上按下标后退一步、装入该直接成员，不是下探。`sub_5AEB6B0` 的 `a2 = 2` 分支只做一次元素页装载与 extref 校验（n = 351–357），不枚举该成员自身的成员。
   - `MPBXBR` 不自递归（不调用自身），`MPBOX` / `VDEMPR` 每个 owner 只调它一次。循环体其余被调例程（成员框 `MBXCOM`、连通、规格、管框）都不再走分支树（见 2.5–2.11）；唯一的子枚举是 `MBXCOM` 经 `sub_108C7000` 枚举成员的 SUBCOM 子件、用于算该成员自己的框（2.6），不是走分支树。

7. 处理顺序：尾 → 成员（从最后一个到第一个）→ 头。`DAFTER(0)`（n = 78）把游标置到最后一个成员之后，`DFIND(PREV, 1)` 每轮后退一步（朝第一个成员 / 头端走），游标越过头端（`sub_5AB6CB0` 的 `v7 ≤ 0` 置错误码 6）时 `DGTERR` @ `0x53AAAFC`（n = 82）为真、循环 `break`（n = 83）。循环结束后 n = 229–296 写 owner 的头管。即从尾端逐个成员向头端走，头管最后写。

8. 「上一点」初值：尾位置 `v50` = TPOS（916805）经 `TRAVEC` 以分支变换 `a2` 变换（n = 70–71）。随行量还有尾方向 `v49` = TDIR（892424，n = 67–68）、尾通径 `v36` = TBOR（896744，n = 75）、`v12 = v13` = LTAI（709869，n = 76–77）。每个成员段的 k = 1 管子连「本成员 arrive 点 `v57`」与「上一点 `v50`」，距离平方 `v39 = Σ(v57ᵢ − v50ᵢ)²`（n = 147–151）。n = 203–219：成员是管路节点（`(v17 & 1)`，由 ATTA / `SPKBRK` 定，见 2.3）且其 leave 点有效（`(v24 & 1)`）时把「上一点」推进为该成员的 leave 点（`v50 = v56`、`v49 = v58`、`v36 = v38`），并置 `v12 = v21`、`v13 = v22`、`v9 = −1`、`v10 = v24`；非管路节点（如非断点 ATTA）「上一点」保持（2.3）。故「上一点」初值是尾点 TPOS，其后沿各管路成员的 leave 点前移。

9. 成员表为空时头管两端点：空成员表时循环零轮，`v50` 保持初值尾点 TPOS、`v10` 保持初值 −1（n = 73）。头管段 n = 239 读 HPOS（916793）入 `v59`，n = 250–253 的距离平方在 `v59`（HPOS）与 `v50`（仍是 TPOS）间算。故成员表为空的 Branch_Owner，头管两端点取自 HPOS（头位置属性）与 TPOS（尾位置属性）——即头直连尾；方向 / 通径取 HDIR / HBOR 与尾的 `v49` / `v36`。

10. Head_Entry 写入还是以「有效 = 0」删除：有条件。头管段同时满足 n = 233 `(v10 & 1)`（末点有效）、n = 244–247 连通（`sub_1025B49F` → `v27`，2.10）、n = 254 `v39 >= 1.0`（距离平方 ≥ 1 mm²，阈值 `qword_10B2FDD8` = `0x3FF0000000000000` = 1.0）、n = 266–267 规格取到（`sub_102FD9D7` → `v7`，2.7）时，n = 269–280 写头管 k = 1（`MBXGO` tube = `0x10B2FE3C` = −1、有效 = `0x10B2FE3C` = −1）。任一不满足时经 n = 283–285（规格缺）或 n = 289–290 / LABEL_72（不连通 / 距离 < 1 mm / `v10` 无效）走 `MBXGO` tube = −1、有效 = `0x10B2FE38` = 0 → `MAPREM` 删该 k = 1。故 Head_Entry 只在头↔上一点（空成员表时即头↔尾）构成有效管段时写入，否则以「有效 = 0」删除。「Branch_Owner 有条目 ⇔ Head_Entry 成立」的完整合取留 2.5 汇总。

- Corpus 核对（6.7，575 文件冻结基线，挂 `ams5052` / `ams5053` / `ams5054` / `ams7351`）：四库最新会话（`ams8000_0001` 会话 1155、`ams7999_0001` 会话 236、`ams251142_0001` 会话 10、`TES023` 会话 109）可达 Branch_Element `entries_k` **8 608 / 8 608 一致**（waiting 0，反例 0；目录不可达 7 580）；SPAMAP_Baseline（`ams8000_0001` 会话 640）**2 868 / 2 868 一致**（waiting 0，反例 0；目录不可达 334）。`tests/spamap_branch_geometry_real.rs` 遍历 563 棵树（含 1 棵空成员表 BRAN），顺序与条数无一反例。
- 依赖与范围：本节的走法与条目写 / 删时机只据 `MPBXBR` 的 Core3D 伪代码与 Core_IDB 导航 worker；条目各字段（框、端点、管径、类型、flags）的取法与段成立合取在 2.3–2.11。

### `spamap.branch.atta_break`

- 状态：坐实（`dbgenlib/SPKBRK` @ `0x53A0DB8`、`IQGSPB` @ `0x55BD7E4`、`MPBXBR` @ `0x102FC293` `pseudocode.n` = 84–90、138–224；默认会话模式下由 ATTA 自身 `SPKBRK` 167983192 布尔属性决定，Corpus 可达 ATTA 最新会话 1 089 / 1 089、会话 640 43 / 43，0 反例）。ATTA 断点判定的每个比较量（名称与 hash、运算符、阈值、且 / 或）与非断点 ATTA 对「上一点」的影响均已坐实。
- 例程：Core3D_IDB 的 `SPKBRK` @ `0x108E98FA` 是 6 字节导入跳板（`jmp ds:__imp_SPKBRK`，导入槽 `0x10AE77FC`，模块 core）；实现为 Core_IDB 导出的 `SPKBRK`（MTRENT 串 `dbgenlib/SPKBRK`，导出序号 0x4B10）@ `0x53A0DB8`，范围 `0x53A0DB8`–`0x53A0E73`。它调 `IQGSPB` @ `0x55BD7E4` 读模式全局 `dword_6BCA6A0` @ `0x6BCA6A0`，调 `DGETL` @ `0x5AB0390`（内部经 `sub_5AC8B60` @ `0x5AC8B60`）读属性，调 `DCLERR` @ `0x5AAF9B0`（经 `sub_5ABC1D0` @ `0x5ABC1D0` 调 `sub_5AEDE80` @ `0x5AEDE80`）清 DB 错误码。模式全局的唯一写者是 Core_IDB 导出的 `IGSPBK` @ `0x55F5C5C`。SPAMAP 中的调用点有两处：`MPBXBR`（`sub_102FC293`）n = 89（指令 @ `0x102FC47D`）与队列模式的 `MBXPAR`（`sub_102FE99B`）n = 71（指令 @ `0x102FEBAF`）。Core3D 的 `SPKBRK` 跳板共 15 处调用，其余 13 处在 MPBXBR、MBXPAR 以外的例程里（本轮复现命令第 10 条列出），本节不展开。
- 行号对应：任务所列 MPBXBR n = 85–91 出自第三期文档，本轮 `pseudo.ps1` 对应 n = 84–90（整体前移 1 行）。下文 MPBXBR、MBXCOM、MBXPAR、PARRIV、PLEAVE、POFLG、ATTABK、GATWPO 的行号为本轮 Core3D_IDB 的 `pseudocode.n`，`SPKBRK`、`IQGSPB`、`DGETL`、`DCLERR`、`IGSPBK`、`ATTOPE` 等为 Core_IDB 各函数的 `pseudocode.n`。

**判定所在的行**

MPBXBR n = 84–90（指令见复现命令）：

```
84    DGETI(&unk_10B2FE34, &v16);     // 0x10B2FE34 = 642215 = TYPE：当前成员的 noun；调用 @ 0x102FC44A
85    v17 = -1;                       // 缺省：链上成员；@ 0x102FC452
86    if ( v16 == 566245 )            // 566245 = ATTA；@ 0x102FC462 cmp eax, 8A3E5h
88      v17 = 0;                      // ATTA 先置「非断点」；@ 0x102FC469
89      SPKBRK(&v17);                 // @ 0x102FC47D
```

`SPKBRK`（Core_IDB）n = 8–21：

```
 8  v2 = ((int (*)(void))IQGSPB)();   // 读模式全局 dword_6BCA6A0；@ 0x53A0DF2
 9  if ( v2 == 1 )                     // @ 0x53A0DFD cmp eax, 1
11    *a1 = -1;                        // @ 0x53A0E05
13  else if ( IQGSPB(v2) == 2 )        // @ 0x53A0E0D 再调一次（不传参），@ 0x53A0E18 cmp eax, 2
15    *a1 = 0;                         // @ 0x53A0E20
19    *a1 = 0;                         // 其余情形；@ 0x53A0E2B
20    DGETL(&unk_5D612FC, a1);         // 0x5D612FC = 167983192 = SPKBRK 属性；@ 0x53A0E42
21    DCLERR();                        // @ 0x53A0E4A
```

- `IQGSPB` n = 7 `v1 = dword_6BCA6A0` 原样返回该全局，无副作用；`SPKBRK` n = 8 与 n = 13 两次调用读的是同一值（反编译在 n = 13 显示的实参 `v2` 不存在，指令 @ `0x53A0E0D` 直接 `call IQGSPB`）。
- `DGETL` n = 8 `sub_5AC8B60(85, *a1, &v4)` 读属性，n = 9–11 `if ( !dword_6453B98 ) *a2 = -(v4 != 0)`：DB 错误码 `dword_6453B98` 为 0 时才写出（值非 0 写 −1，为 0 写 0）；读出错时不写，`*a1` 保持 `SPKBRK` n = 19 置的 0。`sub_5AC8B60` n = 43–44 在读后检查同一个 `dword_6453B98`。`DCLERR` n = 3 调 `sub_5ABC1D0`，后者 n = 6 调 `sub_5AEDE80`，其首条指令 `mov dword_6453B98, 0`（@ `0x5AEDE80`）清错误码。

**逐个比较量**

| 记号 | 比较量 | 名称与 hash / 来源 | 运算符 | 阈值（十进制，单位） | 所在 |
|---|---|---|---|---|---|
| C1 | 成员 noun | 属性 `TYPE`（642215，常数槽 `0x10B2FE34`） | `=` | 566245（ATTA），无量纲 | MPBXBR n = 86，指令 @ `0x102FC462` |
| C2 | 模式全局取值 | Core_IDB 全局 `dword_6BCA6A0`（经 `IQGSPB` 读；不是元素属性） | `=` | 1，无量纲 | `SPKBRK` n = 9，指令 @ `0x53A0DFD` |
| C3 | 模式全局取值 | 同上 | `=` | 2，无量纲 | `SPKBRK` n = 13，指令 @ `0x53A0E18` |
| C4 | 属性读取无错 | Core_IDB 全局 DB 错误码 `dword_6453B98` | `=` | 0，无量纲 | `DGETL` n = 9 |
| C5 | ATTA 的 SPKBRK 值 | 属性 `SPKBRK`（167983192，常数 `0x5D612FC`；BOOL） | `≠` | 0（假），无量纲 | `DGETL` n = 11 |

判定中没有长度、距离、角度或通径阈值，mm 与 mm² 量都不出现。

**且 / 或与定义**（供 2.11 queue 节与 2.5 引用）

- 断点 ATTA（`v17 = −1`）⇔ C1 且（C2，或（非 C2 且 非 C3 且 C4 且 C5））。
- 非断点 ATTA（`v17 = 0`）⇔ C1 且（C3，或（非 C2 且 非 C3 且（非 C4 或 非 C5）））。
- 链上成员（`v17 = −1`）⇔ 非 C1，或断点 ATTA。即非 ATTA 的成员恒为链上成员（n = 85 的缺省值），ATTA 只在判为断点时才是链上成员。2.11 queue 节所用的「非 ATTA，或 `SPKBRK` 判为断点的 ATTA」与此一致。

**模式全局的取值与写者**

- 初值 −1：`0x6BCA6A0` 在 `.data`（`0x6151AF8`–`0x72A4000`），静态值为 −1，既不等于 1 也不等于 2，所以缺省按各 ATTA 自身的 SPKBRK 属性判定（C4 且 C5）。
- 唯一写者 `IGSPBK` n = 7 `dword_6BCA6A0 = *a1`（指令 @ `0x55F5C98`）。`0x6BCA6A0` 的引用共 2 条：读 `0x55BD81C`（`IQGSPB`），写 `0x55F5C98`（`IGSPBK`）。
- 三态以写入该全局的取值为出处。写入的常数只有 1、2、0 三个：`ATTABK` 缺省分支 n = 101 压 `0x10B1FE40` = 1、case 2 n = 29 压 `0x10B1FE44` = 2、case 3 n = 32 压 `0x10B1FE48` = 0；`GATWPO` n = 33 压 `0x10AF4EC8` = 2，n = 111 写回原值；spooler 的 16 处调用里 2 处压 2、14 处压 0；`ATTOPE` n = 145 压 `0x5DB4608` = 0。`SPKBRK` 按这三个取值分岔：n = 9 比较 1（指令 @ `0x53A0DFD`）、n = 13 比较 2（指令 @ `0x53A0E18`），其余值走 n = 19–21 读各 ATTA 的 `SPKBRK` 属性。即取值为 1 时所有 ATTA 都是断点，为 2 时都不是，为 0 或初值 −1 时按各 ATTA 的 SPKBRK 属性。模式值 1 / 2 / 0 在命令界面上的名称不属本节结论，本节只以写入值与 `SPKBRK` 的比较逻辑为出处。
- 调用 `IGSPBK` 的地方（Core_IDB 内 1 处调用，另 1 条为 `0x5E14028` 处的数据引用；Core3D 跳板 `0x108E9B4C` 被调 6 处）：
  - Core3D `descat/ATTABK` @ `0x101F0DEE`（唯一引用是命令表 `0x10C35708` 处的数据引用，即命令界面上设置该模式的入口）：n = 26 `switch (*a2)`，缺省分支 n = 101 `IGSPBK(1)`（`0x10B1FE40` = 1），case 2 n = 29 `IGSPBK(2)`（`0x10B1FE44` = 2），case 3 n = 32 `IGSPBK(0)`（`0x10B1FE48` = 0）。case 4、5（n = 34–92）不改模式，见本节末「交给 2.12」。
  - Core3D `isogetattlib/GATWPO`（`sub_10049072`）@ `0x10049072`：n = 32 `v7 = IQGSPB()` 存下原值，n = 33 `IGSPBK(2)`（`0x10AF4EC8` = 2），n = 111（LABEL_25）`IGSPBK(&v7)` 写回。
  - Core3D `sub_106F3030` @ `0x106F3030`（n = 3 `IGSPBK(&a1)`）：16 处调用都在 `0x106F5950`–`0x10702D5E` 一段，同段的 `sub_106F5950` 抛 `AVSPOOL_AlreadyInSPLDRG` / `AVSPOOL_NoPath`（n = 28、34），即 spooler 模块。调用 @ `0x106FFF2F`（`sub_106FFF00`）与 @ `0x1070278D`（`sub_10702750`）之前为 `push 2`（写 2），其余 14 处之前为 `push 0`（写 0，按 SPKBRK 处理）。从调用位置看，spooler 进入时写 2，退出或出错时写 0。
  - Core_IDB `ATTOPE`（`sub_55F4290`，MTRENT 串在 n = 53）@ `0x55F4290`：n = 145 `IGSPBK(0)`（`0x5DB4608` = 0）。同一函数 n = 156 有出错串 "Unable to open the Attribute Data File - "，可见它是打开 Attribute Data File 的例程；n = 145 所在分支的进入条件（n = 136、140 两个全局标志）本轮未追。
- 小结：能把模式写成 1 的只有 `ATTABK`；写成 2 的有 `ATTABK`、`GATWPO`（运行期间，结束写回原值）与 spooler（进入时）；写成 0 的有 `ATTABK`、`ATTOPE` 与 spooler（退出或出错时）。模式不进库。三态只看这三个写入值在 `SPKBRK` n = 9 / n = 13 的比较结果，不看命令界面上的名称。
- `ATTABK`、`GATWPO`、spooler（`sub_106F3030` 及其调用方 `sub_106F5950`/`sub_106FFF00`/`sub_10702750`）、`ATTOPE` 都不是本节结论的独立出处：它们是 ATTA 断点模式全局 `dword_6BCA6A0` 的写者（经唯一写入点 `IGSPBK`），该全局由允许例程 `SPKBRK`（经 `IQGSPB`）读取；这里列出它们只是为了说明模式全局的取值从哪里写入、写入时机为何（需求 1 第 14 条 / VAL-EVID-004 允许的写者引用），本节「C4 且 C5」判据的结论仍以 `SPKBRK` 本身的比较逻辑为出处。

**`v17` 在 MPBXBR 中的作用：非断点 ATTA 对「上一点」的影响**

全量模式下（`*a3 == 0`，n = 91–94 置 `v18 = −1`），非断点 ATTA（`v17 = 0`）照常进 LABEL_19（n = 109），逐行如下：

1. n = 112–113 `if ((v17 & 1) != 0) sub_1038158C(&v21, &v22)`：`desdblib/POFLG` @ `0x1038158C`（n = 10、17 两处 `DGETL`，读 POSF / ORIF，见 2.6）不调，`v21` / `v22` 不更新。
2. n = 115–130 调 MBXCOM（`sub_102FD2BC`），第三参 `a3 = &v17`。MBXCOM n = 51–52 先置 `*a13 = *a14 = 0`（即 MPBXBR 的 `v24`、`v25`）；n = 56 `if ((*a3 & 1) != 0)` 为假，n = 58–67 的 `PARRIV`（`pplib/PARRIV` @ `0x103BD1C4`）与 `PLEAVE`（`pplib/PLEAVE` @ `0x103BCEF8`）都不调。非断点 ATTA 因此不取两端点：ARRI 有效 `v24` = LEAV 有效 `v25` = 0，`v56` / `v58` / `v38` 与 `v57` / `v54` / `v37` 不写。
3. n = 136–137 写 Member_Entry（k = 0）只看 `v18`，与 `v17` 无关，所以非断点 ATTA 照样有 k = 0 条目（MBXCOM n = 69 的取框分支由第四参 `a4 = &v18` 控制，框的取法见 2.6）。
4. n = 143–144 `(v25 & 1) == 0` 转 LABEL_29，n = 200–201 `sub_102FD8C2(&v51, &v52, &unk_10B2FE3C, &unk_10B2FE38, a5)`，即 MBXGO tube = −1（k = 1）、有效 = 0（`0x10B2FE38` = 0）：非断点 ATTA 自身的 k = 1 条目以「有效 = 0」删除。即使 `v25` 为真，n = 152 的 `(v17 & 1) != 0` 也不成立，同样落到 LABEL_29。供 2.5：`v17` 是成员段成立合取里「算管件」一项，所在行 n = 152。
5. n = 203 `if ((v17 & 1) != 0)` 为假，n = 204–218 整块不执行。「上一点」的位置 `v50`、方向 `v49`、通径 `v36`，随行的连接标志 `v12` / `v13`（上一个链上成员的 POSF / ORIF，初值为尾的 LTAI，见本文 walk 节第 2 条），以及 `v9`、`v10`（上一点有效）全部保持。

结论：非断点 ATTA 不改变「上一点」，不会把它更新为自己的任何 P_Point。它朝头方向的下一个链上成员，k = 1 段从该成员的 LEAV 点连到这个 ATTA 尾侧最近一个链上成员的 ARRI 点；尾侧没有链上成员时连到尾点 TPOS。该段的连通判定（n = 165，2.10）用的也是那个尾侧链上成员的 POSF / ORIF。若 Branch_Owner 的成员全是非断点 ATTA，循环结束时 `v50` 仍为 TPOS、`v10` 仍为 n = 73 的 −1，头管两端点与成员表为空时相同（本文 walk 节第 9 条：HPOS 与 TPOS）。

断点 ATTA（`v17 = −1`）与非 ATTA 成员走同一条路：调 POFLG；MBXCOM 取 ARRI / LEAV；k = 1 段从它的 LEAV 连到「上一点」，按 2.5 的合取写或删；n = 205–213 在 ARRI 有效（`v24`）时把「上一点」推进为它的 ARRI 点（`v50 = v56` 位置、`v49 = v58` 方向、`v36 = v38` 通径）；n = 215–218 不论 `v24` 都置 `v12 = v21`、`v13 = v22`、`v9 = −1`、`v10 = v24`。

**P_Point 名称的依据**：MPBXBR n = 115–130 的实参依次对应 MBXCOM 的 `a2`–`a16`。`PARRIV`（MBXCOM n = 58；PARRIV n = 19 的 MTRENT 串为 `pplib/PARRIV`）的输出写到 `a5 = v56`（n = 60 `TRAVEC`）、`a7 = v58`（n = 62 `MVMULT`）、`a9 = v38`（通径）与 `a13 = v24`（有效）；`PLEAVE`（n = 63；MTRENT 串 `pplib/PLEAVE`）的输出写到 `a6 = v57`、`a8 = v54`、`a10 = v37` 与 `a14 = v25`。所以 n = 203–219 复制进「上一点」的是 ARRI 点，LEAV 点 `v57` 是本成员 k = 1 段靠本成员的一端（n = 147–151、165）。这与从尾向头的走法（本文 walk 节第 7 条）相符：尾点连末成员的 LEAV，末成员的 ARRI 连前一成员的 LEAV，依此类推，首成员的 ARRI 连头。n = 140–141 的跟踪串（`" leave OK="` 对 `v25`，`" arrive ok="` 对 `v10`）也与此相符。本文 walk 节第 8 条与 2.11 queue 节情况 1 把 n = 203–219 推进到的点称为「leave 点」：变量无误，按上述对应其名称应为 ARRI 点（2.6 member 节「位姿组合与 PARRIV 两处取值」与 2.11 queue 节第七条用的就是 ARRI）。本节不改那两节，差异已在交回报告中列出。

**队列模式（交叉引用 2.11）**

- MPBXBR n = 99–102：入队成员是非断点 ATTA 时置 `v11 = −1`（头方向待重算）；n = 105 只有链上成员（`v17` 真）接手 `v11`；n = 222–223 只有链上成员会置 `v9 = 0`。
- `MBXPAR` n = 56–73 找尾侧邻居时用同一判定：n = 66 `DFIND(&unk_10B2FFAC, &unk_10B2FFA4)`（NEXT = 942746，1），n = 67 `DGETI(&unk_10B2FFB0, &v17)`（TYPE = 642215），n = 68–69 `if (v17 != 566245) break`，n = 70–71 `v18 = 0; SPKBRK(&v18)`，n = 73 `while ((v18 & 1) == 0)`。循环停在第一个非 ATTA 或断点 ATTA 上，跳过非断点 ATTA；n = 76 `PARRIV` 取该成员的 ARRI 点作「上一点」。所以队列模式下非断点 ATTA 同样不影响「上一点」，2.11 的「链上成员」与本节定义相同。

- Corpus 核对（6.7）：四库最新会话可达 ATTA 共 1 089 个（`ams8000_0001` 43、`ams7999_0001` 1 046），SPAMAP_Baseline 43 个：`entries_k` 与 `tube` **1 089 / 1 089**（会话 640 **43 / 43**）逐字一致，0 反例。其中非断点 ATTA 均只有 k = 0 而无 k = 1，两侧链上成员的 k = 1 管段跨过该 ATTA，与推论 (a)–(c) 逐条相符。
- 所作假设（6.7 不符时按需求 1 第 12、13 条改记未坐实）：E3D 写出 Corpus 各会话的分支条目时，模式全局 `dword_6BCA6A0` 的取值为 −1 或 0（即没有被写成 1 或 2，且不在 spooler / ISODRAFT 运行期间），断点只由 ATTA 自身的 SPKBRK 属性决定。须用到它的输入类别：成员中有 ATTA 的 Branch_Owner（BRAN 及 HNGT 为真的 noun）。另外，判定比较的是 `TYPE` 字；以 ATTA 为基的 UDET 的 `TYPE` 是否仍为 566245 本轮未读，Corpus 中有无此类实例待 6.7 统计。
- 属性名与 hash：`TYPE` 642215、`SPKBRK` 167983192、noun `ATTA` 566245、`BRAN` 808220、`REF` 535968、`NEXT` 942746、`FIRST` 11547609 由 `e3d_attlib::db1_dehash`（base-27）解码。`schema/e3d31/catalog/noun_layout.json` 中 `SPKBRK` 是 ATTACHMENT（ATTA，566245）的非伪属性，类型 BOOL；它也出现在 ANCI、TRANCI、LUANCI 下，但 MPBXBR 只在 `TYPE` = ATTA 时读它。`schema/e3d31/catalog/noun_attr_fields.json` 中它的 RPTX 为 "Specification break"，DESTEX 为 "ATTA flag to treat as a real element"，与「SPKBRK 为真的 ATTA 当管路节点」一致。
- 交给 2.12：`ATTABK` case 4、5（n = 34–92）不改模式。case 4 对 n = 40–61 循环中逐个取出（n = 46）并 `DGOTO`（n = 47）的元素、case 5 对命令给定的一个 BRAN（n = 70 校验 noun = 808220），逐个 ATTA 成员（n = 48、80 `DFINDI(FIRST, TYPE, ATTA, ATTA)`，n = 55、87 `DFINDI(NEXT, TYPE, ATTA, ATTA)`）取 `REF`（n = 52、84），以 `MLSADD`（`sub_10220F82`）入 SPAMAP 队列（n = 53、85）。它是否对应需求 5 第 2 条的某个改动项由 2.12 判定。
- 依赖与范围：本节只定 ATTA 是否为断点，以及它对「上一点」和 k = 1 写删的影响。段成立的其余合取项在 2.5，连通判定在 2.10，成员框在 2.6。

### `spamap.branch.hngt_variants`

- 状态：坐实（`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 67–77、152–177、235–266，`nounlib/HTCOMP` @ `0x53A8D58`；Corpus 最新会话 `head` 1 532 / 1 532〔BRAN 1 385、HANG 147〕、会话 640 559 / 559，0 反例；LUG / SUPC / TRUNNI 实例数为 0，按需求 1 第 7 条以 E3D_IDB 坐实）。五个 HNGT noun（BRAN、HANG、LUG、SUPC、TRUNNI）的头 / 尾属性 hash 全部相同（不分 noun）；唯一按 noun 分支之处是成员管子规格（LSTU / LSRO）与头管规格（HSTU / HSRO）的属性名选择。
- 例程：`sub_102FC293`（`mapboxlib/MPBXBR`）@ `0x102FC293`；`nounlib/HTCOMP`（`sub_53A8D58`）@ `0x53A8D58`（已在本文 2.2 轮核对，24 = 24）。行号为本轮 `pseudo.ps1` 的 `pseudocode.n`；无新增引用地址（`MPBXBR`、`HTCOMP` 均已在 2.1 / 2.2 轮核过 xref），本节只新读 `pseudocode.n` = 152–177、254–266 两处按 noun 分支的行与 schema 对照，不新增 `check_xrefs.ps1` 条目。

**五 noun 的入口判定与头 / 尾属性相同**：walk 节第 1 条已证 `MPBXBR` 只对 `noun == BRAN`（808220）或 `HTCOMP(noun)` 为真时才被调用；`HTCOMP` @ `0x53A8D58` n = 10 `ATNLOG(a1, &unk_5D677E8, …)` 读的是 noun 定义里的 HNGT（930590）布尔字，与具体是 HANG / LUG / SUPC / TRUNNI 哪一个无关——只要该 noun 的 HNGT 为真就通过同一入口。尾属性（TDIR 892424、TPOS 916805、TBOR 896744、LTAI 709869，walk 节第 2 条）与头属性（HDIR 892412、HBOR 896732、HPOS 916793、LHEA 554997，walk 节第 5 条）在 n = 67–77、235–242 读取，**没有按 `*a4`（owner noun）分支**——同一组 hash 对全部五个 noun 一致读取。

**唯一的 noun 分支：成员管子规格（LSTU / LSRO）**（`pseudocode.n` = 152–163，成员段）：

```
152        if ( v39 >= 1.0 && (v17 & 1) != 0 )
153        {
154          if ( *a4 == 808220 || *a4 == 137403155 || *a4 == 537123 )
155          {
156            DGETF(&unk_10B2FE40, &v60);      // LSTU 959889
157          }
158          else
159          {
160            v33 = HTCOMP(a4);
161            if ( (v33 & 1) != 0 )
162              DGETF(&unk_10B2FE44, &v60);    // LSRO 840333
163          }
```

808220 = BRAN、137403155 = TRUNNI、537123 = LUG（`e3d_attlib::db1_dehash` base-27 解码，与 `schema/e3d31/catalog/noun_layout.json` 中 `BRANCH`（hash 808220）、`TRUNNION`（137403155）、`LUG`（537123）三条对上）。`DGETF` 只带属性 hash 与输出两个实参（无元素引用、无 `DGOTO`），是对**当前 DB 游标**的读取；此处游标正停在本轮 walk 节第 1、6 条所证的「当前成员」上（`DAFTER`/`DFIND` 已进入该成员，`DRETUR` 在 n = 225 才退回 owner）。故 `*a4 == BRAN/TRUNNI/LUG` 时读的是**当前成员**的 LSTU（959889，`schema/e3d31/catalog/noun_attr_fields.json` RPTX "Leav.Tube SPEC."）；否则（owner 为 HANG 或 SUPC，由 `HTCOMP(a4)` 确认是 HNGT noun——在此分支里恒真，因为能走到本函数的非 BRAN/TRUNNI/LUG owner 只有 HANG、SUPC 两种，均 HNGT 为真）读当前成员的 LSRO（840333，RPTX "LEAV.ROD.SPEC"）。`v60` 在函数内无其它赋值来源（只在 n = 156/162/258/264 四处 `DGETF` 写入），两分支恰好互斥地填它。

**头管规格（HSTU / HSRO）同构**（`pseudocode.n` = 254–266，头管段，`a4` 不变仍是 owner noun）：

```
254      if ( v39 >= 1.0 )
255      {
256        if ( *a4 == 808220 || *a4 == 137403155 || *a4 == 537123 )
257        {
258          DGETF(&unk_10B2FE58, &v60);        // HSTU 959885
259        }
260        else
261        {
262          v31 = HTCOMP(a4);
263          if ( (v31 & 1) != 0 )
264            DGETF(&unk_10B2FE5C, &v60);      // HSRO 840329
265        }
266        sub_102FD9D7(&v60, &v30, &v40, &v41, &v61, _340, &v7);
```

此处 `DGETF` 读的是 **owner 自身**（DB 游标此时已 `DRETUR` 回 owner，循环体外）的 HSTU（959885，RPTX "Head tube SPEC."）或 HSRO（840329，RPTX "HEAD.ROD.SPEC"）。`schema/e3d31/catalog/noun_layout.json` 对 `BRANCH`、`TRUNNION`、`LUG` 三个 noun 的 `attrs` 列表核对：三者都声明 `HSTU`（不声明 `HSRO`）；对 `HANGER`、`SUPCOMP` 核对：两者都声明 `HSRO`（不声明 `HSTU`）。即判定分支与 schema 的属性声明逐一对应，没有第三种头管规格属性。

**与 BRAN 的差异点**：五个 noun 在 `MPBXBR` 内只有这一处分支（成员 LSTU/LSRO 与头管 HSTU/HSRO 各一次），其余所有逻辑（走法、ATTA 断点、端点、框、连通、flags、队列范围）都不分 noun。HANG、SUPC 与 BRAN、TRUNNI、LUG 的差异完全由分支条件 `*a4 == 808220 || *a4 == 137403155 || *a4 == 537123` 的假分支体现，没有另外的 if/switch。

**成员 noun 侧的对应关系（E3D_IDB 坐实，供 Corpus 统计参考）**：`schema/e3d31/catalog/noun_layout.json` 中声明 `LSTU` 的成员 noun 含 `ATTACHMENT`（566245，即 ATTA）、`BEND`、`TEE`、`WELD`、`FLANGE`、`VALVE` 等管件类；声明 `LSRO` 的含 `PCLAMP`、`SCLAMP`、`TRNB`、`SNUB`、`SPACER`、`HROD`、`EYRD`、`HANGER` 自身（作子件时）等杆 / 夹类。即 BRAN/TRUNNI/LUG 分支树的直接成员预期取 LSTU（管件规格），HANG/SUPC 分支树的直接成员预期取 LSRO（杆件规格）——与域名含义（Branch 挂管件、Hanger/Support 挂吊杆）相符；若某成员 noun 未声明对应属性，`DGETF` 读空（`v60` 保持未写，下游 `sub_102FD9D7` 的行为见 2.7，取决于其对未初始化 `a2` 的处理，本节未展开，归 2.5 的「规格取到」合取）。

- Corpus 核对（6.7）：四库最新会话共有 Branch_Owner 2 060 个——BRAN 1 819 个（`ams8000_0001` 563、`ams7999_0001` 1 256）、HANG 241 个（`ams7999_0001` 241）、**LUG 0 个、SUPC 0 个、TRUNNI 0 个**。目录可达的 Branch_Owner 中 `head` 一致数：最新会话 **1 532 / 1 532**（BRAN 1 385 / 1 385、HANG 147 / 147，0 反例；HANG 成员 PCLA `tube` 15 / 15），会话 640 **559 / 559**（BRAN 559 / 559，0 反例）。LUG、SUPC、TRUNNI 实例数为 0，按需求 1 第 7 条以 E3D_IDB（`MPBXBR` @ `0x102FC293`、`HTCOMP` @ `0x53A8D58`）坐实。
- 依赖与范围：本节只定按 owner noun 选属性名这一处分支；该属性值如何决定管件规格、几何框由 2.6 / 2.7 / 2.9 读取，与本节的 noun 判定不重叠。
- 属性名与 hash：LSTU 959889（`0x10B2FE40`）、LSRO 840333（`0x10B2FE44`）、HSTU 959885（`0x10B2FE58`）、HSRO 840329（`0x10B2FE5C`）四个常数值已在 2.2 轮的常数读取表中核对（第 9 条）；noun BRAN 808220、TRUNNI 137403155、LUG 537123 由 `e3d_attlib::db1_dehash`（base-27）解码并与 `schema/e3d31/catalog/noun_layout.json` 的 `BRANCH`/`TRUNNION`/`LUG` 条目的 `hash` 字段对上；HANG（`HANGER`，679463）、SUPC（`SUPCOMP`，602740）两 noun hash 取自同一 schema 文件，本节未在反编译中直接引用其立即数（`MPBXBR` 对它们只走 `else` 分支，不比较具体值）。

### `spamap.branch.tube_condition`

- 状态：坐实（`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 105–202、227–292，`build/LIMPOK` @ `0x1025B49F`、`mapboxlib/MGTUBE` @ `0x102FD9D7`、`mapboxlib/MBXCOM` @ `0x102FD2BC`；Corpus 四库最新会话 `tube` 7 076 / 7 076、`head` 1 532 / 1 532，会话 640 `tube` 2 309 / 2 309、`head` 559 / 559，Property 5 1 724 棵完整可达树 92 段成立与 9 784 段不成立一一对应，Property 11 覆盖对账 42 092 / 42 092、waiting 0，0 反例）。两段合取同构（连通、距离、规格三项相同形状），差一个「算管件」前置项（只在成员段出现）。
- 例程：`sub_102FC293`（`mapboxlib/MPBXBR`）@ `0x102FC293`，`pseudocode.n` = 105–202（成员段）、227–292（头管段）；所依 `sub_1025B49F`（连通，`pseudocode.n` 整段，Core3D_IDB）@ `0x1025B49F`（2.10 `spamap.branch.connect`）、`sub_102FD9D7`（规格，MGTUBE）@ `0x102FD9D7`（2.7 `spamap.branch.tube_spec`）、`sub_102FD2BC`（MBXCOM，两端点与算管件标志的消费方）@ `0x102FD2BC`（2.6 `spamap.branch.member_box`）。全部地址已在 2.1/2.2/2.6/2.7/2.10 轮核过 xref，本节不新增 `check_xrefs.ps1` 条目。行号为本轮 `MPBXBR` 的 `pseudocode.n`。

**成员段（Tube_Entry，k = 1）写 / 删完整合取**（`pseudocode.n` = 105–202）：

```
105      if ( (v11 & 1) != 0 && (v17 & 1) != 0 )     // 仅队列模式的接手判定，全量模式恒由 n=91-94 的 v18=-1 进入
106      {
107        v18 = 0;
108        v11 = 0;
109  LABEL_19:
110        GETRAM(&v53);
111        CONCAT(&v55, a2, &v53);
112        if ( (v17 & 1) != 0 )
113          sub_1038158C(&v21, &v22);             // POFLG：算管件时才读 POSF/ORIF
114-130    sub_102FD2BC(...);                       // MBXCOM：取两端点 v56/v57/v58/v54/v38/v37，有效 v24/v25
131-135    if (!(v23 & 1)) MBXPOI(...);             // 框无效回退点框，与本段条件无关（2.6）
136-137    if (v18 & 1) MBXGO(... k=0, 有效=-1 ...); // Member_Entry 恒写（本节范围外，见 walk 节第 3 条）
143        if ( (v25 & 1) == 0 ) goto LABEL_29;      // 合取①：本成员 LEAV 有效
145        if ( (v10 & 1) == 0 ) goto LABEL_29;      // 合取②：「上一点」有效
147-151    v39 = Σ(v57ᵢ - v50ᵢ)²;                    // 距离平方：本成员 LEAV 与「上一点」
152        if ( v39 >= 1.0 && (v17 & 1) != 0 )        // 合取③：距离 ≥ 1 mm² 且 合取④：算管件（v17）
153-163      DGETF(LSTU 或 LSRO, &v60);               // 按 owner noun 选规格属性（2.4）
164-167    v27 = sub_1025B49F(..., &v27);  v27 = 0 if (v32 & 1)==0;  // 合取⑤：连通（2.10）
168        if ( (v27 & 1) != 0 ) {
170-175      if (!(v18 & 1)) CGOCAT(&v60, ...);      // 队列模式下已导航过则跳过重复 CGOCAT
176          sub_102FD9D7(&v60, &v30, &v40, &v41, &v61, _340, &v7);  // 合取⑥：规格取到（v7，2.7）
178        if ( (v27 & 1) != 0 && (v7 & 1) != 0 ) {   // 连通 且 规格取到 → 写
180-190      取框（TUBE 走 MBXCIR 半径=OD1/2，否则 MBXDUC，2.9）
191          MBXGO(..., 有效=-1);                     // 写 Tube_Entry
193-196    } else {
195          MBXGO(..., 有效=0);                      // 连通或规格任一失败 → 删
197      } else {
200-201      MBXGO(..., 有效=0);                      // LABEL_29：合取①②③④任一失败 → 删
202      }
```

即成员段 Tube_Entry 写入的完整合取为：**本成员 LEAV 有效（①）∧「上一点」有效（②）∧ 距离平方 ≥ 1 mm²（③）∧ 算管件 `v17`（④）∧ 连通判定 `v27` 为真（⑤，2.10 六量合取）∧ 规格取到 `v7` 为真（⑥，2.7「CGOCAT 导航成功」）**。六项中任一为假都以「有效 = 0」删除（①②③④任一假落 LABEL_29，⑤⑥任一假落 n = 193–196 的 else），没有「部分写入」的中间态。

**头管段（Head_Entry）写 / 删完整合取**（`pseudocode.n` = 229–292）：

```
229-231    if ( (v11 & 1) || !*a3 || (MBXPAR(...) & 1) )  // 本段是否重算：全量模式（!*a3 为真）恒成立（2.11）
232      {
233        if ( (v10 & 1) == 0 ) goto LABEL_72;       // 合取①：「上一点」有效（成员表为空时即 walk 节第 9 条的尾点）
235-242    读 HPOS/HDIR/HBOR/LHEA（头属性，walk 节第 5 条）
244-246    v28 = sub_1025B49F(..., &v27);  v27 = 0 if (v28 & 1)==0;  // 合取②：连通（2.10）
247        if ( (v27 & 1) == 0 ) goto LABEL_72;
250-253    v39 = Σ(v59ᵢ - v50ᵢ)²;                    // 距离平方：HPOS 与「上一点」
254        if ( v39 >= 1.0 ) {                         // 合取③：距离 ≥ 1 mm²（头管段没有「算管件」前置项）
256-265      DGETF(HSTU 或 HSRO, &v60);               // 按 owner noun 选规格属性（2.4）
266          sub_102FD9D7(&v60, &v30, &v40, &v41, &v61, _340, &v7);  // 合取④：规格取到（v7）
267        if ( (v7 & 1) != 0 ) {                      // 规格取到 → 写
269-279      取框
280          MBXGO(..., 有效=-1);                      // 写 Head_Entry
282-285    } else {
284          MBXGO(..., 有效=0);                       // 规格未取到 → 删
286      } else {
289-290  LABEL_72:
          MBXGO(..., 有效=0);                         // ①②③任一失败 → 删
292      }
```

头管段 Head_Entry 写入的完整合取为：**「上一点」有效（①）∧ 连通判定为真（②，2.10）∧ 距离平方 ≥ 1 mm²（③）∧ 规格取到为真（④，2.7）**。与成员段相比：(a) 没有「算管件」这一前置项——Branch_Owner 自身恒参与头管判定，不存在「owner 不算管件」的情形；(b) 连通判定（②）与距离判定（③）的顺序互换（成员段先判距离再判连通，头管段先判连通再判距离），但同为合取、顺序不影响最终真值；(c) 规格选择按 2.4 读 HSTU / HSRO 而非 LSTU / LSRO，四项合取结构与成员段的②③⑤⑥一一对应，只是少了「算管件」这一项。

**「Branch_Owner 有条目 ⇔ Head_Entry 成立」**：分两种模式，各自单一结论，不合并成一句话。

- **全量模式**（`MPBOX` 调用、或 `VDEMPR` 调用且 n = 229–231 的「本段是否重算」为真）：等价成立。Branch_Owner（即 BRAN 及 HNGT 为真的 owner）在 SPAMAP 中的条目只有头管这一条 k = 1（walk 节第 4 条：owner 没有 k = 0）；头管段恰好决定这条 k = 1 的写或删（n = 280 写、n = 284/290 删）。「有条目」与「Head_Entry 成立」在本函数内是同一件事的两种说法——n = 280 与「成立」是同一条件（合取①②③④全真），n = 284/290 与「不成立」也是同一条件，两者没有额外的独立判据，owner 也没有 Head_Entry 之外的第二条目可以让两者分离。故在全量模式下该等价恒成立，不需要 Corpus 另外验证两个独立量是否相符；6.7 要核对的是「本节读出的合取」与「Corpus 里 E3D 实际写 / 删这条 k = 1」是否逐字相符。
- **队列模式**（`VDEMPR` 调用且 n = 229–231 三项——`(v11 & 1)`、`!*a3`、`MBXPAR(...)`——全假）：本段判为「不重算」，`MBXGO` 不被调用，这条 k = 1 条目保持上一次写 / 删的原样，不随本次调用改变。此时「有条目」与「Head_Entry 成立」仍然一致（因为条目没动），但这个一致性不是本次调用判出来的，而是延续自上一次；判断哪些 owner 落在「重算」范围内（也就是 n = 229–231 何时为真）由 2.11 的队列范围决定，本节不重复。

两种模式合起来看，等价关系本身没有反例，但证明路径不同：全量模式下是头管段合取的直接推论；队列模式下是「未重算则条目不变」的推论，范围见 2.11。

**与 2.3（ATTA 断点）、2.11（队列范围）的交叉**：`v17`（算管件）在非断点 ATTA 时为 0，使合取④恒假，该 ATTA 自身永远落 LABEL_29 删除其 k = 1（即使 ATTA 有框、有 k = 0 条目）——与 2.3 结论「非断点 ATTA 自身的 k = 1 条目以有效 = 0 删除」一致。「上一点」`v50`/`v49`/`v36` 的推进只在合取④为真（链上成员）时发生（n = 203），所以合取①②里的「上一点」始终是**最近一个链上成员的 LEAV 点**（或尾点），与 2.3「k = 1 段从该成员的 LEAV 连到尾侧最近一个链上成员的 ARRI 点」的描述要对齐一处命名差异：2.3 原文称「上一点」为「ARRI 点」，但 n = 207–213 推进时写入的是 `v56`/`v58`/`v36`，对应 MBXCOM 输出的 `a5`/`a7`/`a9`，即 2.6 节标注的 **ARRI** 点（MBXCOM n = 58 的 `PARRIV` 输出）——两节一致，均为 ARRI，本节沿用。队列模式下本段的重算范围（哪些成员的 Tube_Entry、Head_Entry 是否重算）由 2.11 决定，本节只定「给定要重算的那一段，写或删的判据是什么」。

- Corpus 核对（6.7）：四库最新会话 `tube` **7 076 / 7 076**、`head` **1 532 / 1 532**（waiting 0，反例 0）；会话 640 `tube` **2 309 / 2 309**、`head` **559 / 559**（waiting 0，反例 0）。Property 5（`tests/spamap_branch_geometry_real.rs::holding_segments_correspond_one_to_one_with_k1_entries_on_disk`）全量核对 1 724 棵目录完整可达树（92 段成立、9 784 段不成立），段成立与盘上 k = 1 条目一一对应且两端点各轴均落在盘上框 ±0.1 mm 内，0 反例。
- 依赖与范围：本节的六/四项合取各自依赖 2.6（两端点）、2.7（规格取到）、2.10（连通）、2.3（算管件标志）、2.4（规格属性名选择）的取值；本节只定这些量如何合取成写 / 删判据，不重复它们各自的取法。
- 属性名与 hash：距离阈值 `qword_10B2FDD8` = 1.0（mm²，已在 2.2 轮常数读取第 10 条核对）；noun TUBE 631901（判 TUBE 圆管框走 MBXCIR，2.9）；其余属性 hash 见 2.4（LSTU/LSRO/HSTU/HSRO）、2.6（两端点）、2.7（规格）、2.10（连通）各节。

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

### 本轮（2.2，`spamap.branch.walk`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 `MPBXBR`、两处调用方、`MBXGO`、`MBXCOM` 的反编译与行号映射、常数与阈值读取、走法指令、成员 / 头管 `MBXGO` 调用点实参、Core_IDB 导航 worker 的反编译、`funcs` 范围与新引用地址的交叉引用核对。Core.dll 例程的 `pseudo.ps1` / `sql.ps1` / `check_xrefs.ps1` 不带 `--target-idb`（默认 Core_IDB）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 60 ORDER BY n"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FB475 96 131
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102208C7 17 75
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD8C2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD2BC
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FE1C AS a UNION ALL SELECT 0x10B2FE20 UNION ALL SELECT 0x10B2FE24 UNION ALL SELECT 0x10B2FE28 UNION ALL SELECT 0x10B2FE2C UNION ALL SELECT 0x10B2FE30 UNION ALL SELECT 0x10B2FE34 UNION ALL SELECT 0x10B2FE38 UNION ALL SELECT 0x10B2FE3C UNION ALL SELECT 0x10B2FE40 UNION ALL SELECT 0x10B2FE44 UNION ALL SELECT 0x10B2FE48 UNION ALL SELECT 0x10B2FE4C UNION ALL SELECT 0x10B2FE50 UNION ALL SELECT 0x10B2FE54 UNION ALL SELECT 0x10B2FE58 UNION ALL SELECT 0x10B2FE5C UNION ALL SELECT 0x10B2FD80 UNION ALL SELECT 0x10B22B24 UNION ALL SELECT 0x10B2FE10)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', read_i64(0x10B2FDD8)) AS q"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE func_ea = 0x102FC293 AND ((address > 0x102FC70E - 0x34 AND address <= 0x102FC70E) OR (address > 0x102FD28D - 0x34 AND address <= 0x102FD28D) OR (address > 0x102FD187 - 0x34 AND address <= 0x102FD187)) ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE (address >= 0x102FC3B0 AND address <= 0x102FC44A) OR (address >= 0x102FC560 AND address <= 0x102FC580) OR (address >= 0x102FCCCA AND address <= 0x102FCD09) ORDER BY address"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AAF8F0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AAFF40
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AB1A10
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AB9D50
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AB6CB0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AEB6B0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53A8D58
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53AAAFC
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x5D677E8 AS a)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x102FB475, 0x102FD8C2)"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x5AAF8F0, 0x5AAFF40, 0x5AB1A10, 0x5AB9D50, 0x5AB6CB0, 0x5AEB6B0, 0x53A8D58, 0x53AAAFC)"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD8C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAF8F0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAFF40
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB1A10
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB9D50
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB6CB0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AEB6B0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A8D58
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53AAAFC
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

常数读取（第 9 条）给出尾 / 头属性与走法常数：`0x10B2FE1C` = 892424（TDIR）、`0x10B2FE20` = 916805（TPOS）、`0x10B2FE24` = 896744（TBOR）、`0x10B2FE28` = 709869（LTAI）、`0x10B2FE2C` = 968614（PREV）、`0x10B2FE30` = 1、`0x10B2FE34` = 642215、`0x10B2FE38` = 0、`0x10B2FE3C` = −1、`0x10B2FE40` = 959889（LSTU）、`0x10B2FE44` = 840333（LSRO）、`0x10B2FE48` = 892412（HDIR）、`0x10B2FE4C` = 896732（HBOR）、`0x10B2FE50` = 916793（HPOS）、`0x10B2FE54` = 554997（LHEA）、`0x10B2FE58` = 959885（HSTU）、`0x10B2FE5C` = 840329（HSRO）、`0x10B2FD80` = 0、`0x10B22B24` = −1、`0x10B2FE10` = 0。第 10 条距离阈值 `0x10B2FDD8` = `0x3FF0000000000000` = 1.0；第 21 条 `0x5D677E8` = 930590（HNGT）。第 26–35 条各输出一行 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，数字即本轮「环境」节所列。

### 本轮（2.3，`spamap.branch.atta_break`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`。中间依次为：Core3D 侧 `MPBXBR` 的反编译、行号与指令、常数，`SPKBRK` 跳板、导入与调用方，MBXCOM、PARRIV、PLEAVE、POFLG 与 MBXPAR 的相应行（第 3–18 条）；Core 侧 `SPKBRK` 实现、导出表、`IQGSPB` / `DGETL` / `DCLERR` 链、模式全局的初值 / 所在段 / 引用、写者 `IGSPBK` 与 `ATTOPE`（第 19–40 条）；Core3D 侧模式的读写者：导入、跳板、`QATTAB`（只读，仅供对照命令名）、`ATTABK`、`GATWPO` 与 spooler 调用点（第 41–56 条）；新引用地址的交叉引用核对（第 57–75 条）。Core.dll 例程的 `pseudo.ps1` / `sql.ps1` / `check_xrefs.ps1` 不带 `--target-idb`（默认 Core_IDB）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 79 AND n <= 113 ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x102FC430 AND address <= 0x102FC48C ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FE34 AS a UNION ALL SELECT 0x10B2FE38 UNION ALL SELECT 0x10B2FE3C)"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108E98FA
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x108E98FA AND address < 0x108E9900 ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS address, module, name, ordinal FROM imports WHERE name LIKE '%SPKBRK%'"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x108E98FA ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FD2BC 1 70
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BD1C4 1 45
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103BCEF8 1 45
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, line FROM pseudocode WHERE func_ea = 0x1038158C AND (line LIKE '%MTRENT%' OR line LIKE '%DGETL%') ORDER BY n"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FE99B 50 90
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FE99B AND n >= 56 AND n <= 76 ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FFA4 AS a UNION ALL SELECT 0x10B2FFAC UNION ALL SELECT 0x10B2FFB0)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x103BD1C4, 0x103BCEF8, 0x1038158C, 0x108E98FA, 0x108E997E, 0x108E9B4C, 0x102FE99B) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53A0DB8
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x53A0DB8 AND address < 0x53A0E73 ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x53A0DB8, 0x55BD7E4, 0x5AB0390, 0x5AAF9B0, 0x5AC8B60, 0x5ABC1D0, 0x53AAAFC) OR name LIKE '%GSPB%' OR name = 'SPKBRK' ORDER BY start_ea"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT * FROM entries WHERE name LIKE '%SPKBRK%' OR name LIKE '%GSPB%'"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55BD7E4
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AB0390
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AC8B60
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AAF9B0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5ABC1D0
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea = 0x5AEDE80"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x5AEDE80 AND address < 0x5AEDE92 ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x5D612F8 AS a UNION ALL SELECT 0x5D612FC UNION ALL SELECT 0x6BCA6A0)"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS start_ea, printf('0x%X', end_ea) AS end_ea FROM segments WHERE start_ea <= 0x6BCA6A0 AND end_ea > 0x6BCA6A0"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x6BCA6A0 ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55F5C5C
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x55F5C5C AND address < 0x55F5CC1 ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x55F5C5C ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x55BD7E4 ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea = 0x55F4290"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55F4290 1 60
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x55F4290 AND ea >= 0x55F4800 AND ea <= 0x55F4980 ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x5DB4608 AS a)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS address, module, name, ordinal FROM imports WHERE name LIKE '%GSPB%' OR name LIKE '%SPBK%'"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE name LIKE '%GSPB%' OR name LIKE '%SPBK%'"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', x.from_ea) AS from_ea, t.name AS target, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM funcs t JOIN xrefs x ON x.to_ea = t.start_ea LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE t.name LIKE '%GSPB%' OR t.name LIKE '%SPBK%' ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x101F0DEE, 0x102C17DB, 0x10049072, 0x106F3030, 0x10025565, 0x10025985, 0x10025FA7) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102C17DB
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F0DEE
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B1FE40 AS a UNION ALL SELECT 0x10B1FE44 UNION ALL SELECT 0x10B1FE48 UNION ALL SELECT 0x10AF4EC8)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B1FE4C AS a UNION ALL SELECT 0x10B1FE50 UNION ALL SELECT 0x10B1FE54 UNION ALL SELECT 0x10B1FE58 UNION ALL SELECT 0x10B1FE5C UNION ALL SELECT 0x10B1FE60 UNION ALL SELECT 0x10B1FE64)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x101F0DEE ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x10049072 AND (line LIKE '%MTRENT%' OR line LIKE '%IGSPBK%' OR line LIKE '%IQGSPB%') ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x10049072 AND n >= 28 AND n <= 36 ORDER BY n"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10049072 100 125
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x106F3030
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', x.from_ea) AS from_ea, x.type_name, f.name, printf('0x%X', f.start_ea) AS func FROM xrefs x LEFT JOIN funcs f ON x.from_ea >= f.start_ea AND x.from_ea < f.end_ea WHERE x.to_ea = 0x106F3030 ORDER BY x.from_ea"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE (address >= 0x106F5A43 AND address <= 0x106F5A4F) OR (address >= 0x106F5BA3 AND address <= 0x106F5BAF) OR (address >= 0x106F5CF3 AND address <= 0x106F5CFF) OR (address >= 0x106F5ED4 AND address <= 0x106F5EE0) OR (address >= 0x106F60CB AND address <= 0x106F60D7) OR (address >= 0x106F6263 AND address <= 0x106F626F) OR (address >= 0x106F6389 AND address <= 0x106F6395) OR (address >= 0x106F64C3 AND address <= 0x106F64CF) OR (address >= 0x106F663F AND address <= 0x106F664B) OR (address >= 0x106FFF23 AND address <= 0x106FFF2F) OR (address >= 0x1070004D AND address <= 0x10700059) OR (address >= 0x10700101 AND address <= 0x1070010D) OR (address >= 0x1070013F AND address <= 0x1070014B) OR (address >= 0x10700172 AND address <= 0x1070017E) OR (address >= 0x10702781 AND address <= 0x1070278D) OR (address >= 0x10702D52 AND address <= 0x10702D5E) ORDER BY address"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x106F5950
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BD1C4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BCEF8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038158C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E997E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9B4C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F0DEE --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102C17DB --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10049072 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106F3030 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A0DB8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55BD7E4
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55F5C5C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x6BCA6A0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB0390
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AC8B60
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAF9B0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5ABC1D0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AEDE80
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55F4290
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

常数读取：第 6 条 `0x10B2FE34` = 642215（TYPE）、`0x10B2FE38` = 0、`0x10B2FE3C` = −1；第 17 条 `0x10B2FFA4` = 1、`0x10B2FFAC` = 942746（NEXT）、`0x10B2FFB0` = 642215（TYPE）；第 30 条 `0x5D612F8` = 4（MTRENT 的参数）、`0x5D612FC` = 167983192（SPKBRK）、`0x6BCA6A0` = −1（模式初值）；第 31 条 `0x6BCA6A0` 所在段 `.data`（`0x6151AF8`–`0x72A4000`）；第 40 条 `0x5DB4608` = 0；第 47 条 `0x10B1FE40` = 1、`0x10B1FE44` = 2、`0x10B1FE48` = 0、`0x10AF4EC8` = 2；第 48 条 `0x10B1FE4C` = 11547609（FIRST）、`0x10B1FE50` = 642215（TYPE）、`0x10B1FE54` = 566245（ATTA）、`0x10B1FE58` = 535968（REF）、`0x10B1FE5C` = 942746（NEXT）、`0x10B1FE60` = 4、`0x10B1FE64` = 177。第 22 条给出 Core_IDB 导出 `SPKBRK`（序号 0x4B10）@ `0x53A0DB8`、`IQGSPB`（0x4907）@ `0x55BD7E4`、`IGSPBK`（0x48D9）@ `0x55F5C5C`；第 9、41 条给出 Core3D 自 core 导入的 `SPKBRK`（导入槽 `0x10AE77FC`）、`IQGSPB`（`0x10AE7854`）、`IGSPBK`（`0x10AE7988`）。第 57–75 条各输出一行 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，数字即本轮「环境」节所列。

2.3 补充轮（第 1、2 条为首条调用前的 `env`，第 6、7 条为末条调用后的 `env`）：

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106F5950 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106FFF00 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10702750 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（2.4，`spamap.branch.hngt_variants`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间读 `MPBXBR` 按 owner noun 分支的两处行（成员段、头管段）。本节未引用新地址（`MPBXBR` @ `0x102FC293`、`HTCOMP` @ `0x53A8D58` 均已在 2.1 / 2.2 轮 `check_xrefs.ps1` 核过），不新增交叉引用条目；`0x10B2FE40`（LSTU）、`0x10B2FE44`（LSRO）、`0x10B2FE58`（HSTU）、`0x10B2FE5C`（HSRO）四个常数值已在 2.2 轮命令第 9 条的字段字读取表中给出。noun hash 的 db1_dehash 解码与 schema 对照见 `tools/probe_noun_defaults.py` 的 `db1_dehash`（base-27，与 `e3d_attlib::db1_dehash` 同一方案）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 152 AND n <= 177 ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 254 AND n <= 266 ORDER BY n"
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（2.5，`spamap.branch.tube_condition`）命令

在仓库根执行。第 1 条为本轮首条调用前的 `env`（Core3D_IDB），末 1 条为末条调用后的 `env`；中间读 `MPBXBR` 成员段与头管段的写 / 删合取两处行区间。本节未引用新地址（`MPBXBR` @ `0x102FC293`、`sub_1025B49F` @ `0x1025B49F`、`sub_102FD9D7` @ `0x102FD9D7`、`sub_102FD2BC` @ `0x102FD2BC` 均已在 2.1 / 2.6 / 2.7 / 2.10 轮 `check_xrefs.ps1` 核过），不新增交叉引用条目；距离阈值 `qword_10B2FDD8` = 1.0 已在 2.2 轮命令第 10 条的常数读取里给出。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 105 AND n <= 202 ORDER BY n"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT n, printf('0x%X', ea) AS ea, line FROM pseudocode WHERE func_ea = 0x102FC293 AND n >= 227 AND n <= 292 ORDER BY n"
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
```

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`；第 3–25 条为本文「结论」节引用全部子例程地址的 `check_xrefs.ps1` 复核（Core3D_IDB 与 Core_IDB 各一批）；末 2 条为末条调用后的 `env`。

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
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10049072 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F0DEE --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102C17DB --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD8C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038158C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BCEF8 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103BD1C4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106F3030 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106F5950 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x106FFF00 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10702750 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E997E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9B4C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A0DB8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53A8D58
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x53AAAFC
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55BD7E4
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55F4290
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55F5C5C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAF8F0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAF9B0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AAFF40
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB0390
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB1A10
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB6CB0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AB9D50
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5ABC1D0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AC8B60
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AEB6B0
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5AEDE80
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x6BCA6A0
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`evidence-scrutiny-fixes-round1`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 4、5 条为末条调用后的 `env`；第 3 条为 `sub_108C7000` 的交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C7000 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`evidence-user-testing-fixes-round1`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 4、5 条为末条调用后的 `env`；第 3 条为 2.3 轮 `funcs` 范围查询带出的 3 个脚本地址（`0x10025565`、`0x10025985`、`0x10025FA7`）补的交叉引用核对（本文「环境」节「本轮（`evidence-user-testing-fixes-round1`，补 3 个脚本地址的 xref 行）」）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10025565 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10025985 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10025FA7 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 一次性机械核对（VAL-EVID-002，地址 ⊆ xref 记录，`evidence-scrutiny-fixes-round1`，仅比结论节）

本轮对四份文档各自核对：「结论」节出现的每个子例程地址（`sub_XXXXXXXX` 名或「名字 @ \`0x...\`」，不含裸的「指令 @ 0xADDR」「调用 @ 0xADDR」这类指令地址标注）是否都在本文档自己的「环境」节有对应记录。核对方法：用 `Select-String -Pattern '^## '` 先切出每份文档「环境」「结论」两节的起止行号，再分别用 `[regex]::Matches` 以模式 `` sub_([0-9A-Fa-f]{6,8})\b `` 与 `` `?([A-Za-z_][A-Za-z0-9_:./]{2,})`?\s*@\s*`?(0x[0-9A-Fa-f]+) ``（后一条跳过「指令」「调用」「调用点」「跳板」开头的记法）抓地址集合，对「结论」集合减「环境」集合求差集。

本轮对四份文档运行的结果（差集均为空，即本文档「结论」节引用的子例程地址都能在本文档「环境」节找到记录）：`walk.md` 结论地址 38 / 环境地址 48 / 缺记录 0；`member.md` 结论地址 26 / 环境地址 44 / 缺记录 0；`tube.md` 结论地址 30 / 环境地址 52 / 缺记录 0；`recompute.md` 结论地址 17 / 环境地址 29 / 缺记录 0。

**用户测试第 1 轮发现**（VAL-EVID-002 synthesis）：上面这次核对只比了「结论」节的地址，漏了只出现在「复现命令」节（如本文 2.3 轮 `funcs` 范围查询带出的 `0x10025565`、`0x10025985`、`0x10025FA7` 三个脚本地址，见本文「环境」节「本轮（`evidence-user-testing-fixes-round1`，补 3 个脚本地址的 xref 行）」）、正文叙述但未落入「结论」节判定、或只以 `end_ea` 范围边界出现（如 recompute.md 的 `sub_102FD8C2`、`sub_102FEE44`）的地址。下面改为对**全文**（环境节之外的全部内容：结论、反例、复现命令等）核对，见下「一次性机械核对（VAL-EVID-002，全文版）」。

### 一次性机械核对（VAL-EVID-002，全文版，`evidence-user-testing-fixes-round1` 起；`evidence-user-testing-fixes-round2` 改用入库脚本）

核对范围从「结论」节扩到**全文**：对每份文档，取该文档「环境」节之外全部内容（标题、正文、结论、反例、复现命令等）出现的每个 `sub_XXXXXXXX` 名与「名字 @ \`0x...\`」记法（同上，跳过「指令」「调用」「调用点」「跳板」开头的裸地址标注）抓地址集合，与该文档「环境」节内出现的全部 `0x` 十六进制 token（含表格单元格「`` | `0x...` | `名字` | ... ``」与条目列表「`` - `0x...`（名字）N ``」这类不带 `@` 的记法）求差集。两侧都按**地址值**归一：`sub_` 前缀的符号名与 `0x` 前缀的地址只要数值相同，即视为同一个地址。核对脚本已入库，不属于 IDA 取证，故单列于下（`evidence-user-testing-fixes-round2`）：

```powershell
powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1
```

不带参数时依次核对本文与另外三份 Phase_4_Evidence_Doc，也可传文档路径。每份输出一行 `body=` / `environment=` / `missing=` 计数；差集非空时逐条列出 `MISSING 0x...` 并退出 1，差集为空退出 0。

本轮对四份文档运行的结果（差集均为空）：`walk.md` 全文地址 39 / 环境地址 57 / 缺记录 0；`member.md` 全文地址 27 / 环境地址 44 / 缺记录 0；`tube.md` 全文地址 32 / 环境地址 52 / 缺记录 0；`recompute.md` 全文地址 17 / 环境地址 29 / 缺记录 0。计数与上一轮（38 / 26 / 30 / 17）的差别来自本轮 `atta_break` 节改写时新增的常数地址与环境节既有的 `sub_` 写法被一并归一，差集仍为空。

`evidence-user-testing-fixes-round3` 再跑一次：`walk.md` 全文地址 38 / 环境地址 57 / 缺记录 0；`member.md` 27 / 44 / 0；`tube.md` 32 / 52 / 0；`recompute.md` 17 / 29 / 0，退出 0。`walk.md` 由 39 降为 38，是「结论」`spamap.branch.atta_break` 节删去那条仅供对照命令名的查询例程引用后，全文不再出现该地址；环境节与复现命令节的历史查询记录按合同「检查对象」一行不计入，未改动。

### 6.7 / 7.12 Corpus 核对命令（`--rules confirmed` waiting 归零）

```powershell
cargo run --release --offline --bin e3d-descriptor -- spamap-check --input D:\e3dio-fixtures\phase3\ams8000_0001 --input D:\e3dio-fixtures\phase3\ams7999_0001 --input D:\e3dio-fixtures\phase3\ams251142_0001 --input D:\e3dio-fixtures\phase3\TES023 --schema schema\e3d31 --rules confirmed --catalogue D:\e3dio-parity\project\ams000\ams5052_0001 --catalogue D:\e3dio-parity\project\ams000\ams5053_0001 --catalogue D:\e3dio-parity\project\ams000\ams5054_0001 --catalogue D:\e3dio-parity\project\ams000\ams7351_0001
cargo run --release --offline --bin e3d-descriptor -- spamap-check --input D:\e3dio-fixtures\phase3\ams8000_0001 --session D:\e3dio-fixtures\phase3\ams8000_0001=640 --schema schema\e3d31 --rules confirmed --catalogue D:\e3dio-parity\project\ams000\ams5052_0001 --catalogue D:\e3dio-parity\project\ams000\ams5053_0001 --catalogue D:\e3dio-parity\project\ams000\ams5054_0001 --catalogue D:\e3dio-parity\project\ams000\ams7351_0001
cargo test --release --offline --test spamap_branch_geometry_real --test spamap_branch_codec_real --test spamap_coverage_real
```

实测输出摘要（同一提交连跑两次 stdout 逐字节相同）：
- 四库最新会话：顶层 `entries_k` 18 257 / 18 257（waiting 0）、`coverage` 42 092 / 42 092（waiting 0，剔除不可达 Branch_Owner 528）；`branch.entries_k` 8 608 / 8 608（waiting 0，反例 0）、`tube` 7 076 / 7 076、`head` 1 532 / 1 532、`member_built_in` 27 / 27、`member_given` 7 049 / 7 049、`catalogue_unreachable` 7 580（`ams8000_0001` 334、`ams7999_0001` 7 246）。
- SPAMAP_Baseline（会话 640）：顶层 `entries_k` 3 298 / 3 298（waiting 0）、`coverage` 6 635 / 6 635（waiting 0）；`branch.entries_k` 2 868 / 2 868（waiting 0，反例 0）、`tube` 2 309 / 2 309、`head` 559 / 559、`member_built_in` 3 / 3、`member_given` 2 306 / 2 306、`catalogue_unreachable` 334。

## 反例

6.7 在冻结基线（575 文件，挂 `ams5052` / `ams5053` / `ams5054` / `ams7351`）上对四库最新会话与 SPAMAP_Baseline（会话 640）全量核对：`spamap.branch.walk`、`spamap.branch.atta_break`、`spamap.branch.hngt_variants`、`spamap.branch.tube_condition` 四节反例均为 **0**（最新会话 `entries_k` 8 608 / 8 608、`tube` 7 076 / 7 076、`head` 1 532 / 1 532；会话 640 `entries_k` 2 868 / 2 868、`tube` 2 309 / 2 309、`head` 559 / 559）。LUG / SUPC / TRUNNI 在四库中的 Branch_Owner 实例数为 0，按需求 1 第 7 条以 E3D_IDB 坐实。

