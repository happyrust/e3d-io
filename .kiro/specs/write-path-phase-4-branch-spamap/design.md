# Design Document

## Overview

第四期只做一件事：让 BRAN 与 `HNGT` 为真的 noun（HANG、LUG、SUPC、TRUNNI）的分支树，由 e3d-io 按 Core3D.dll `mapboxlib/MPBXBR` @ `0x102FC293` 的算法维护 SPAMAP 条目。完成的判据是 `docs/evidence/2026-10-03-spamap-branch-entries.md` 与 `docs/evidence/2026-10-03-spamap-coverage.md` 记下的 waiting 归零：Codec_Check `entries_k` 在 Corpus 各库最新会话 14 350、在 SPAMAP_Baseline（会话 640）2 642，第三期 Property 7 `spamap.coverage` 在 Corpus 2 060（BRAN 1 819、HANG 241）；归零的口径是「判定数 = 总数 − 目录不可达数，0 反例」（需求 4 第 3–5 条）。

D1–D5 取推荐默认（用户未改选）：

| # | 本设计采用的默认 | 唯一落点 |
|---|---|---|
| D1 | 成员 k = 0 框：闭式可算的情形自算，须目录几何集（GMRE / GMSE 原语）的由调用方给；Tube_Entry 与 Head_Entry 恒自算 | `src/spatial/branch/member_box.rs` 的 `BUILT_IN_MEMBER_CASES` |
| D2 | 调用方显式挂只读目录库：`Transaction::mount_catalogue`、CLI 与 Codec_Check 的 `--catalogue PATH`（可重复） | `src/spatial/branch/catalogue.rs` 的 `CatalogueSource` |
| D3 | 重算范围与 E3D_Core 相同，按 Branch_Recompute_Rows | `core_rules::branch_recompute_row` |
| D4 | 目录库改动不触发重算 | `CatalogueSource` 只在挂载时钉会话，Recompute_Set 不读它 |
| D5 | TTY_Gate 新增 Q16、Q16a–Q16e；另两个门只须不回归 | `tools/e3d/q16_gate.ps1`，由 `write_gate.ps1` 点源 |

设计沿用第三期的三条约束，并加一条：

1. 依赖 E3D_Core 行为的每一处都从 Rule_Registry（`src/core_rules.rs`）取规则，未坐实时统一走 D7 回退。
2. 每个 D# 依赖点只收在一个常量、枚举或模块里（上表「唯一落点」）。
3. 顺序：core 取证 → 读侧 → 写侧 → 真 E3D 门（需求 11 第 7、8 条）。写侧提交的父提交里须已有坐实该规则的 Phase_4_Evidence_Doc 与对应的读侧代码和测试。
4. 本期新增：requirements.md「`MPBXBR` 已知 / 待取证」表里标「待取证」的 8 项，在本设计中**只定接口与回退，不定算法**。它们各对应一个新规则槽，在 Phase_4_Evidence_Doc 坐实之前恒为 `Slot::Pending`。凡用到这些槽的计算都返回 `NeedsUnconfirmed`，写侧视同没有可用 World_AABB。本文出现的「两端 P 点」「管径」「连通」等量，算法一律以 Phase_4_Evidence_Doc 为准。

### 切片与依赖

```mermaid
flowchart TD
  E0["E0 core 取证：sub_102FD2BC · sub_102FD9D7 · sub_102FECE3 / sub_102FE6A2<br/>sub_1025B49F · SPKBRK · sub_102FE99B · 四个 HNGT noun · flags · MLSADD / VDEMPR<br/>需求 1、需求 5 第 1–5 条 → Phase_4_Evidence_Doc"]
  R0["R0 Rule_Registry 新增 11 条规则（全部 Pending）<br/>需求 1 第 12、14 条，需求 3 第 7 条"]
  R1["R1 CatalogueSource · DesignHost · Branch_Geometry_Reader<br/>需求 2"]
  R2["R2 Branch_Codec · 成员 Built_In_AABB 情形 · coverage 扩展<br/>需求 3"]
  R3["R3 Codec_Check --catalogue · 第三期 Property 7 扩展 · Corpus 归零<br/>需求 4"]
  G1{{"需求 11 第 7 条门槛：父提交已有 Evidence_Doc + 读侧代码与测试"}}
  W1["W1 Transaction::mount_catalogue · SpatialStage 带 CatalogueSource<br/>需求 6"]
  W2["W2 plan 接 Branch_Codec · Recompute_Set ⑧<br/>需求 5 第 6–10 条、需求 7"]
  W3["W3 e3d-write --catalogue · 报告<br/>需求 8"]
  Q["Q TTY_Gate Q16、Q16a–Q16e · 回归 · 文档<br/>需求 9、10"]
  E0 --> R0 --> R1 --> R2 --> R3 --> G1
  R0 -.->|槽先建，坐实一条填一条| R2
  G1 --> W1 --> W2 --> W3 --> Q
```

- R0 可以先于 E0 完成落地：新槽全部 `Pending`，`RuleSet::confirmed()` 的行为不变（`tests/core_rules_registry.rs` 断言）。
- E0 的每一项坐实后，按第三期惯例一次提交完成四件事：Phase_4_Evidence_Doc 节、实现类型加变体、`CONFIRMED` 填槽、`RULES` 改状态。
- R1–R3 都在 `src/spatial/` 与 `src/bin/e3d-descriptor.rs`，不在 `src/write/` 下，可先于门槛落地。Codec_Check 的输出就是 Phase_4_Evidence_Doc「Corpus 核对」所用的数（需求 1 第 9、13 条，需求 4）。
- W1–W3 改 `src/write/` 与 `src/bin/e3d-write.rs`，受门槛 G1 约束（需求 11 第 7、8 条）。W1 只加 API，本身不改写出字节；W2 是第一个非字节中性的写侧提交。
- 文档（需求 10 第 4–6 条）随 W3 与 Q 落地。需求 11 的不做项与触发条件记在 tasks 文档的 Spec_Ledger，本设计不展开。

### 已在需求中定下的三处

下面三处原是设计对需求的解读，现已写进 requirements.md，本设计按对应条款实现：

1. **未挂目录时的逐字节相同范围。** 只对三种批次与 0.5.0 逐字节相同：「要求」下的批次、「关闭」下的批次，以及 Recompute_Set 不含 Branch_Element 的批次（需求 6 第 2 条、需求 8 第 7 条、需求 10 第 8 条）。「跳过」下 Recompute_Set 含 Branch_Element 时，这些元素的旧条目被删去（需求 6 第 7 条、需求 7 第 6 条）；「要求」下同类批次仍被拒写、文件不变，拒写原因由 0.5.0 的 `MissingInput("the tube leaving it, …")` 改为「未挂目录」。两项变化记入 CHANGELOG（需求 10 第 4 条）。
2. **`set_aabb` 对 Branch_Owner 放宽。** 0.5.0 的 `Transaction::set_aabb` 对 IMAP 不是 1、5、7 的 noun 返回 `SpatialError::NotGeometric`，BRAN 与四个 `HNGT` noun 的 IMAP 都是 2。本期签名不变，对 Branch_Owner 改为成功、不用该值、在提交报告中列为「未使用的 World_AABB」（需求 7 第 4 条），并在 CHANGELOG 写明迁移方法（需求 10 第 3、4 条）。
3. **未坐实规则下的 Branch_Codec 输出。** 用 `RuleSet::candidates()` 时给出条目，并在 `relied_on` 中列出候选替代的规则名；用 `RuleSet::confirmed()` 时返回 `NeedsUnconfirmed(规则名)`。两种情况下 Transaction 都视该元素没有可用 World_AABB（需求 3 第 8 条）。

## Architecture

### 落点

| 位置 | 内容 | 理由 |
|---|---|---|
| `docs/evidence/YYYY-MM-DD-spamap-branch-*.md` | Phase_4_Evidence_Doc，按 `tools/ida/EVIDENCE_TEMPLATE.md` 写，交稿前跑 `tools/ida/check_evidence.ps1` | 需求 1、需求 5 第 1–5 条 |
| `src/core_rules.rs` | 新增 11 个 `RuleId`、`RULES` 行、`RuleSet` 槽、`candidate::Branch*` 函数类型、`branch_recompute_row` | Rule_Registry；读写两侧共用 |
| `src/spatial/branch/mod.rs` | `BranchTree`（一棵 Branch_Tree 的成员表与处理顺序）、值类型 | 新子模块，不在 `src/write/` 下（需求 2 第 4 条前提、需求 11 第 7 条） |
| `src/spatial/branch/catalogue.rs` | `CatalogueSource`：在 `DbSet` 上只读挂目录库、钉会话、解析目录引用 | D2 唯一落点；读侧与写侧共用 |
| `src/spatial/branch/design_host.rs` | `DesignHost`：设计侧元素的读取接口；为 `SpatialState` 实现适配器 | 让 `DbElementParamEnv` 能在 `EndState` 上求值（下文「DesignHost」） |
| `src/spatial/branch/geometry.rs` | Branch_Geometry_Reader：P_Point 世界位置、Tube_Segment 序列 | 需求 2 |
| `src/spatial/branch/member_box.rs` | 成员 k = 0 框的来源判定与 `BUILT_IN_MEMBER_CASES` | D1 唯一落点；需求 3 第 1、6 条 |
| `src/spatial/branch/codec.rs` | Branch_Codec：一棵 Branch_Tree 的 Branch_Entries | 需求 3 |
| `src/spatial/branch/check.rs` | Codec_Check 的分支项（五项计数、目录不可达清单） | 需求 4 |
| `src/spatial/codec.rs` | 新增 `SpamapCodec::encode_box`：给定 k、框与 flags 编一条条目 | 复用第三期已坐实的取整、Key0、桶规则（需求 3 第 5 条） |
| `src/spatial/rules.rs` | 坐实后的分支规则实现函数；`coverage_by_imap` 不改签名 | 与第三期同一处 |
| `src/spatial/candidates.rs` | 分支规则的候选（只给 Codec_Check 与测试） | 第三期惯例 |
| `src/db_param_env.rs` | `DbElementParamEnv` 的设计侧改由 `DesignHost` 承载；公开签名不变 | 需求 2 第 4 条：不另写表达式求值器 |
| `src/write/spamap/plan.rs`、`end_state.rs`、`mod.rs` | 分支元素改走 Branch_Codec；Recompute_Set ⑧；`SpatialStage.catalogue` | 写侧 |
| `src/write/transaction.rs` | `mount_catalogue`、`catalogues`；`set_aabb` 对 Branch_Owner 放宽 | 需求 6、需求 7 第 4 条 |
| `src/bin/e3d-descriptor.rs` | `spamap-check --catalogue PATH`（可重复）；新增只读子命令 `branch-geometry` | 需求 2 第 8、9 条与需求 4 的复现命令 |
| `src/bin/e3d-write.rs` | `--catalogue PATH`（可重复）、报告新增 `branch_entries` 与 `catalogues` | 需求 8 |
| `tools/e3d/q16_gate.ps1`、`q16_checks.ps1`、`q16_selfcheck.ps1`、`write_gate_ops/q16_*.json`、`write_gate.mac.template`、`write_gate_e3d_saves.mac.template` | Q16 组 | 沿用 Q13–Q15 的组织（`write_gate.ps1` 点源 `q13_gate.ps1`） |

### 读侧数据流

```mermaid
flowchart LR
  subgraph 设计侧
    S["SpatialState<br/>ReadState（某会话）或 EndState（本批结束状态）"]
  end
  subgraph 目录侧
    C["CatalogueSource<br/>DbSet，每库钉在挂载时的最新会话"]
  end
  S --> T["BranchTree::of(owner)<br/>成员表、处理顺序（尾 → 头）"]
  S --> H["DesignHost 适配器"]
  C --> P["目录链解析<br/>SPRE → … → PTSE；LSTU / LSRO / HSTU / HSRO → …"]
  H --> E["DbElementParamEnv（设计 = DesignHost，目录件 = DbElement）"]
  P --> E
  E --> X["catalogue_pml::evaluate_words · axis_spec::direction"]
  X --> PP["P_Point（局部）"]
  S --> F["ChainComposer（aabb.compose / aabb.ori_form）→ 成员 WorldFrame"]
  PP --> W["P_Point（WORL）"]
  F --> W
  W --> G["Branch_Geometry_Reader：Tube_Segment 序列"]
  T --> G
  G --> BC["Branch_Codec：Member_Entry / Tube_Entry / Head_Entry"]
  MB["member_box：Given · BuiltIn · PointBox · 须调用方给"] --> BC
  BC --> K["SpamapCodec::encode_box（spamap.rounding / key0 / short_axis / zero_extent / bucket / word_sign）"]
```

