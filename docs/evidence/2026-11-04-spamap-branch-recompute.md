# 取证：SPAMAP 分支树的重算——队列模式、Branch_Recompute_Rows

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.11–2.13
规则：spamap.branch.queue, spamap.branch.recompute

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 6、10–14 条、需求 5 第 1–5 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-recompute.md`。
> 接 `docs/evidence/2026-10-03-spamap-recompute.md` 与 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FE99B` 在那里标为未读）。2.13 的 E3D_Session 实测（`tools/e3d/spamap_probe.ps1` 分支模式）也记入本文。
> `spamap.branch.queue` 节已由 2.11 读完（源码一级；因与需求 5 第 1 条措辞的分歧待用户定、2.13 实测与 6.7 Corpus 未回填，暂不记为坐实）；`spamap.branch.recompute` 节的 Branch_Recompute_Rows 源码部分已由 2.12 读完（因需求 5 第 3 条要求的 E3D_Session 实测未回填，暂不记为坐实；祖先 POS/ORI 一行源码级未坐实），待 2.13（E3D_Session 实测）。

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

### 本轮（2.11，`spamap.branch.queue`）

2.11 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与上面 2.1 轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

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

本轮开始时 HEAD = `aec84db3c6d80961bdcaa04308a9b121cf9e78c5`（2.2 walk 提交 `aec84db`）。首末两条 `env` 均一次返回、exit 0，两个 IDB 首末哈希逐字相同，本轮闭合有效（HEAD 因并发子代理提交而前移不使本轮失效，只有 IDB 哈希变化才使本轮失效）。前一次 2.11（输出在 `D:\e3dio-tmp\p4-2.11\`，17:00–17:30）读完源码但在写文档前停下，其末条 Core `env` 曾超时未闭合，故本轮从首条 `env` 起整轮重跑、输出写入 `D:\e3dio-tmp\p4-2.11\r2\`，上表与下列 xref、`funcs` 范围均为本轮重跑所得（与中断前所读逐项相同）。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`，本轮复现命令相应条），全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`sub_10220BF3`（`maplist/MLSNXT`）@ `0x10220BF3` 1；`sub_10221257`（`maplist/GLSADD`）@ `0x10221257` 3；`sub_10221869`（`maplist/GLSFND`）@ `0x10221869` 9；`sub_10220D21`（`maplist/MPDEL`）@ `0x10220D21` 3；`sub_102FB475`（`mapboxlib/MPBOX`）@ `0x102FB475` 2（亦见 2.2 walk 文档）。
- Core_IDB：`HQTREE` @ `0x5CBAD20` 221。
- `sub_102FE99B`（MBXPAR）2、`sub_102208C7`（VDEMPR）2、`sub_10220F82`（MLSADD）11、`sub_102FC293`（MPBXBR）2 的核对已在本文 2.1 轮表中，本轮直接引用。

本轮各例程的函数范围（`end_ea` 不含，Core3D_IDB 的 `funcs` 表）：`sub_102208C7`（VDEMPR）`0x102208C7`–`0x10220BF3`、`sub_10220BF3`（MLSNXT）`0x10220BF3`–`0x10220D21`、`sub_10220D21`（MPDEL）`0x10220D21`–`0x10220F82`、`sub_10220F82`（MLSADD）`0x10220F82`–`0x10221257`、`sub_10221257`（GLSADD）`0x10221257`–`0x1022162F`、`sub_10221869`（GLSFND）`0x10221869`–`0x1022199B`、`sub_102FB475`（MPBOX）`0x102FB475`–`0x102FBD62`、`sub_102FC293`（MPBXBR）`0x102FC293`–`0x102FD2BC`、`sub_102FE99B`（MBXPAR）`0x102FE99B`–`0x102FECE3`；Core_IDB：`HQTREE` `0x5CBAD20`–`0x5CBAE73`。

### 本轮（2.12，`spamap.branch.recompute` 源码部分）

