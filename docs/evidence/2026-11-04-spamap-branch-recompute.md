# 取证：SPAMAP 分支树的重算——队列模式、Branch_Recompute_Rows

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.11–2.13
规则：spamap.branch.queue, spamap.branch.recompute

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 6、10–14 条、需求 5 第 1–5 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-recompute.md`。
> 接 `docs/evidence/2026-10-03-spamap-recompute.md` 与 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FE99B` 在那里标为未读）。2.13 的 E3D_Session 实测（`tools/e3d/spamap_probe.ps1` 分支模式）也记入本文。
> `spamap.branch.queue` 节已由 2.11 读完（源码一级；因与需求 5 第 1 条措辞的分歧待用户定、2.13 实测与 6.7 Corpus 未回填，暂不记为坐实）；`spamap.branch.recompute` 节仍为骨架，待 2.12（源码）、2.13（E3D_Session 实测）。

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

## 结论

`spamap.branch.queue` 已由 2.11 读完（下）；`spamap.branch.recompute` 仍为骨架，待 2.12 源码部分与 2.13 E3D_Session 实测。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）与 E3D_Session 实测。

### `spamap.branch.queue`

- 状态：源码已读完，队列的建法与标志语义、`VDEMPR` 的分派、`MBXPAR` 的「在不在队列里」判定、`MPBXBR` 队列模式下逐成员的 Member_Entry / Tube_Entry 重记与 Head_Entry 重记条件都可下结论；但本节**不记为坐实**，原因有二：(1) 源码读出的 `HeadwardNeighbour` 行为与需求 5 第 1 条措辞有分歧（下文「九、与需求 5 第 1 条的分歧」），是否改需求待用户定；(2) 2.13 的 E3D_Session 实测与 6.7 的 Corpus 核对尚未回填（需求 1 第 13 条、需求 5 第 4、5 条）。本节只定「给定队列后，E3D 对哪些成员重记哪种条目」；条目各字段（框、端点、管径、类型、flags）与段成立合取的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）、2.9（框）、2.10（连通）、2.5（段成立）、2.3（ATTA 断点）。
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

- Corpus 核对：待 6.7 回填（本任务不跑 Corpus）。
- 依赖与范围：本节的分派与逐成员重记时机只据 `VDEMPR` / `MPBXBR` / `MBXPAR` / 队列例程的伪代码；条目各字段与段成立合取在 2.3、2.5–2.10。2.13 的 E3D_Session 实测（改中间成员 POS、删中间成员）与本节源码结论冲突的行，按需求 5 第 5 条改记未坐实并记实测会话号与差异（回填于 `spamap.branch.recompute` 节）。
- 未坐实时另写：所作假设——（a）需求 5 第 1 条「紧邻的一个成员」按源码取「朝头方向第一个链上成员」；（b）2.13 实测将证实「改中间成员 POS」只动该成员的 Member_Entry、以及该成员与头向第一个链上成员的 Tube_Entry，必要时 Head_Entry。须用到它的输入类别：含非断点 ATTA 的分支树、队列模式提交（改成员属性而非增删）。反例见「反例」（待 2.13 与 6.7 回填）。

### `spamap.branch.recompute`

- 状态：待取证（任务 2.12 源码部分、2.13 E3D_Session 实测）
- 例程：`sub_10220F82`（`maplist/MLSADD`）@ `0x10220F82`、`sub_102208C7`（`maplist/VDEMPR`）@ `0x102208C7` 与 `sub_102FE99B` @ `0x102FE99B`（均在 Core3D_IDB）
- 须写出（需求 5 第 1–5 条）：Branch_Recompute_Rows——对需求 5 第 2 条所列每项改动，分 Member_Entry、Tube_Entry、Head_Entry 写「触发 / 不触发 / 未坐实」，范围限 `Itself`、`HeadwardNeighbour`、`OwnerHead`、`WholeTree` 的组合，每行注明函数地址与 `pseudocode.n` 行号范围；无出处或依赖未读完子例程的行记「未坐实」并写明缺什么证据；E3D_Session 实测（至少 3 个成员的 Branch_Tree 上 (a) 改中间成员 POS、(b) 删一个中间成员，各 `SAVEWORK`）与源码结论冲突的行改为「未坐实」，记实测会话号与差异
- Corpus 核对：不适用（重算行以源码与 E3D_Session 实测为据）；实测结果待 2.13 回填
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

## 反例

待取证；源码与 E3D_Session 实测的冲突行在 2.12、2.13 回填。