- 设计侧只经 `SpatialState` 读。读侧核对用 `ReadState`，写侧用 `EndState`，所以 Corpus 上核对过的同一段代码就是写侧用的代码。第三期 `SpamapCodec` 与 `BuiltInAabb` 也是这样安排的。
- 目录侧只经 `CatalogueSource` 读。设计库本身不挂进 `CatalogueSource`：设计侧的状态必须来自 `SpatialState`，否则写侧会读到上一会话而不是本批结束状态。
- 成员的世界系用第三期已坐实的 `ChainComposer`（`aabb.compose`、`aabb.ori_form`、`aabb.arithmetic`）。`MPBXBR` 是否也这样组合位姿、P_Point 的局部坐标取在哪个标架，由 `spamap.branch.member_box` 坐实，并由需求 2 第 8 条的 E3D_Session P 点查询独立核对。在坐实之前，P_Point 世界位置只作诊断输出（`branch-geometry` 子命令），不进入任何条目。

### 写侧数据流

```mermaid
flowchart TD
  A["Transaction::stage：与第三期相同，直至 EndState"] --> B{"Spatial_Policy"}
  B -->|关闭| Z["不读表、不读目录、不分配页（与 0.5.0 相同）"]
  B -->|要求 / 跳过| RS["Recompute_Set ①–⑦（第三期）"]
  RS --> R8["⑧ Branch_Recompute_Rows：按 (refno, 条目种类) 收入"]
  R8 --> GT["按 Branch_Owner 分组成 Branch_Tree<br/>（EndState 下；删除与换出按上一会话）"]
  GT --> NC{"已挂 CatalogueSource？"}
  NC -->|否| MI["树上须用目录的元素：MissingAabb（未挂目录）"]
  NC -->|是| BCo["Branch_Codec（RuleSet::confirmed）"]
  BCo --> TE["每元素每 k：写入条目 / 删去 / 保留旧值"]
  RS --> NB["非分支元素：第三期路径（给值 → Built_In_AABB → Codec）"]
  TE --> ED["编辑集：按 (refno, k) 删旧插新"]
  NB --> ED
  MI --> POL{"要求：拒整批<br/>跳过：删旧不登记、列入 skipped"}
  ED --> CoW["rewrite_table::<7>，页序与第三期相同"]
```

- 分支元素与非分支元素在 plan 中分两条路，在编辑集处汇合。编辑集仍是「先全部删、再全部插」，CoW、建表、页序、记录项补丁都沿用第三期，不改。
- Branch_Element 的判定：noun 满足 `rules::records_its_members`（Branch_Owner），或其 owner 的 noun 满足它（Branch_Member）。第三期 `plan.rs` 的 `geometric(noun)` 只认 IMAP 1、5、7，所以 IMAP 不是这三个的成员会被漏掉，Branch_Owner 自身（IMAP 2）也会被漏掉。本期在 `geometric` 之前先判 Branch_Element，与 `rules::coverage_by_imap`「成员不看 IMAP」一致。
- 只有至少一个 Branch_Element 进了 Recompute_Set，才调用 Branch_Codec 并读目录。所以不含分支元素的批次，在挂与不挂目录时写出的字节都与 0.5.0 相同（需求 6 第 9 条、需求 10 第 8 条）。

### Recompute_Set ⑧ 的粒度

第三期的 Recompute_Set 以 refno 为单位：一个元素进集，就删去它的全部旧条目，插入它的全部 Target_Entries。需求 5 第 1、2 条要求对 Member_Entry、Tube_Entry、Head_Entry 分别写明是否重算，`sub_102FE99B` 也可能只重记某个成员的某一种条目。因此 ⑧ 以 `(refno, EntryKind)` 为单位：

- 经 ①–⑦ 进集的 Branch_Element，其全部条目种类都进集。成员是 Member + Tube，Branch_Owner 是 Head。
- 经 ⑧ 进集的，只收 Branch_Recompute_Rows 该行「触发」或「未坐实」的那几种。
- 编辑集按 `(refno, k)` 计算：k = 0 对应 Member，k = 1 对应 Tube 与 Head。只删、只插进集的那几个 k，其余 k 的旧条目原样保留。
- 需求 7 第 2 条的模型性质据此按 `(refno, k)` 表述：新会话条目 = 上一会话中 `(refno, k)` 不在 ⑧∪①–⑦ 展开集里的条目 ∪ 展开集里各 `(refno, k)` 的目标条目。不含分支元素时，这个表述与第三期 Property 9 相同。

### D7 回退

| 依赖的规则 | 未坐实时的行为 |
|---|---|
| `spamap.branch.walk`、`member_box`、`tube_spec`、`tube_box`、`tube_condition`、`connect`、`atta_break`、`flags`、`hngt_variants` | Branch_Codec 对用到它的 Branch_Element 返回 `NeedsUnconfirmed(规则名)`；写侧视为没有可用 World_AABB，原因附规则名，交 Spatial_Policy（需求 3 第 8 条、需求 7 第 5、6 条） |
| `spamap.branch.recompute`（Branch_Recompute_Rows 的某一行） | 该行按「触发」处理，范围取整棵 Branch_Tree 的三种条目（需求 5 第 6 条）。这比 E3D_Core 可能的范围大；重写出的值若与旧值相同，净编辑为空，不改表 |
| `spamap.branch.queue`（`sub_102FE99B`） | 与 `spamap.branch.recompute` 未坐实时相同 |
| 成员 k = 0 框是否闭式可算（`spamap.branch.member_box`） | 不纳入 `BUILT_IN_MEMBER_CASES`。调用方给了框就用给的；没给时为 MissingInput（成员框须调用方给出） |
| 「Branch_Owner 有条目 ⇔ Head_Entry 成立」（`spamap.coverage` 的分支部分，依 `spamap.branch.tube_condition`） | 第三期 Property 7 对 Branch_Owner 仍记 `waiting` |

检查沿用第三期两层：编译期 `const` 断言「槽不是 `Pending` ⇒ `RULES` 中为 Confirmed」；`tests/core_rules_registry.rs` 断言规则名唯一、Confirmed 规则的出处文件存在且「结论」节含规则名、`src/write/` 下不出现 `candidates`。本期另加一条：Phase_4_Evidence_Doc 中每个标为「未坐实」的项，在 `RULES` 中都有一条状态为 `Unconfirmed` 的规则，其 `evidence` 字段指向该文档（需求 1 第 14 条）。

## Components and Interfaces

### Phase_4_Evidence_Doc 与取证范围

取证经 `tools/ida/ib.ps1`（`--target-idb D:\ida_scratch\plant3\Core3D.dll.i64`）。「环境」节记首末两次 SHA-256、IDA 版本、40 位 HEAD 与 `check_xrefs.ps1` 结果（需求 1 第 10、11 条），其余格式同第三期。每个待取证项产出一节，节名就是规则名，Rule_Registry 的 `evidence` 字段写 `path#规则名`：

| 节（规则名） | 读的例程 | 须写出的结论（需求条款） | 坐实后用在 |
|---|---|---|---|
| `spamap.branch.walk` | `MPBXBR` n = 68–82、92–96、242–317 | 尾属性、走法、是否下探后代、空成员表时的头管两端点（1.8） | `BranchTree`、Head_Entry 段 |
| `spamap.branch.member_box` | `sub_102FD2BC` @ `0x102FD2BC`；`MPBXBR` n = 116–136 | 成员框、两端点取哪两个 P_Point、取位置 / 方向 / 通径的哪几项、目录链每一跳、`MBXPOI` 点框条件（1.1） | `geometry.rs` 端点、`member_box.rs` |
| `spamap.branch.tube_spec` | `sub_102FD9D7` @ `0x102FD9D7` | 类型、管径（外径或通径）、取自哪个元素的哪个属性或参数、目录链（1.2） | Tube_Segment 的管径与类型 |
| `spamap.branch.tube_box` | `sub_102FECE3` @ `0x102FECE3`、`sub_102FE6A2` @ `0x102FE6A2` | 每步算式、浮点宽度、常数的十进制值与原始字面量（1.3） | Tube_Entry、Head_Entry 的框 |
| `spamap.branch.connect` | `sub_1025B49F` @ `0x1025B49F` | 比较量、阈值、运算符、且 / 或（1.4） | 段成立条件 |
| `spamap.branch.atta_break` | `SPKBRK`；`MPBXBR` n = 85–91 | ATTA 断点条件、非断点 ATTA 对「上一点」的影响（1.5） | 走成员 |
| `spamap.branch.tube_condition` | `MPBXBR` n = 144–215、242–317 | 段成立条件的完整合取（含已知的「距离平方 ≥ 1 mm²」）与头管条件 | 段成立、Head_Entry、coverage |
| `spamap.branch.queue` | `sub_102FE99B` @ `0x102FE99B`；`VDEMPR` n = 44–49 | 队列模式下哪些成员的哪种条目重记（1.6） | Recompute_Set ⑧ |
| `spamap.branch.recompute` | `MLSADD` @ `0x10220F82`、`VDEMPR` @ `0x102208C7`；E3D_Session 实测 | Branch_Recompute_Rows（5.1–5.5） | `branch_recompute_row` |
| `spamap.branch.hngt_variants` | `MPBXBR` 中按 noun 分支的行；E3D_IDB 中的地址 | BRAN、HANG、LUG、SUPC、TRUNNI 各自的头、尾、成员规格、头管规格属性（1.7） | `BranchTree` 的属性表 |
| `spamap.branch.flags` | `sub_102FD2BC`、`sub_102FD9D7` 的 flags 出口 | 每一位的来源；Corpus 各 Spatial_Flags 值按 k 的计数与复现命令（1.9） | Branch_Entries 的值字 6 |

- 已知项（入口、尾属性 hash、成员 k = 0「有效 = −1」、BRAN 无 k = 0、头属性 hash）出自 `2026-10-03-spamap-branch-entries.md`。它们仍要在 `spamap.branch.walk` 一节按行号重述并重新核对 xref，才能作为 Confirmed 的出处（需求 1 第 14 条要求出处是 Phase_4_Evidence_Doc）。
- 某项读不到能下结论的程度，或与 Corpus 中 E3D 写的条目有 1 处或以上不符时，标为「未坐实」，写明假设、输入类别、反例个数与至少 1 个 refno，对应规则保持 `Unconfirmed`（需求 1 第 12、13 条）。
- `spamap.branch.recompute` 的 E3D_Session 实测（需求 5 第 4 条）由 `tools/e3d/spamap_probe.ps1` 新增的分支模式驱动：在一个至少 3 个成员的 Branch_Tree 上做 (a) 改中间成员的 POS 并 `SAVEWORK`，(b) 删一个中间成员并 `SAVEWORK`。用 `e3d-descriptor spamap --refno` 逐条比较前后两会话。实测与源码结论冲突时，以实测为准，该行记为「未坐实」（需求 5 第 5 条）。

### Rule_Registry（`src/core_rules.rs`）