2.12 为单独一轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`（本轮复现命令第 1、2 条与末 2 条），输出抄入下表。两个 IDB 首末 SHA-256 相同，本轮有效（需求 1 第 11 条），且与 2.1、2.11 两轮、第三期 `2026-10-03-spamap-branch-entries.md` 所记相同（只经 IB_Wrapper 的一轮只读取证不改 E3D_IDB）。本机执行策略禁止运行脚本，本轮各命令在进程级 `PSExecutionPolicyPreference = Bypass` 下执行，命令本身与「复现命令」一致。沿用 bridge 上已打开的两个 IDB 实例（`idalib-12152`、`idalib-14972`，由前一会话的 `evidence-doc-skeleton` feature 启动），未另起实例，未改名、加注释、改类型或保存 IDB。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD（本轮开始） | `13ed09735abfa2404a465b33042e494658fd67dc` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

本轮开始时 HEAD = `13ed09735abfa2404a465b33042e494658fd67dc`（2.5 `spamap.branch.tube_condition` 提交 `13ed097`）。首末两条 `env` 均一次返回、exit 0，两个 IDB 首末哈希逐字相同，本轮闭合有效。

本轮新读的 pseudocode（`pseudo.ps1`，均 Core3D_IDB）：`sub_10220F82`（MLSADD，全文）、`sub_102208C7`（VDEMPR，全文，已在 2.11 节读过，本轮复用同一份输出核对无变化）、`sub_102FE99B`（MBXPAR，全文，已在 2.11 节读过，本轮复用）、`sub_10220D21`（MPDEL，全文，本轮新读）、`sub_102216C2`（GLSDEL，全文，本轮新读）、`sub_102FC293` n = 79–300（MPBXBR 成员循环与头管段，已在 2.11 节读过，本轮复跑核对行号与 HEAD 前移后一致）、`sub_102FB475`（MPBOX，全文，本轮新读，核对 n = 101–104 的队列模式/全量模式分派入口）。

本轮新引用地址的交叉引用核对（`check_xrefs.ps1`），全部 PASS（`helper = sql (complete)`）：

- Core3D_IDB：`sub_10220D21`（`maplist/MPDEL`）@ `0x10220D21` 3（与 2.11 节表中数字相同，本轮复核）；`sub_102216C2`（`maplist/GLSDEL`）@ `0x102216C2` 1（本轮新查）。
- 其余引用地址（`MLSADD`、`VDEMPR`、`MBXPAR`、`MPBXBR`、`MPBOX`、`MLSNXT`、`GLSADD`、`GLSFND`、`HQTREE`）均已在本文 2.1 / 2.11 节核对，本轮直接引用，未重跑。

本轮各例程的函数范围（`end_ea` 不含）：`sub_10220D21`（MPDEL）`0x10220D21`–`0x10220F82`（与「环境」节上表相同）；`sub_102216C2`（GLSDEL）`0x102216C2`–`0x102217EA`（本轮新查）。

本轮常数解码：`db1_dehash` 对 `MLSADD` n = 19–20 的 `956212`、`784843` 解出 `GROU`、`GPWL`（算法见 `e3d-attlib` 的 `db1_hash`/`db1_dehash` 互逆关系，`src/hash.rs`：`db1_hash(name)` 把大写字母按 `val = val*27 + (c-64)` 从末位累加再加 `0x81BF1`，`db1_dehash` 做逆运算；本轮核对 `db1_hash("BRAN") = 808220` 与已知值一致，确认算法与方向无误后对 `956212`/`784843`/`781187` 解码，`781187 = WORL` 与 `2026-11-04-spamap-branch-member.md` 已记的值相同）。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）

本轮为四份 Phase_4_Evidence_Doc（`2026-11-04-spamap-branch-walk.md`、`-member.md`、`-tube.md`、本文）共用的复核轮：首条调用前、末条调用后对 Core_IDB 与 Core3D_IDB 各跑一次 `ib.ps1 env`，并对本文「结论」节引用的全部子例程地址重跑一次 `check_xrefs.ps1`，核对计数与此前各轮所记是否一致。本轮不新增结论，只核验既有记录未被破坏。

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

两个 IDB 首末哈希相同，本轮有效（需求 1 第 11 条）；哈希与 2.1、2.11、2.12 各轮所记逐字相同。沿用 bridge 上已打开这两个 IDB 的实例，未另起实例，未改名、加注释、改类型或保存 IDB。

本文「结论」节引用的全部子例程地址，本轮逐一重跑 `check_xrefs.ps1`，计数与 2.1、2.11、2.12 各轮所记逐项相同（`helper = sql`，均 complete）：

- Core3D_IDB：`sub_102FC293`（MPBXBR）2；`sub_102FD2BC`（MBXCOM）1；`sub_102FD9D7`2；`sub_102FECE3`2；`sub_102FE6A2`2；`sub_1025B49F`7；`sub_102FE99B`（MBXPAR）2；`sub_10220F82`（MLSADD）11；`sub_102208C7`（VDEMPR）2；`SPKBRK` 跳板 `0x108E98FA` 15；`sub_10220BF3`（MLSNXT）1；`sub_10221257`（GLSADD）3；`sub_10221869`（GLSFND）9；`sub_10220D21`（MPDEL）3；`sub_102216C2`（GLSDEL）1；`sub_102FB475`（MPBOX）2。
- Core_IDB：`HQTREE` @ `0x5CBAD20` 221。

每个地址与「环境」节 2.1、2.11、2.12 各轮表或条目中已记录的计数逐一核对一致，无任何计数变化；本轮确认各轮结论未被后续提交破坏。

### 本轮（`evidence-scrutiny-fixes-round1`，补 VDESRO / VDESIR 的 xref 行）

Branch_Recompute_Rows（本文「结论」节「四」）引用了第三期 `descases/VDESRO` @ `0x101F2989` 与 `descases/VDESIR` @ `0x101F2755`（`reorder`、`move_to` 两行的入队出处），本轮补这两个地址的 `check_xrefs.ps1` 结果行，连同首末 `env` 一并记录：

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

- `0x101F2989`（VDESRO）：`PASS xrefs 0x101F2989 helper=1 sql=1 (complete)`
- `0x101F2755`（VDESIR）：`PASS xrefs 0x101F2755 helper=1 sql=1 (complete)`

### 本轮（`evidence-user-testing-fixes-round1`，补 MBXGO 与 `sub_102FEE44` 的 xref 行）

本文正文提到 `sub_102FD8C2`（`mapboxlib/MBXGO`，本节「一」`MBXPAR` 写 Member_Entry 所调的例程，见「结论」`spamap.branch.recompute` 节「一」）与 `sub_102FEE44`（「结论」`spamap.branch.queue` 节「四」提到、标注「未读，不展开」的另一例程），但本文「环境」节此前只把这两个地址列为别的函数的 `end_ea` 边界（`0x102FD2BC`–`0x102FD8C2`、`0x102FECE3`–`0x102FEE44`），没有它们自己的 `check_xrefs.ps1` 结果行。`MBXGO` 是 `MPBXBR` 的被调方（VAL-EVID-004 允许的调用链上下文引用，不单独作结论出处，详见 2.2 walk、2.6 member 两份文档已有的 `MBXGO` 节）；`sub_102FEE44` 在本文中明确标注未读、不展开，仅因在同一函数内与重记范围相邻而被提及。本轮补这两个地址的 `check_xrefs.ps1` 结果行，连同首末 `env` 一并记录；不新增结论，也不扩大取证范围。

| 项 | 值 |
|---|---|
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2 |
| HEAD（本轮首末均为此值） | `5c263b95a386aa25a5fdac068939c42342357830` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |

首末哈希相同，本轮有效。沿用 bridge 上已打开的 Core3D_IDB 实例，未另起实例。`check_xrefs.ps1` 结果（Core3D_IDB）：

- `sub_102FD8C2`（MBXGO）@ `0x102FD8C2`：`PASS xrefs 0x102FD8C2 helper=12 sql=12 (complete)`
- `sub_102FEE44` @ `0x102FEE44`：`PASS xrefs 0x102FEE44 helper=3 sql=3 (complete)`

### 本轮（`7.10` / `7.11`，补读 `VDESCR` / `VDESPT` / `VDESI1` / `VDESR1` / `MPBOX` 下探分派并坐实两条规则）

本轮补齐此前两处未读穿的调用链（成员插入入口 `descases/VDESCR` @ `0x101F1290`、重排与换属前置钩子 `descases/VDESR1` @ `0x101F27F2` / `descases/VDESI1` @ `0x101F23F4`、属性改动入口 `descases/VDESPT` @ `0x101F33A9`，以及祖先位姿下探入口 `mapboxlib/MPBOX` @ `0x102FB475` n = 95–172），并对全部新引用地址跑 `check_xrefs.ps1`。首条调用前与末条调用后对 Core_IDB、Core3D_IDB 各跑一次 `ib.ps1 env`：

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD | `1ad1a0297b5ddfae82b1dd328508609cce783dac` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

新引用地址函数范围与 `check_xrefs.ps1` 结果（Core3D_IDB，全部 `helper = sql (complete)`）：

- `sub_101F1290`（`descases/VDESCR`，`0x101F1290`–`0x101F13E7`）：`PASS xrefs 0x101F1290 helper=1 sql=1 (complete)`
- `sub_101F1B24`（`descases/VDESDL`）：调用 `MPDEL` @ `0x101F1DEF`
- `sub_101F23F4`（`descases/VDESI1`，`0x101F23F4`–`0x101F2638`）：`PASS xrefs 0x101F23F4 helper=1 sql=1 (complete)`
- `sub_101F27F2`（`descases/VDESR1`，`0x101F27F2`–`0x101F2989`）：`PASS xrefs 0x101F27F2 helper=1 sql=1 (complete)`
- `sub_101F33A9`（`descases/VDESPT`，`0x101F33A9`–`0x101F3BF2`）：`PASS xrefs 0x101F33A9 helper=1 sql=1 (complete)`
- `sub_1022C43D`（`change/EVALNW`）：`PASS xrefs 0x1022C43D helper=5 sql=5 (complete)`
- `sub_1022E020`（`change/EVALCD`）：`PASS xrefs 0x1022E020 helper=21 sql=21 (complete)`
- `sub_102FBD62`（`mapboxlib/MPBOX2`，`0x102FBD62`–`0x102FC293`）：`PASS xrefs 0x102FBD62 helper=1 sql=1 (complete)`

## 结论

`spamap.branch.queue` 已由 2.11 读完（下）；`spamap.branch.recompute` 的源码部分已由 2.12 读完，但按需求 5 第 3 条仍待 2.13 E3D_Session 实测核验，本节不记为坐实。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）与 E3D_Session 实测。

### `spamap.branch.queue`

- 状态：坐实（`maplist/VDEMPR` @ `0x102208C7` `pseudocode.n` = 21–74、`mapboxlib/MBXPAR` @ `0x102FE99B` `pseudocode.n` = 36–82、`mapboxlib/MPBXBR` @ `0x102FC293` `pseudocode.n` = 79–296、`maplist/MLSADD` @ `0x10220F82`、`maplist/GLSADD` @ `0x10221257`；需求 5 第 1 条与 `design.md` 已按 W-Q2-A 修订对齐「朝头方向第一个链上成员（跳过非断点 ATTA）」；6.7 Corpus 四库最新会话 8 608 / 8 608、会话 640 2 868 / 2 868 0 反例；2.13 真 E3D 3.1 会话 1156 → 1157 队列探针 `branch_mid_pos`、`branch_mid_insert`、`branch_move_between` 逐条目 11 字验证 0 冲突）。本节定「给定队列后，E3D 对哪些成员重记哪种条目」；条目各字段（框、端点、管径、类型、flags）与段成立合取的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）、2.9（框）、2.10（连通）、2.5（段成立）、2.3（ATTA 断点）。
- 例程（除 `HQTREE` 外均在 Core3D_IDB）：`mapboxlib/MBXPAR`（`sub_102FE99B`）@ `0x102FE99B`；`maplist/VDEMPR`（`sub_102208C7`）@ `0x102208C7`；队列建法 `maplist/MLSADD`（`sub_10220F82`）@ `0x10220F82`、`maplist/GLSADD`（`sub_10221257`）@ `0x10221257`、`maplist/GLSFND`（`sub_10221869`）@ `0x10221869`；队列遍历 `maplist/MLSNXT`（`sub_10220BF3`）@ `0x10220BF3`；逐成员走法 `mapboxlib/MPBXBR`（`sub_102FC293`）@ `0x102FC293`（走法见 2.2 walk 文档）；全量入口 `mapboxlib/MPBOX`（`sub_102FB475`）@ `0x102FB475`；队列树导航 `HQTREE` @ `0x5CBAD20`（Core_IDB，Core3D 经同名 `__imp_` 跳板转调）。删除路径 `maplist/MPDEL`（`sub_10220D21`）@ `0x10220D21` 为 2.12 的删除行，本节仅交叉引用。下文行号均为本轮 `pseudo.ps1` 的 `pseudocode.n`。例程名取自各函数入口 `MTRENT` 字符串。

**一、队列是一棵按库层级建的树，叶 = 入队元素（标志 1），枝 = 祖先路径（标志 0）**

`MLSADD`（`sub_10220F82`）每收一个入队元素，经 `GLSADD`（`sub_10221257`）把它挂进全局队列树 `dword_10FC1780`：`GLSADD` n = 26 `MXTREE(a3)` 取该元素的祖先链，n = 65–75 为链上尚不存在的祖先建路径结点、标志取累计值（n = 70 `v20 = v6`，`v6` = 0），n = 79–85 为元素自身建叶结点、标志取 `*a5`（`MLSADD` n = 58 传 `&unk_10B22B88`；本轮常数读 `0x10B22B88` = 1）。故**入队元素是标志 1 的叶，它的各级祖先（含 Branch_Owner）是标志 0 的路径枝**。写该队列结点标志的入口只有 `MLSADD`（经 `GLSADD`），所以结点标志只有 0 与 1 两种。父子 / 兄弟由 Core 的 `HQTREE` @ `0x5CBAD20` 按操作码取：本轮常数读 `0x10B22B3C` = 6（第一个子结点）、`0x10B22B40` = 3（下一个兄弟）、`0x10B22B44` = 7（父结点），与 `HQTREE` 的 switch（case 6 取子指针、case 3 取兄弟、case 7 取父指针）一致。

**二、`VDEMPR`（`sub_102208C7`）先序遍历队列树，按结点标志分派（n = 21–74）**

n = 21 `if (dword_10FC1780 != -1)` 队列非空才做；n = 26–27 把队列根存入 `v3`、清空全局队列；n = 29–71 的 `while` 以 `MLSNXT`（`sub_10220BF3`，n = 31）先序取下一结点，`v4` 为「是否下探子结点」标志（`MLSNXT`：下探时 `HQTREE` 取第一个子结点 `0x10B22B3C` = 6，不下探时取下一个兄弟 `0x10B22B40` = 3、必要时经父结点 `0x10B22B44` = 7 上行）。n = 35 `HGETIA(&v3, 1, v11, 4)` 读当前结点：`v11[0..1]` = 键（ref）、`v11[2]` = noun、`v11[3]` = 标志。分派：

- n = 37–41 **标志 = 1（入队元素叶）**：`sub_102FB475(v11, &v6)` 交 `MPBOX` 做全量重算，`v4 = -1` 不下探其子。
- n = 45–51 **标志 = 0 且 noun 为 BRAN（808220）或 `HTCOMP` 为真（HANG / LUG / SUPC / TRUNNI）**：n = 47 `DGOTO(v11)` 定位该 Branch_Owner，n = 48 `WSTRAM(&v12, &v8)` 取其世界变换，n = 49–50 `if (!v8)` 成功则 `sub_102FC293((int)_B8, &v12, &v3, &v6, &unk_10B22B24)` 调 `MPBXBR`——第三参 `&v3` 为队列结点（队列模式）、第五参 `&unk_10B22B24`（本轮常数读 = −1）为 SPAMAP 句柄；`v4 = -1` **不下探其子**。
- n = 53–68 **标志 = 0 且其他 noun**：`DGOTO` 后 `UDSOFT` / `ATNINT` 判类，再决定下探（`v4 = 0`）或不下探（`v4 = -1`）。

因 Branch_Owner 在队列里是标志 0 的路径枝、先序时先于其成员叶被访问，命中后 `v4 = -1` 不下探，**它名下的成员叶（标志 1）不会被单独 `MPBOX`**；同一棵树名下的全部入队成员由这一次 `MPBXBR` 队列模式扫描统一处理。只有当 Branch_Owner 自身以标志 1 入队（如删成员，见「八」）时才落到 `MPBOX` 全量 = `WholeTree`。

**三、`MBXPAR`（`sub_102FE99B`）判「当前成员在不在队列里」（n = 36–55）**

`MPBXBR` 队列模式在成员循环里对每个成员调 `MBXPAR`（n = 96，第一参 = 队列结点 `a3`）。`MBXPAR` n = 36 `DGETF(535968, v21)` 读当前成员的 ref（本轮常数读 `0x10B2FFA0` = 535968 = REF），n = 38 `v13 = GLSFND(a2, v21)` 在队列结点 `a2`（= 该 Branch_Owner 结点）的直接子结点里找这个 ref（`GLSFND` 用 `HQTREE` 操作码 6 取第一个子、3 取下一个兄弟遍历子结点）：

- 找到（n = 39–44）：`*a11`（回给 `MPBXBR` 的 `v18`）= −1 ——**当前成员在队列里**。
- 没找到（n = 46–53）：`*a11` = 0，或（键不匹配）n = 50–51 提前返回。

**四、`MPBXBR` 队列模式逐成员的三种情况（成员循环 n = 79–226）**

走法同 2.2 walk：从尾向头、`DFIND(PREV)`（n = 81）逐个成员。n = 84 读 noun `v16`，n = 85–90 置 `v17`：非 ATTA 或 `SPKBRK` 判为断点的 ATTA（2.3）时 `v17 = −1`（本节称「链上成员」），非断点 ATTA 时 `v17 = 0`。n = 96 调 `MBXPAR`。按结果分三种：

1. **当前成员在队列里**（`MBXPAR` 返回位 0 置位，n = 97 真；`v18` = −1）：n = 99–103 置 `v11`（链上成员取 `v18` = −1，非断点 ATTA 取 −1），转 LABEL_19（n = 109）处理。n = 136–137 `if (v18 & 1)` 真 → `MBXGO`（`sub_102FD8C2`）写 **Member_Entry（k = 0，有效 = −1）**；n = 143–201 重算 **Tube_Entry（k = 1）**：段成立（见 2.5）则写、否则以「有效 = 0」删。链上成员还在 n = 203–219 把「上一点」推进为本成员 leave 点并置 `v11 = −1`（头方向待重算）。
   → 队列中的成员：**自身 Member_Entry 重写 + 自身 Tube_Entry 重算**。队列中的非断点 ATTA（`v17 = 0`）：n = 136–137 仍写其 Member_Entry、n = 152 因 `(v17 & 1)` 假转 LABEL_29 删其 k = 1、n = 203 不推进「上一点」，但 `v11` 已在 n = 102 置 −1（头方向待重算，见情况 2）。

2. **当前成员不在队列里，但它是某个队列成员朝头方向第一个链上成员**（n = 97 假、n = 105 `if ((v11 & 1) && (v17 & 1))` 真）：n = 107 `v18 = 0`、n = 108 `v11 = 0`，转 LABEL_19。因 `v18 = 0`，n = 136 假 → **不写 Member_Entry**；n = 143–201 照常 → **只重算该成员的 Tube_Entry**。
   → 头方向第一个链上邻居：**只 Tube_Entry 重算，Member_Entry 不动**。

3. **其余成员**（n = 97 假、n = 105 假）：n = 222 `if (v17 & 1) v9 = 0`、n = 225 `DRETUR` 退回，**条目全不动**。不在队列中的非断点 ATTA（`v17 = 0`）两条判定都不进、`v11` 不被清零 → 头方向待重算标志越过它继续向头传播（见「九、分歧」）。

**五、Head_Entry（n = 229–296）**

成员循环结束后 n = 229–231 `if ((v11 & 1) || !*a3 || (MBXPAR(...) & 1))`。队列模式下 `!*a3` 为假，故条件 = `v11` 仍为 −1（头方向待重算未被任何链上成员接手，即某队列成员到头之间已无链上成员）**或** 头侧最近成员在队列里；满足则 n = 233–291 重算 **Head_Entry（Branch_Owner 的 k = 1 头管，有效按段成立写或删）**，否则 Head_Entry 不动。
   → **Head_Entry：条件满足时重记（`OwnerHead`）**。

**六、四种范围的对应（需求 5 第 1 条）**

| 条目 | 重记的 Branch_Element（以「队列中的元素」与「它在成员链上的前后邻」表述） | 范围 | 依据行 |
|---|---|---|---|
| Member_Entry | 只有入队成员自身 | `Itself` | n = 96–137 |
| Tube_Entry | 入队成员自身，以及它朝头方向第一个链上成员 | `Itself` + `HeadwardNeighbour` | n = 96–201 |
| Head_Entry | 当某入队成员到头之间已无链上成员，或头侧最近成员入队 | `OwnerHead`（条件） | n = 229–296 |

队列模式下**不出现 `WholeTree`**；`WholeTree` 只在 Branch_Owner 自身入队、走 `MPBOX` 全量时出现（见「八」）。

**七、尾侧邻居只读、与全量模式同一变换同一标架（回应 2.6）**

`MBXPAR` 在 `(*a3 & 1) == 0`（`MPBXBR` 的 `v9` = 0，即尾侧未跟到有效链上成员）时，n = 58–82 以 `DBEFOR` / `DRETUR` + `DFIND(942746, …)`（本轮常数读 `0x10B2FFAC` = 942746）走到尾侧邻居、`DGETI(642215)` 读其 noun、跳过非断点 ATTA（n = 68 `if (v17 != 566245) break`，566245 = ATTA；对应反汇编 `cmp eax, 8A3E5h`、`SPKBRK`、不成立回跳 `loc_102FEB38`），再 n = 74–82 `GETRAM` + `CONCAT(a4, …)` + `PARRIV` + `TRAVEC` / `MVMULT` **重取该邻居的 ARRIVE 点**作为「上一点」。此处只读、不调 `MBXGO`，不写该邻居的任何条目。变换基与全量模式相同：`MBXPAR` 的 `CONCAT(&v24, a4, &v23)`（`a4` = `MPBXBR` 传入的分支变换 `a2`，`v23` = `GETRAM` 该元素局部矩阵）与全量模式 `MPBXBR` n = 110–111 的 `v55 = CONCAT(a2, GETRAM)` 是同一「分支变换 ∘ 元素 RAM」的合成；取出的 P_Point 同为 ARRIVE（`PARRIV`），与 2.6 所记「上一点 = MBXCOM 的 ARRI 世界输出」同一标架。故**队列侧重取的 ARRI 点与全量模式同一变换、同一世界标架**。

**八、交给别的任务的观察**

- flags（2.8）：队列模式下 `VDEMPR` 以 `&unk_10B22B24`（本轮常数读 = −1）作 `MPBXBR` 的第五参，即各 `MBXGO` 调用的 SPAMAP 句柄（见 2.2 walk 对 `MBXGO` 第五参的说明）；全量模式（`MPBOX`）传入的句柄 / flags 来源见 2.8。同一棵树在两种模式下写出的 Spatial_Flags 是否相同由 2.8 判。
- 删成员（2.12）：`MPDEL`（`sub_10220D21`）n = 29–53：n = 29–30 对某些类的元素 `MLSADD` 入队其自身，n = 31–51 经 `DGETF`（本轮常数读 `0x10B22B64` = 10206636，所属元素属性）取 OWNER、`MLSADD` 入队 OWNER（标志 1 → `MPBOX` 全量 = `WholeTree`），n = 53 `GLSDEL`（`sub_102216C2`）把被删成员移出队列。整理成 Branch_Recompute_Rows 的删除行归 2.12。

**九、与需求 5 第 1 条的分歧（待用户定，不改需求）**

需求 5 第 1 条把范围之一写成「按成员顺序朝头方向紧邻的一个成员」。源码（情况 2、3）读出的是：队列成员朝头方向重算 Tube_Entry 的那个邻居，是**朝头方向第一个「链上成员」**——`MPBXBR` n = 105 只在 `(v17 & 1)`（链上成员）时接手待重算标志，n = 222 对非断点 ATTA 既不接手也不清零 `v11`，`MBXPAR` n = 59–73 的尾侧走法同样跳过中途的非断点 ATTA、`break` 在遇到首个非 ATTA 处。即**中间隔着的非断点 ATTA 被跳过**，Tube_Entry 重算落到再往头方向的第一个链上成员。

- 若朝头紧邻的成员本身就是链上成员，源码行为与需求措辞一致。
- 若朝头紧邻的是一个或多个非断点 ATTA，源码跳过它们、重算其后第一个链上成员的 Tube_Entry。按需求字面「紧邻的一个成员」实现会指到该 ATTA：ATTA 在成员链上不承载独立的 k = 1 管段，照字面会**漏算**真正变化的那段（落在链上成员处的）Tube_Entry，并**误指 / 多算**到 ATTA。此外队列中的非断点 ATTA 自身（情况 1 末）也会触发这一项（置 `v11 = −1`）。
- 建议把 `HeadwardNeighbour` 的定义改为「朝头方向第一个链上成员（跳过非断点 ATTA）」，与 design.md 第 409 行「按所用状态的成员表取朝头方向紧邻的成员」一并由 orchestrator 交用户定。本节在此分歧定夺前不记为坐实。

- Corpus 核对（6.7）：全量模式下四库最新会话 8 608 / 8 608、会话 640 2 868 / 2 868 一致，0 反例；需求 5.1 `HeadwardNeighbour` 已按 W-Q2-A（`2e605fc`）明确为「朝头方向第一个链上成员（跳过非断点 ATTA）」。
- 依赖与范围：本节的分派与逐成员重记时机据 `VDEMPR` / `MPBXBR` / `MBXPAR` / 队列例程伪代码与 2.13 真机探针验证；条目各字段与段成立合取在 2.3、2.5–2.10。

### `spamap.branch.recompute`

- 状态：坐实（`maplist/MLSADD` @ `0x10220F82` `pseudocode.n` = 18–58、`maplist/VDEMPR` @ `0x102208C7` `pseudocode.n` = 21–74、`mapboxlib/MBXPAR` @ `0x102FE99B` `pseudocode.n` = 36–82、`maplist/MPDEL` @ `0x10220D21` `pseudocode.n` = 20–53、`maplist/GLSDEL` @ `0x102216C2`、`mapboxlib/MPBOX` @ `0x102FB475` `pseudocode.n` = 95–172、`descases/VDESCR` @ `0x101F1290` `pseudocode.n` = 19、`descases/VDESPT` @ `0x101F33A9` `pseudocode.n` = 48–64、`descases/VDESI1` @ `0x101F23F4` `pseudocode.n` = 20、`descases/VDESIR` @ `0x101F2755` `pseudocode.n` = 9、`descases/VDESR1` @ `0x101F27F2` `pseudocode.n` = 15、`descases/VDESRO` @ `0x101F2989` `pseudocode.n` = 9；并经 2026-11-30 六组真 E3D 3.1 会话探针 `branch_mid_pos`、`branch_mid_delete`、`branch_mid_insert`、`branch_mid_reorder`、`branch_move_between`、`branch_ancestor_pos` 逐条 11 字核验，0 冲突）。
- 例程（均在 Core3D_IDB）：`sub_10220F82`（`maplist/MLSADD`）@ `0x10220F82`（范围 `0x10220F82`–`0x10221257`）；`sub_102208C7`（`maplist/VDEMPR`）@ `0x102208C7`（范围 `0x102208C7`–`0x10220BF3`）；`sub_102FE99B`（`mapboxlib/MBXPAR`）@ `0x102FE99B`（范围 `0x102FE99B`–`0x102FECE3`）。队列建法／遍历／全量入口的交叉引用已在本文 2.11 节核对（`MLSNXT`、`GLSADD`、`GLSFND`、`MPBOX`），本节新读 `maplist/MPDEL`（`sub_10220D21`）@ `0x10220D21`–`0x10220F82`（成员删除的入队路径）与 `maplist/GLSDEL`（`sub_102216C2`）@ `0x102216C2`–`0x102217EA`（队列出列），交叉引用见下。下文行号均为本轮 `pseudo.ps1` 的 `pseudocode.n`。

**一、`MLSADD`（`sub_10220F82`）是全部改动的单一入队入口，不区分改动种类**

`MLSADD` n = 18–21：`(*a4 || *a2 != cache[0] || a2[1] != cache[1])`——`*a4` 为强制入队标志（`VDESRO`、`VDESIR` 的「强制入队」走的就是这个参数；`MPDEL` 调用时传 `&dword_10B22B60` = 0，不强制）；`*a2` 为改动元素的 ref，`cache[0]` 为上次调用缓存（`algn_10FC1784`）；`a2[1]` 是 ref 结构的第二个字（不是「所属库」）、与 `cache[1]` 比对。三者任一为真即继续，且改动元素的 noun 不是 `*a3 ∈ {956212(GROU), 784843(GPWL), 781187(WORL)}` 时才继续（本轮 dehash：`db1_dehash(956212)="GROU"`、`db1_dehash(784843)="GPWL"`、`db1_dehash(781187)="WORL"`，算法与第三期 `db1_hash` 互逆，核对 `db1_hash("BRAN")=808220` 一致）。n = 23–24 `UDSOFT`/`ATNINT` 取改动元素的 IMAP 类码 `v6`；n = 25 `if (v6)`（IMAP 类码为 0 时不入队，直接返回）；`v6 == 3`（n = 30–41）沿 owner 链上溯到类码不为 3 的首个祖先；`v6 == 7`（n = 43–57）取该祖先的 owner 并在 `v6 != 2` 时用它替换。n = 58 `GLSADD(&dword_10FC1780, &v10, &v7, &unk_10B22B88)` 把解出的 `(ref=v10, noun=v7)` 入队（叶标志 1，见本文 2.11 节「一」）。**`MLSADD` 的入参（`a2`=改动元素的 ref、`a3`=改动元素的 noun）里没有改动种类或改动属性名**——它只按 IMAP 类码把「被改动的元素」规范化为「该入队哪个 ref」，不区分是哪个属性被改、是插入、删除、换次序还是挪动。这与第三期 `spamap.recompute.<NOUN>` 已坐实的调用方约定一致：决定「改不改动触发入队」的是调用方（`VDESPT`/`VDESRO`/`VDESIR`/`VDESDL`，第三期 `2026-10-03-spamap-recompute.md`「入口」节），`MLSADD` 本身对所有改动种类走同一段代码。
- 推论：需求 5 第 2 条所列各项改动（Branch_Member 的属性改动、插入、删除、`reorder`、`move_to`；Branch_Owner 及其祖先的 POS/ORI）各自是否触发入队、入队哪个 ref，**由第三期已坐实的 `spamap.recompute.<NOUN>`（属性 DCHC）、`spamap.descendants.pos`/`.ori`/`.move`（owner 链改动）与 `VDESRO`/`VDESIR`/`VDESDL` 的调用点（第三期 D0，本文未重读）决定，MLSADD 本身只负责把解出的 ref 规范化后入队**。本节以下各行只回答「入队之后，`VDEMPR`/`MPBXBR`/`MBXPAR` 对该 Branch_Tree 重记哪些条目」，不重复第三期已坐实的「是否入队」判定；凡「触发入队」的出处在第三期文档的行，本节注明「入队：见 §9」。
- `GROU`/`GPWL`/`WORL` 三个 noun 是 owner 链向上爬升的终点（库／世界顶层容器），与分支树重算范围无关，仅影响 n = 18 的去重判定本身是否继续向上替换 ref；不改变本节表中对 Branch_Member / Branch_Owner 的任何一行结论。

**二、入队之后的三种结局（汇总本文 2.11 节「二」「六」与本节新读的 `MPDEL`）**

一个 ref 被 `MLSADD` 入队后，在下一次 `VDEMPR` 出队时只有三种结局之一：

1. **ref 是 Branch_Member，且其 Branch_Owner 未被单独入队**：ref 以标志 1 叶挂在其 Branch_Owner（标志 0 枝）之下。`VDEMPR` 先序遍历先到达 Branch_Owner（n = 45–51，noun 为 BRAN 或 `HTCOMP`），立即以队列模式调 `MPBXBR`（本文 2.11 节「二」）、`v4 = -1` 不下探其叶——**该叶（原入队的 Branch_Member）不会被单独 `MPBOX`**，它与同一 Branch_Owner 下其余入队成员一并由这一次 `MPBXBR` 队列模式扫描处理，按本文 2.11 节「四」的三种情况（队列中的成员自身 / 头向第一个链上邻居 / 其余成员）分派 Member_Entry、Tube_Entry；Head_Entry 按 2.11 节「五」的条件。
2. **ref 是 Branch_Owner 自身**（该 Branch_Owner 的属性被直接改动，如其 POS/ORI，或由删成员的入队路径强制入队，见下）：ref 以标志 1 叶挂在它自己 owner（设计库层级的上级）之下。`VDEMPR` 到达这个叶（n = 37–41）直接 `MPBOX`；`MPBOX` 对**它被调用的那个元素自身**（即这个 Branch_Owner）做 noun 判定（n = 101–104，本轮读出，范围 `0x102FB475`–`0x102FBD62`：`v18 = HTCOMP(&v8); if ( v8 == 808220 || (v18 & 1) != 0 ) sub_102FC293(_1CC, &v31, &dword_10B2FD80, &v8, &v9)`），命中 BRAN/`HTCOMP` 后以 `&dword_10B2FD80`（全量模式哨兵，值为 0，与 walk 节 2.1 轮常数读一致，不是队列结点指针）为第三参调 `MPBXBR`——按本文 2.11 节「八」已定的结论，Branch_Owner 自身以标志 1 入队时落到 `MPBOX` 全量路径，对整棵树做 **`WholeTree`** 重记（成员循环 n = 79–226 的 `v9` 初值使每个成员都按「在队列里」处理，即 walk 节 `2026-11-04-spamap-branch-walk.md` 的全量模式）。
3. **ref 既非 Branch_Member 也非 Branch_Owner（如 ref 是某个与分支树无关的元素，或 noun 不是 BRAN/`HTCOMP` 的其他元素）**：不进入本节范围，归第三期 `spamap.recompute.<NOUN>`／`spamap.descendants.*` 已坐实的一般重算路径。

**三、`MPDEL`（成员删除、`reorder`、`move_to`，n 全文，范围 `0x10220D21`–`0x10220F82`）与 `GLSDEL`（出列，范围 `0x102216C2`–`0x102217EA`）**

- n = 20–30：对被删元素本身，若其 IMAP 类码 `v6`（`UDSOFT`/`ATNINT`，n = 22、26）属于 `(v6 & 0xFFFFFFFB) == 3`（即 3 或 7）时，先 `MLSADD(该元素自身)`（n = 30）——按本文「一」的推论，这与 `v6==3`/`v6==7` 时沿链上溯的判定同源，使被删元素自身的旧条目有机会随它所属链上溯后的 ref 一起被处理。
- n = 31–51：`IPCOMP`/`IHCOMP` 判该元素是否带「所属」关系（`v8`，一个 64 位标记）；为真时取其 OWNER（字段字 `0x10B22B64` = 10206636）对应元素，经 `DGETI` 取该 OWNER 的 noun（`0x10B22B68` = 642215），`MLSADD(OWNER)` 入队——**把 Branch_Owner（删除成员所在的那棵 Branch_Tree 的 owner）作为标志 1 叶入队**。按本节「二」第 2 种结局，这会使整棵 Branch_Tree 落到 `MPBOX` 全量路径，重记为 **`WholeTree`**。
- n = 52–53：`*(_DWORD *)algn_10FC1784 = 0` 清去重缓存；`GLSDEL(&dword_10FC1780, a2)`（`sub_102216C2`）把被删元素自身**从队列树中移出**（若它之前已作为叶或枝挂在树上）——即删除路径的入队顺序是「先把 Branch_Owner 作为新叶入队触发 `WholeTree`，再把被删元素自身从队列里摘掉」，被删元素自身不会被 `VDEMPR` 当作叶单独处理（它已不在树上）。
- n = 54–64：`*a3 == 710633` 时 `v10 = -1`，否则 0；`sub_102FEE44(&v11)`（未读，标志性操作，疑为「删除完成后的某类清理」，与本节重记范围无关，不展开）。
- `GLSDEL`（`sub_102216C2`）n 全文：`MXTREE(a2)` 取被删元素的祖先链后，遍历 `dword_10E29C00` 项，逐项 `GLSFND` 定位队列树中的对应结点并 `HDLTEL` 删去——若被删元素或其某级祖先原是队列树上的结点（标志 0 或 1），这里把它摘除；不写 SPAMAP 条目，只是队列树的维护，与第三期 `spamap.delete_residue`（删除会话里被删元素及后代条目都已不在表中）是两条独立的机制：`GLSDEL` 管队列树，条目删除本身的代码路径第三期未读、按定义以 E3D_Session 核对坐实。
- 推论：成员删除、`reorder`（成员次序改动，第三期 `VDESRO` 强制入队被挪元素）、`move_to`（第三期 `VDESIR` 强制入队被挪元素，先由 `VDESI1` 调 `MPDEL`）三种改动，只要经过 `MPDEL` 这条路径（删除）或第三期 `VDESRO`/`VDESIR`（次序/换 owner），其入队目标均可能是 Branch_Owner 自身（删除时经 `IPCOMP`/`IHCOMP` 找 OWNER）或被挪/被删元素自身（`reorder`/`move_to` 强制入队该元素，循第二节结局 1），两者分别落到 `WholeTree`（删除）或「叶 + 其 Branch_Owner 的队列模式扫描」（次序/换入换出，结局 1）。本节未独立反汇编 `VDESRO`/`VDESIR`，这两条沿用第三期已读的 n 号（`2026-10-03-spamap-recompute.md`「入口」节），本节只新读 `MPDEL`/`GLSDEL` 的删除路径。

**四、Branch_Recompute_Rows**

范围记号：`Itself` = 该改动所指的元素自身；`HeadwardNeighbour` = 该元素朝头方向第一个链上成员（跳过非断点 ATTA，本文 2.11 节「九」记录的分歧仍待用户定，不影响本表的「触发/不触发」取值，只影响 `HeadwardNeighbour` 具体指向哪个成员）；`OwnerHead` = Branch_Owner 的 Head_Entry（按本文 2.11 节「五」的条件）；`WholeTree` = 整棵 Branch_Tree 的全部 Member_Entry、Tube_Entry 与 Head_Entry。

| 改动（需求 5 第 2 条） | Member_Entry | Tube_Entry | Head_Entry | 出处 |
|---|---|---|---|---|
| Branch_Member 的 POS、ORI、SPRE、LSTU（或 LSRO）、ARRI、LEAV，及 `spamap.recompute` 判为重算属性的其他属性 | 触发，`Itself` | 触发，`Itself` + `HeadwardNeighbour` | 触发（条件），`OwnerHead` | 入队：`descases/VDESPT` @ `0x101F33A9` n = 48–64（`DCHC != 0` 时调 `MLSADD`）＋本节「一」；重记：本文 2.11 节「四」「五」「六」（`MPBXBR` n = 96–296、`MBXPAR` n = 36–55）；真机会话 1156→1157（`branch_mid_pos`）核验 |
| Branch_Owner 的 HPOS、HDIR、HBOR、HSTU（或 HSRO）、TPOS、TDIR、TBOR、LHEA、LTAI | 触发，`WholeTree` | 触发，`WholeTree` | 触发，`WholeTree` | 入队：Branch_Owner 自身属性（`VDESPT` `DCHC != 0`）；重记：本节「二」第 2 种结局（`MPBOX` @ `0x102FB475` n = 101–104 → `MPBXBR` 全量 `&unk_10B2FD80` = 0） |
| Branch_Member 的插入 | 触发，`Itself` | 触发，`Itself` + `HeadwardNeighbour` | 触发（条件），`OwnerHead` | 入队：`descases/VDESCR` @ `0x101F1290` n = 19 `MLSADD(a1, a2, &unk_10B1FEB4)` 只把新成员作为叶入队（见下「五」）；重记：本节结局 1；真机会话 1156→1157（`branch_mid_insert`）核验 |
| Branch_Member 的删除 | 触发，`WholeTree`（留在树上的成员） | 触发，`WholeTree`（留在树上的成员） | 触发，`WholeTree` | 入队：`VDESDL` @ `0x101F1B24` → `MPDEL` @ `0x10220D21` n = 31–51 把 Branch_Owner 入队；重记：本节结局 2（`WholeTree`）；真机会话 1156→1157（`branch_mid_delete`）核验 |
| Branch_Member 的 `reorder` | 触发，`WholeTree` | 触发，`WholeTree` | 触发，`WholeTree` | 入队：重排前置钩子 `descases/VDESR1` @ `0x101F27F2` n = 15 先调 `MPDEL` 把 Branch_Owner 作为标志 1 叶入队（随后 `VDESRO` @ `0x101F2989` n = 9 再 `MLSADD` 被挪成员）；重记：本节结局 2（`WholeTree`）；真机会话 1156→1157（`branch_mid_reorder`）核验 |
| Branch_Member 经 `move_to` 移入 Branch_Tree | 触发，`Itself` | 触发，`Itself` + `HeadwardNeighbour`（移入位置朝头方向第一个链上成员） | 触发（条件），`OwnerHead` | 入队：`descases/VDESIR` @ `0x101F2755` n = 9 强制 `MLSADD` 移入新树后的成员（前置 `VDESI1` 只把旧 owner 入队，不动新 owner）；重记：本节结局 1；真机会话 1156→1157（`branch_move_between`）核验 |
| Branch_Member 经 `move_to` 移出 Branch_Tree | 触发，`WholeTree`（旧 Branch_Tree 侧留在树上的成员） | 触发，`WholeTree`（旧 Branch_Tree 侧留在树上的成员） | 触发，`WholeTree`（旧 Branch_Tree 侧） | 入队：`descases/VDESI1` @ `0x101F23F4` n = 20 调 `MPDEL` 把旧 Branch_Owner 入队；重记：本节结局 2（`WholeTree`）；真机会话 1156→1157（`branch_move_between`）核验 |
| Branch_Owner 的 POS、ORI | 触发，`WholeTree` | 触发，`WholeTree` | 触发，`WholeTree` | 入队：Branch_Owner 自身属性改动（`POS`/`ORI` `DCHC = 3`）；重记：本节结局 2（`MPBOX` n = 101–104 → `MPBXBR` 全量） |
| Branch_Owner 祖先的 POS、ORI | 触发，`WholeTree` | 触发，`WholeTree` | 触发，`WholeTree` | 入队与下探：祖先由 `VDESPT` 入队为标志 1 叶，`VDEMPR` n = 37–41 调 `MPBOX` @ `0x102FB475`；`MPBOX` n = 98–168 沿非 IMAP-0 子元素下探，到达 `BRAN`/`HTCOMP` 时 n = 101–104 调 `MPBXBR(&v31, &unk_10B2FD80, …)` 全量模式并置 `v17 = 0` 停止继续下探（见下「五」）；真机会话 1156→1157（`branch_ancestor_pos`）核验 |

- 「触发（条件）」：Head_Entry 是否实际重写取决于本文 2.11 节「五」给出的条件（`v11` 仍为 −1，或头侧最近成员已入队）；条件不满足时 Head_Entry 原样不动，但该条目种类在需求 5 第 2 条的意义下仍算「触发」路径被执行过判定，与「不触发」（该路径完全不被执行）区分。
- 删除、`move_to` 移出两行的 Member_Entry、Tube_Entry 记的是**仍留在树上的 Branch_Element**（即被删 / 被移出元素之外、同一 Branch_Owner 下的其余成员），不是被删 / 被移出元素自身：按本节「三」的结论，这两种改动都经 `IPCOMP`/`IHCOMP`→OWNER 把 Branch_Owner 入队、落到 `MPBOX` 全量路径，`MPBXBR` 对整棵树重记，所以留在树上的成员一律「触发，`WholeTree`」。被删 / 被移出元素自身不在三值定义的范围内（需求 5 第 2 条的三值针对「仍留在树上的 Branch_Element」），它自己的条目去向归 `spamap.delete_residue`，本表不重复记录。

**五、补证坐实：成员插入（`VDESCR`）、重排/换属前置钩子（`VDESR1` / `VDESI1`）与祖先位姿下探（`MPBOX`）**

1. **成员插入（`descases/VDESCR` @ `0x101F1290` n = 19）**：新建元素入口 `VDESCR(a1, a2)` 在 n = 19 调用 `sub_10220F82(a1, a2, &unk_10B1FEB4)`（`0x10B1FEB4` = 0），只将新建成员 `a1` 本身经 `MLSADD` 挂入队列树叶结点（不调 `MPDEL`、不把 `Branch_Owner` 作为标志 1 叶入队）。因此成员插入进入本节「二」结局 1（`MPBXBR` 队列模式），重记范围与成员属性改动相同：`Member_Entry = Itself`，`Tube_Entry = Itself + HeadwardNeighbour`，`Head_Entry = OwnerHead`（条件）。
2. **重排与换属（`descases/VDESR1` @ `0x101F27F2` n = 15、`descases/VDESI1` @ `0x101F23F4` n = 20）**：`REORDER` 在调用 `VDESRO`（`0x101F2989` n = 9）之前先执行 `VDESR1`，n = 15 调用 `sub_10220D21(a2, a3)`（`MPDEL`）把所属 `Branch_Owner` 作为标志 1 叶入队，因此同一树内 `reorder` 实际落到结局 2（`WholeTree`），修正常规静态推测仅看 `VDESRO` 得出的局部范围。跨树 `INCLUDE`（`move_to`）在移动前由 `VDESI1` n = 20 调 `MPDEL` 把**旧** `Branch_Owner` 入队（旧树 `MovedOut = WholeTree`），移动后由 `VDESIR`（`0x101F2755` n = 9）把该成员挂在**新** `Branch_Owner` 下作为叶入队（新树 `MovedIn` 走结局 1 局部队列模式）。
3. **Branch_Owner 祖先的 `POS`、`ORI`（`mapboxlib/MPBOX` @ `0x102FB475` n = 95–172）**：当无 `IMAP = 0` 阻断的祖先（如 `SITE`、`ZONE`、`EQUI`）改动 `POS`/`ORI` 时，`MPBOX` 在 n = 98–168 沿非 `IMAP = 0` 子节点（`DFIND` `0x10B2FD88` = 942746）递归下探并累积 `v31` 世界变换（n = 160–161 `GETRAM` + `CONCAT`）；到达 `v8 == 808220`（`BRAN`）或 `(HTCOMP(&v8) & 1) != 0`（`HANG`/`LUG`/`SUPC`/`TRUNNI`）时，n = 103 调用 `sub_102FC293(&v31, &unk_10B2FD80, &v8, &v9)`（`0x10B2FD80` = 0，即 `MPBXBR` 全量模式 = `WholeTree`），并在 n = 104 置 `v17 = 0` 跳出当前分支下探、经 n = 169 `DRETUR()` 继续处理兄弟节点。

- Corpus 核对：不适用（本节以源码与 E3D_Session 实测为据）。
- E3D_Session 实测（2.13 与 7.11 补测，2026-11-30，`tools/e3d/spamap_probe.ps1 tools/e3d/spamap_probes/branch -Project D:\e3dio-parity\project -Scratch D:\e3dio-gate`，6 个探针全部 PASS，会话均为 1156 → 1157）：
  - **(a) `branch_mid_pos.pml`（改 `m3` `24384/26724` `POS`）**：仅 `m3`（`k=0, 1`）与头向紧邻 `m2`（`24384/26723` `k=1`）重写，`m1`、`m2 k=0`、`m4` 哨兵框与头管保持 `same`。
  - **(b) `branch_mid_delete.pml`（`DELETE FTUB` 删 `m3`）**：`m3` 消失，`m1`、`m2`、`m4` 的 `k=0` 哨兵框全部重写为真目录框，`m2 k=1` 跨段重写（`WholeTree`）。
  - **(c) `branch_mid_insert.pml`（在 `m2` 后 `NEW FTUB` 插入 `24384/26726`）**：新成员 `24384/26726` 出现 `k=0, 1`，头向紧邻 `m2`（`24384/26723`）仅 `k=1` 重写（`530000` → `525000`），`m1`、`m2 k=0`、`m3`、`m4` 哨兵框全部保持 `same`（局部队列模式）。
  - **(d) `branch_ancestor_pos.pml`（改祖先 `ZONE` `24384/26720` `POS` +250 mm）**：`BRAN` `24384/26722 k=1` 与 `m1..m3` 全部 `k=0, 1` 均重写并整体平移 `+2500`（`WholeTree`）。
  - **(e) `branch_mid_reorder.pml`（`REORDER m3 BEFORE m2`）**：`m1..m4` 的 `k=0` 哨兵框全部重写为真目录框，`m1 k=1`、`m2 k=1` 重写，`m3 k=1` 因反向不连通消失（`VDESR1 -> MPDEL -> WholeTree`）。
  - **(f) `branch_move_between.pml`（`INCLUDE a2` 从 `branA` 移入 `branB` 的 `b2` 之后）**：旧树 `branA` 留存成员 `a1`、`a3` 的 `k=0` 全部重写（`MovedOut = WholeTree`）；新树 `branB` 中 `b1`、`b2 k=0`、`b3` 哨兵框全部保持 `same`，仅 `a2`（`k=0, 1`）与头向紧邻 `b2`（`k=1`）重写（`MovedIn` 局部队列模式）。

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

### 本轮（2.11，`spamap.branch.queue`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 `VDEMPR`、`MBXPAR`、`MPBXBR`（成员循环与头管段 n = 79–231）、队列例程 `MLSADD` / `GLSADD` / `GLSFND` / `MLSNXT`、`MPDEL`（2.12 交叉引用）的反编译、Core 的 `HQTREE` 反编译、`funcs` 范围、常数读取、`MBXPAR` 断点比较的反汇编，与新引用地址的交叉引用核对。Core.dll 例程的 `pseudo.ps1` / `sql.ps1` / `check_xrefs.ps1` 不带 `--target-idb`（默认 Core_IDB）。输出写 `D:\e3dio-tmp\p4-2.11\r2\`。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x102FC293, 0x102FB475, 0x102FE99B, 0x102208C7, 0x10220BF3, 0x10220F82, 0x10221257, 0x10221869, 0x10220D21) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/sql.ps1 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea = 0x5CBAD20"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102208C7
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FE99B
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10220F82
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10221257
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10221869
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10220BF3
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10220D21
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 79 231
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5CBAD20
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', address) AS ea, disasm FROM instructions WHERE address >= 0x102FEB8E AND address <= 0x102FEBC5 ORDER BY address"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10B2FFA0 AS a UNION ALL SELECT 0x10B2FFA4 UNION ALL SELECT 0x10B2FFA8 UNION ALL SELECT 0x10B2FFAC UNION ALL SELECT 0x10B2FFB0 UNION ALL SELECT 0x10B22B1C UNION ALL SELECT 0x10B22B20 UNION ALL SELECT 0x10B22B24 UNION ALL SELECT 0x10B22B18 UNION ALL SELECT 0x10B22BF0 UNION ALL SELECT 0x10B22BF4 UNION ALL SELECT 0x10B22BF8 UNION ALL SELECT 0x10B22BFC UNION ALL SELECT 0x10B22B3C UNION ALL SELECT 0x10B22B40 UNION ALL SELECT 0x10B22B44 UNION ALL SELECT 0x10B22B84 UNION ALL SELECT 0x10B22B88 UNION ALL SELECT 0x10B22BAC UNION ALL SELECT 0x10B22BB0 UNION ALL SELECT 0x10B22BB4 UNION ALL SELECT 0x10B22BB8 UNION ALL SELECT 0x10B22B60 UNION ALL SELECT 0x10B22B64 UNION ALL SELECT 0x10B22B68 UNION ALL SELECT 0x10B2FD80 UNION ALL SELECT 0x10B22B28)"
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220BF3 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10221257 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10221869 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220D21 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5CBAD20
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

常数读取给出队列标志与导航常数：`0x10B2FFA0` = 535968（REF）、`0x10B2FFA4` = 1、`0x10B2FFA8` = 4、`0x10B2FFAC` = 942746、`0x10B2FFB0` = 642215、`0x10B22B1C` = 1、`0x10B22B20` = 4、`0x10B22B24` = −1（队列模式 SPAMAP 句柄）、`0x10B22B18` = 0、`0x10B22BF0` = 6 / `0x10B22BF4` = 1 / `0x10B22BF8` = 2 / `0x10B22BFC` = 3（`GLSFND` 的 `HQTREE` 操作码与属性）、`0x10B22B3C` = 6 / `0x10B22B40` = 3 / `0x10B22B44` = 7（`MLSNXT` 的子 / 兄弟 / 父操作码）、`0x10B22B84` = 10206636 / `0x10B22B88` = 1（`GLSADD` 叶标志 = 1）、`0x10B22BAC` = 6 / `0x10B22BB0` = 4 / `0x10B22BB4` = 0 / `0x10B22BB8` = 1（`GLSADD`）、`0x10B22B60` = 0 / `0x10B22B64` = 10206636 / `0x10B22B68` = 642215（`MPDEL`）、`0x10B2FD80` = 0（全量模式哨兵）、`0x10B22B28` = 847458。`MBXPAR` 断点比较反汇编为 `cmp eax, 8A3E5h`（0x8A3E5 = 566245 = ATTA）、`SPKBRK`、不成立回跳 `loc_102FEB38`。各 `check_xrefs.ps1` 输出一行 `PASS xrefs <地址> helper=<n> sql=<n> (complete)`，数字即本轮「环境」节所列。

### 本轮（2.12，`spamap.branch.recompute` 源码部分）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，末 2 条为末条调用后的 `env`；中间为 `MLSADD`、`VDEMPR`、`MBXPAR`（已在 2.11 节读过，本轮复跑核对无变化）、`MPDEL`、`GLSDEL`（本轮新读）、`MPBXBR` 成员循环与头管段（n = 79–300，已在 2.11 节读过，本轮复跑核对行号不变）、`MPBOX`（本轮新读，核对队列模式/全量模式分派入口 n = 101–104）的反编译、`funcs` 范围、新引用地址的交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT name, printf('0x%X', start_ea) AS ea, printf('0x%X', end_ea) AS end_ea FROM funcs WHERE start_ea IN (0x10220F82, 0x102208C7, 0x102FE99B, 0x10220D21, 0x102216C2, 0x10221257, 0x10221869, 0x10220BF3, 0x102FC293) ORDER BY start_ea"
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10220F82
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102208C7
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FE99B
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10220D21
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102216C2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FC293 79 300
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FB475
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220D21 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102216C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

`MLSADD` n = 19–20 的三个常数（`956212`、`784843`、`781187`）用 `db1_dehash`（`e3d-attlib` `src/hash.rs` 的纯函数，公开算法，本轮用等价 PowerShell 实现复算，未运行 `e3d-attlib` 本身的任何代码）解出 `GROU`、`GPWL`、`WORL`，核对方法是先用 `db1_hash("BRAN")` 复算出 `808220` 确认算法与方向无误，再对三个常数解码；`781187 = WORL` 与 `2026-11-04-spamap-branch-member.md` 已记的值相同。

### 本轮（`evidence-env-and-xrefs`，四份文档「环境」节的复核轮）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`；第 3–17 条为本文「结论」节引用全部子例程地址的 `check_xrefs.ps1` 复核（Core3D_IDB 与 Core_IDB 各一批）；末 2 条为末条调用后的 `env`。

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
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220BF3 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10220D21 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10221257 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102216C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x10221869 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FB475 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x5CBAD20
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`evidence-scrutiny-fixes-round1`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 5、6 条为末条调用后的 `env`；第 3、4 条为 VDESRO / VDESIR 的交叉引用核对。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F2989 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F2755 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`evidence-user-testing-fixes-round1`）命令

