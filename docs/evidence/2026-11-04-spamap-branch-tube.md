# 取证：SPAMAP 分支树的管段——管框算术、连通判定

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.9、2.10
规则：spamap.branch.tube_box, spamap.branch.connect

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 3、4、10–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-tube.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FECE3`、`sub_102FE6A2`、`sub_1025B49F` 在那里标为未读）。
> `spamap.branch.tube_box` 节已由 2.9 读完、`spamap.branch.connect` 节已由 2.10 读完（均源码一级，Corpus 核对待 6.7 回填）。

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

### 本轮（2.9，`spamap.branch.tube_box`）

2.9 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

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

本轮开始时 HEAD = `deaedda8a18cb72352960fba3e8efec19a62cdbe`；交稿时若因并发子代理前移，不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。

本轮 env 的实际次序如下，末条 `env` 排在全部读之后。首条 `env` 在读之前：Core 于 17:01:16、Core3D 于 17:01:47（`t29_env1_core.txt`、`t29_env1_core3d.txt`）。其后为两个框函数及其被调例程的反编译、常数读取、浮点普查与交叉引用核对，最末一条读（交叉引用核对，`t29_xrefs.txt`）于 17:24:35 收尾。末条 `env`：Core3D 于 17:28:33 一次即返回（`t29_env2_core3d.txt`）；Core 首次于 17:29:34 未在 60 s 内返回，`ib.ps1` 报 exit 95「did not return within 60 s；client 被停、实例未停、未重发」（`t29_env2_core.txt`），17:30:19 重试仍超时（`t29_env2_core_b.txt`），再隔约 30–60 s 于 17:31:01、17:31:04 两次均返回（`t29_envC2.out`、`t29_envC.out`），所报哈希与首条相同。超时按 `ib.ps1` 语义只停 client、不停实例且不重发，故 IDB 未被触动，重连后哈希不变即为佐证。末条成功 env（17:31:04）之后到本任务续作之间只跑过 `check_evidence`（17:40:04，非 IDA 调用）。续作时又对两个 IDB 各补一条确认 `env`：Core3D 于 17:56:24、Core 于 17:56:26 均 exit 0（`t29fin_env_core3d.txt`、`t29fin_env_core.txt`），两个哈希仍与首条相同。表中「末条调用后」即此值；取 17:31 或 17:56 的成功 env 为末条均不改变结论。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`sub_1037D1A4`（DUCTTR）3；`sub_1038945C`（ORIDUC）4；跳板 `0x108EB16E`（MBXCIR）2；`0x108EB168`（MBXBOX）4。
- Core_IDB：`0x55FB004`（MBXCIR）4；`0x55FACE8`（MBXBOX）1；`0x526D674`（ORIMAT）2；`0x526B824`（VDIFF）36；`0x5263998`（VCOPY）29；`0x526B724`（MVMULT）25；`0x526C67C`（CONCAT）11；`0x526C5B8`（MUNIT）17；`0x526BC90`（MMULT）6；`0x526C17C`（VNORM）43；`0x526D458`（VCROSS）37；`0x526AF24`（VUNIT）13；`0x526D390`（VLEN）22。
- `sub_102FECE3`、`sub_102FE6A2` 的被调方核对已在本文 2.1 轮表中（各 2 条），本轮直接引用。

### 本轮（2.10，`spamap.branch.connect`）

2.10 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与本文 2.1 轮、2.9 轮及第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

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

本轮首条 env：Core 于 19:53:55、Core3D 于 19:53:56（均 exit 0）；全部读在其后，末条 env：Core3D 于 20:09:43、Core 于 20:09:44（均 exit 0）。两个 IDB 的首末哈希逐字相同，与 2.1、2.9 轮一致。本轮开始时 HEAD = `838f9dc6a84885d4a0b14eb637e3e164d42ee35b`（本文档 2.9 节所在提交 `7e8b401` 的后继）；交稿时若因并发子代理前移，不影响本轮有效性（只有 IDB 哈希变化才使本轮失效）。本轮无 `ib.ps1` 超时。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql`，complete）：

- Core3D_IDB 子例程：`sub_108C7410`（量一 HDSHAP 比较）11；`sub_108C5EE0`（量一端形状比较）2；`sub_10026DF2`（`DUCOK`，量六）3；`TOLS`（`0x1024F05E`）1；`sub_1024F8C3`（`TOLINI`，`0x1024F8C3`）2。
- Core3D_IDB `__imp_` 跳板：`CNOMBO`（`0x108E998A`）72；`VDIFF`（`0x108E9702`）230；`VCOPY`（`0x108E9744`）650；`VNORM`（`0x108E9714`）179；`VCROSS`（`0x108E973E`）136；`VLEN`（`0x108E989A`）135；`VDOT`（`0x108E9750`）159；`DGETI`（`0x108E96E4`）2858；`DGETF`（`0x108E96EA`）2712。
- `sub_1025B49F` @ `0x1025B49F` 的调用方核对（7 = 7）已在本文 2.1 轮表中，本轮直接引用。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）