```rust
pub enum RuleId {
    // …第三期 30 个不变…
    SpamapBranchWalk,           // "spamap.branch.walk"
    SpamapBranchMemberBox,      // "spamap.branch.member_box"
    SpamapBranchTubeSpec,       // "spamap.branch.tube_spec"
    SpamapBranchTubeBox,        // "spamap.branch.tube_box"
    SpamapBranchTubeCondition,  // "spamap.branch.tube_condition"
    SpamapBranchConnect,        // "spamap.branch.connect"
    SpamapBranchAttaBreak,      // "spamap.branch.atta_break"
    SpamapBranchFlags,          // "spamap.branch.flags"
    SpamapBranchHngtVariants,   // "spamap.branch.hngt_variants"
    SpamapBranchQueue,          // "spamap.branch.queue"
    SpamapBranchRecompute,      // "spamap.branch.recompute"
}
impl RuleId { pub const ALL: [RuleId; 41]; }   // 0.5.0 为 [RuleId; 30]，见下文兼容

pub struct RuleSet {
    // …第三期槽不变…
    pub(crate) branch_walk: Slot<BranchWalk, candidate::BranchWalk>,
    pub(crate) branch_member_box: Slot<BranchMemberBox, candidate::BranchMemberBox>,
    pub(crate) branch_tube_spec: Slot<BranchTubeSpec, candidate::BranchTubeSpec>,
    pub(crate) branch_tube_box: Slot<BranchTubeBox, candidate::BranchTubeBox>,
    pub(crate) branch_tube_condition: Slot<BranchTubeCondition, candidate::BranchTubeCondition>,
    pub(crate) branch_connect: Slot<BranchConnect, candidate::BranchConnect>,
    pub(crate) branch_atta_break: Slot<BranchAttaBreak, candidate::BranchAttaBreak>,
    pub(crate) branch_flags: Slot<BranchFlags, candidate::BranchFlags>,
    pub(crate) branch_hngt_variants: Slot<BranchHngtVariants, candidate::BranchHngtVariants>,
    pub(crate) branch_queue: Slot<BranchQueue>,
    pub(crate) branch_recompute: Slot<BranchRecompute>,
}
```

- 11 个实现类型（`BranchWalk` …）一开始都是**空枚举**。按第三期惯例，坐实一条才加一个变体，变体的文档注释指向 `src/spatial/rules.rs` 中的实现函数。`CONFIRMED` 与 `NOTHING_CONFIRMED` 中这 11 个槽都是 `Slot::Pending`。
- `candidate::Branch*` 是函数类型，参数只用 `src/spatial/branch/` 的值类型（Data Models）和 `&dyn SpatialState`，不含 `src/write/` 的类型。下面只列形状。参数的语义（哪个 P 点、哪个阈值）由取证定，所以签名只收「能用到的全部输入」，不预设算法：

```rust
pub type BranchWalk = fn(owner: RefNo, state: &dyn SpatialState) -> Result<Option<WalkPlan>, UndecodableAttr>;
pub type BranchMemberBox = fn(member: &MemberInputs<'_>) -> Option<MemberGeometry>;
pub type BranchTubeSpec = fn(spec: &SpecInputs<'_>) -> Option<TubeSpec>;
pub type BranchTubeBox = fn(segment: &SegmentEnds, spec: &TubeSpec) -> Option<[f64; 6]>;
pub type BranchConnect = fn(previous: &PPoint, this: &PPoint) -> Option<bool>;
pub type BranchAttaBreak = fn(atta: RefNo, state: &dyn SpatialState) -> Result<Option<bool>, UndecodableAttr>;
pub type BranchTubeCondition = fn(facts: &SegmentFacts) -> Option<Result<(), SegmentFailure>>;
pub type BranchFlags = fn(kind: EntryKind, member: Option<&MemberGeometry>, spec: Option<&TubeSpec>) -> Option<u32>;
pub type BranchHngtVariants = fn(noun: u32) -> Option<BranchAttrs>;
```

  `None` 表示「候选不覆盖这一情形」，与第三期 `Walk::need` 的约定一致，计为该规则 pending。坐实后若发现某项要的输入不在签名里，就改签名（这些类型是 `#[doc(hidden)]` 的 `candidate` 模块，不属公开面）。
- `branch_queue` 与 `branch_recompute` 只有坐实形态，没有候选，与第三期 `recompute` 相同。对外经函数取用：

```rust
pub enum EntryKind { Member, Tube, Head }
pub enum BranchChange {
    MemberAttr { attr: u32 },       // Branch_Member 的属性（POS、ORI、SPRE、LSTU / LSRO、ARRI、LEAV 及 spamap.recompute 的其他重算属性）
    OwnerAttr { attr: u32 },        // Branch_Owner 的 HPOS、HDIR、HBOR、HSTU / HSRO、TPOS、TDIR、TBOR、LHEA、LTAI 等
    MemberInserted, MemberDeleted, MemberReordered, MovedIn, MovedOut,
    OwnerPose,                      // Branch_Owner 的 POS / ORI
    AncestorPose,                   // Branch_Owner 祖先的 POS / ORI
}
pub enum Scope { Itself, HeadwardNeighbour, OwnerHead, WholeTree }
pub struct BranchRow { pub member: (Trigger, Vec<Scope>), pub tube: (Trigger, Vec<Scope>), pub head: (Trigger, Vec<Scope>) }
/// `spamap.branch.recompute` 与 `spamap.branch.queue` 都坐实前，每行三种条目都为
/// (Trigger::Unconfirmed, [WholeTree])。
pub fn branch_recompute_row(owner_noun: u32, change: BranchChange) -> BranchRow;
```

- `Scope` 的四个取值来自需求 5 第 1 条，取证只能在这四种里组合；若取证读出别的范围，先改需求。
- 兼容：`RuleId` 已标 `#[non_exhaustive]`，加变体不破坏下游。`RuleId::ALL` 的类型由 `[RuleId; 30]` 变为 `[RuleId; 41]`，是公开常量的类型变化，在 CHANGELOG 写明迁移方法：按切片 `&RuleId::ALL[..]` 使用（需求 10 第 3 条所列例外）。落地前先在 Downstream_Crates 中搜对 `RuleId::ALL` 长度的依赖，搜到即先停下取得用户确认（需求 10 第 3、7 条）。`EntryKind`、`BranchChange`、`Scope`、`BranchRow` 新建时标 `#[non_exhaustive]`。

### CatalogueSource（`src/spatial/branch/catalogue.rs`）

```rust
pub struct CatalogueSource {
    set: Arc<DbSet>,                // DbSet::new(attlib)，与设计侧分开
    mounts: Vec<CatalogueMount>,    // 挂载顺序
}
#[non_exhaustive]
pub struct CatalogueMount { pub path: PathBuf, pub canonical: PathBuf, pub dbno: u32, pub sesno: u32 }

impl CatalogueSource {
    pub fn new(schema: &SchemaPack) -> Result<Self, CatalogueMountError>;
    /// 规范化后同一路径已挂时返回已有的那一项，不重开（需求 6 第 1 条）。
    pub fn mount(&mut self, path: impl AsRef<Path>) -> Result<&CatalogueMount, CatalogueMountError>;
    pub fn mounts(&self) -> &[CatalogueMount];
    /// 解析一条目录引用：落在已挂库中且存在时返回句柄，否则返回断点。
    pub fn element(&self, from: RefNo, attr: &'static str, target: RefNo) -> Result<DbElement, CatalogueUnreachable>;
}
```

- 挂载以 `DbSet::add_db(DbFilePin { file, template, db_type, sesno: None })` 完成。`sesno: None` 时，`DbSet` 在开库那一刻解析一次最新会话，此后在池的生命周期内冻住（`src/db_element.rs` 的 `DbFilePin` 注释）。这就是需求 6 第 4 条「记下挂载时的最新会话号」，之后目录库被别的进程改动也不换会话（D4）。
- `template`：读文件描述符得到库类型，再按 `db_element::template_file_for` 在 SchemaPack 的模板目录中取 `*vir.dat`。取不到时报「无法作为 E3D 3.1 库打开」。
- 只读：`DbSet` 经 `ReadOnlyEngine` 开库，不创建任何文件。需求 6 第 3 条、需求 2 第 10 条、需求 4 第 1 条由测试比对挂载前后的文件 SHA-256、长度与目录清单来断言。
- `CatalogueMountError` 的种类与需求 6 第 6 条一一对应：`NotFound { path }`、`NotOpenable { path, detail }`、`SameAsDesign { path }`。`SameAsDesign` 由 `Transaction::mount_catalogue` 比较规范化路径后给出；`CatalogueSource` 本身不知道设计库。同一个 `CatalogueSource` 的第二次及以后的 `mount` 用首次 `new` 所给 SchemaPack 的 attlib。
- 目录链：`element` 只解析一跳。整条链（如 `SPRE → SPCO.CATR → SCOM.PTRE`）由 Branch_Geometry_Reader 按 `spamap.branch.member_box` / `tube_spec` 坐实的跳法逐跳调用。每一跳失败都给出 `CatalogueUnreachable`，写明起点 refno、属性名、引用值与断因（Data Models），对应需求 2 第 5 条、需求 4 第 9 条。坐实之前，链的跳法由候选给出，只在 Codec_Check 与测试中用。

### DesignHost（`src/spatial/branch/design_host.rs`、`src/db_param_env.rs`）

需求 2 第 4 条要求 P_Point 的距离、坐标与通径都经 `DbElementParamEnv` 与 `catalogue_pml` 现有的求值得出。`DbElementParamEnv` 的设计侧现在是 `Option<DbElement>`，而 `DbElement` 读的是已提交的会话；写侧要的却是本批结束状态（`EndState`）。

做法：把 `DbElementParamEnv` 对设计侧元素的读取收成一个 crate 私有 trait，`DbElement` 与 `SpatialState` 适配器各实现一份：

```rust
pub(crate) trait DesignHost {
    fn refno(&self) -> RefNo;
    fn noun_name(&self) -> Option<String>;                                  // element_type
    fn attribute(&self, name: &str) -> Result<Option<DescriptorValue>, DbElementError>;
    fn number(&self, name: &str, env: &dyn ParamEnv) -> Result<AttributeNumber, DbElementError>; // get_number
    fn attribute_names(&self) -> Result<Vec<String>, DbElementError>;
    fn uda_by_key(&self, key: u32) -> Result<Option<DescriptorValue>, DbElementError>;
    fn reference(&self, name: &str) -> Result<Option<RefNo>, DbElementError>;  // get_element 的 refno
    fn owner(&self) -> Result<Option<RefNo>, DbElementError>;
}
pub(crate) struct StateDesignHost<'s> { state: &'s dyn SpatialState, refno: RefNo, templates: … }
```

- `DbElementParamEnv` 的 `design` 字段改为 `Option<Box<dyn DesignHost + '_>>`（私有字段）。`new`、`design_only`、`catalogue_only` 等公开构造函数签名不变，内部把 `DbElement` 装箱。新增 crate 私有构造 `with_design_host`。trait 的方法清单按 `src/db_param_env.rs` 中对 `self.design` 的全部调用（`attribute`、`get_number`、`get_element`、`element_type`、`attribute_names`、`uda_by_key`，`selection_answers` 与 `related_element` 的 owner 上溯）定。实现时以 `rg "self\.design" src/db_param_env.rs` 的结果核对，漏一处则编译不过。
- 跨到别的元素（`get_element("CREF")`、owner 上溯）时，`StateDesignHost` 仍在同一个 `SpatialState` 上取元素；目标在目录库时交给 `CatalogueSource`。
- `StateDesignHost::number` 对存值返回 `Stored`。设计元素在显式流中存表达式的情形（`DbElement::get_number` 的 `Evaluated` 分支），适配器经同一个 `catalogue_pml::evaluate_words` 求值，表达式字取自 `SpatialState::attr` 对负 hash 的读取。读不到时返回 `NotEvaluable`，最终成为需求 2 第 6 条的错误，不猜值。
- 等价性由性质测试守住（Property 3）：同一会话上，`StateDesignHost(ReadState)` 与 `DbElement` 作设计侧，对同一目录件求出的 P_Point 逐位相同。

### Branch_Geometry_Reader（`src/spatial/branch/geometry.rs`）

```rust
pub struct BranchGeometry<'r> { rules: &'r RuleSet, catalogue: &'r CatalogueSource, composer: &'r dyn FrameComposer }

impl BranchGeometry<'_> {
    /// 需求 2 第 1 条：成员两端的 P_Point（WORL）。
    pub fn member_ends(&self, state: &dyn SpatialState, member: RefNo) -> Result<MemberEnds, BranchGeometryError>;
    /// 需求 2 第 2、3 条：按 MPBXBR 处理顺序的 Tube_Segment 序列。
    pub fn segments(&self, state: &dyn SpatialState, owner: RefNo) -> Result<Vec<TubeSegment>, BranchGeometryError>;
    /// 不依赖任何分支规则：成员第 `number` 个 P_Point（WORL），供需求 2 第 8 条对 E3D 的 P 点查询。
    pub fn p_point(&self, state: &dyn SpatialState, member: RefNo, number: i32) -> Result<PPoint, BranchGeometryError>;
}
```