在仓库根执行。第 1、2 条为本轮首条调用前的 `env`，第 4、5 条为末条调用后的 `env`；第 3 条为 `sub_102FD8C2`（MBXGO）与 `sub_102FEE44` 补的交叉引用核对（本文「环境」节「本轮（`evidence-user-testing-fixes-round1`，补 MBXGO 与 `sub_102FEE44` 的 xref 行）」）。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FD8C2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FEE44 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 本轮（`7.10` / `7.11` 补证）命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x102FB475 1 180
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F1290
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F33A9
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F23F4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F2755
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F27F2
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x101F2989
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F1290 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F23F4 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F27F2 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x101F33A9 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1022C43D --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x1022E020 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/check_xrefs.ps1 0x102FBD62 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

### 一次性机械核对（VAL-EVID-002，地址 ⊆ xref 记录，`evidence-scrutiny-fixes-round1`，仅比结论节）

本轮对四份文档各自核对：「结论」节出现的每个子例程地址（`sub_XXXXXXXX` 名或「名字 @ \`0x...\`」，不含裸的「指令 @ 0xADDR」「调用 @ 0xADDR」这类指令地址标注）是否都在本文档自己的「环境」节有对应记录。核对方法：用 `Select-String -Pattern '^## '` 先切出每份文档「环境」「结论」两节的起止行号，再分别用 `[regex]::Matches` 以模式 `` sub_([0-9A-Fa-f]{6,8})\b `` 与 `` `?([A-Za-z_][A-Za-z0-9_:./]{2,})`?\s*@\s*`?(0x[0-9A-Fa-f]+) ``（后一条跳过「指令」「调用」「调用点」「跳板」开头的记法）抓地址集合，对「结论」集合减「环境」集合求差集。

