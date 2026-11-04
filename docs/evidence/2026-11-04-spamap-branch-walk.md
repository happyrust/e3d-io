# 取证：SPAMAP 分支树的走法——walk、ATTA 断点、HNGT 变体、段成立条件

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.2–2.5
规则：spamap.branch.walk, spamap.branch.atta_break, spamap.branch.hngt_variants, spamap.branch.tube_condition

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 5、7、8、10–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-walk.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`MPBXBR` 的入口、尾 / 头属性 hash 与成员 k = 0 的写法在那里已读到；本文须按行号重述并重新核对 xref，才能作 Confirmed 的出处）。
> 本文目前是骨架：「结论」各节状态为「待取证」，即尚未读到能下结论的程度，也尚未判为未坐实。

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

## 结论

骨架：四节均为「待取证」。每节列出须读的例程与须写出的项；取证后按模板改为「坐实」或「未坐实」，并填 Corpus 核对（6.7 用候选跑出后回填）。

### `spamap.branch.walk`

- 状态：源码已读完，走法、处理顺序、「上一点」初值、空成员表时的头管两端点与 Head_Entry 的写入 / 删除都可下结论；最终坐实 / 未坐实待 6.7 Corpus 核对回填（需求 1 第 13 条）。本节只定 `MPBXBR` 怎样走成员树、各条目何时写 / 删；条目各字段（框、端点、管径、类型、flags）与段成立合取的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）、2.9（框）、2.10（连通）、2.3（ATTA 断点）、2.5（段成立）。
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

- Corpus 核对：待 6.7 回填（本任务不跑 Corpus）。
- 依赖与范围：本节的走法与条目写 / 删时机只据 `MPBXBR` 的 Core3D 伪代码与 Core_IDB 导航 worker；条目各字段（框、端点、管径、类型、flags）的取法与段成立合取在 2.3–2.11。本节结论与 Corpus 中 E3D 写的条目（条数、k）是否逐字相符待 6.7 回填；不符则按需求 1 第 13 条改记未坐实，并列不符个数与至少 1 个 refno。

### `spamap.branch.atta_break`

- 状态：待取证（任务 2.3）
- 例程：`SPKBRK` @ `0x108E98FA`（Core3D_IDB；6 字节，算法所在待查）；`sub_102FC293` 待读 `pseudocode.n` = 85–91
- 须写出（需求 1 第 5 条）：ATTA 判为断点的条件，逐个比较量写属性名与 hash、阈值、运算符与且 / 或；非断点 ATTA 对「上一点」的影响（保持，或更新为哪个 P_Point）
- Corpus 核对：待 6.7 回填
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」

### `spamap.branch.hngt_variants`

- 状态：待取证（任务 2.4）
- 例程：`sub_102FC293` 中按 noun 分支的行（行号待读）
- 须写出（需求 1 第 7 条）：BRAN、HANG、LUG、SUPC、TRUNNI 各自的头属性、尾属性、成员管子规格属性（LSTU / LSRO）与头管规格属性（HSTU / HSRO）的属性名与 hash；与 BRAN 不同处写反编译行；LUG、SUPC、TRUNNI 写明 Corpus 实例数为 0、只以 E3D_IDB 坐实，并附 E3D_IDB 地址
- Corpus 核对：待 6.7 回填
- 未坐实时另写：所作假设；须用到它的输入类别；反例见「反例」

### `spamap.branch.tube_condition`

- 状态：待取证（任务 2.5）
- 例程：`sub_102FC293` 待读 `pseudocode.n` = 144–215、242–317；所依子例程 `sub_1025B49F` @ `0x1025B49F`（连通）、`sub_102FD9D7` @ `0x102FD9D7`（规格）
- 须写出（需求 1 第 4、5、8 条，需求 3 第 2、3、7 条）：段成立条件的完整合取（算管件、两端点取到、距离平方 ≥ 1 mm²、连通、规格取到）与头管条件，每项注明所在行与所依子例程节；「Branch_Owner 有条目 ⇔ Head_Entry 成立」是否成立
- Corpus 核对：待 6.7 回填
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

## 反例

待取证；各节的 Corpus 反例在 6.7 用候选跑出后回填。