- `p_point` 的组成部分都已在仓内：经 `CatalogueSource` 走到 PTSE；按 `NUMB` 选点；位置与通径用 `catalogue_pml::evaluate_words`（或 `catalogue_expr::evaluate_words`，看存储形式）求；方向用 `axis_spec::direction` 或 `direction_spec::direction`；最后乘成员 `WorldFrame`。它不依赖新规则，所以能先落地，先用需求 2 第 8 条的 E3D_Session 查询核对（见 Testing Strategy「E3D 核对」）。PTSE 成员 noun 的覆盖范围（PTAX、PTCA、PTMI、PTPOS 等）以 Corpus 中 Branch_Member 实际引用到的为准；没覆盖到的 noun 返回 `Unevaluable`。
- `member_ends` 取哪两个 P_Point（ARRI / LEAV 或其他）由 `spamap.branch.member_box` 定；`segments` 的走法、ATTA 判断、上一点更新、成立条件由 `walk`、`atta_break`、`connect`、`tube_condition`、`tube_spec`、`hngt_variants` 定。任一所需槽为 `Pending` 时返回 `BranchGeometryError::NeedsUnconfirmed(规则名)`，不返回部分结果。
- 一棵树中某个元素目录不可达时，按需求 2 第 5 条返回处理顺序上第一个目录不可达元素的错误。Branch_Codec 需要「其余元素照常」（需求 3 第 9 条），所以 Branch_Codec 不调用 `segments`，而是调用 crate 私有的 `segments_partial`。它对每段单独给出 `Result`，`segments` 是它「首错即返」的包装，两者共用同一个走法。
- 角色校验：`member_ends` 的参数不是 Branch_Member、`segments` 的参数不是 Branch_Owner 时，返回 `NotBranchMember` / `NotBranchOwner { refno, noun }`（需求 2 第 7 条）。
- 只读、确定：不缓存跨调用的可变状态，同一输入重复调用逐位相同（需求 2 第 1 条，Property 1）。

### 成员 k = 0 框（`src/spatial/branch/member_box.rs`，D1）

```rust
/// 成员 k = 0 框由 e3d-io 自算的情形；每项附规则名与 Evidence_Doc 节。
/// D1 的唯一落点：备选 A 往这里加目录几何集原语，备选 B 清空它。坐实前为空。
pub const BUILT_IN_MEMBER_CASES: &[MemberCase] = &[];

pub enum MemberBox {
    Given(WorldAabb),            // 调用方给的（需求 7 第 3 条，优先于自算）
    BuiltIn(WorldAabb, MemberCase),
    PointBox([f64; 3]),          // MBXPOI：成员世界原点的点框（需求 3 第 1 条）
    NeedsCaller,                 // 须调用方给而未给 → MissingInput「成员框须调用方给出」
    NeedsUnconfirmed(Vec<RuleId>),
}
pub fn member_box(rules: &RuleSet, inputs: &MemberInputs<'_>, given: Option<&WorldAabb>) -> MemberBox;
```

- 判定顺序：先看可用的调用方给值；再看 `spamap.branch.member_box` 坐实的 `MBXPOI` 条件，成立时取点框（世界原点由 `ChainComposer` 求）；再看是否属于 `BUILT_IN_MEMBER_CASES`；都不是时为 `NeedsCaller`。
- `MBXPOI` 点框是否算「闭式可算」：`MBXPOI` 取的是元素原点，只用成员属性与位姿，按 D1 的定义属于自算，所以写进 `BUILT_IN_MEMBER_CASES`，并在 Spec_Ledger 记为一项（需求 3 第 6 条）。但它何时触发由 `sub_102FD2BC` 定，坐实前不启用。
- 按 D1 推荐默认，凡 `sub_102FD2BC` 须用目录几何集原语求框的成员，都要调用方给框。这类成员在 Corpus 中有多少个，由 Phase_4_Evidence_Doc 的 Corpus 计数给出（本设计不估计）。这个数决定调用方的负担，取证后若数目大，可回头改选 D1 备选 A。
- 给在 Branch_Owner 上的框不使用，列入 `unused_aabb`，注明「Branch_Owner 没有 k = 0 条目」（需求 7 第 4 条）。

### Branch_Codec（`src/spatial/branch/codec.rs`、`src/spatial/codec.rs`）

```rust
pub struct BranchCodec<'r> { rules: &'r RuleSet, geometry: BranchGeometry<'r>, codec: SpamapCodec<'r> }

impl BranchCodec<'_> {
    /// 一棵 Branch_Tree 的 Branch_Entries。`given` 是调用方按成员给的 World_AABB。
    pub fn encode_tree(&self, state: &dyn SpatialState, owner: RefNo,
                       given: &dyn Fn(RefNo) -> Option<WorldAabb>) -> Result<BranchEncoded, CodecError>;
}

impl SpamapCodec<'_> {
    /// 新增：一条条目（给定 k、毫米框、flags），走 rounding → word_sign → short_axis
    /// → zero_extent → bucket → key0；不经 entries_k 与 flags 规则。
    pub fn encode_box(&self, refno: RefNo, k: u32, aabb: &WorldAabb, flags: u32) -> Result<Result<SpamapEntry, Vec<RuleId>>, CodecError>;
}
```

- 条数与 k（需求 3 第 1–3、11 条）：每个 Branch_Member 恰有一条 Member_Entry（k = 0），框取到与否都写，与 `MBXGO` 的「有效 = −1」一致。每个 Branch_Member 的 Tube_Entry（k = 1）只在段成立时写，不成立时该元素的 k = 1 处置为 `Remove`。Branch_Owner 只有 Head_Entry（k = 1），成立时写，不成立时为 `Remove`。Branch_Owner 从不产生 k = 0。成员表为空时只判 Head_Entry。
- 框到条目：三种条目都经 `encode_box`，所用规则全是第三期已坐实的 `spamap.rounding`、`key0`、`short_axis`、`zero_extent`、`bucket`、`word_sign`（需求 3 第 5 条）。flags 由 `spamap.branch.flags` 给出。
- 「框取不到时也写 k = 0」：`MBXGO` 第六参为 −1 时，框无效的条目也写入。本设计不预设「无效框」在 7 个值字里写成什么：`sub_102FD2BC` 的 flags / 框出口坐实之前，这种情形返回 `NeedsUnconfirmed([spamap.branch.member_box])`。
- 目录不可达（需求 3 第 9 条）：该元素为 `BranchMissing::Catalogue(..)`。Tube_Segment 用到它 P_Point 的相邻元素（按 `spamap.branch.walk` 坐实的「上一点」关系）也是同一个缺失。树上其余元素照常给出。
- 返回值逐元素、逐 k（Data Models 的 `BranchEncoded`），写侧据此按 `(refno, k)` 构造编辑集，Codec_Check 据此按五项计数。
- 内部分两步：`facts`（调 Branch_Geometry_Reader 与 `member_box`，得出每个元素的 `ElementFacts`：两端点、段成立与否、成员框来源、缺失输入）与 `assemble`（纯函数，由 `ElementFacts` 序列定出每个元素每个 k 的处置，再调 `encode_box`）。条数、k、删除标记与缺失的传播都在 `assemble` 里，可以不读任何库文件做性质测试（Property 6、8、9）。
- 固定样例（需求 3 第 10 条）：Phase_4_Evidence_Doc 选定会话 640 中 `ams8000_0001` 一个有 Head_Entry 的 E3D_Authored_Element BRAN（该库 563 个 BRAN 中 3 个有条目，取其一），把 refno 与期望的全部条目写入文档，并作为 `tests/spamap_branch_codec_real.rs` 的固定样例。不符时报第一条不同条目的键与成员 refno。

### `spamap.coverage` 的分支部分

`rules::coverage_by_imap` 签名不改，对 Branch_Owner 仍返回 `None`。需要目录时用新的读侧函数：

```rust
pub fn coverage_with_branches(refno: RefNo, state: &dyn SpatialState, branch: &BranchCodec<'_>) -> Result<Option<bool>, CodecError>;
```

非 Branch_Owner 时直接用 `coverage_by_imap` 的答案；是 Branch_Owner 时，`spamap.branch.tube_condition` 坐实后答「Head_Entry 成立」，未坐实时答 `None`（需求 3 第 7 条后半、需求 4 第 5 条）。

### Codec_Check（`src/spatial/branch/check.rs`、`e3d-descriptor spamap-check`）

- 命令行新增 `--catalogue PATH`，可重复，每次一个目录库路径。挂载在任何核对之前完成；任一路径挂不上就以非零退出码结束，打印路径与原因（不存在 / 不可读 / 非目录库），不打印报告（需求 4 第 1、2 条）。不给 `--catalogue` 时，分支项全部记 `waiting`，原因是「未挂目录」，其余输出与 0.5.0 相同。
- 每库输出新增 `branch` 节（需求 4 第 9 条），复用第三期的 `Item`：`entries_k`（分支元素的条数与 k）、`tube`、`head`、`member_built_in`、`member_given`，各有 `agree` / `total` / `waiting` 与前 100 个反例；`catalogue_unreachable`：个数，以及按 refno 升序的前 100 个，每个附所断的引用属性名。目录不可达的元素不计入任何一项。
- `member_given`（需求 4 第 8 条）：用盘上该成员 k = 0 条目的 6 个值字（经 `spamap.word_sign` 解码，再除以 10 换成毫米）作为调用方给的框编码，核对 Key0 与 flags。
- E3D_Authored_Element 与剔除清单的口径同第三期（`Authors`、需求 4 第 17 条）。
- `tests/spamap_coverage_real.rs` 的第三期 Property 7 改用 `coverage_with_branches`，目录集合取 Phase_4_Evidence_Doc「复现命令」节所列（`D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000` 下的 `ams5052_0001`、`ams7351_0001` 等，以文档为准），样本缺失时经 `common::missing` 报 skip。
- 确定性（需求 4 第 12 条）：输出只含按键或 refno 排序的集合，不含时间与绝对临时路径。在同一提交上运行两次，标准输出逐字节相同。
- 新增只读子命令 `branch-geometry --db PATH --session N --refno W0/W1 --catalogue PATH… [--schema PACK]`：输出成员 P_Point 或 Branch_Owner 的 Tube_Segment 序列（JSON）。Phase_4_Evidence_Doc 的需求 2 第 8、9 条核对与门的 Probe_Element 预判都用它。

### 写侧：SpatialStage 与 plan（`src/write/spamap/`）

```rust
pub(crate) struct SpatialStage {
    pub(crate) policy: SpatialPolicy,
    pub(crate) given: HashMap<RefNo, WorldAabb>,
    pub(crate) reminted: Vec<(RefNo, RefNo)>,
    pub(crate) base_sesno: u32,
    pub(crate) catalogue: Option<Rc<CatalogueSource>>,   // 新增；None = 未挂
}
```

- `prepare` 在「关闭」时照旧立即返回，不读目录（需求 7 第 7 条）。
- `recompute_set` 之后调用新的 `branch_recompute(end) -> BTreeMap<RefNo, BTreeSet<EntryKind>>`：
  1. 由 `end.drafts()` 与重排检测（第三期已有）得出本批的每一处改动，归类为 `BranchChange`。插入与改动在 `EndState` 中找所属 Branch_Tree；删除与换出在上一会话中找（需求 5 第 6 条）。
  2. 对每处改动查 `branch_recompute_row`，把 `Scope` 展开成 Branch_Element。`HeadwardNeighbour` 按所用状态的成员表与 `spamap.branch.walk` 的方向取朝头方向第一个链上成员（跳过非断点 ATTA）；`WholeTree` 取全部 Branch_Element。`Trigger::Unconfirmed` 按触发处理。
  3. 与 ①–⑦ 合并：①–⑦ 中的 Branch_Element 补齐其全部条目种类。同一 `(refno, kind)` 只出现一次。