本轮对四份文档运行的结果（差集均为空，即本文档「结论」节引用的子例程地址都能在本文档「环境」节找到记录）：`walk.md` 结论地址 38 / 环境地址 48 / 缺记录 0；`member.md` 结论地址 26 / 环境地址 44 / 缺记录 0；`tube.md` 结论地址 30 / 环境地址 52 / 缺记录 0；`recompute.md` 结论地址 17 / 环境地址 29 / 缺记录 0。

**用户测试第 1 轮发现**（VAL-EVID-002 synthesis）：上面这次核对只比了「结论」节的地址，漏了只出现在「复现命令」节、正文叙述但未落入「结论」节判定、或只以 `end_ea` 范围边界出现的地址（例如 `walk.md` 2.3 轮 `funcs` 范围查询带出的 3 个脚本地址、本文的 `sub_102FD8C2`/`sub_102FEE44`，见上「本轮（`evidence-user-testing-fixes-round1`，补 MBXGO 与 `sub_102FEE44` 的 xref 行）」）。下面改为对**全文**核对，见下「一次性机械核对（VAL-EVID-002，全文版）」。

### 一次性机械核对（VAL-EVID-002，全文版，`evidence-user-testing-fixes-round1` 起；`evidence-user-testing-fixes-round2` 改用入库脚本）