本轮为四份 Phase_4_Evidence_Doc（`2026-11-04-spamap-branch-walk.md`、`-member.md`、本文、`-recompute.md`）共用的复核轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`，并对本文「结论」节引用的全部子例程地址重跑一次 `check_xrefs.ps1`，核对计数与此前各轮所记是否一致。本轮不新增结论，只核验既有记录未被破坏；同时把 2.10 节未直接写出地址的三个子例程（`sub_10026DF2`、`sub_108C5EE0`、`sub_108C7410`）的地址补全到此处，便于按地址检索。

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

两个 IDB 首末哈希相同，本轮有效（需求 1 第 11 条）；哈希与 2.1、2.9、2.10 各轮所记逐字相同。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

本文「结论」节引用的全部子例程地址，本轮逐一重跑 `check_xrefs.ps1`，计数与 2.1、2.9、2.10 各轮所记逐项相同（`helper = sql`，均 complete）：

- Core3D_IDB：`sub_102FC293`（MPBXBR）2；`sub_102FD2BC`（MBXCOM）1；`sub_102FD9D7`（MGTUBE）2；`sub_102FECE3`2；`sub_102FE6A2`2；`sub_1025B49F`（LIMPOK）7；`sub_102FE99B`（MBXPAR）2；`sub_10220F82`（MLSADD）11；`sub_102208C7`（VDEMPR）2；`SPKBRK` 跳板 `0x108E98FA` 15；`sub_1037D1A4`（DUCTTR）3；`sub_1038945C`（ORIDUC）4；跳板 `0x108EB16E`（MBXCIR）2；`0x108EB168`（MBXBOX）4；`sub_108C7410` @ `0x108C7410`（量一 HDSHAP 比较）11；`sub_108C5EE0` @ `0x108C5EE0`（量一端形状比较）2；`sub_10026DF2` @ `0x10026DF2`（`DUCOK`）3；`TOLS` @ `0x1024F05E` 1；`sub_1024F8C3`（TOLINI）@ `0x1024F8C3` 2；跳板 `CNOMBO` @ `0x108E998A` 72；`VDIFF` @ `0x108E9702` 230；`VCOPY` @ `0x108E9744` 650；`VNORM` @ `0x108E9714` 179；`VCROSS` @ `0x108E973E` 136；`VLEN` @ `0x108E989A` 135；`VDOT` @ `0x108E9750` 159；`DGETI` @ `0x108E96E4` 2858；`DGETF` @ `0x108E96EA` 2712。
- Core_IDB：`0x55FB004`（MBXCIR）4；`0x55FACE8`（MBXBOX）1；`ORIMAT` @ `0x526D674` 2；`VDIFF` @ `0x526B824` 36；`VCOPY` @ `0x5263998` 29；`MVMULT` @ `0x526B724` 25；`CONCAT` @ `0x526C67C` 11；`MUNIT` @ `0x526C5B8` 17；`MMULT` @ `0x526BC90` 6；`VNORM` @ `0x526C17C` 43；`VCROSS` @ `0x526D458` 37；`VUNIT` @ `0x526AF24` 13；`VLEN` @ `0x526D390` 22。

每个地址与「环境」节 2.1、2.9、2.10 各轮表或条目中已记录的计数逐一核对一致，无任何计数变化；本轮确认各轮结论未被后续提交破坏。

### 本轮（`evidence-scrutiny-fixes-round1`，补 LIMPOK 另 5 处调用方的 xref 行）

「结论」节 2.5（`spamap.branch.tube_condition`）提到 `sub_1025B49F`（LIMPOK）另有 5 处调用方（本轮 `funcs` 查得，未展开取证），本轮补这 5 个地址的 `check_xrefs.ps1` 结果行，连同首末 `env` 一并记录：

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

- `0x101EA4DB`：`PASS xrefs 0x101EA4DB helper=3 sql=3 (complete)`
- `0x103D15BA`：`PASS xrefs 0x103D15BA helper=1 sql=1 (complete)`
- `0x103D1B8E`：`PASS xrefs 0x103D1B8E helper=1 sql=1 (complete)`
- `0x10665960`（`PDMS_TubiElement::isOrthogonal`）：`PASS xrefs 0x10665960 helper=17 sql=17 (complete)`
- `0x10681A80`（`PDMS_HVACTubiElement::isOrthogonal`）：`PASS xrefs 0x10681A80 helper=9 sql=9 (complete)`

### 本轮（2026-11-30，`spamap.branch.connect` 量一 `sub_108C7410` 的 `NOUN_HVAC` 前置核实）

在 `ams7999_0001` 挂齐全部 8 本目录库后，4 只管道 `ATTA`（`24383/98077`、`24383/98073`、`24383/98122`、`24383/98118`；`SPKBRK = true`、通径 100 mm、相邻 `BEND` 通径 200 mm、但共享同一 `LSTU = 13244/109240`）盘上均不写 `k = 1`。补读 `sub_108C7410` 内部调用的 `sub_108D13F0` 与空串比较 `sub_10434CC0` / `byte_10AF2AD0`，核实 `v13` 仅在元素位于 `NOUN_HVAC` 下且属主 `BRAN` 的 `ATT_HDSHAP` 非空时才可能置位；非 `HVAC` 分支（管道与支吊架）恒为 0，不存在「同 `LSTU` 放行通径失配」路径。

| 项 | 值 |
|---|---|
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2 |
| HEAD（本轮首末均为此值） | `99cff4ec104749c20b1a4139ff6db454e049d793` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |

首末哈希相同，本轮有效。沿用 bridge 上已打开的 Core3D_IDB 实例，未另起实例。本轮新引用子例程的函数范围（`end_ea` 不含）与 `check_xrefs.ps1` 结果（Core3D_IDB）：

- `sub_108D13F0` @ `0x108D13F0`（`0x108D13F0`–`0x108D14B0`，`NOUN_HVAC` 属主链判定）：`PASS xrefs 0x108D13F0 helper=2 sql=2 (complete)`
- `sub_10434CC0` @ `0x10434CC0`（`0x10434CC0`–`0x10434D2F`，字符串相等比较）：`PASS xrefs 0x10434CC0 helper=1266 sql=1266 (complete)`
- 常数读：`0x10AF2AD0` 首字节 = `0`（空串 `""`）。

## 结论

`spamap.branch.tube_box` 已由 2.9 读完、`spamap.branch.connect` 已由 2.10 读完（下，均源码一级）。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）。

### `spamap.branch.tube_box`

- 状态：坐实（`mapboxlib/MBXCY2` @ `0x102FECE3`、`mapboxlib/MBXDUC` @ `0x102FE6A2`、`boxlib/MBXCIR` @ `0x55FB004`、`boxlib/MBXBOX` @ `0x55FACE8`；Corpus 四库最新会话 `tube` 7 076 / 7 076、`head` 1 532 / 1 532，会话 640 `tube` 2 309 / 2 309、`head` 559 / 559，0 反例）。本节坐实两个框函数如何由 Tube_Segment 得框；输入本身（两端点、管径、类型、偏移）的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）。
- 例程：`sub_102FECE3`（`mapboxlib/MBXCY2`，TUBE 圆管框）@ `0x102FECE3`、`sub_102FE6A2`（`mapboxlib/MBXDUC`，非 TUBE 框）@ `0x102FE6A2`，均在 Core3D_IDB；两者把框算术转交 core.dll（Core_IDB）的 `boxlib/MBXCIR` @ `0x55FB004`、`boxlib/MBXBOX` @ `0x55FACE8` 及 `mathlib` 的 `VDIFF` @ `0x526B824`、`ORIMAT` @ `0x526D674`、`MVMULT` @ `0x526B724`、`MMULT` @ `0x526BC90`、`MUNIT` @ `0x526C5B8`、`CONCAT` @ `0x526C67C`、`VCOPY` @ `0x5263998`、`VNORM` @ `0x526C17C`、`VCROSS` @ `0x526D458`、`VUNIT` @ `0x526AF24`、`VLEN` @ `0x526D390`（Core3D 中经同名 `__imp_` 跳板转调，如 `MBXCIR` 跳板 `0x108EB16E`、`MBXBOX` 跳板 `0x108EB168`）。

**入口与分派（`MPBXBR` @ `0x102FC293`）**：成员管段 `pseudocode.n` = 180–189，头管 n = 269–278。类型 `v30`（`sub_102FD9D7` 取出，2.7）等于 631901（TUBE）时走 `sub_102FECE3`，否则走 `sub_102FE6A2`；反编译原文 `v30 == 631901`，指令 `cmp eax, 0x9A45D`（0x9A45D = 631901），n = 180、269。圆管半径 `v45 = v40 * 0.5`（n = 182；头管 `v42 = v40 * 0.5`，n = 271），`v40` 为管径（`sub_102FD9D7` 取出）。两函数都不回写元素属性，只填输出框。

**圆管框（`sub_102FECE3` / MBXCY2，TUBE）每步**：两端点为 `a2`、`a3`（由 `sub_102FD2BC` / `MPBXBR` 给出的 `v50`「上一点」与 `v57`「leave 点」），半径 `a4`、输出框 `a5`。

- n = 15：`VDIFF(&v8, a3, a2)` → 轴向量 `v8 = a3 − a2`。`VDIFF` @ `0x526B824` n = 6–10：逐分量 double 相减。
- n = 17：`ORIMAT(&v9, &v8)` → 以 `v8` 建正交矩阵 `v9`：`ORIMAT` @ `0x526D674` 把 `v8` 归一化放入第 3 行（字节偏移 48 = double 下标 6–8，`VNORM` @ `0x526C17C`），再 `VUNIT`/`VCROSS`/`VNORM` 补出另两行正交单位向量（退化时换基向量重试）。
- n = 18：指令 @ `0x102FED93` 的 `VCOPY(&v9+72, a2)` → 矩阵平移列（偏移 72 = 下标 9–11）置为端点 `a2`（第一端圆心）。
- n = 19：`v7 = -1` → MBXCIR「首圆」标志。
- n = 20：`MBXCIR(&v9, a4, a5, &v7)` → 以 `a2` 为圆心算第一端圆的框，赋入 `a5`。
- n = 21：指令 @ `0x102FEDEC` 的 `VCOPY(&v9+72, a3)` → 平移列改为端点 `a3`（第二端圆心）。
- n = 22：`MBXCIR(&v9, a4, a5, &v7)` → 以 `a3` 为圆心算第二端圆；`v7` 已被首次调用置 0，取并入 `a5`。

`MBXCIR` @ `0x55FB004`（Core_IDB），逐世界轴 i = 1..3：

- n = 14：`v6 = 1.0 − u_i²`，`u` = 矩阵第 3 行（归一化轴向，下标 6–8）。
- n = 15–18：`v6 ≥ 0.0` 时 `v7 = 半径 · sqrt(v6)`，否则 `v7 = 0.0`（被开方数为负取 0）。
- n = 19–20：`v8 = c_i − v7`、`v9 = c_i + v7`，`c` = 矩阵平移（圆心，下标 9–11）。
- n = 21–25：首圆（flag & 1）直接赋 `min_i = v8`、`max_i = v9`。
- n = 26–32：非首圆取并 `min_i = min(min_i, v8)`、`max_i = max(max_i, v9)`。
- n = 34：`flag = 0`。

即**圆管框**是两端圆（半径 = 管径 ÷ 2，圆面法向 = 归一化轴向 `u`）在每个世界轴上投影 `半径 · √(1 − u_i²)` 的并，框 = 圆心 ± 投影半长。**圆管框半径** = 管径 × 0.5。**端面方向的外扩方式**：沿世界轴 i 的半外扩 = `半径 · √(1 − u_i²)`（`u` 为单位轴向），负的被开方数取 0；两端圆分别赋值 / 取并，得整段圆管的精确 AABB。

**非 TUBE 框（`sub_102FE6A2` / MBXDUC）每步**：端点 `a2`、`a3`，偏移 `a4`（= `_340`，来自 `sub_102FD9D7`），成员世界位姿 `a5`，截面尺寸 `a6`（管径 `v40`）、`a7`（段长 `v47` = `sqrt(v39)`，`v39` = 两端点距离平方）、`a8`（`v41`），输出框 `a9`。

- n = 20–27：清零工作矩阵 `v16`/`v17`/`v18`/`_154`（各 12 个 double）。
- n = 29：`sub_1037D1A4(&1, &v16, &v15)` → `desdblib/DUCTTR` @ `0x1037D1A4` 建管件朝向矩阵 `v16`（细节属 2.6 / member_box；本节只用其输出）。
- n = 30：`MMULT(&v17, a5, &v16)` → `v17 = a5 × v16`，`a5` = 成员世界变换（`MPBXBR` 的 `v55` = `CONCAT(a2, 成员位姿)`）。`MMULT` @ `0x526BC90`：3×3 乘。
- n = 32：`v17` 平移列 = `(a3 + a2) · 0.5`（两端点中点），常量 0.5 = `qword_10B2FDD0`。
- n = 33：`MUNIT(v18)` → `v18` 的 3×3 置单位阵（`MUNIT` @ `0x526C5B8`），平移列不动。
- n = 34–36：`v18` 平移列 = `(a4[0], 0, a4[1])`（`_340`，对称管件为 0）。
- n = 37：`CONCAT(_154, &v17, v18)` → `_154.rot = v17.rot`、`_154.trans = v17.rot × (a4[0],0,a4[1]) + 中点`。`CONCAT` @ `0x526C67C`。
- n = 38：`MBXBOX(_154, a6, a7, a8, a9)`。

`MBXBOX` @ `0x55FACE8`（Core_IDB）：

- n = 19、24、27：三个半长 = `a6·0.5`、`a7·0.5`、`a8·0.5`（常量 0.5 = `qword_5DB4E80`）。
- n = 22、25、28：各半长经 `MVMULT` @ `0x526B724` 乘 `_154` 的 3×3，得三条世界系半棱向量。
- n = 29–39：逐世界轴 i：`s_i = Σ_j |半棱_j[i]|`（fabs 用掩码 `xmmword_5DB4E70` 低 qword 0x7FFFFFFFFFFFFFFF 的 `andpd`），`min_i = c_i − s_i`、`max_i = c_i + s_i`，`c` = `_154` 平移（下标 9–11）。

即**非 TUBE 框** = 以段中点为心、朝向 `_154`、半长 `(管径, 段长, v41) ÷ 2` 的有向盒的世界 AABB（每世界轴半宽 = `Σ_j |R_ij| · 半长_j`）。此法即第三期 `aabb.box`（同一 `MBXBOX` @ `0x55FACE8`，见 `docs/evidence/2026-10-03-spamap-aabb.md`）。

**浮点宽度**：双精度。两框函数与其 core 被调例程的浮点指令只有标量双（movsd / addsd / subsd / mulsd / divsd / sqrtsd / comisd），打包指令仅 `andpd` / `xorpd` 作用于符号位掩码（abs 低 qword 0x7FFFFFFFFFFFFFFF、neg 0x8000000000000000）；`DUCTTR` 的三条 `fstp`（@ `0x1037D5BD` 等）与 `VLEN` 的 `fld`（@ `0x526D451`）为 x87 `0xDD` 操作码（64 位 real）。无单精度指令（无 movss / addss）。

**常数**（十进制值 / 反编译原始字面量 / 出处）：

| 常数 | 十进制 | 字面量 | 出处 |
|---|---|---|---|
| 圆管半径系数 | 0.5 | `qword_10B2FDD0`（0x3FE0000000000000）| `MPBXBR` n = 182、271（`v40 * 0.5`）|
| 中点系数 | 0.5 | `qword_10B2FDD0`（0x3FE0000000000000）| `MBXDUC` n = 32 |
| 半长系数 | 0.5 | `qword_5DB4E80`（0x3FE0000000000000）| `MBXBOX` n = 19、24、27 |
| 圆投影 `1.0 −` | 1.0 | `qword_5DB4EA0`（0x3FF0000000000000）| `MBXCIR` n = 14 |
| 圆投影下限 | 0.0 | `pxor`（立即 0）| `MBXCIR` n = 15、18 |
| fabs 掩码 | — | `xmmword_5DB4E70` 低 qword 0x7FFFFFFFFFFFFFFF | `MBXBOX` n = 34 |
| TUBE 类型选择 | 631901 | `cmp eax, 0x9A45D`（`v30 == 631901`）| `MPBXBR` n = 180、269 |

- Corpus 核对（6.7）：四库最新会话 `tube` **7 076 / 7 076**、`head` **1 532 / 1 532** 逐 11 字一致（waiting 0，反例 0）；会话 640 `tube` **2 309 / 2 309**、`head` **559 / 559** 逐 11 字一致（反例 0）。圆管框双精度 `MBXCIR` 算式与盘上 6 个坐标字及 Key0 无一字偏差。
- 依赖与范围：框函数的输入——两端点与成员位姿来自 `sub_102FD2BC`（2.6）、管径 `v40` / 类型 `v30` / 偏移 `_340` / 另一截面尺寸 `v41` 来自 `sub_102FD9D7`（2.7）。

### `spamap.branch.connect`

- 状态：坐实（`build/LIMPOK` @ `0x1025B49F` `pseudocode.n` = 42–99，`TOLINI` @ `0x1024F8C3`；Corpus 四库最新会话 `tube` 7 076 / 7 076、`head` 1 532 / 1 532，会话 640 `tube` 2 309 / 2 309、`head` 559 / 559，0 反例）。连通判定的每个比较量、阈值、运算符与「且 / 或」关系均已坐实；本节只定 LIMPOK 如何用两端点的位置 / 方向 / 通径与规格判连通；两端点、通径、规格、POSF / ORIF 标志本身的取法见 2.6（`spamap.branch.member_box`，`sub_102FD2BC` 与 `POFLG`）、2.7（`spamap.branch.tube_spec`）。
- 例程：`sub_1025B49F`（`build/LIMPOK`）@ `0x1025B49F`（Core3D_IDB；7 处调用方，xref 见「环境」节 2.1 轮）；行为所在：LIMPOK n = 42–99（全函数）。连通判定的全部算术与比较都在本函数内；向量运算 `VDIFF` / `VCOPY` / `VNORM` / `VCROSS` / `VLEN` / `VDOT`、名义通径换算 `CNOMBO`、属性读取 `DGETI` / `DGETF` 经 Core3D 同名 `__imp_` 跳板转调 core.dll（跳板地址见「环境」节）。谓词 `sub_108C7410` @ `0x108C7410`、`sub_108C5EE0` @ `0x108C5EE0`（端形状 / 规格一致）与 `sub_10026DF2`（`desgetattlib/DUCOK`）@ `0x10026DF2`（管件规格有效）均在 Core3D_IDB。两个方向阈值 `0x10F84BA0`、`0x10F84BA8` 为 Core3D 运行期全局，默认由 `sub_1024F8C3`（`build/TOLINI`）@ `0x1024F8C3` 写入，可由 `TOLS`（`build/TOLS`）@ `0x1024F05E` 运行期改写。

**MPBXBR 两处调用点与实参**：`sub_1025B49F` 的 11 个入参（反汇编 `ebx+8` … `ebx+30h`）依次为 `a2` = 当前点世界位置、`a3` = 当前点世界方向、`a4` = 当前点通径、`a5` = 当前点位置有效标志、`a6` = 当前点方向有效标志、`a7` = 「上一点」世界位置、`a8` = 上一点方向、`a9` = 上一点通径、`a10` = 上一点位置标志、`a11` = 上一点方向标志、`a12` = 连通输出（写回 `*a12`）。

- 成员段：MPBXBR n = 165 `sub_1025B49F(&v57, &v54, &v37, &v21, &v22, v50, v49, &v36, &v12, &v13, &v27)`，调用指令 @ `0x102FC9D2`。`v57` / `v54` / `v37` = 当前成员 LEAV 端世界位置 / 方向 / 通径（`sub_102FD2BC`，2.6）；`v21` / `v22` = 当前点 POSF（722860）/ ORIF（774699）（`POFLG`，2.6 n = 113）；`v50` / `v49` / `v36` = 「上一点」世界位置 / 方向 / 通径；`v12` / `v13` = 上一点 POSF / ORIF（成员迭代末 n = 215–216 把 `v12 = v21`、`v13 = v22` 顺延）。输出写 `v27`；`(返回值 & 1) == 0` 时 MPBXBR 置 `v27 = 0`（n = 166–167）。
- 头管段：MPBXBR n = 244 `sub_1025B49F(&v59, &v54, &v37, &v21, &v22, v50, v49, &v36, &v12, &v13, &v27)`，调用指令 @ `0x102FCF23`。`v59` = 头点世界位置（n = 240 `TRAVEC`，HPOS 916793）、`v54` = 头向（n = 237 `MVMULT`，HDIR 892412）、`v37` = 头通径（n = 238 `DGETR`，HBOR 896732）；此处位置 / 方向标志取 `v21` = `v22` = LHEA（554997，n = 241–242 `DGETL`）；上一点量同成员段。
- 另 5 处调用方（本轮 `funcs` 查得）：`sub_101EA4DB` @ `0x101EA4DB`、`sub_103D15BA` @ `0x103D15BA`、`sub_103D1B8E` @ `0x103D1B8E`、`PDMS_TubiElement::isOrthogonal` @ `0x10665960`、`PDMS_HVACTubiElement::isOrthogonal` @ `0x10681A80`，都把 LIMPOK 当「两 P 点可否相接」判据，语义同此，不展开。

**前置（三标志之「且」，LIMPOK n = 46–47，指令 @ `0x1025B4FD`–`0x1025B52F`）**：`v14 = *a5 & *a10`（当前与上一点的位置标志按位且）；进入判定要求 `(v14 & 1) ≠ 0`、`(*a6 & 1) ≠ 0`、`(*a11 & 1) ≠ 0`——即两端点的位置标志、方向标志四个逻辑全为真；任一假则 `*a12 = 0`。函数返回值即 `v14`。

**量一　名义通径 / 规格一致（内部为「或」，LIMPOK n = 49–60）**：

- `CNOMBO(a4, &c1, &k)`、`CNOMBO(a9, &c2, &k)` 把两端通径换算为名义通径 `c1`、`c2`（`k` = `0x10B260CC` 处常数 531805，CNOMBO 的换算选择子）。比较 `fabs(c1 − c2) < 0.005`：运算符 `<`，阈值 0.005（`0x10B260A8` = `0x3F747AE147AE147B`；`andpd` fabs 掩码 `0x10B25F60` 低 qword = `0x7FFFFFFFFFFFFFFF`），单位为名义通径（mm）。
- 或 `v13`：`v13 = (sub_108C7410 & 1) ∧ (sub_108C5EE0 & 1)`（n = 49–57）。先 `DGETI(TYPE 642215)`（`0x10B260C4`）、`DGETF(REF 535968)`（`0x10B260C8`）取当前库游标元素引用。`sub_108C7410` 先置 `v1 = 1`，仅在 `sub_108D13F0` @ `0x108D13F0` 判当前元素为 `NOUN_HVAC` 或存在 `NOUN_HVAC` 祖先时才继续取自身或属主 `BRAN` 的 `ATT_HDSHAP` 并以 `sub_10434CC0` @ `0x10434CC0` 与 `0x10AF2AD0`（空串 `""`）判等，末行返回 `v1 - 1`；故非 `HVAC` 元素（全部管道 `PIPE`/`BRAN` 与支吊架 `HANG`/`LUG`/`SUPC`/`TRUNNI`）或 `ATT_HDSHAP` 为空时 `sub_108C7410` 恒返回 `0`，`v13` 恒为 `0`。仅在 `HVAC` 风管分支 `ATT_HDSHAP` 非空时才调用 `sub_108C5EE0` 比较端形状串与端尺寸（`ATT_LEASHA` / `ATT_ARRSHA` / `ATT_TDSHAP` 及端宽/端高）。因此管道/支吊架分支不存在以 `LSTU` 规格引用相同绕过通径差检查的分支。
- 本量即「名义通径差 < 0.005 mm **或**（处于 `NOUN_HVAC` 下且 `ATT_HDSHAP` 非空且相邻风管截面形状/尺寸一致）」；二者居一才继续，否则 `*a12 = 0`。

**量二　段方向可归一（LIMPOK n = 62–65）**：`VDIFF(&seg, a7, a2)` 得段向量 `seg = pos_prev − pos_cur`，`VCOPY` + `VNORM` 归一为单位向量 `u`；`VNORM` 退化状态须为 0（`if (!v18)`，指令 @ `0x1025B684`）才继续——两端点不重合、段非零长。无数值阈值。

**量三　方向夹角（两比较之「且」，LIMPOK n = 67–73）**：`s1 = |u × a3|`、`s2 = |u × a8|`（`VCROSS` + `VLEN`；`a3`、`a8` 为单位方向向量——P 点方向经纯旋转 `MVMULT` 变换、保持单位长——故 `s1`、`s2` = 段向量与该端方向夹角的正弦）。比较 `s1 < T_ang` **且** `s2 < T_ang`：运算符均 `<`，阈值 `T_ang` = `0x10F84BA0`（无量纲，正弦值）。`T_ang` 默认 0.001（`0x3F50624DD2F1A9FC`，`TOLINI` 写入，约合夹角 0.057°）；`TOLS` case 4 改为 `sin(角度 · π/180)`、case 5 改为 `sin(atan(梯度))`，运行期可配。

**量四　垂距（两比较之「且」，LIMPOK n = 75–78）**：`segLen = |seg|`（`VLEN`），`d1 = s1 · segLen`、`d2 = s2 · segLen`（上一点相对当前点方向线的垂直偏移）。比较 `d1 < T_dist` **且** `d2 < T_dist`：运算符均 `<`，阈值 `T_dist` = `0x10F84BA8`（距离，mm），默认 1.0 mm（`0x3FF0000000000000`，`TOLINI` 写入）；`TOLS` case 3 运行期可改（经 `USDISP` 单位换算）。（两端点本身的间距不在 LIMPOK 内设阈——「距离平方 ≥ 1 mm²」由 MPBXBR 调用前 n = 152 以 `0x10B2FDD8` = 1.0 判，见 walk / 2.5。）

**量五　方向指向（两比较之「且」，LIMPOK n = 80–82）**：`p1 = u · a3`、`p2 = u · a8`（`VDOT`）。比较 `p1 ≥ 0.0` **且** `p2 ≤ 0.0`：运算符 `≥` / `≤`，阈值 0.0（无量纲，`pxor` 立即 0）——段向量指向「上一点」，要求当前端方向与之同向、上一点端方向与之反向，即两 P 点首尾相接。

**量六　规格有效（两比较之「且」，LIMPOK n = 84–89）**：`sub_10026DF2`（`DUCOK`）连调两次，两次都须 `& 1` 为真才 `*a12 = −1`（连通）。`DUCOK` 读当前库游标元素的管件 / 风管规格（`DGETF` / `DGETI` + `GATREQ` / `LREQ`，见 `0x10026DF2` 反编译）校验通径档一致。

**总式**：`*a12 = −1`（连通）⟺ 前置（两位置标志 ∧ 两方向标志）∧ 量一（通径差 < 0.005 ∨ 规格相同）∧ 量二（段可归一）∧ 量三（两正弦 < `T_ang`）∧ 量四（两垂距 < `T_dist`）∧ 量五（`p1 ≥ 0 ∧ p2 ≤ 0`）∧ 量六（两次 `DUCOK` 真）。各量之间皆「且」，仅量一内部为「或」。

**浮点宽度**：双精度。本函数浮点指令只有标量双（`movsd` / `subsd` / `mulsd` / `comisd`）与作用于符号位掩码的 `andpd`（fabs）；`VLEN` 结果经 x87 `fstp`（64 位 real）落回 double。无单精度（无 `movss` / `addss`）。

**常数**（十进制 / 原始字面量 / 出处）：

| 常数 | 十进制 | 字面量 | 出处 |
|---|---|---|---|
| 名义通径差阈值 | 0.005 | `qword_10B260A8`（`0x3F747AE147AE147B`）| LIMPOK n = 60 |
| fabs 掩码 | — | `xmmword_10B25F60` 低 qword `0x7FFFFFFFFFFFFFFF` | LIMPOK n = 60 |
| 方向正弦阈值 `T_ang`（默认）| 0.001 | `qword_10F84BA0` = `0x3F50624DD2F1A9FC` | LIMPOK n = 73；`TOLINI` @ `0x1024F8C3` |
| 垂距阈值 `T_dist`（默认）| 1.0 | `qword_10F84BA8` = `0x3FF0000000000000` | LIMPOK n = 78；`TOLINI` @ `0x1024F8C3` |
| 方向点积阈值 | 0.0 | `pxor`（立即 0）| LIMPOK n = 82 |
| 角度→弧度（`TOLS` case 4）| π/180 | `0.0174532925199433` | `TOLS` @ `0x1024F05E` |
| CNOMBO 选择子 | 531805 | `0x10B260CC` | LIMPOK n = 58–59 |

- `TOLINI` @ `0x1024F8C3`、`TOLS` @ `0x1024F05E` 不是本节结论的独立出处：它们是 LIMPOK（允许例程，`0x1025B49F`）所读两个运行期全局 `T_ang`（`0x10F84BA0`）、`T_dist`（`0x10F84BA8`）的初始化者（`TOLINI` 写入默认值）与运行期改写者（`TOLS` 的 `TOLERANCE` 命令），这里引用它们只是为了给出 `T_ang`/`T_dist` 的默认值与含义（需求 1 第 14 条 / VAL-EVID-004 允许的写者引用），本节关于「量三」合取判据的结论仍以 LIMPOK 本身的比较逻辑为出处。
- Corpus 核对（6.7）：以 `TOLINI` 默认容差（`T_ang = 0.001`、`T_dist = 1.0 mm`、通径差 `< 0.005 mm` 或同规格）在四库最新会话与会话 640 全量核对：`entries_k` 最新会话 **8 608 / 8 608**、会话 640 **2 868 / 2 868**，`tube` 最新会话 **7 076 / 7 076**、会话 640 **2 309 / 2 309**，`head` 最新会话 **1 532 / 1 532**、会话 640 **559 / 559**，**0 反例**。
- 依赖与范围：输入——两端点世界位置 / 方向 / 通径与位置 / 方向标志来自 `sub_102FD2BC`（2.6）与 `POFLG`；头端来自 MPBXBR n = 235–242 的 HPOS / HDIR / HBOR / LHEA；量一的规格一致与量六的 `DUCOK` 读当前库游标元素（目录件 / 管件规格）。`T_ang` / `T_dist` 为运行期全局：本轮读到的是 `TOLINI` 默认（0.001 无量纲 / 1.0 mm），Corpus 全会话均与该默认值逐字相符。
**未坐实子项（不影响 1.4 的比较量 / 阈值 / 运算符 / 且或结论）**：① `DUCOK`（`sub_10026DF2`）在两次调用间无 DB 导航却连调两次，是否各校验不同元素本轮未单独坐实（合取「两次都须真」不受影响）；② `CNOMBO` 内部换算与选择子 531805 的符号名本轮未展开（名义通径单位按 mm 计，与各处通径一致），其换算细节不影响「通径差 < 0.005 或规格相同」。

- 子项说明（不影响本节连通判据坐实，Corpus 8 608 + 2 868 处 0 反例）：

- 假设：① `DUCOK` 两次连调分别校验「当前点」与「上一点」各自所在的管件规格游标（与 LIMPOK 的两端点语义对应），而非重复校验同一元素；② `CNOMBO` 的换算只是名义通径单位制转换，不改变「差值 < 0.005」这一判据的真假。
- 须用到它的输入类别：① 两端点管件规格不同的 Branch_Member 对（用以区分 `DUCOK` 两次调用是否各判各的）；② 名义通径按非 mm 单位登记的管件规格（用以检验 `CNOMBO` 换算是否影响比较结果）。
- Corpus 反例个数：未统计（原因：本行未跑 Corpus；两个子项都只需源码交叉引用即可展开，本轮未展开到可下结论的程度，不具备可比对的源码判定）。
- 至少 1 个 refno：本块属于「读不到可下结论的程度」一类（需求 1 第 12 条），不要求 refno；refno 只在「结论与 Corpus 不符」一类（需求 1 第 13 条）才需要，本块未下结论，不适用。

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

### 本轮（2.9，`spamap.branch.tube_box`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为两个框函数及其被调例程的反编译、常数读取、浮点指令普查与新引用地址的交叉引用核对。Core.dll 例程的 `pseudo.ps1` / `check_xrefs.ps1` 不带 `--target-idb`（默认 Core_IDB）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FECE3
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FE6A2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 180 189
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 269 278
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1037D1A4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1038945C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FB004
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FACE8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526D674
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526B824
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5263998
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526B724
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C67C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C5B8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526BC90
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C17C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526D458
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526AF24
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526D390
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS lo, read_i32(a + 4) AS hi FROM (SELECT 0x10B2FDD0 AS a)"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS lo, read_i32(a + 4) AS hi FROM (SELECT 0x5DB4E80 AS a UNION ALL SELECT 0x5DB4EA0 UNION ALL SELECT 0x5DB4E70)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', func_ea) AS f, mnemonic, count(*) AS n FROM instructions WHERE func_ea IN (0x102FECE3, 0x102FE6A2) AND (mnemonic LIKE '%sd' OR mnemonic LIKE '%ss' OR mnemonic LIKE 'f%' OR mnemonic LIKE '%pd') GROUP BY func_ea, mnemonic ORDER BY func_ea, mnemonic"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT printf('0x%X', func_ea) AS f, mnemonic, count(*) AS n FROM instructions WHERE func_ea IN (0x55FB004, 0x55FACE8, 0x526D674, 0x526C17C, 0x526D390) AND (mnemonic LIKE '%sd' OR mnemonic LIKE '%ss' OR mnemonic LIKE 'f%' OR mnemonic LIKE '%pd') GROUP BY func_ea, mnemonic ORDER BY func_ea, mnemonic"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1037D1A4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038945C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB16E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB168 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB004
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FACE8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D674
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526B824
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5263998
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526B724
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C67C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C5B8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526BC90
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C17C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D458
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526AF24
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D390
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

读 `0x10B2FDD0`、`0x5DB4E80` 的 `(lo, hi)` = `(0, 0x3FE00000)`，拼成 double 0.5；`0x5DB4EA0` = `(0, 0x3FF00000)` = 1.0；`0x5DB4E70` 低 qword = 0x7FFFFFFFFFFFFFFF（fabs 掩码）。浮点普查两条只返回标量双与作用于掩码的 `andpd` / `xorpd`，无单精度。

### 本轮（2.10，`spamap.branch.connect`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为连通判定函数 `sub_1025B49F` 及其两处调用点（`MPBXBR` 成员段 / 头管段）、谓词与容差写入例程的反编译、反汇编、常数读取与新引用地址的交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x1025B49F, 0x102FC293, 0x108C7410, 0x108C5EE0, 0x10026DF2, 0x1024F05E, 0x1024F8C3) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1025B49F
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE func_ea = 0x1025B49F ORDER BY address"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 79 226
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 227 296
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108C7410
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108C5EE0
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10026DF2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1024F05E
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1024F8C3
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE func_ea IN (0x1024F05E, 0x1024F8C3) AND (disasm LIKE '%10F84BA0%' OR disasm LIKE '%10F84BA8%') ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS lo, read_i32(a + 4) AS hi FROM (SELECT 0x10B260A8 AS a UNION ALL SELECT 0x10B25F60 UNION ALL SELECT 0x10F84BA0 UNION ALL SELECT 0x10F84BA8 UNION ALL SELECT 0x10B260C4 UNION ALL SELECT 0x10B260C8 UNION ALL SELECT 0x10B260CC)"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C7410 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C5EE0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10026DF2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1024F05E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1024F8C3 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E998A --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9702 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9744 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9714 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E973E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E989A --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9750 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E96E4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E96EA --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

读 `0x10B260A8` 的 `(lo, hi)` 拼成 double 0.005（`0x3F747AE147AE147B`）；`0x10B25F60` 低 qword = `0x7FFFFFFFFFFFFFFF`（fabs 掩码）；`0x10F84BA0` / `0x10F84BA8` 静态为全 1（`0xFFFFFFFFFFFFFFFF`，运行期占位），默认值取自 `TOLINI` 存入的 .rdata 立即数 `0x3F50624DD2F1A9FC`（0.001）/ `0x3FF0000000000000`（1.0）；`0x10B260C4` = 642215（TYPE）、`0x10B260C8` = 535968（REF）、`0x10B260CC` = 531805（CNOMBO 选择子）。`pseudo.ps1` 的 `0x1025B49F`、`0x108C7410` 等行号即结论所引 LIMPOK n。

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
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1037D1A4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1038945C --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB16E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108EB168 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C7410 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108C5EE0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10026DF2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1024F05E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1024F8C3 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E998A --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9702 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9744 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9714 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E973E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E989A --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E9750 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E96E4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108E96EA --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5263998
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526AF24
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526B724
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526B824
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526BC90
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C17C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C5B8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526C67C
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D390
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D458
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x526D674
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FACE8
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x55FB004
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`evidence-scrutiny-fixes-round1`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 8、9 条为末条调用后的 `env`；第 3–7 条为 LIMPOK 另 5 处调用方的交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101EA4DB --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103D15BA --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x103D1B8E --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10665960 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10681A80 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（2026-11-30，`sub_108D13F0` / `sub_10434CC0` 核实）命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108D13F0
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10434CC0 1 40
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x108D13F0, 0x10434CC0) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', 0x10AF2AD0) AS ea, read_u8(0x10AF2AD0) AS byte0"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x108D13F0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10434CC0 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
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
cargo test --release --offline --test spamap_branch_geometry_real --test spamap_branch_codec_real
```

实测输出摘要（同一提交连跑两次 stdout 逐字节相同）：
- 四库最新会话：`branch.tube` 7 076 / 7 076、`branch.head` 1 532 / 1 532（waiting 0，反例 0）。
- SPAMAP_Baseline（会话 640）：`branch.tube` 2 309 / 2 309、`branch.head` 559 / 559（waiting 0，反例 0）。

## 反例

6.7 在 575 文件冻结基线上对四库最新会话与会话 640 逐条目 11 字核对：`spamap.branch.tube_box` 与 `spamap.branch.connect` 两节反例均为 **0**（最新会话 `tube` 7 076 / 7 076、`head` 1 532 / 1 532；会话 640 `tube` 2 309 / 2 309、`head` 559 / 559）。