- 逐 Branch_Tree：
  - 未挂目录时，树上进集的每个元素记 `MissingReason::NoCatalogue`（需求 6 第 7 条）。
  - 已挂时调用 `BranchCodec::encode_tree(end, owner, given)`，`RuleSet::confirmed()`，只取进集的 `(refno, kind)` 的结果：`Write(entry)` 进插入集；`Remove` 与「该 k 的旧条目」进删除集；`MissingInput` / `NeedsUnconfirmed` 转成 `MissingAabb`，与第三期的统一处理相同。
  - 「跳过」下，一个元素有缺失时，删去它全部旧条目，不登记新条目（需求 7 第 6 条）。这里按元素整体删，不按 k，原因是条目不完整时无法判断剩下的那条是否仍然正确。
- 被删的 Branch_Element 走第三期 `Deleted` 路径（删光其条目）。删除引起的邻成员重算走 ⑧。
- 调用方给值的失效判定（Merge_Commit）与重铸改挂沿用第三期。`given` 只对 Branch_Member 的 Member_Entry 生效。
- `RecordItemPatch` 沿用第三期：按 `(refno, k)` 写 Key0 槽，删除的 k 写 `0x8000_0001`，`spamap.record_item` 已坐实为对每个 noun 都写。
- 新的 `RecomputeCause` 变体：`Branch { change: BranchChange, at: RefNo, kinds: Vec<EntryKind> }`，`at` 为改动所在的元素。

### Transaction 与公开 API

```rust
impl<'a> Transaction<'a> {
    /// 挂一个只读目录库；可多次调用，规范化后同一路径只计一次（需求 6 第 1、6 条）。
    pub fn mount_catalogue(&mut self, path: impl AsRef<Path>, schema: &SchemaPack) -> Result<&CatalogueMount, TransactionError>;
    /// 已挂的目录库，按挂载顺序。
    pub fn catalogues(&self) -> &[CatalogueMount];
}
#[non_exhaustive] pub struct SpatialReport { /* 第三期字段 */ pub catalogues: Vec<CatalogueMount> } // 需求 6 第 5 条
pub enum SpatialError { /* … */ Catalogue(CatalogueMountError) }       // 已标 #[non_exhaustive]
```

- `mount_catalogue` 只在调用处做三项检查：路径存在、能作为 E3D 3.1 库打开、与 `self.path` 规范化后不是同一文件。任一项不过即返回错误，`CatalogueSource` 与 Transaction 的其余状态都不变（需求 6 第 6 条）。首次调用时用 `schema` 建 `CatalogueSource`。
- `stage_batch` 把 `CatalogueSource` 以 `Rc` 交给 `SpatialStage`。`commit_observed` 遇 `Moved` 重 stage 时用同一个 `CatalogueSource`，会话号不变（需求 6 第 4 条）。
- `set_aabb`：对 Branch_Owner 不再返回 `NotGeometric`，照收，到 plan 时列入 `unused_aabb`（需求 7 第 4 条；CHANGELOG 按需求 10 第 3、4 条写明，见「已在需求中定下的三处」第 2 条）。对 Branch_Member 不再看 IMAP（成员可能不是 IMAP 1、5、7）。其余校验不变。
- 未挂目录时：`SpatialStage.catalogue = None`。不含 Branch_Element 的批次写出与 0.5.0 相同的字节和报告（需求 6 第 2 条、需求 10 第 8 条）；含 Branch_Element 的批次，「要求」下以「未挂目录」拒写，「跳过」下删去其旧条目，「关闭」下与 0.5.0 逐字节相同（需求 6 第 2、7 条，需求 7 第 6 条）；`SpatialReport.catalogues` 为空。
- 兼容（需求 10 第 3 条；下列每项都是该条所列须写进 CHANGELOG 的例外，落地前先搜 Downstream_Crates，搜到即停下取得用户确认）：
  - `SpatialReport` 已是 `#[non_exhaustive]`，加字段不破坏下游。
  - `MissingReason` 与 `RecomputeCause` 在 0.5.0 没有标 `#[non_exhaustive]`，加变体会破坏下游的穷尽 `match`。本期给两者加上 `#[non_exhaustive]`，在 CHANGELOG 写明「`match` 加通配分支」的迁移方法。落地前先在 Downstream_Crates 中搜这两个类型的穷尽 `match`；搜到即与需求 10 第 7 条冲突，先停下取得用户确认（需求 10 第 3 条）。
  - `ElementSpatial` 不加字段：分支条目经已有的 `registered` / `removed` 表达，k 在键第 4 字。
  - `spatial::check::Checked` 加 `branch` 字段：它没有 `#[non_exhaustive]`，但实现了 `Default`。在 CHANGELOG 写明结构体字面量改用 `..Default::default()`，并同样先搜下游。

### Write_CLI（`src/bin/e3d-write.rs`）

- `--catalogue PATH` 可重复，可与 `--dry-run`、`--spatial`、`--base`、`--on-clash` 任意组合，写进 `USAGE`。`--catalogue` 后缺值走现有的 `Failure::Usage`（退出码 2）。路径的检查在打开 `--db` 之后、应用第一条指令之前，按命令行次序进行，失败走 `Failure::Setup`（退出码 1）：不存在 / 打不开（经 `mount_catalogue`），以及同一路径出现两次以上或与 `--db` 相同（CLI 自己按规范化绝对路径比较，比 Transaction 的「只计一次」严，需求 8 第 3 条）。这些检查都在写任何字节之前完成。
- `aabb` 允许出现在 Branch_Owner 上（与 `set_aabb` 一致），到 plan 时列入 `unused_aabb`。
- `--report` 新增两节（需求 8 第 4 条）：
  - `branch_entries`：按 refno 升序；每个 refno 下按键序列出条目，每条 `{key: [4], value: [7], k, action: "register" | "remove"}`，取自 `SpatialReport.elements` 中 Branch_Element 的 `registered` / `removed`。
  - `catalogues`：`[{path, sesno}]`，按命令行次序。
  - 未给 `--catalogue` 时两节都是空数组，其余字段取值与 0.5.0 相同（需求 8 第 7 条）。「未使用的 World_AABB」、拒写原因、跳过原因沿用 `unused_aabb`、`error`、`spatial.skipped`，原因字符串新增「未挂目录」「目录不可达: <属性名> = <引用值>」「成员框须调用方给出」「未坐实规则: <规则名>」四种。
- `--dry-run` 照旧经 `stage` 取报告再 rollback，分支条目与真实提交逐条相同（需求 8 第 5 条）。
- 因 Branch_Element 拒写时退出码 1，`error` 中逐个列出 refno 与原因（需求 8 第 6 条），与第三期 `MissingAabb` 的列法相同。

### 门（`tools/e3d/`，D5）

- `write_gate.ps1` 在 Q14 之后点源 `q16_gate.ps1`。e3d-io 的写入全部经 `e3d-write apply --spatial <策略> --catalogue <门用目录库> --report` 与 Gate_Ops 完成：
  - `q16_control.json`：「关闭」下写对照 BRAN。
  - `q16_branch.json`：「要求」下写 Q16_Branch。BRAN 至少 3 个成员；SPRE、HSTU、LSTU 引用门用项目中已有的目录件；至少一段 Tube_Segment 不短于 500 mm，有 Head_Entry；按 D1 须调用方给框的成员，在指令上带 `aabb`。
  - `q16_pos.json`：改成员 POS。
  - `q16_delete.json`：删中间成员。
  - `q16_probes.json`：作 Probe_Element 的 BOX。
- 门用目录库的路径写在 `q16_gate.ps1` 顶部的一个常量里。实现时从门用项目中目录件所在的库选定，并记入 Spec_Ledger（需求 9 第 1 条）。所问的 refno 一律取自 `--report`。
- E3D 侧：`write_gate.mac.template` 加 Q16 段，每问以 `$P [Q16x-BEGIN]` / `$P [Q16x-END]` 夹住，只用 PML1 的 `VAR !r EVALUATE (REF) FOR ALL … WITHIN VOLUME … ` 与 `Q VAR !r`，与 Q13 相同。Q16e 所需的「E3D 改 POS 并 `SAVEWORK`」放在 `write_gate_e3d_saves.mac.template`。
- Probe_Element 预判：`q16_checks.ps1` 用 `e3d-descriptor branch-geometry` 与 `spamap --refno` 取 Q16_Branch 全部条目的框，加余量后判相交，打印 `PROBE <问号> …`，抄入 Spec_Ledger（需求 9 第 9 条）。预判与该问的要求不符时不做该问的搜索，输出 `FAIL <问号>`（需求 9 第 11 条）。
- Q16e：E3D 写出新会话后，用 `e3d-descriptor spamap-check --refno <BRAN> --catalogue <同一目录库>` 比对 E3D 写的该树全部条目与 Branch_Codec 的结果，不符时输出 `FAIL Q16e` 并逐条列出 refno、k 与双方 11 字（需求 9 第 7 条）。
- 级联与缺答：Q16 为 FAIL，或写 Q16_Branch 的 `e3d-write` 非零退出，或其报告缺元素 / 缺条目时，Q16a–Q16e 一律 FAIL（需求 9 第 8 条）。某问日志段缺 `Q VAR` 输出或含 E3D 错误号时，该问 FAIL，不算「省略」（需求 9 第 12 条）。
- `q16_selfcheck.ps1` 离线自检判定逻辑（用录好的日志段），沿用 `q13_selfcheck.ps1` 的写法。加上 Q16 组后，TTY_Gate 共输出 45 行 `PASS` / `FAIL`（需求 9 第 10 条）。`alternate_write_gate.ps1` 与 `format0_gate.ps1` 只跑、不改。

### 文档

- CHANGELOG `Unreleased`：需求 10 第 4 条要求的四条功能与行为变化，以及同条另列的三条与 0.5.0 的行为差异（「跳过」下未挂目录的分支批次删去旧条目、「要求」下拒写原因改为「未挂目录」、`set_aabb` 对 Branch_Owner 改为成功）；再加需求 10 第 3 条所列、各附迁移方法的兼容例外：`RuleId::ALL` 的类型、`MissingReason` / `RecomputeCause` 改为 `#[non_exhaustive]`、`Checked.branch`、`set_aabb` 对 Branch_Owner 放宽。
- MISSION Out of scope：按需求 10 第 5 条改写现有一行（「Built_In_AABB 之外的几何求解……」），写明 D1 的分支框来源，并继续列出不做项。
- README：TTY_Gate 门问数与 Q16 组；引用每份 Phase_4_Evidence_Doc 的仓内相对路径（需求 10 第 6 条）。

## Data Models