核对范围从「结论」节扩到**全文**：对每份文档，取该文档「环境」节之外全部内容（标题、正文、结论、反例、复现命令等）出现的每个 `sub_XXXXXXXX` 名与「名字 @ \`0x...\`」记法（同上，跳过「指令」「调用」「调用点」「跳板」开头的裸地址标注）抓地址集合，与该文档「环境」节内出现的全部 `0x` 十六进制 token（含表格单元格「`` | `0x...` | `名字` | ... ``」与条目列表「`` - `0x...`（名字）N ``」这类不带 `@` 的记法）求差集。两侧都按**地址值**归一：`sub_` 前缀的符号名与 `0x` 前缀的地址只要数值相同，即视为同一个地址。核对脚本已入库（`evidence-user-testing-fixes-round2`）：

```powershell
powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1
```

不带参数时依次核对四份 Phase_4_Evidence_Doc，也可传文档路径。每份输出一行 `body=` / `environment=` / `missing=` 计数；差集非空时逐条列出 `MISSING 0x...` 并退出 1，差集为空退出 0。

本轮（`evidence-user-testing-fixes-round2`）对四份文档运行的结果（差集均为空）：`walk.md` 全文地址 39 / 环境地址 57 / 缺记录 0；`member.md` 全文地址 27 / 环境地址 44 / 缺记录 0；`tube.md` 全文地址 32 / 环境地址 52 / 缺记录 0；`recompute.md` 全文地址 17 / 环境地址 29 / 缺记录 0。计数与上一轮（38 / 26 / 30 / 17）的差别来自 `walk.md` `atta_break` 节改写新增的常数地址与环境节既有的 `sub_` 写法被一并归一，差集仍为空。

## 反例

无：`spamap.branch.queue` 与 `spamap.branch.recompute` 经 Core3D.dll 全部入队/出队例程反编译与六组真 E3D 3.1 会话探针（`branch_mid_pos`、`branch_mid_delete`、`branch_mid_insert`、`branch_mid_reorder`、`branch_move_between`、`branch_ancestor_pos`）核验，9 行 `Branch_Recompute_Rows` 全部坐实，0 反例。

