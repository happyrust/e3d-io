# 取证：SPAMAP 分支树的管段——管框算术、连通判定

日期：2026-11-04
任务：write-path-phase-4-branch-spamap 2.1（骨架与首轮环境核查）；各节取证见 2.9、2.10
规则：spamap.branch.tube_box, spamap.branch.connect

> 按 `.kiro/specs/write-path-phase-4-branch-spamap/requirements.md` 需求 1 第 3、4、10–14 条与 `tools/ida/EVIDENCE_TEMPLATE.md` 写；交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-11-04-spamap-branch-tube.md`。
> 接 `docs/evidence/2026-10-03-spamap-branch-entries.md`（`sub_102FECE3`、`sub_102FE6A2`、`sub_1025B49F` 在那里标为未读）。
> `spamap.branch.tube_box` 节已由 2.9 读完（源码一级，Corpus 核对待 6.7 回填）；`spamap.branch.connect` 节仍为骨架，待 2.10。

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

## 结论

`spamap.branch.tube_box` 已由 2.9 读完（下）；`spamap.branch.connect` 仍为骨架，待 2.10。每节取证后按模板填 Corpus 核对（6.7 用候选跑出后回填）。

### `spamap.branch.tube_box`

- 状态：源码已读完，两个框函数由 Tube_Segment 得框的算术全部读出、可下结论；最终坐实 / 未坐实待 6.7 Corpus 核对回填（需求 1 第 13 条）。本节只坐实框函数如何用输入成框；输入本身（两端点、管径、类型、偏移）的取法见 2.6（`sub_102FD2BC`）、2.7（`sub_102FD9D7`）。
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

- Corpus 核对：待 6.7 回填（本任务不跑 Corpus）。
- 依赖与范围：框函数的输入——两端点与成员位姿来自 `sub_102FD2BC`（2.6）、管径 `v40` / 类型 `v30` / 偏移 `_340` / 另一截面尺寸 `v41` 来自 `sub_102FD9D7`（2.7）。本节读到的框算术与 Corpus 中 E3D 写的条目是否逐字相符待 6.7 回填；不符则按需求 1 第 13 条改记未坐实，并列不符个数与至少 1 个 refno。

### `spamap.branch.connect`

- 状态：待取证（任务 2.10）
- 例程：`sub_1025B49F` @ `0x1025B49F`（Core3D_IDB；7 处调用方）
- 须写出（需求 1 第 4 条）：比较的每个量（端点距离、方向、通径或其他）；每个量的阈值（十进制值与单位 mm / mm² / 无量纲）、运算符；各比较之间是且还是或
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

## 反例

待取证；各节的 Corpus 反例在 6.7 用候选跑出后回填。