```rust
// src/spatial/branch/mod.rs

/// 一个 P_Point，世界系（WORL），毫米。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PPoint {
    pub number: i32,           // PTSE 中的点号（NUMB）
    pub catalogue: RefNo,      // 定义该点的目录元素（PTAX / PTCA / …）
    pub position_mm: [f64; 3],
    pub direction: [f64; 3],   // 单位向量，|模 − 1| ≤ 1e-6
    pub bore_mm: f64,
}

/// 成员两端；取哪两个点由 spamap.branch.member_box 定。
pub struct MemberEnds { pub member: RefNo, pub ends: [PPoint; 2] }

#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum EntryKind { Member, Tube, Head }   // k = 0, 1, 1

pub struct TubeSpec { pub spec: RefNo, pub type_word: u32, pub diameter_mm: f64, pub flags: u32 }

/// 一段管子：所属元素、两端、规格、成立与否（需求 2 第 2 条）。
pub struct TubeSegment {
    pub element: RefNo,                    // 段所记在的元素：成员（Tube）或 Branch_Owner（Head）
    pub kind: EntryKind,                   // Tube 或 Head
    pub ends_mm: Option<[[f64; 3]; 2]>,
    pub spec: Option<TubeSpec>,
    pub holds: Result<(), SegmentFailure>,
}

/// 段不成立的原因，取值限需求 1 坐实的条件。
#[non_exhaustive]
pub enum SegmentFailure {
    NotTubeComponent,          // 非算管件（ATTA 且非断点）
    EndMissing,
    TooShort { distance2_mm2: f64 },   // < 1 mm²
    NotConnected,
    NoSpec,
}

/// 目录不可达：哪一个元素、哪条引用、断在哪里（需求 2 第 5 条、需求 6 第 8 条）。
pub struct CatalogueUnreachable { pub element: RefNo, pub attr: &'static str, pub value: RefNo, pub cause: CatalogueBreak }
#[non_exhaustive]
pub enum CatalogueBreak {
    NotMounted { dbno: u32 },          // 引用值所在库未挂
    NoSuchElement { refno: RefNo },    // 库已挂，元素不存在
    BrokenLink { at: RefNo, attr: &'static str },  // 链在中途断开
}

#[non_exhaustive]
pub enum BranchGeometryError {
    NotBranchMember { refno: RefNo, noun: u32 },
    NotBranchOwner { refno: RefNo, noun: u32 },
    Catalogue(CatalogueUnreachable),
    Unevaluable { at: RefNo, attr: String, text: String },   // catalogue_pml::render 的文本（需求 2 第 6 条）
    Undecodable(UndecodableAttr),
    NeedsUnconfirmed(Vec<RuleId>),
}

// src/spatial/branch/codec.rs

pub enum KDisposition { Write(SpamapEntry), Remove }

#[non_exhaustive]
pub enum BranchMissing {
    NoCatalogue,                        // 未挂目录
    Catalogue(CatalogueUnreachable),    // 目录不可达
    MemberBoxNeeded,                    // 成员框须调用方给出
}

pub enum BranchElementOutcome {
    /// k → 处置；Branch_Owner 只有 k = 1。relied_on：候选替代的规则（仅 candidates 规则集）。
    Entries { by_k: BTreeMap<u32, KDisposition>, member_box: Option<MemberBoxSource>, relied_on: Vec<RuleId> },
    NeedsUnconfirmed(Vec<RuleId>),
    MissingInput(BranchMissing),
}
pub enum MemberBoxSource { Given, BuiltIn(&'static str /* MemberCase 名 */), PointBox }

pub struct BranchEncoded {
    pub owner: RefNo,
    pub order: Vec<RefNo>,                                   // MPBXBR 处理顺序：成员尾 → 头，Branch_Owner 最后
    pub elements: BTreeMap<RefNo, BranchElementOutcome>,
}

// src/spatial/mod.rs（新增变体；MissingReason 与 RecomputeCause 本期起标 #[non_exhaustive]）
pub enum MissingReason {
    NoValue, Invalidated, Unconfirmed(Vec<&'static str>), MissingInput(&'static str),
    NoCatalogue,                                           // 新：未挂目录
    CatalogueUnreachable { attr: &'static str, value: RefNo, cause: String },  // 新
    MemberBoxNeeded,                                       // 新：成员框须调用方给出
}
pub enum RecomputeCause { /* 第三期 11 个变体 */ Branch { change: BranchChange, at: RefNo, kinds: Vec<EntryKind> } }

// src/spatial/branch/check.rs
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BranchChecked {
    pub entries_k: Item, pub tube: Item, pub head: Item,
    pub member_built_in: Item, pub member_given: Item,
    pub catalogue_unreachable: u64,
    pub unreachable_listed: Vec<(RefNo, Vec<&'static str>)>,   // 按 refno 升序，前 100 个
}
```

`e3d-write --report` 新增字段的形状：

```json
{
  "catalogues": [{ "path": "D:\\…\\ams5052_0001", "sesno": 123 }],
  "branch_entries": [
    { "refno": "24384/31500", "entries": [
      { "key": [300008495, 24384, 31500, 1], "value": [8495, 18000, 27500, 11505, 22000, 32500, 0], "k": 1, "action": "register" }
    ] }
  ]
}
```

（示例中的数字只示意字段形状，不是任何会话的真实值。）

`spamap-check` 每库的 `branch` 节：

```json
{ "branch": {
  "entries_k": { "agree": 0, "total": 0, "waiting": 0, "misses": [] },
  "tube": { … }, "head": { … }, "member_built_in": { … }, "member_given": { … },
  "catalogue_unreachable": { "count": 0, "first": [{ "refno": "…", "attrs": ["SPRE"] }] }
} }
```

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system-essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

性质是系统在所有合法执行中都应成立的特征或行为，也就是对系统应做什么的形式化陈述。本期性质从 1 起重新编号；引用第三期的性质时写作「第三期 Property N」。

测试手段：

- 库：`proptest = "=1.11.0"`（已是 dev-dependency）。失败种子入库，放在 `proptest-regressions/`。
- 用例数：纯内存的性质至少 100 例（`ProptestConfig::with_cases(256)`）。要拷贝库文件的性质，默认 `cargo test` 下每次 16 例，即需求 7 第 2 条的下限；`tools/e3d/regression.ps1` full 模式设 `PROPTEST_CASES=100` 再跑一遍。Corpus 核对类性质对 Corpus 做全量遍历，不抽样；样本缺失时经 `common::missing` 报 skip，skip 不计为通过。
- 目录库只读：读侧性质直接只读打开 Corpus 中的目录库（`CatalogueSource`），不拷贝；设计侧用合成的 `SpatialState` 或 `DbCopy::of` 的副本。
- 规则状态：被测的 Transaction 只用 `RuleSet::confirmed()`。规则坐实前，Branch_Codec 与 Branch_Geometry_Reader 的性质用 `RuleSet::candidates()` 跑同一组生成器（候选在 E0 中作为假设写进 `src/spatial/candidates.rs`），并另断言 `confirmed()` 下得到 `NeedsUnconfirmed`、所列规则名与读侧相同。坐实后期望值改由 `confirmed()` 算。Corpus 核对类性质在坐实前的结果只作取证数据，不作通过判据。
- 标注：每个性质测试带注释 `// Feature: write-path-phase-4-branch-spamap, Property N: <标题>`。每个性质只由一个性质测试实现；同一性质分层实现时，各层带同一标注。

### Property 1: P_Point 方向为单位向量且结果确定

*For any* Branch_Member 状态（成员 noun 取自 Corpus 中出现的 Branch_Member noun，SPRE 指向 Corpus 目录库中的真实目录件，POS 与 ORI 随机，owner 链随机平移与旋转），以及该目录件 PTSE 中的任一点号，`BranchGeometry::p_point` 若返回 P_Point，则其方向模长与 1 之差不超过 1e-6；对同一输入调用两次，返回值逐位相同。坐实 `spamap.branch.member_box` 后，`member_ends` 的两个端点满足同样两条。

**Validates: Requirements 2.1**

### Property 2: Tube_Segment 的处理顺序与段结构

*For any* Branch_Tree（Branch_Owner 为 BRAN 或四个 `HNGT` noun 之一，成员 0–12 个，含 ATTA 与非 ATTA，含端点重合的成员），`BranchGeometry::segments` 返回的序列满足三条。第一，Tube 段按成员从尾到头排列，Head 段只有一个且排在最后。第二，每段的 `element` 与 `kind` 一致：Tube 段属于成员，Head 段属于 Branch_Owner。第三，成员表为空时序列恰为一个 Head 段。此外，每段的 `holds` 要么为 `Ok`，要么为 `SegmentFailure` 中的一种。

**Validates: Requirements 2.2, 2.3**

### Property 3: DesignHost 适配器与 DbElement 等价

*For any* Corpus 各库最新会话中、目录可达的 Branch_Member，以及其目录件 PTSE 中的任一点号，以 `StateDesignHost(ReadState)` 作设计侧求出的 P_Point（位置、方向、通径）与以 `DbElement` 作设计侧求出的逐位相同；一方返回 `Unevaluable` 时另一方也返回 `Unevaluable`，且渲染文本相同。

**Validates: Requirements 2.4**

### Property 4: 读侧错误不返回部分结果

*For any* Branch_Tree 与以下任一注入：把一个元素的目录引用改为未挂库中的 refno、改为已挂库中不存在的 refno、或使目录链中途某一跳为空；把一个 P_Point 的表达式换成 `catalogue_pml` 求不出的程序；以非 Branch_Member 调 `member_ends`、以非 Branch_Owner 调 `segments`。Branch_Geometry_Reader 返回错误，不返回任何 P_Point 或 Tube_Segment。错误内容如下：目录不可达时，指明按处理顺序遇到的第一个目录不可达元素的 refno、所断的引用属性名与 `CatalogueBreak` 种类；不可求值时，指明目录元素 refno、属性名与 `catalogue_pml::render` 的文本；角色不符时，指明 refno 与 noun。

**Validates: Requirements 2.5, 2.6, 2.7**

### Property 5: 段成立与否与 Corpus 中的 k = 1 条目一一对应

*For any* Corpus 中目录可达、键 refno 为 E3D_Authored_Element 的 Branch_Tree，`segments` 判为成立的段，其元素在盘上有 k = 1 条目；判为不成立的段，其元素在盘上没有 k = 1 条目。每个成立段的两端点各轴都落在对应 k = 1 条目所示的框内，容差 0.1 mm。

**Validates: Requirements 2.9**

### Property 6: Branch_Entries 的条数与 k

*For any* `ElementFacts` 序列（成员 0–12 个，每段成立或不成立，成员框为给值、自算、点框之一），`BranchCodec::assemble` 的结果满足：每个 Branch_Member 恰有一条 k = 0 的 `Write`；它的 k = 1 为 `Write` 当且仅当其段成立，否则为 `Remove`；Branch_Owner 没有 k = 0，其 k = 1 为 `Write` 当且仅当头管段成立，否则为 `Remove`。点框情形下，k = 0 条目的框最小角与最大角都等于该成员的世界原点（编码前，毫米）。

**Validates: Requirements 3.1, 3.2, 3.3, 3.11**

### Property 7: `encode_box` 与第三期编码一致

*For any* refno、k ∈ {0, 1}、World_AABB（含各轴边界附近与超出 `spamap.word_sign` 可表示范围的坐标、最短轴并列、最短轴 extent 为 0）与 flags，`SpamapCodec::encode_box` 的结果满足：键第 4 字等于 k；键第 1 字与值字 0–5 等于第三期 `SpamapCodec::encode` 对同一框所编条目的对应字；值字 6 等于给定的 flags；越界时两者都返回 `OutOfRange`，且轴相同。

**Validates: Requirements 3.5**

### Property 8: Branch_Codec 结果三分

*For any* Branch_Tree 事实序列与随机的 `CandidatePick`（决定 11 条分支规则中哪些有候选实现），`BranchCodec` 对每个元素恰给出三者之一：完整的条目（每个 k 都有处置，`relied_on` 等于所用到的候选规则名）、`NeedsUnconfirmed`（所列规则名等于该元素所需而处于 `Pending` 的全部规则）、`MissingInput`。它从不给出只含部分 k 的结果。在 `RuleSet::confirmed()` 下，所需规则未全部坐实的元素恰为 `NeedsUnconfirmed`。

**Validates: Requirements 3.8**

### Property 9: 单个目录断点只影响它与用到它 P 点的邻元素

*For any* 目录可达的 Branch_Tree T 与 T 中任一元素 e，把 e 的一条目录引用改为不可达（得到 T′）后，`BranchCodec` 对 T′ 给出 `MissingInput(Catalogue)` 的元素集合，恰为 e 加上 Tube_Segment 用到 e 的 P_Point 的那些元素；其余每个元素在 T′ 中的结果与在 T 中逐 k 相同。

**Validates: Requirements 3.9**

### Property 10: Branch_Codec 与盘上逐字相同

*For any* Corpus 各库最新会话（`ams8000_0001` 853、`ams7999_0001` 213、`ams251142_0001` 10、`TES023` 109）与 SPAMAP_Baseline（会话 640）中，键 refno 为 E3D_Authored_Element、目录可达的 Branch_Element，Branch_Codec 由该元素在所读会话中的状态算出的条目满足以下三条，反例只按第三期需求 4 第 17 条剔除。Tube_Entry 与 Head_Entry 与盘上条目条数、k 相同且逐条 11 字相同。Member_Entry 的框属 Built_In_AABB 时，与盘上逐条 11 字相同。Member_Entry 的框须调用方给出时，以盘上该条目的 6 个值字作为给值编出的条目与盘上逐条 11 字相同。在此范围内，`entries_k` 的 waiting 为 0。

**Validates: Requirements 3.4, 4.3, 4.4, 4.6, 4.7, 4.8**

### Property 11: 覆盖对账含分支

*For any* Corpus 各库最新会话中的 E3D_Authored_Element，若它不属于「目录不可达」，则它在该会话 SPAMAP 表中有至少 1 条条目，当且仅当 `coverage_with_branches` 判是；对 Branch_Owner 即当且仅当 Branch_Codec 判其 Head_Entry 成立。`waiting` 为 0。

**Validates: Requirements 4.5**

### Property 12: 分支五项分开计数

*For any* Corpus 库与该库中任一 Branch_Element 条目的单项失配注入（改 Tube_Entry 一个值字、改 Head_Entry 一个值字、改自算 Member_Entry 一个值字、改给框 Member_Entry 的 Key0 或 flags、删一条 k = 1 条目），Codec_Check 的 `branch` 节满足三条：每项都有 `agree + waiting + 反例数 = total`；注入只改变对应那一项（删 k = 1 条目时还改变 `entries_k`）的计数；「目录不可达」的元素不出现在任何一项的计数与反例中。

**Validates: Requirements 4.9**

### Property 13: Recompute_Set ⑧ 模型

*For any* 合成的上一会话与本批结束状态（含 1–4 棵 Branch_Tree，改动取 `BranchChange` 的全部种类：成员与 Branch_Owner 的属性、插入、删除、重排、移入、移出、Branch_Owner 及其祖先的位姿），并随机指定 `branch_recompute_row` 的每行为「触发 + 范围」「不触发」或「未坐实」，`branch_recompute` 求出的 `(refno, EntryKind)` 集合，等于按需求 5 第 6 条直译的参考实现所得。直译时：插入与改动按本批结束状态取 Branch_Tree，删除与换出按上一会话取；「未坐实」按触发、范围取整棵 Branch_Tree；同一 `(refno, kind)` 只出现一次。

**Validates: Requirements 5.6**

### Property 14: 单行批次的差异不超出触发范围

*For any* Corpus 库副本中至少 3 个成员的 Branch_Tree，以及 Branch_Recompute_Rows 中任一行对应的单项改动，以「要求」或「跳过」提交只含该改动的批次后，比较提交前后两会话，条目有差异的 Branch_Element 集合包含于该行「触发」所指集合；该行「不触发」所指的 Branch_Element，其条目与上一会话逐字相同。

**Validates: Requirements 5.8, 5.9**

### Property 15: 目录挂载序列

*For any* 一串 `mount_catalogue` 调用（路径取自 2–3 个真实目录库副本的不同写法：大小写、相对 / 绝对、`.\` 前缀；另混入不存在的路径、非库文件、该 Transaction 的设计库），`catalogues()` 等于按首次出现顺序、规范化后去重的成功路径列表，每项的会话号等于挂载调用时该库的最新会话号。失败的调用返回指明路径与三种原因之一的错误，调用前后 `catalogues()` 与 Transaction 的其余状态相同。提交后 `SpatialReport.catalogues` 等于 `catalogues()`。

**Validates: Requirements 6.1, 6.4, 6.5, 6.6**

### Property 16: 「关闭」、未挂目录与无分支批次与 0.5.0 逐字节相同

*For any* `tests/write_stage*.rs` 中的批次（固定 `SessionRequest.clock` 与预铸 refno）以及以下任一配置：Spatial_Policy 为「关闭」（不论是否含 Branch_Element 写入）；未挂目录且 Recompute_Set 不含 Branch_Element；已挂目录且 Recompute_Set 不含 Branch_Element。写出的文件 SHA-256 等于在 `db448d8` 上录下的金样；「关闭」下新会话 SPAMAP 表与上一会话逐条相同。未挂目录且 Recompute_Set 含 Branch_Element 的批次不在本性质内：「要求」下以「未挂目录」拒写、文件不变，「跳过」下删去其旧条目，二者由 Property 19 断言（需求 6 第 2 条所列例外）。

**Validates: Requirements 6.2, 6.9, 7.7, 8.7, 10.8**

### Property 17: 分支树的提交模型

*For any* Spatial_Policy 为「要求」或「跳过」、由 1–20 个操作组成（覆盖 insert / set / move_to / reorder / delete，作用于 Branch_Element 与非分支元素）且提交成功的批次，SPAMAP_Reader 读回的新会话条目序列等于两部分之并，按键序排列：其一是上一会话表中 `(refno, k)` 不在展开后 Recompute_Set（①–⑦ 的全部条目种类加 ⑧）里的条目；其二是展开后 Recompute_Set 中各 `(refno, k)` 的目标条目，目标条目由 Branch_Codec 或第三期 Codec 在本批结束状态下算出，「跳过」下结果为 MissingInput 或 NeedsUnconfirmed 的元素记为空。

**Validates: Requirements 5.8, 7.1, 7.2**

### Property 18: 调用方给框

*For any* 含 Branch_Element 的批次，以及在 Branch_Member 与 Branch_Owner 上的任意给框序列（含不可用的框），提交结果满足以下四条。Branch_Member 的 Member_Entry 框等于最后一次给出的可用框；没有可用给值时，等于 Built_In_AABB 情形的自算框（属 `BUILT_IN_MEMBER_CASES` 时），否则该成员为「成员框须调用方给出」。Tube_Entry 与不给框时逐字相同。给在 Branch_Owner 上的框不改任何条目，该 refno 列入 `unused_aabb`，并注明「Branch_Owner 没有 k = 0 条目」。

**Validates: Requirements 7.3, 7.4, 7.11, 7.12**

### Property 19: 缺值拒写与跳过

*For any* 含 Branch_Element 的批次，以及在其 Recompute_Set 中注入的原因组合（未挂目录、目录不可达、成员框须调用方给出、依赖未坐实规则），处理分三种。「要求」下整批被拒：错误按 refno 升序列出全部此类元素，每个附原因（目录不可达附引用属性名与引用值），设计库与目录库各文件 SHA-256 与长度不变。「跳过」下批次提交：这些元素在新会话中没有任何条目，`SpatialReport.skipped` 按 refno 升序恰为这些元素及其原因，其余元素的条目与无注入时相同。「关闭」下不拒写，SPAMAP 表与上一会话相同。

**Validates: Requirements 5.10, 6.2, 6.7, 6.8, 7.5, 7.6, 8.7**

### Property 20: 合并下的分支树

*For any* 含 Branch_Element 写入的 Merge_Commit（另一写者在 base 之后改动、增删同一或另一 Branch_Tree 的成员，含 `Moved` 重 stage），新会话表满足 Property 17 的等式，其中上一会话换为 Merge_Latest，本批结束状态换为 Merged_State；Branch_Tree 与相邻关系按 Merged_State 求。

**Validates: Requirements 7.8**

### Property 21: dry run 与提交一致

*For any* 含 Branch_Element 写入的批次（含会被拒的批次），在同一文件状态上，dry run（`stage` + `rollback`，CLI `--dry-run`）报告的分支树待登记与待删去条目，与提交所得逐条相同；若提交会被拒，dry run 报出相同的拒绝和相同的 refno、原因列表。dry run 后设计库与目录库各文件 SHA-256 与长度不变。

**Validates: Requirements 7.9, 8.5**

### Property 22: 原生 BRAN 复刻往返

*For any* Corpus 库副本中有 Head_Entry 的 E3D_Authored_Element BRAN（`ams8000_0001` 中 3 个、`ams7999_0001` 中 219 个，抽样遍历），在同一副本中插入一个 BRAN 及一列成员，使 HPOS、TPOS、HBOR、TBOR、HSTU、LSTU 取自原生 BRAN，成员按原顺序、SPRE、POS、ORI 与原生成员相同，须调用方给框的成员以原生 k = 0 条目的框给出。提交后，读侧读到的新 BRAN 树的 Branch_Entries 与原生树的 Branch_Entries 除键第 2、3 字外逐条相同（k、值字与 Spatial_Flags 逐位相等）。

**Validates: Requirements 7.10**

### Property 23: CLI `--catalogue` 校验

*For any* 命令行参数组合（`--catalogue` 缺值、给出不存在的路径、非库文件、同一路径的两种写法各出现一次、与 `--db` 同一文件，并与 `--dry-run`、`--spatial`、`--base`、`--on-clash` 任意组合），Write_CLI 在写任何字节之前以非零退出码结束：缺值为 2，其余为 1，消息指明路径与原因（重复时指明重复的路径）。`--db` 文件与每个给出的目录库文件 SHA-256 不变。

**Validates: Requirements 8.2, 8.3**

### Property 24: CLI 分支报告等于读回差集

*For any* 含 Branch_Element 写入且提交成功的指令文件，`--report` 的 `branch_entries` 中每个 refno 的 `register` 条目，恰为读侧读新会话表有、上一会话表无的该 refno 的条目，`remove` 反之（11 字整体比较），按 refno 升序、refno 内按键序排列；`catalogues` 按命令行次序列出每个目录库的路径与所用会话号。

**Validates: Requirements 8.4**

### 不作为性质的条款

| 验证方式 | 条款 |
|---|---|
| Phase_4_Evidence_Doc 审阅 | 1.1–1.9、1.12、1.13、3.4（规则出处）、3.6、4.10、5.1–5.5 |
| `tools/ida/check_evidence.ps1` 机检 | 1.10、1.11（首末哈希） |
| `tests/core_rules_registry.rs` | 1.12、1.14、3.7（规则表与文档的对应） |
| E3D_Session 实测，记入 Phase_4_Evidence_Doc | 2.8（≥ 20 个成员的 P 点位置，各轴 ≤ 0.1 mm）、5.4、5.5 |
| 示例测试 | 2.10（读前后哈希）、5.9（固定样例 BRAN）、4.1、4.2（三种坏路径）、4.12（两次运行逐字节相同）、5.7（挂载后改目录库副本，Recompute_Set 与会话号不变）、6.3（提交前后目录库哈希与目录清单）、8.1（USAGE、挂载次序）、8.6（拒写退出码 1 与清单） |
| Spec_Ledger 记录 | 3.6、4.11（须用户书面确认）、9.9、9.11、11.1–11.6 |
| 提交顺序核查（记入 Spec_Ledger） | 11.7、11.8 |
| TTY_Gate 门问 | 9.1–9.8、9.10、9.12 |
| Build_Checks 与下游 `cargo check` | 10.1、10.2、10.3、10.7、10.9 |
| 落地前在 Downstream_Crates 中搜受影响类型（记入 Spec_Ledger，搜到即停下取得用户确认） | 10.3 |
| 文档审阅 | 10.4、10.5、10.6 |

## Error Handling

### 错误类型的关系

```mermaid
flowchart LR
  CM["CatalogueMountError<br/>NotFound · NotOpenable · SameAsDesign"] --> SE
  CU["CatalogueUnreachable<br/>element · attr · value · CatalogueBreak"] --> BG["BranchGeometryError"]
  BG --> BM["BranchMissing / BranchElementOutcome"]
  BM --> MR["MissingReason<br/>NoCatalogue · CatalogueUnreachable · MemberBoxNeeded · Unconfirmed"]
  MR --> MA["MissingAabb（第三期）"] --> SE["SpatialError"] --> TE["TransactionError::Spatial"] --> CLI["e3d-write 退出码 1"]
  CE["CodecError（OutOfRange · Undecodable）"] --> SE
```

- 读侧（`src/spatial/branch/`）的错误不跨到写侧类型：Branch_Codec 把「缺输入」表达为 `BranchElementOutcome::MissingInput`。plan 把它转成 `MissingReason`，与第三期的 `MissingAabb` 一起处理。
- 「缺输入」（未挂目录、目录不可达、成员框须调用方给、未坐实规则）是 A 类原因，交给 Spatial_Policy 处理。「无法继续」（属性解码失败、Codec 越界、上一会话表页不合规、表目录已满）是 B 类原因，在「要求」与「跳过」下都拒写。这与第三期的划分相同。`BranchGeometryError::Unevaluable` 归 A 类（视为目录不可达的一种，原因写出渲染文本）：它取决于目录内容，调用方可以换目录件或给框，不是 e3d-io 的读错。

### 错误表

| 错误 | 发现处 | 上抛 | 携带 | 要求 / 跳过 / 关闭 |
|---|---|---|---|---|
| `CatalogueMountError` | `mount_catalogue` 调用处；CLI 应用第一条指令前；`spamap-check` 核对前 | `TransactionError::Spatial(SpatialError::Catalogue)`；CLI 退出码 1；`spamap-check` 非零退出 | 路径、原因（不存在 / 不可打开 + 细节 / 与设计库同一文件） | 三种策略相同：本次挂载不生效，状态不变 |
| `NoCatalogue` | plan：Recompute_Set 含须用目录的 Branch_Element 且未挂 | `MissingAabb` | refno、「未挂目录」 | 要求：拒整批；跳过：删旧不登记、列入 `skipped`；关闭：不适用 |
| `CatalogueUnreachable` | Branch_Geometry_Reader 逐跳解析 | `MissingAabb` | refno、属性名、引用值、断因 | 同上 |
| `MemberBoxNeeded` | `member_box` | `MissingAabb` | refno、「成员框须调用方给出」 | 同上 |
| `Unconfirmed` | Branch_Codec 遇 `Pending` 槽 | `MissingAabb` | refno、规则名 | 同上 |
| `Unevaluable` | P_Point 求值 | `MissingAabb`（原因含 `catalogue_pml::render` 文本） | 目录元素 refno、属性名、文本 | 同上 |
| `UndecodableAttr` | 设计侧或目录侧属性解码失败 | `SpatialError::UndecodableAttr` | refno、属性名、hash | 要求、跳过都拒；关闭不适用 |
| `OutOfRange` | `encode_box` | `SpatialError::OutOfRange` | refno、轴、毫米值、范围 | 要求、跳过都拒 |
| `NotBranchMember` / `NotBranchOwner` | 读侧 API 角色校验 | 读侧调用方（`branch-geometry` 子命令非零退出） | refno、noun | 写侧不经此路径 |

### 拒写时文件逐字节不变

- 目录挂载与 Branch_Codec 都在内存规划阶段运行，发生在追加第一页之前；拒写不依赖 rollback。第三期已以 Property 15、17 保证这一点，本期 Property 19、21 同样在拒写后比对设计库的 SHA-256 与长度。
- 目录库只经 `ReadOnlyEngine` 打开，任何路径都不写目录库。Property 19、21 与示例测试 6.3 也比对目录库的 SHA-256、长度与所在目录的文件清单。
- `mount_catalogue` 失败时不改 `CatalogueSource`：先在一个临时 `DbSet` 槽上开库并做全部检查，通过后才登记。

### 合并与 Moved

- `commit_observed` 遇 `Moved` 重 stage 时沿用同一个 `CatalogueSource` 与钉住的会话号；Recompute_Set ⑧ 与 Branch_Codec 随整个 stage 重算（第三期需求 8 第 7 条）。
- Merge_Latest 中另一写者对同一 Branch_Tree 的改动，按 Merged_State 求相邻关系；SPAMAP 条目差异不算撞车，与第三期相同。

### Write_CLI 退出码

沿用 0.5.0：`Failure::Usage` 退出码 2；`Setup` 与 `Refused` 退出码 1。

- `--catalogue` 缺值：`Usage`，退出码 2，在打开 `--db` 之前退出。
- 路径不存在、打不开、重复、与 `--db` 相同：`Setup`，退出码 1，在应用第一条指令之前退出。
- 因 Branch_Element 拒写：`Refused`，退出码 1，消息与报告 `error` 逐个列出 refno 与原因。

### Codec_Check

- `--catalogue` 路径有问题时，在开始任何核对之前以非零退出码结束，只输出错误，不输出报告（需求 4 第 2 条）。
- 某个输入库出错时，沿用第三期：列出路径与错误，继续处理其余库，最后以退出码 1 结束。

## Testing Strategy

### 测试分层

- 模块内单测（`#[cfg(test)]`）：`member_box` 的判定顺序、`encode_box` 的示例、`branch_recompute_row` 的 `Unconfirmed` 回退、`CatalogueSource` 的三类挂载错误、CLI 参数解析。只写具体示例与边界，不重复性质测试已覆盖的输入空间。
- 纯内存 proptest（≥ 100 例）：Property 6、7、8、9、13，以及 CLI 解析部分的 Property 23。
- 读侧 proptest（只读打开 Corpus 目录库，合成设计侧状态，≥ 100 例）：Property 1、2、4。
- Corpus 全量遍历：Property 3、5、10、11、12（注入失配部分为 proptest）。
- 库副本 proptest（默认 16 例，full 回归 100 例）：Property 14、15、17、18、19、20、21、22。
- 金样逐字节比对：Property 16。在第一个本期 `src/write/` 改动之前，于 `db448d8` 上用 `tools/golden/record.ps1` 录 `tests/golden/off_compat_phase4.json`；录法与剔除规则同第三期 Golden_Hashes。
- CLI 真跑 bin：Property 21（`--dry-run`）、23、24 与示例测试 8.1、8.6。
- 写侧读回测试（需求 11 第 7 条、第三期需求 2 第 5 条）：Property 14、17、19、20、22、24 都只用读侧解码读提交后的文件。
- 规则注册表：`tests/core_rules_registry.rs` 扩到 41 条规则，另加「Phase_4_Evidence_Doc 的每个『未坐实』节在 `RULES` 中有 `Unconfirmed` 行」。

### 测试文件与性质对应

| 测试文件 | Property |
|---|---|
| `tests/spamap_branch_geometry_props.rs` | 1、2、4 |
| `tests/spamap_branch_geometry_real.rs` | 3、5 |
| `src/spatial/branch/codec.rs`（模块内） | 6、8、9 |
| `tests/spamap_codec_props.rs`（扩充） | 7 |
| `tests/spamap_branch_codec_real.rs` | 10，及 5.9 固定样例 |
| `tests/spamap_coverage_real.rs`（扩充） | 11 |
| `tests/spamap_branch_check_props.rs` | 12 |
| `src/write/spamap/plan.rs`（模块内） | 13 |
| `tests/write_stage11_branch_rows.rs` | 14 |
| `tests/write_stage11_catalogue_api.rs` | 15，及 5.7、6.3 示例 |
| `tests/write_stage11_off_compat.rs` + `tests/golden/off_compat_phase4.json` | 16 |
| `tests/write_stage11_branch_model.rs` | 17、18、21 |
| `tests/write_stage11_branch_refuse.rs` | 19 |
| `tests/write_stage11_branch_merge.rs` | 20 |
| `tests/write_stage11_branch_native.rs` | 22 |
| `src/bin/e3d-write.rs`（模块内）+ `tests/write_stage11_branch_cli.rs` | 23、24，及 8.1、8.6 示例 |

`write_stage11_*` 的编号接在第三期 `write_stage8`–`write_stage10` 之后。

### 夹具

- `tests/common/write_fixture.rs` 的 `DbCopy::of`：设计库副本。分支性质要的样本（`ams8000_0001`、`ams7999_0001` 及其目录库）沿用 `tools/golden/snapshot.ps1` 钉下的快照目录（`E3DIO_WRITE_FIXTURES`）。
- 新增 `tests/common/catalogue.rs`：按 Phase_4_Evidence_Doc「复现命令」节的目录库清单建 `CatalogueSource`；库缺失时经 `common::missing` 报 skip。
- 新增 `tests/common/branch_state.rs`：合成的 `SpatialState`（Branch_Owner、成员、owner 链），成员的 SPRE 指向真实目录件。Property 1、2、4 用它。
- Property 15 的「另一进程改动目录库」：在目录库副本上用 `Transaction` 另写一个会话，模拟 E3D 写目录。

### 规则坐实的生命周期

1. R0：11 个槽全部 `Pending`。此时所有分支性质只能验证 `NeedsUnconfirmed` 一支，Property 8 的「confirmed 下恰为 NeedsUnconfirmed」成立，Property 10、11 的 waiting 仍为 14 350 / 2 642 / 2 060（记作取证数据）。
2. E0 期间：候选写进 `src/spatial/candidates.rs`，`spamap-check --rules candidates --catalogue …` 与 Corpus 核对。0 反例且 Phase_4_Evidence_Doc 写出出处之后，才进入第 3 步。
3. 每坐实一条：一次提交完成 Evidence_Doc 节、实现类型变体、`CONFIRMED` 填槽、`RULES` 改状态；对应性质的期望值从 `candidates()` 改为 `confirmed()`。
4. 全部 11 条坐实、Property 10、11 waiting 为 0 之后，才开始 W1（门槛 G1）。部分规则若始终坐实不了，相应元素留在 D7 回退，需求 4 第 10、11 条的 Spec_Ledger 记录与用户确认先行。

### E3D 核对

- 需求 2 第 8 条：从 Corpus 选至少 20 个 E3D_Authored_Element 的 Branch_Member，覆盖 Corpus 中出现的每种 Branch_Member noun 至少 1 个。用 E3D_Session 的 P 点位置查询（所用命令在 Phase_4_Evidence_Doc 写明），与 `e3d-descriptor branch-geometry` 的 `p_point` 比较，各轴之差不超过 0.1 mm。元素清单与逐元素差值记入文档。
- 需求 5 第 4 条：`tools/e3d/spamap_probe.ps1` 分支模式的两次实测。

### 门

- TTY_Gate：新增 Q16、Q16a–Q16e，合计 45 行 `PASS` / `FAIL`。
- 不回归：既有 39 问（Q0、28 问、Q13 / Q13a–h、Q14）、`alternate_write_gate.ps1`（含 Q15）、`format0_gate.ps1`（只跑不改）。
- 判定逻辑离线自检：`tools/e3d/q16_selfcheck.ps1`。

### Build_Checks 与基线

- 基线 `db448d8`（2026-11-03 实测）：`cargo test` 864 passed / 1 failed / 35 ignored（861 passed 属纯 `db448d8` 源码，另 3 条属 1.2 的 `tests/write_stage11_off_compat.rs`；唯一失败是 `session_diff_real` 依赖装机样本追加会话），样本 skip 提示 9 条，`cargo clippy --all-targets` 63 条 warning，`cargo doc` 26 条 warning。TTY_Gate 39 问 PASS，`alternate_write_gate.ps1` 的 T4a–T4c PASS、Q15 FAIL（`src/write/index_cow.rs:184` 越界 panic），`format0_gate.ps1` PASS。
- 发布提交：0 失败；基线测试以同名通过；ignored 不超过 35 加本期新增且注明原因的条数；skip 不超过 9 条；clippy 不超过 63 条、`cargo doc` 不超过 26 条，且本期改过的 `.rs` 文件 0 条 warning；`tools/e3d/regression.ps1` full 模式退出码 0（需求 10 第 1、2 条）。
- 既有测试的适配：`set_aabb` 对 Branch_Owner 放宽后，若某个既有测试断言 BRAN 上的 `NotGeometric`，改为断言 `unused_aabb`，并记入 Spec_Ledger 与 CHANGELOG 的改名清单。

## D# 对照表

| D# | 推荐默认的落点 | 改选备选时要动的地方 |
|---|---|---|
| D1 | `BUILT_IN_MEMBER_CASES`（`src/spatial/branch/member_box.rs`）、`spamap.branch.member_box`、MISSION、README | A：往常量里加目录几何集原语的情形，新增 `aabb.*` 规则槽与 Evidence_Doc，改 MISSION Out of scope，撤销需求 11 第 2 条；B：新增按 k 给框的公开 API（`set_branch_aabb(refno, k, aabb)`），`member_box` 改读它，Property 18 改写 |
| D2 | `CatalogueSource`（`src/spatial/branch/catalogue.rs`）、`Transaction::mount_catalogue`、两个 CLI 的 `--catalogue` | 在 `CatalogueSource` 内加由 MDB / 系统库发现目录库的构造函数；`mount_catalogue` 保留为显式覆盖；撤销需求 11 第 3 条 |
| D3 | `core_rules::branch_recompute_row` 与 `Scope` | 函数对每行恒返回 `(Triggers, [WholeTree])`；Property 13、14 的参考实现随改 |
| D4 | `CatalogueSource` 只在挂载时钉会话；`branch_recompute` 不读目录 | `CatalogueSource` 记录每库挂载会话与最新会话的差，`branch_recompute` 加「引用了改动目录件的 Branch_Element」一类；要跨库反查引用 |
| D5 | `tools/e3d/q16_gate.ps1`（由 `write_gate.ps1` 点源）、`write_gate.mac.template`、`write_gate_e3d_saves.mac.template`、`write_gate_ops/q16_*.json` | 另起 `branch_gate.ps1` 与模板，加入 E3D_Gate_Set；README 门描述与需求 9 第 10 条的「45 行」随改 |
| D7（第三期） | `RuleSet::confirmed()` / `Pending` 槽、本文 D7 回退表 | 不变 |
