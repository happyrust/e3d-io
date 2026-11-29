# Requirements Document

e3d-io 写路径第四期——BRAN / HNGT 分支树的 SPAMAP

## Introduction

第三期（`.kiro/specs/write-path-phase-3/`，0.5.0 发布，tasks 全部勾完）让 Transaction 为 `MPBOX2` 路径上的几何元素维护 SPAMAP，但分支树整片没有覆盖。`docs/evidence/2026-10-03-spamap-branch-entries.md` 坐实：Core3D.dll 中写条目的 `maplib/MAPINS` 只由 `mapboxlib/MBXGO` 调用；`MBXGO` 的调用方是 `MPBOX2`（tube 恒为 0，一条 k = 0、用元素自己的框）与 `mapboxlib/MPBXBR` @ `0x102FC293`（及其子例程 `sub_102FD2BC`）。`MPBXBR` 只处理 noun 为 BRAN 或 `HNGT` 为真（HANG、LUG、SUPC、TRUNNI）的元素：从尾到头走成员，给每个成员记自身的框（k = 0）与离开它、朝尾方向的那段管子（k = 1），最后给 BRAN 只记头管（k = 1）。管子的框要目录 P 点与管子规格的管径，第三期不读目录，所以 `rules::entries_by_mpbox` 对分支与吊架树返回 MissingInput（第三期需求 6 第 15 条），写侧按 D7 回退：默认 Spatial_Policy「要求」下，写进分支树的批次被整批拒写，调用方只能用「跳过」或「关闭」。

现状的数字（均出自上述取证文档与 `docs/evidence/2026-10-03-spamap-coverage.md`）：

| 核对 | 判定 | waiting | 出处 |
|---|---|---|---|
| Codec_Check `entries_k`，Corpus 各库最新会话 | 11 168 / 11 168 | 14 350（`ams8000_0001` 2 642、`ams7999_0001` 11 708、`ams251142_0001` 0、`TES023` 0） | branch-entries 文档复现命令第 16 条 |
| Codec_Check `entries_k`，SPAMAP_Baseline（会话 640） | 986 / 986 | 2 642 | 同上第 17 条 |
| 第三期 Property 7 `spamap.coverage`，Corpus | 40 560 / 40 560 | 2 060（BRAN 1 819、HANG 241） | coverage 文档复现命令第 33 条 |
| BRAN 有条目的个数 | `ams8000_0001` 3 / 563、`ams7999_0001` 219 / 1 256 | — | coverage 文档 |

本期只做一件事：让 BRAN / HNGT 分支树的 SPAMAP 条目由 e3d-io 按 E3D_Core 的算法写出，并让上表的 waiting 归零。方法论与第三期相同：先经 `tools/ida/ib.ps1` 读 Core3D_IDB 落 Evidence_Doc，再做读侧（读侧是写侧的验收方），再做写侧，最后过真 E3D 3.1 TTY 门。规则在 `src/core_rules.rs` 登记，未坐实的留 Unconfirmed 并按第三期 D7 回退。

基线：分支 `write-path` @ `db448d8`；`cargo test` 864 passed / 1 failed / 35 ignored（实测：861 passed 为纯 `db448d8` 源码，另 3 条来自尚未入库的 `tests/write_stage11_off_compat.rs`；唯一失败是 `session_diff_real` 依赖装机样本追加会话所致，1.3 起改读 `phase3` 快照），样本 skip 提示 9 条，`cargo clippy --all-targets` 63 条 warning，`cargo doc` 26 条 warning（`tools/e3d/regression.ps1` 的阈值）；TTY_Gate 39 问 PASS（Q0、既有 28 问、Q13 / Q13a–h、Q14），`alternate_write_gate.ps1` 的 T4a–T4c PASS 而 Q15 FAIL（`src/write/index_cow.rs:184` 越界 panic，排在 W1 之后修），`format0_gate.ps1` PASS。

**`MPBXBR` 已知 / 待取证**（已知项出自 branch-entries 文档「结论」节，n 为 `pseudocode.n`）

| 项 | 状态 |
|---|---|
| 入口：`MPBOX` n = 98–103 对 BRAN（808220）或 `HTCOMP` 为真的元素调 `MPBXBR`，第三参 0；`maplist/VDEMPR` n = 44–49 对队里的这类项调它，第三参为队列 | 已知 |
| 尾：TDIR / TPOS / TBOR / LTAI；从最后一个成员 `DFIND(PREV, 1)` 往前走 | 已知 |
| 成员 k = 0：`MBXGO(框, flags, tube = 0, 有效 = −1)`，框有效与否都写；框取不到时 `MBXPOI` 取元素原点作点框 | 已知 |
| 成员 k = 1 的条件：算管件（非 ATTA，或 ATTA 经 `SPKBRK` 判为断点）、两端点取到、本端到上一点距离平方 ≥ 1 mm²、`sub_1025B49F` 判连通、管子规格（BRAN / TRUNNI / LUG 读 LSTU，其余 `HTCOMP` noun 读 LSRO）经 `sub_102FD9D7` 取到；不满足时以「有效 = 0」删掉 k = 1 | 已知（子例程未读） |
| 管框：类型为 TUBE（631901）时 `sub_102FECE3` 以半径 = 管径 / 2 取圆管框，否则 `sub_102FE6A2` 取框 | 已知（子例程未读） |
| BRAN 自身：HDIR / HBOR / HPOS / LHEA，规格 HSTU 或 HSRO；同样条件下写头管为 k = 1，否则删；BRAN 没有 k = 0 | 已知 |
| `sub_102FD2BC`：成员的框、两端点与 flags 从哪来（目录 P 点、目录几何、ARRI / LEAV） | 待取证 |
| `sub_102FD9D7`：类型、管径、flags 从管子规格怎么取 | 待取证 |
| `sub_102FECE3` / `sub_102FE6A2`：管框的算术（端点外扩、方向、精度） | 待取证 |
| `sub_1025B49F`：连通判定 | 待取证 |
| `sub_102FE99B`：队列模式下哪些成员重记 | 待取证 |
| `SPKBRK`：ATTA 何时算断点 | 待取证 |
| 四个 `HNGT` noun 的头尾属性、成员规格属性与 BRAN 的差异 | 待取证 |
| 分支树条目的 Spatial_Flags（成员 k = 0 来自 `sub_102FD2BC`，k = 1 来自 `sub_102FD9D7`） | 待取证 |

**待拍板决策**（需求按推荐默认写，相关验收标准标「D#」；改选备选时按所选项改写这些条目）

| # | 问题 | 推荐默认 | 备选 |
|---|---|---|---|
| D1 | 成员 k = 0 的框从哪来 | 按需求 1 坐实的 `sub_102FD2BC` 方法：能由成员属性、目录 P 点与管径闭式算出的（含 `MBXPOI` 点框情形）由 e3d-io 自算并纳入 Built_In_AABB；须用到目录几何集（GMRE / GMSE 原语）的由调用方给出，沿用第三期「每元素一个 World_AABB」接口，该值即成员 k = 0 框。管子 k = 1 与 BRAN 头管恒由 e3d-io 自算 | A：e3d-io 自算目录几何集原语的包围盒（范围扩大，MISSION 的 Out of scope 要改）。B：调用方按 k 逐条给框（新增接口），e3d-io 只算条数与 k |
| D2 | Transaction 从哪读目录 | 调用方显式挂上只读的目录库（新增的加法 API，CLI `--catalogue PATH` 可重复）；没挂、或引用解析不到时，涉及的元素为 MissingInput，按 Spatial_Policy 处理 | 由项目目录与系统库自动发现目录库（要读 MDB / 系统库，本期不做） |
| D3 | 分支树中一处改动后重算哪些元素 | 与 E3D_Core 一致（需求 5 坐实的范围，不多不少，使 e3d-io 与 E3D 对同一改动写出的表逐字可比） | 任一成员或分支属性改动即重算整棵分支树 |
| D4 | 目录库（外部输入）改动 | 不触发重算（沿用第三期需求 16 第 5 条） | 重算引用该目录件的全部分支树（要跨库反查引用） |
| D5 | 验收门口径 | TTY_Gate 新增 Q16 与 Q16a–Q16e（需求 9）；另两个门只须不回归 | 另起 `branch_gate.ps1` |

**细化时采用的默认**（每条可被用户推翻）

- 需求 1：本期读 `MPBXBR` 及其 7 个子例程、`MLSADD` / `VDEMPR` 中与分支相关的分支；`HNGT` 四个 noun 中 Corpus 只有 HANG（241 个），其余三个只能以 E3D_IDB 坐实。
- 需求 2：P 点求值放在读侧（不在 `src/write/` 下），复用 `record::catalogue_pml`、`record::axis_spec`、`db_param_env::DbElementParamEnv` 的现有求值；第二独立来源取 E3D_Session 的 P 点查询与 Corpus 中 E3D 写的 k = 1 条目。
- 需求 4：Codec_Check 的 Corpus 加上各设计库所引用的目录库（`D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000` 下的 `ams5052_0001`、`ams7351_0001` 等，以 `DbSet` 挂载）；目录引用在 Corpus 内解析不到的元素单列「目录不可达」，不计入 waiting 也不计入一致。
- 需求 6：目录库以只读打开，提交前后逐字节不变；目录状态取打开时的最新会话。
- 需求 7：调用方给框的口径不变（每元素一个，多次取最后一次）；给在 BRAN 或 `HNGT` noun 元素上的框不使用（它们没有 k = 0），报告为「未使用的 World_AABB」。

## Glossary

沿用第三期 `requirements.md` 术语表中的 E3D_Core、Core_IDB、Core3D_IDB、E3D_IDB、IB_Wrapper、Evidence_Doc、坐实 / 未坐实、Spec_Ledger、Corpus、E3D_Authored_Element、SPAMAP、SPAMAP_Entry、World_AABB、Key0、Spatial_Flags、Geometric_Noun、SPAMAP_Recompute、重算属性、Built_In_AABB、Spatial_Policy、SPAMAP_Reader、SPAMAP_Codec、SPAMAP_Writer、SPAMAP_Baseline、Transaction、Merge_Commit、Merge_Latest、Merged_State、上一会话、本批结束状态、从 WORL 可达、Recompute_Set、Target_Entries、可用 World_AABB、Write_CLI、TTY_Gate、E3D_Gate_Set、门问、E3D_Session、Gate_Ops、Codec_Check、Probe_Element、MISSION、Release_Docs、发布提交 / 默认构建、Build_Checks、Downstream_Crates，定义不变。以下为本期新增或改义的术语。

- **Phase_4_Evidence_Doc**：基线 `db448d8` 之后新增的 Evidence_Doc，按 `tools/ida/EVIDENCE_TEMPLATE.md` 写，交稿前 `tools/ida/check_evidence.ps1` 通过；其余约束同第三期需求 1 第 7–9 条。
- **Phase_4_Workflow**：本期的开发流程：core 取证 → 读侧 → 写侧 → 真 E3D 门，顺序约束同第三期需求 2。
- **Branch_Owner**：noun 为 BRAN，或 noun 的 `HNGT` 字段为真（`attlib.dat` 中恰为 HANG、LUG、SUPC、TRUNNI）的元素，即 `MPBOX` 交给 `MPBXBR` 的元素。
- **Branch_Member**：Branch_Owner 的直接成员。
- **Branch_Tree**：一个 Branch_Owner 与它的全部 Branch_Member。
- **Branch_Element**：属于某个 Branch_Tree 的元素（Branch_Owner 或 Branch_Member）。
- **Member_Entry**：Branch_Member 的 k = 0 条目（自身的框）。
- **Tube_Entry**：Branch_Member 的 k = 1 条目（从该成员朝尾方向的那段管子的框）。
- **Head_Entry**：Branch_Owner 的 k = 1 条目（头管的框）。
- **Branch_Entries**：一个 Branch_Tree 中全部 Branch_Element 的 Member_Entry、Tube_Entry 与 Head_Entry。
- **Tube_Segment**：`MPBXBR` 为一个 Tube_Entry 或 Head_Entry 所取的两端点、管径与管子规格类型。
- **P_Point**：目录点集（`SCOM.PTRE` 所指的 PTSE 及其 PTAX / PTCA / PTMI / PTPOS 等成员）中的一个点，含位置、方向与通径。
- **Catalogue_Source**：调用方为 Transaction 或 Codec_Check 挂上的只读目录库集合（D2）。
- **Branch_Geometry_Reader**：读侧计算 Branch_Element 的 P_Point 世界位置、Tube_Segment 与管径的部分，不在 `src/write/` 下，不调用 `src/write/` 的代码。
- **Branch_Codec**：SPAMAP_Codec 中按 `MPBXBR` 得出 Branch_Entries（条数、k、键、值、Spatial_Flags）的部分。
- **目录不可达**：一个 Branch_Element 的 SPRE、LSTU、LSRO、HSTU、HSRO 等目录引用在 Catalogue_Source 中解析不到（库未挂、元素不存在或链在中途断开）。
- **Branch_Recompute_Rows**：需求 5 坐实的分支树重算表：每行为一项改动，写明 E3D_Core 对哪些 Branch_Element 做 SPAMAP_Recompute。
- **Rule_Registry**：`src/core_rules.rs` 中的规则表 `RULES` 与 `RuleSet::confirmed`，登记每条 E3D_Core 规则的名称、状态（`Confirmed` / `Unconfirmed`）与 Evidence_Doc 出处。
- **Q16_Branch**：TTY_Gate Q16 组中由 e3d-io 以 Spatial_Policy「要求」写入的 BRAN 及其成员。

## Requirements

### Requirement 1: `MPBXBR` 的 core 取证

**User Story:** 作为写侧开发者，我想把 `MPBXBR` 及其子例程逐行读完并落成取证文档，以便分支树每一条条目的条数、k、框与 flags 都能指回 Core3D.dll 的具体反编译行。

#### Acceptance Criteria

1. THE Phase_4_Evidence_Doc SHALL 为 `sub_102FD2BC` @ `0x102FD2BC` 写明成员框、两端点与 flags 的来源，地址与行号按第三期需求 1 第 8 条书写。须写明的项为：每项读了哪些属性（属性名与 hash）；走了哪条目录链（如 `SPRE → SPCO.CATR → SCOM.PTRE`），链上每一跳读的属性名与 hash；两端点取哪两个 P_Point（ARRI / LEAV 或其他），以及取的是 P_Point 的位置、方向、通径中的哪几项；框取不到时 `MBXPOI` 点框的确切条件，即判定所在的反编译行与条件表达式。
2. THE Phase_4_Evidence_Doc SHALL 为 `sub_102FD9D7` @ `0x102FD9D7` 写明由管子规格（LSTU / LSRO / HSTU / HSRO）取得类型、管径与 flags 的方法。须写明管径取外径还是通径，管径取自哪个元素的哪个属性或目录参数（属性名与 hash，或参数序号），从规格元素到该元素所走的目录链，以及类型值（如 TUBE = 631901）读自哪个属性。
3. THE Phase_4_Evidence_Doc SHALL 为 `sub_102FECE3` @ `0x102FECE3` 与 `sub_102FE6A2` @ `0x102FE6A2` 写明由 Tube_Segment 得出框的算术，每一步给出算式与所在反编译行。须写明的项为：圆管框的半径；端面方向的外扩方式；非 TUBE 类型的框法；计算所用的浮点宽度（单精度或双精度）；算式中出现的每个常数，同时给出十进制值与反编译中的原始字面量。
4. THE Phase_4_Evidence_Doc SHALL 为 `sub_1025B49F` @ `0x1025B49F` 写明连通判定比较的每个量（端点距离、方向、通径或其他）。每个量须写明其阈值（十进制值、单位为 mm 或 mm² 或无量纲）、比较运算符（`<`、`≤`、`>`、`≥` 或 `=`），以及各比较之间是「且」还是「或」。
5. THE Phase_4_Evidence_Doc SHALL 为 `SPKBRK` 写明一个 ATTA 被判为断点的条件，要求同第 4 条，即逐个比较量写出属性名与 hash、阈值与比较运算符。THE Phase_4_Evidence_Doc SHALL 同时写明非断点 ATTA 在走成员时对「上一点」的影响：「上一点」保持不变，还是被更新为该 ATTA 的某个 P_Point。
6. THE Phase_4_Evidence_Doc SHALL 为 `sub_102FE99B` @ `0x102FE99B` 写明队列模式下（`VDEMPR` 以队列为第三参调 `MPBXBR`）哪些 Branch_Member 的 Member_Entry 与 Tube_Entry 被重记、哪些保持不变。判定须以「队列中的元素」与「该元素在成员链上的前后邻」等可由成员表与队列内容确定的关系写出。
7. THE Phase_4_Evidence_Doc SHALL 分别为 BRAN、HANG、LUG、SUPC、TRUNNI 写明 `MPBXBR` 所读的头属性、尾属性、成员管子规格属性与头管规格属性（属性名与 hash）。某项与 BRAN 不同时，须写出差异所在的反编译行。对 Corpus 中实例数为 0 的 noun（LUG、SUPC、TRUNNI），须写明该 noun 在 Corpus 中的实例数为 0，并注明其结论只以 E3D_IDB 坐实，附 E3D_IDB 中的地址。
8. THE Phase_4_Evidence_Doc SHALL 写明 `MPBXBR` 只走 Branch_Owner 的直接成员，还是也下探更深的后代；若下探，须写明下探的层数上限与入选条件。THE Phase_4_Evidence_Doc SHALL 同时写明成员表为空的 Branch_Owner 的头管两端点取自哪两个属性（如头直连尾），以及此时 Head_Entry 是写入还是以「有效 = 0」删除。
9. THE Phase_4_Evidence_Doc SHALL 写明分支树条目的 Spatial_Flags 每一位的来源（反编译行与所读的属性或常数）。THE Phase_4_Evidence_Doc SHALL 按 Corpus 各库最新会话中 Branch_Element 条目实际出现的每个不同 Spatial_Flags 值，分 k = 0 与 k = 1 给出条目个数，并附可复现该计数的命令。
10. THE Phase_4_Evidence_Doc SHALL 在「环境」节记录以下内容：本轮首条调用前与末条调用后 Core_IDB 与 Core3D_IDB 各自的 SHA-256（前后须相同）；IDA 版本号；仓库 HEAD 的 40 位提交号；文中每个被引用的子例程地址经 `tools/ida/check_xrefs.ps1` 核对调用方的结果。
11. IF Core_IDB 或 Core3D_IDB 在本轮首条调用前与末条调用后的 SHA-256 不同，THEN THE Phase_4_Evidence_Doc SHALL 在「环境」节标明该轮无效，并以新一轮读取的结论替换该轮的全部结论；该轮的任何结论不得作为 Rule_Registry 中 `Confirmed` 规则的出处。
12. IF 第 1–9 条中的一项未能读到可写出结论的程度，THEN THE Phase_4_Evidence_Doc SHALL 把该项标为「未坐实」，写明所作假设、须用到它的输入类别，以及该假设在 Corpus 上的反例个数（无法统计时写明原因）；`src/core_rules.rs` 中对应规则保持 `Unconfirmed`（第三期 D7）。
13. IF 第 1–9 条中某项的结论与 Corpus 中 E3D 写出的 Branch_Element 条目（条数、k 或 Spatial_Flags）有 1 处或以上不符，THEN THE Phase_4_Evidence_Doc SHALL 把该项标为「未坐实」，并列出不符的个数与至少 1 个不符元素的引用号。
14. WHEN 第 1–9 条中的一项在 Phase_4_Evidence_Doc 中坐实，THE Rule_Registry SHALL 把对应规则登记为 `Confirmed`，出处写为该 Phase_4_Evidence_Doc 的文件名与节名；文档中标为「未坐实」的每一项，在 Rule_Registry 中都有一条状态为 `Unconfirmed` 的对应规则。

### Requirement 2: 读侧的 P 点、管径与管段

**User Story:** 作为写侧开发者，我想让读侧算出分支成员 P 点的世界位置、管径与每段管子的两端，以便写侧有独立于 `src/write/` 的验收方，下游也能直接用这些量。

#### Acceptance Criteria

1. WHEN 调用方以一个 Branch_Member 与 Catalogue_Source 调用 Branch_Geometry_Reader，THE Branch_Geometry_Reader SHALL 返回需求 1 第 1 条坐实的两端 P_Point，每个含：世界系（WORL）位置（毫米）、世界系方向（单位向量，模长与 1 之差不超过 1e-6）与通径（毫米）；对同一输入重复调用时，返回值逐位相同。
2. WHEN 调用方以一个 Branch_Owner 与 Catalogue_Source 调用 Branch_Geometry_Reader，THE Branch_Geometry_Reader SHALL 按需求 1 坐实的走法返回该 Branch_Tree 的 Tube_Segment 序列，顺序为 `MPBXBR` 的处理顺序：先按成员从尾到头排列 Tube_Entry 段，Head_Entry 段排最后。每段注明：所属元素 refno；段是 Tube_Entry 还是 Head_Entry；两端点世界坐标（毫米）；管径（毫米）；管子规格类型；按需求 1 第 4、5 条该段成立与否；不成立时注明不成立的原因，原因取自需求 1 坐实的条件，包括非算管件、端点取不到、距离平方 < 1 mm²、不连通、管子规格取不到。
3. IF 一个 Branch_Owner 没有 Branch_Member，THEN THE Branch_Geometry_Reader SHALL 返回只含一个 Head_Entry 段的 Tube_Segment 序列，该段的成立与否按需求 1 坐实的头管条件判定。
4. THE Branch_Geometry_Reader SHALL 以 `record::catalogue_pml` 与 `db_param_env::DbElementParamEnv` 的现有表达式求值得出 P_Point 的距离、坐标与通径，不另写一套表达式求值器。
5. IF 一个 Branch_Element 目录不可达，THEN THE Branch_Geometry_Reader SHALL 返回错误，不返回部分结果。错误须指明：该元素 refno、所断的引用属性名（SPRE、LSTU、LSRO、HSTU、HSRO 之一或需求 1 坐实的其他引用属性），以及断点属于未挂的库号、不存在的 refno 或断开的链环中的哪一种。以 Branch_Owner 调用时，错误指明按第 2 条处理顺序遇到的第一个目录不可达的 Branch_Element。
6. IF 一个 P_Point 的表达式无法求值（`catalogue_pml` 返回 `None`），THEN THE Branch_Geometry_Reader SHALL 返回错误，不返回部分结果。错误须指明：P_Point 所在目录元素的 refno、属性名，以及表达式渲染文本（`catalogue_pml::render`）。
7. IF 第 1 条调用所给的元素不是 Branch_Member，或第 2 条调用所给的元素不是 Branch_Owner，THEN THE Branch_Geometry_Reader SHALL 返回错误，指明该元素的 refno 与 noun，不返回任何 P_Point 或 Tube_Segment。
8. FOR ALL Corpus 中至少 20 个 E3D_Authored_Element 的 Branch_Member（覆盖 Corpus 中出现的每个 Branch_Member noun 至少 1 个），Branch_Geometry_Reader 算出的两端 P_Point 世界位置 SHALL 与 E3D_Session 对同一元素的 P 点位置查询回答比较，各轴之差不超过 0.1 mm。所用 E3D 命令、元素清单与逐元素差值记入 Phase_4_Evidence_Doc，作为第二独立来源。
9. FOR ALL Corpus 中目录可达的 E3D_Authored_Element 的 Branch_Tree，THE Branch_Geometry_Reader SHALL 满足以下两点。第一，判为成立的段与 Corpus 中 E3D 写的 k = 1 条目一一对应：判为成立的段，其元素有 k = 1 条目；判为不成立的段，其元素没有 k = 1 条目。第二，每个成立段的两端点各轴都落在对应 k = 1 条目所示的框内，容差 0.1 mm。核对的分支树个数、不一致项清单与复现命令记入 Phase_4_Evidence_Doc。
10. THE Branch_Geometry_Reader SHALL 以只读方式打开 Catalogue_Source 与设计库，调用前后各文件逐字节不变。

### Requirement 3: 分支树条目的编码（Branch_Codec 与 Built_In_AABB 扩展）

**User Story:** 作为写侧开发者，我想让 SPAMAP_Codec 按 `MPBXBR` 为整棵分支树算出与 E3D 逐字相同的条目，以便分支树不再落入 MissingInput。

#### Acceptance Criteria

1. THE Branch_Codec SHALL 为每个 Branch_Member 恰好给出一条 Member_Entry（k = 0），且不论该框是否取到都给出这一条（对应 `MBXGO` 的「有效 = −1」）。框按 D1 取：属于 Built_In_AABB 情形的由 e3d-io 自算，其余取调用方为该元素给出的 World_AABB，多次给出时取最后一次。当成员落入需求 1 第 1 条的 `MBXPOI` 点框条件时，框为该成员世界原点的点框，即框的最小角与最大角都等于该原点。
2. THE Branch_Codec SHALL 为一个 Branch_Member 给出一条 Tube_Entry（k = 1），当且仅当需求 1 坐实的成管条件全部成立。这些条件是：算管件、两端点取到、两端点距离平方 ≥ 1 mm²、连通、规格取到。框按需求 1 第 3 条由 Tube_Segment 算出。任一条件不成立时，Branch_Codec 不给出该成员的 Tube_Entry，并在编码结果中把该成员标为「删除 k = 1」（对应 `MBXGO` 的「有效 = 0」），使上一会话中已有的该成员 k = 1 条目被删除。
3. THE Branch_Codec SHALL 为一个 Branch_Owner 给出一条 Head_Entry（k = 1），当且仅当需求 1 坐实的头管条件全部成立，框按需求 1 第 3 条由头管的 Tube_Segment 算出。头管条件不成立时，Branch_Codec 不给出 Head_Entry，并把该 Branch_Owner 标为「删除 k = 1」。在任何情况下，Branch_Codec 都不为 Branch_Owner 给出 k = 0 条目。
4. THE Branch_Codec SHALL 按需求 1 第 9 条坐实的规则计算 Member_Entry、Tube_Entry 与 Head_Entry 的 Spatial_Flags。Member_Entry 的 Spatial_Flags 依 `sub_102FD2BC` 的坐实结果，Tube_Entry 与 Head_Entry 的 Spatial_Flags 依 `sub_102FD9D7` 的坐实结果。
5. THE Branch_Codec SHALL 以第三期已坐实的 `spamap.rounding`、`spamap.key0`、`spamap.short_axis`、`spamap.zero_extent`、`spamap.bucket`、`spamap.word_sign` 规则，把每条框编成 4 个键字与 7 个值字。键的第 4 字为 k：Member_Entry 取 0，Tube_Entry 与 Head_Entry 取 1。
6. WHERE D1 取推荐默认，THE Branch_Codec SHALL 把需求 1 第 1 条坐实为闭式可算的 Branch_Member 情形纳入 Built_In_AABB。闭式可算指只用成员属性、P_Point 与管径就能算出 Member_Entry 框，这些情形由 e3d-io 自算，调用方无需给框。每个这样的情形都列入 Spec_Ledger，每项写明对应的 noun、所依的规则名与 Evidence_Doc 节。
7. THE Rule_Registry SHALL 为本期每条新规则登记一项，至少包括 `spamap.branch.member_box`、`spamap.branch.tube_box`、`spamap.branch.tube_condition`、`spamap.branch.connect`、`spamap.branch.atta_break`、`spamap.branch.flags`、`spamap.branch.hngt_variants`、`spamap.branch.queue`。每项的状态为 `Confirmed`（附 Evidence_Doc 节）或 `Unconfirmed`（附假设与输入类别）。在 `spamap.branch.tube_condition` 坐实之后，`spamap.coverage` 对 Branch_Owner 的「不说」改为按头管条件判定。
8. IF 编码一个 Branch_Element 的条目须用到状态为 `Unconfirmed` 的规则，THEN THE Branch_Codec SHALL 按所用规则集处理该元素：以 `RuleSet::candidates()` 运行时（Codec_Check 与测试），照常给出该元素的条目，并在该元素编码结果的 `relied_on` 中列出被候选实现替代的全部规则名；以 `RuleSet::confirmed()` 运行时，不给出条目，返回 `NeedsUnconfirmed(规则名)`。两种情况下，Transaction 都视该元素没有可用 World_AABB（第三期需求 6 第 14 条、D7）。
9. IF 一个 Branch_Element 目录不可达，或其 Member_Entry 按 D1 须由调用方给框而调用方未给，THEN THE Branch_Codec SHALL 对该元素返回 MissingInput，并注明所缺的输入（引用的属性名，或「成员框须调用方给出」）。若目录不可达，Tube_Segment 用到该元素 P_Point 的相邻 Branch_Element 也返回 MissingInput，注明同一缺失输入。同一 Branch_Tree 中其余 Branch_Element 的条目照常给出。
10. WHEN Branch_Codec 以会话 640 中一个 `ams8000_0001` BRAN 的状态为输入，THE Branch_Codec SHALL 得出与 SPAMAP_Baseline 中该 Branch_Tree 全部条目逐条相同的 Branch_Entries，比对条数、每条的 4 个键字与 7 个值字。该 BRAN 由 Phase_4_Evidence_Doc 选定，是有 Head_Entry 的 E3D_Authored_Element。它的 refno 与期望条目写入 Evidence_Doc，并作为 `cargo test` 的固定样例；任一项不同时，该测试失败，并报告第一条不同条目的键与成员 refno。
11. IF 一个 Branch_Owner 没有 Branch_Member，THEN THE Branch_Codec SHALL 不给出 Member_Entry 与 Tube_Entry，只按第 3 条判定是否给出 Head_Entry。

### Requirement 4: Corpus 核对使 waiting 归零

**User Story:** 作为仓库维护者，我想让 Codec_Check 与第三期 Property 7 在全量语料上对分支树逐字核对、waiting 归零，以便本期结论有 0 反例的全量出处。

#### Acceptance Criteria

1. THE Codec_Check SHALL 接受 Catalogue_Source 参数（`--catalogue PATH`，可重复，每次一个目录库路径），以只读方式挂载各库，且运行前后各库全部文件逐字节不变（以运行前后各文件的字节长度与内容逐字节比较判定）。
2. IF 某个 Catalogue_Source 路径不存在、不可读或不是可打开的目录库，THEN THE Codec_Check SHALL 在开始任何核对之前终止，以非零退出码结束，输出一条指明该路径与失败原因（不存在 / 不可读 / 非目录库）的错误信息，不输出任何核对报告，且不修改任何输入库或 Catalogue_Source。
3. WHEN Codec_Check 以 `--rules confirmed` 运行于 Corpus 各库最新会话（`ams8000_0001` 853、`ams7999_0001` 213、`ams251142_0001` 10、`TES023` 109），且所带 Catalogue_Source 为 Phase_4_Evidence_Doc「复现命令」节所列的目录库集合（`D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000` 下的 `ams5052_0001`、`ams7351_0001` 等），THE Codec_Check SHALL 报告：`entries_k` 一项 waiting 为 0；四库合计判定数等于合计总数减合计「目录不可达」数（现状合计总数为 11 168 判定 + 14 350 waiting = 25 518）；0 反例。
4. WHEN Codec_Check 以第 3 条的同样参数运行于 SPAMAP_Baseline（会话 640），THE Codec_Check SHALL 报告：`entries_k` waiting 为 0（现状 2 642）；判定数等于总数减「目录不可达」数（现状总数为 986 + 2 642 = 3 628）；0 反例。
5. WHEN `tests/spamap_coverage_real.rs` 的第三期 Property 7 以 `RuleSet::confirmed` 运行于 Corpus 各库最新会话，THE Codec_Check SHALL 报告 coverage waiting 为 0（现状 2 060：BRAN 1 819、HANG 241），判定数等于总数减「目录不可达」数（现状总数为 40 560 + 2 060 = 42 620），并且每个 Branch_Owner 在盘上有 SPAMAP_Entry 当且仅当 Branch_Codec 判其 Head_Entry 成立，0 反例。
6. FOR ALL Corpus 各库最新会话与 SPAMAP_Baseline 中键 refno 为 E3D_Authored_Element 且不属「目录不可达」的 Branch_Element，Branch_Codec 由该元素在所读会话中的状态算出的 Tube_Entry 与 Head_Entry SHALL 与盘上条目逐条 11 字相同，条数与 k 也相同（反例只按第三期需求 4 第 17 条剔除）。
7. FOR ALL 第 6 条所述元素中 Member_Entry 的框属 Built_In_AABB（需求 3 第 6 条）的 Branch_Member，Branch_Codec 算出的 Member_Entry SHALL 与盘上条目逐条 11 字相同。
8. FOR ALL 第 6 条所述元素中 Member_Entry 的框按 D1 须由调用方给出的 Branch_Member，Branch_Codec 以盘上该条目的 6 个值字作为调用方所给的框，编出的 Member_Entry SHALL 与盘上条目逐条 11 字相同（这是对 Key0 与 Spatial_Flags 的核对）。
9. THE Codec_Check SHALL 为每个输入库分列输出以下内容：`entries_k`、Tube_Entry、Head_Entry、Member_Entry（自算）、Member_Entry（给框）五项各自的一致数 / 总数与 waiting 数；「目录不可达」元素数，以及按 refno 升序的前 100 个此类元素，每个附上所断的引用属性名（SPRE、LSTU、LSRO、HSTU、HSRO 之一或多个）；每项按键升序列出的前 100 个反例，含键字与盘上 / 算出的值字。「目录不可达」元素不计入任一项的一致数、总数、waiting 或反例。
10. IF 第 3–8 条的核对出现反例，或「目录不可达」元素数大于 0，THEN THE Phase_4_Evidence_Doc SHALL 逐个列出反例与「目录不可达」元素，并把出现反例的规则在 Rule_Registry 中记为 `Unconfirmed`（未坐实）。
11. IF 「目录不可达」元素数大于 0，THEN THE Spec_Ledger SHALL 记录每个此类元素的成因（库未挂、目标元素不存在或引用链中途断开），并在把本期 Corpus 核对记为完成之前取得用户的书面确认。
12. THE Phase_4_Evidence_Doc SHALL 在「复现命令」节给出第 3–8 条所用的完整 `cargo` 命令（含全部 `--input`、`--session`、`--rules` 与 Catalogue_Source 参数），在同一提交上运行两次时，这些命令的标准输出逐字节相同，且与文档中记录的输出逐字节相同。

### Requirement 5: 分支树的重算时机（D3 / D4）

**User Story:** 作为写侧开发者，我想知道分支树中哪一处改动让 E3D 重记哪些成员的哪些条目，以便 e3d-io 在同样的时机维护同样的条目，不多不少。

#### Acceptance Criteria

1. THE Phase_4_Evidence_Doc SHALL 以 `maplist/MLSADD` @ `0x10220F82`、`maplist/VDEMPR` @ `0x102208C7` 与 `sub_102FE99B` 坐实：一个 Branch_Member 被改动入队后，E3D_Core 对哪些 Branch_Element 重记 Member_Entry、Tube_Entry 或 Head_Entry。结论取下列范围之一或其组合：改动的成员自身、按成员顺序朝头方向第一个链上成员（跳过非断点 ATTA）、Branch_Owner 的 Head_Entry、整棵 Branch_Tree。每项结论注明所依据的函数地址与 `pseudocode.n` 行号范围。
2. THE Phase_4_Evidence_Doc SHALL 给出 Branch_Recompute_Rows，至少覆盖下列改动：Branch_Member 的 POS、ORI、SPRE、LSTU（或 LSRO）、ARRI、LEAV，以及第三期 `spamap.recompute` 判为重算属性的其他属性；Branch_Owner 的 HPOS、HDIR、HBOR、HSTU（或 HSRO）、TPOS、TDIR、TBOR、LHEA、LTAI；Branch_Member 的插入、删除、`reorder`，以及经 `move_to` 移入或移出 Branch_Tree；Branch_Owner 的 POS / ORI 与其祖先的 POS / ORI。每行对 Member_Entry、Tube_Entry、Head_Entry 三种条目分别写明受重算的 Branch_Element（用第 1 条的范围表述），取值限「触发」、「不触发」或「未坐实」。
3. THE Phase_4_Evidence_Doc SHALL 为 Branch_Recompute_Rows 中每一行「触发」或「不触发」注明出处（函数地址与 `pseudocode.n`，或第 4 条的实测会话号）。没有出处的行，以及依赖第 1 条中未读完子例程的行，SHALL 记为「未坐实」，并写明缺什么证据。
4. WHEN 做第 1 条结论的 E3D_Session 实测，THE Phase_4_Evidence_Doc SHALL 记录至少两次改动，各自在一个至少 3 个 Branch_Member 的 Branch_Tree 上执行并 `SAVEWORK`：(a) 改一个 Branch_Member 的 POS；(b) 删一个既非第一个也非最后一个的 Branch_Member。每次改动用 SPAMAP_Reader 逐条比较改动前后两会话中该 Branch_Tree 全部 Branch_Entries 的条数、k、键、值与 Spatial_Flags，并列出发生变化的 Branch_Element 与条目种类。
5. IF 第 4 条实测中某 Branch_Element 的条目发生了变化，而 Branch_Recompute_Rows 对应行把它判为「不触发」；或者某个判为「触发」、按改动预期值会变的条目没有变化，THEN THE Phase_4_Evidence_Doc SHALL 以实测为准，把该行改为「未坐实」，并记下实测会话号与差异。
6. THE Recompute_Set SHALL 在第三期定义的 ①–⑦ 之外并入 ⑧：本批中每一处 Branch_Recompute_Rows 列为「触发」的改动所指的全部 Branch_Element。插入与改动按本批结束状态确定，删除与换出按上一会话确定。Branch_Recompute_Rows 中「未坐实」的行按「触发」处理（第三期 D7）。同一 Branch_Element 被多处改动指到时，在 Recompute_Set 中只出现一次。
7. WHERE D4 取推荐默认，THE Recompute_Set SHALL 不因 Catalogue_Source 中目录元素的改动而纳入引用该目录元素的 Branch_Element（目录库本就不经 Transaction 写入）。
8. WHERE D3 取推荐默认，THE SPAMAP_Writer SHALL 只为 Recompute_Set 中的 Branch_Element 重写条目。不在 Recompute_Set 中的 Branch_Element，其条目的条数、k、键、值与 Spatial_Flags SHALL 与上一会话逐字相同。
9. WHERE D3 取推荐默认，WHEN Transaction 提交一个只含 Branch_Recompute_Rows 中某一行改动的批次，THE SPAMAP_Writer SHALL 使提交前后条目有差异的 Branch_Element 集合是该行「触发」所指 Branch_Element 集合的子集，并且该行「不触发」所指的 Branch_Element 的条目与上一会话逐字相同。SPAMAP_Reader 比较提交前后两会话即可判定。
10. IF Recompute_Set 中的某个 Branch_Element 为目录不可达，或其他原因的 MissingInput，THEN THE SPAMAP_Writer SHALL 按 Spatial_Policy（第三期 D7）处理该批次：「要求」下整批拒写并保持上一会话不变，报告中写明该 Branch_Element 及缺失的输入；「跳过」与「关闭」下按第三期的约定处理。

### Requirement 6: Transaction 的目录访问（D2）

**User Story:** 作为 e3d-io 的调用方，我想把项目的目录库挂给 Transaction，以便它能算分支树的管段框，而设计库之外的文件一字不改。

#### Acceptance Criteria

1. THE Transaction SHALL 提供挂载 Catalogue_Source 的公开方法（加法 API，0.5.0 既有公开方法的签名与语义不变）；该方法可多次调用，每次把给定路径加入 Catalogue_Source，同一路径（规范化后相同）重复挂载只计一次。
2. WHILE Transaction 未挂载 Catalogue_Source，THE Transaction SHALL 对以下三种批次写出与 0.5.0 逐字节相同的设计库文件：Spatial_Policy 为「要求」的批次、Spatial_Policy 为「关闭」的批次，以及 Recompute_Set 不含 Branch_Element 的批次；其中 Recompute_Set 不含 Branch_Element 的批次，提交报告内容也与 0.5.0 相同。Spatial_Policy 为「要求」且 Recompute_Set 含 Branch_Element 时，该批次在 0.5.0 与本期都被拒写、设计库文件不变，但拒写原因由 0.5.0 的 MissingInput 文本改为「未挂目录」（第 7 条）。Spatial_Policy 为「跳过」且 Recompute_Set 含 Branch_Element 时，按第 7 条与需求 7 第 6 条删去这些元素的旧条目，设计库文件与 0.5.0 不同；这一行为变化记入 `CHANGELOG.md`（需求 10 第 4 条）。
3. WHEN 调用方挂载 Catalogue_Source 后提交一个批次，THE Transaction SHALL 只以只读方式打开 Catalogue_Source 中的库，提交前后各目录库文件逐字节不变，且目录库所在目录中没有新增、删除或改名的文件。
4. WHEN 调用方挂载一个目录库，THE Transaction SHALL 记下该库在挂载调用时的最新会话号，此后该 Transaction 的每次提交都按这个会话解析目录引用；挂载之后目录库文件即使被其他进程改动，所用会话也不变，并且不触发 SPAMAP_Recompute（D4）。
5. WHEN 已挂载 Catalogue_Source 的 Transaction 完成一次提交，THE Transaction SHALL 在提交报告中列出 Catalogue_Source 中每个目录库的路径与第 4 条所记的会话号，每库一行，按挂载顺序排列。
6. IF 挂载调用给出的某个路径不存在、无法作为 E3D 3.1 库打开，或与该 Transaction 写入的设计库是同一文件，THEN THE Transaction SHALL 在该挂载调用处返回错误，错误指明该路径与三种原因中的哪一种，本次调用给出的路径一个都不加入 Catalogue_Source，Transaction 的其余状态不变。
7. WHILE Transaction 未挂载 Catalogue_Source，WHEN 本批 Recompute_Set 含须用到目录的 Branch_Element，THE Transaction SHALL 视这些元素没有可用 World_AABB，原因注明「未挂目录」，并按 Spatial_Policy 处理（默认「要求」时拒写整批，逐个列出 refno，设计库文件逐字节不变）。
8. WHILE Transaction 已挂载 Catalogue_Source，IF 本批 Recompute_Set 中某个 Branch_Element 为目录不可达，THEN THE Transaction SHALL 视该元素没有可用 World_AABB，原因注明「目录不可达」以及解析不到的那条引用的属性名（SPRE、LSTU、LSRO、HSTU 或 HSRO）与引用值，并按 Spatial_Policy 处理，处理方式与第 7 条相同。
9. WHEN 已挂载 Catalogue_Source 的 Transaction 提交的批次中，Recompute_Set 不含 Branch_Element，THE Transaction SHALL 写出与未挂载时逐字节相同的设计库文件。

### Requirement 7: 分支树的 SPAMAP 随写入维护

**User Story:** 作为 e3d-io 的调用方，我想让 Transaction 在我写分支、改管件、增删成员时自动维护整棵分支树的条目，以便 E3D 的空间搜索对 e3d-io 写的管道与 E3D 自己写的给出同样的答案。

#### Acceptance Criteria

1. WHERE Spatial_Policy 为「要求」或「跳过」，WHEN Transaction 提交的批次使一个 Branch_Element 进入 Recompute_Set，且该元素的 Branch_Codec 结果既不是 MissingInput、也不依赖未坐实规则，THE SPAMAP_Writer SHALL 使新会话 SPAMAP 表中键 refno 为该元素的条目恰为它的 Target_Entries。条数、k、键、值与 Spatial_Flags 均须逐条相同，不多不少。Target_Entries 由 Branch_Codec 以该元素在本批结束状态（合并时为 Merged_State）下的 Branch_Tree 算出。
2. WHERE Spatial_Policy 为「要求」或「跳过」，WHEN Transaction 成功提交一个含 Branch_Element 写入的批次（insert / set / move_to / reorder / delete 的任意组合），THE SPAMAP_Reader SHALL 读回这样一个新会话条目序列：它等于「上一会话表中键 refno 不属于 Recompute_Set 的条目」与「Recompute_Set 中各元素的 Target_Entries（「跳过」下结果为 MissingInput 或未坐实的元素记为空）」之并，并按键序排列。这一性质由基于性质的 `cargo test` 断言，库副本经 `DbCopy::of` 取得，每次运行不少于 16 例随机批次，每批 1–20 个操作，覆盖上述五种操作与两种 Spatial_Policy（第三期需求 7 第 9 条的模型对照性质扩至分支树）。
3. WHEN 调用方为一个 Branch_Member 给出可用 World_AABB，THE Transaction SHALL 以该值作为该成员 Member_Entry 的框，即使该成员的框也能由 Built_In_AABB 算出。同一成员在一批中给出多次时，取最后一次给出的值。该成员的 Tube_Entry 不受影响，仍由 Branch_Codec 自算。
4. WHEN 调用方以 `Transaction::set_aabb` 为一个 Branch_Owner（BRAN 或 HNGT 为真的 noun，IMAP 为 2）给出 World_AABB，THE Transaction SHALL 以与 0.5.0 相同的签名接受该调用并返回成功（0.5.0 对此返回 `SpatialError::NotGeometric`，这一放宽记入 `CHANGELOG.md`，需求 10 第 3、4 条），不使用该值，照常提交该批，并在提交报告中把该 refno 列为「未使用的 World_AABB」，注明「Branch_Owner 没有 k = 0 条目」。该 Branch_Owner 的 Head_Entry 仍由 Branch_Codec 自算。
5. IF Spatial_Policy 为「要求」，且 Recompute_Set 中至少一个 Branch_Element 的 Branch_Codec 结果为 MissingInput 或依赖未坐实规则，THEN THE Transaction SHALL 拒绝整批提交，不写出新会话，设计库与 Catalogue_Source 各文件逐字节不变。返回的错误须按 refno 升序列出全部此类元素（不只第一个），每个元素附一项原因：目录不可达（附引用属性名，如 SPRE、LSTU、LSRO、HSTU、HSRO），或成员框须调用方给出，或未挂目录，或未坐实规则（附 Rule_Registry 中的规则名）。
6. WHERE Spatial_Policy 为「跳过」，IF Recompute_Set 中一个 Branch_Element 的 Branch_Codec 结果为 MissingInput 或依赖未坐实规则，THEN THE SPAMAP_Writer SHALL 删去新会话中键 refno 为该元素的全部旧条目，不为它登记新条目，照常提交该批的其余写入与其余元素的 Target_Entries，并在提交报告中按 refno 升序列出该元素及第 5 条所列原因之一。
7. WHERE Spatial_Policy 为「关闭」，THE Transaction SHALL 对 `tests/write_stage*.rs` 的每个批次写出与 0.5.0 逐字节相同的文件（固定 `SessionRequest.clock` 与预铸 refno），且新会话的 SPAMAP 表与上一会话的逐条相同，不论批次是否含 Branch_Element 写入。
8. WHEN Transaction 对含 Branch_Element 写入的批次做 Merge_Commit，THE SPAMAP_Writer SHALL 以 Merge_Latest 的 SPAMAP 表为起点，按 Merged_State 中的 Branch_Tree 算 Target_Entries，使第 2 条的性质在以 Merge_Latest 代替上一会话后成立（第三期需求 8 第 1–4 条扩至分支树）。
9. WHEN Transaction 对含 Branch_Element 写入的批次做 dry run，THE Transaction SHALL 报告的分支树待登记条目与待删去条目逐条等于在同一文件状态上提交该批时写出的结果（若提交会被拒，则报告相同的拒绝与相同的 refno、原因列表）。rollback 之后，设计库与 Catalogue_Source 各文件逐字节不变。
10. WHEN Transaction 提交的批次在 Corpus 库副本上插入一个 BRAN 及一列成员，THE SPAMAP_Writer SHALL 写出与原生 BRAN 的 Branch_Entries 除键第 2、3 字外逐条相同的条目，k、值与 Spatial_Flags 逐位相等。原生 BRAN 指该库中一个有 Head_Entry 的 E3D_Authored_Element BRAN。插入的 BRAN 的 HPOS、TPOS、HBOR、TBOR、HSTU、LSTU 取自该原生 BRAN；插入的成员按原顺序排列，SPRE、POS、ORI 与原生 BRAN 的成员相同。这一结果由只用读侧解码的 `cargo test` 断言（第三期需求 2 第 5 条）。skip 只用于样本缺失：库中没有这样的 BRAN（`ams251142_0001`、`TES023`）时，测试改为断言该库合格 BRAN 数为 0 并通过，不以 skip 记过。
11. IF 调用方为一个 Branch_Member 给出的 World_AABB 不是可用 World_AABB，THEN THE Transaction SHALL 按第三期对不可用 World_AABB 的处理来处理该值，不把它用作 Member_Entry 的框，并在 Spatial_Policy「要求」下按第 5 条、「跳过」下按第 6 条对待该成员（原因为「成员框须调用方给出」）。只有在该成员的框也不能由 Built_In_AABB 算出时，才这样对待它。
12. WHEN Recompute_Set 中一个 Branch_Member 没有调用方给出的可用 World_AABB，且按 D1 该成员的 k = 0 框能由成员属性、目录 P_Point 与管径闭式算出（含 `MBXPOI` 点框情形），THE SPAMAP_Writer SHALL 以 Built_In_AABB 算出的框作为该成员 Member_Entry 的框（D1）。

### Requirement 8: `e3d-write apply` 的目录参数

**User Story:** 作为用指令文件写管道的调用方，我想在命令行挂上目录库并在报告里看到分支树的条目，以便不写 Rust 也能写出 E3D 空间可见的管道。

#### Acceptance Criteria

1. WHERE 命令行给出一个或多个 `--catalogue PATH`（可与 `src/bin/e3d-write.rs` 既有的 `--dry-run`、`--spatial`、`--base`、`--on-clash` 任意组合），THE Write_CLI SHALL 在应用第一条指令之前，按命令行出现次序把这些库作为 Catalogue_Source 挂给 Transaction（需求 6 第 1 条），并把 `--catalogue` 写进 USAGE 文本。
2. IF `--catalogue` 后缺少路径值，或所给路径不存在、不能作为 E3D 3.1 库打开（需求 6 第 6 条），THEN THE Write_CLI SHALL 在写任何字节之前以非零退出码结束，消息指明该路径与原因；`--db` 文件与每个已给的目录库文件逐字节不变。
3. IF 同一个 `--catalogue` 路径出现两次以上，或某个 `--catalogue` 路径与 `--db` 指向同一文件（按规范化后的绝对路径比较），THEN THE Write_CLI SHALL 在写任何字节之前以非零退出码结束，消息指明重复的路径；`--db` 文件与每个目录库文件逐字节不变。
4. WHEN Write_CLI 写报告（`--report`），THE Write_CLI SHALL 按 refno 升序列出本批登记与删去的 Branch_Entries：每个 refno 下按键序列出条目，每条给出 4 键字、7 值字、k，并标明「登记」或「删去」。报告另按命令行次序列出每个目录库的路径与所用会话号（需求 6 第 5 条），以及需求 7 第 4、5、6 条列出的 refno 与原因（「未使用的 World_AABB」、拒写原因、跳过原因各列一处）。
5. WHEN Write_CLI 以 `--dry-run` 与 `--catalogue` 运行，THE Write_CLI SHALL 在报告中给出与同一参数下真实提交相同的分支树待登记与待删去条目，或给出相同的拒绝（需求 7 第 9 条）；rollback 后 `--db` 文件与每个目录库文件逐字节不变。
6. IF Transaction 因 Branch_Element 拒绝整批（Spatial_Policy「要求」下出现目录不可达、成员框须调用方给出、未挂目录或未坐实规则，需求 6 第 7、8 条、需求 7 第 5 条），THEN THE Write_CLI SHALL 以与其他拒写相同的退出码 1 结束，消息逐个列出 refno 与原因；`--db` 文件与每个目录库文件逐字节不变；给了 `--report` 时报告的 `error` 中含同样的 refno 与原因清单。
7. WHERE 命令行未给 `--catalogue`，THE Write_CLI SHALL 对 Recompute_Set 不含 Branch_Element 的指令文件写出与 0.5.0 逐字节相同的 `--db` 文件，报告中 0.5.0 已有的字段取值不变，新增的分支条目与目录库字段为空数组；Recompute_Set 含 Branch_Element 时按需求 6 第 2、7 条处理：`--spatial require` 下拒写，`--db` 文件不变，原因为「未挂目录」；`--spatial skip` 下删去这些元素的旧条目并提交其余写入；`--spatial off` 下写出与 0.5.0 逐字节相同的 `--db` 文件。

### Requirement 9: 真 E3D 3.1 验收门（D5）

**User Story:** 作为仓库维护者，我想让真 E3D 3.1 亲口回答 e3d-io 写的管道在空间上存在、管段位置对、随改动更新，以便分支树 SPAMAP 以 E3D 为 oracle 验收。

#### Acceptance Criteria

1. THE TTY_Gate SHALL 以 `e3d-write apply --spatial require`、Gate_Ops 与 `--catalogue`（所挂目录库即门用项目中该目录件所在的库）写入 Q16_Branch：一个 BRAN 带至少 3 个成员，每个成员的 SPRE 与 BRAN 的 HSTU、各成员的 LSTU 均引用门用项目已有、在 Catalogue_Source 中可解析的目录件（无一为目录不可达）；至少一段 Tube_Entry 的 Tube_Segment 两端点距离不小于 500 mm，且有 Head_Entry；会话 USER 为 `e3dio`，所问元素的 refno 取自该次运行的 `--report`，不写死 refno。
2. WHEN TTY_Gate 在 Q16 之前以 Spatial_Policy「关闭」写入同形的对照 BRAN（成员数、目录引用与 Q16_Branch 相同，位置使其全部框与 Q16_Branch 的全部 Branch_Entries 框加余量后都不相交），并以只与对照 BRAN 某段 Tube_Segment 相交、与 Q16_Branch 全部框都不相交的 Probe_Element 为体积做空间搜索，THE E3D_Session SHALL 在回答中省略该对照 BRAN 及其全部成员（Q16，判别力对照）。
3. WHEN TTY_Gate 以只与 Q16_Branch 某段 Tube_Segment 相交、与 Q16_Branch 各成员 Member_Entry 框及 Head_Entry 框都不相交的 Probe_Element 为体积做空间搜索，THE E3D_Session SHALL 在回答中列出该段所属的 Branch_Member（Q16a）。
4. WHEN TTY_Gate 以只与 Q16_Branch 的 Head_Entry 框相交、与各成员的 Member_Entry 框及 Tube_Entry 框都不相交的 Probe_Element 为体积做空间搜索，THE E3D_Session SHALL 在回答中列出该 BRAN（Q16b）。
5. WHEN e3d-io 以 `e3d-write apply --spatial require` 改动 Q16_Branch 一个成员的 POS，使其 Tube_Segment 的框（按 Branch_Codec 对改动后状态算出）与 Q16a 所用的 Probe_Element 不再相交，THE E3D_Session SHALL 在以 Q16a 所用 Probe_Element 为体积的同一空间搜索中省略该成员，并在以只与新 Tube_Segment 框相交、与该成员 Member_Entry 框不相交的 Probe_Element 为体积的空间搜索中列出该成员（Q16c）。
6. WHEN e3d-io 以 `e3d-write apply --spatial require` 删除 Q16_Branch 的一个中间成员（既不是最头也不是最尾的成员），THE E3D_Session SHALL 在以只与跨越被删成员两侧的新 Tube_Segment 框相交、与删除前的全部 Tube_Entry 框及删除后的全部 Member_Entry 框都不相交的 Probe_Element 为体积的空间搜索中，列出朝头方向的相邻成员（Q16d）。
7. WHEN E3D_Session 改动 Q16_Branch 一个成员的 POS（位移使 Branch_Codec 对改动前后状态算出的该成员 Tube_Entry 值至少一字不同）并 `SAVEWORK`，THE E3D_Session 在该会话中写出的该 Branch_Tree 全部条目 SHALL 与 Branch_Codec 以第 1 条所挂的同一 Catalogue_Source 对该 Branch_Tree 在该会话中的状态算出的条目条数相同、逐条 11 字相同，由 SPAMAP_Reader 读该会话核对；有差异时该问输出 `FAIL Q16e` 并列出每条不同条目的 refno、k 与双方 11 字（Q16e）。
8. IF Q16 为 FAIL，或第 1 条的 `e3d-write apply` 以非零退出码结束，或其 `--report` 缺 Q16_Branch 任一元素的 refno、或未登记每个成员一条 Member_Entry、至少一条 Tube_Entry 与一条 Head_Entry，THEN THE TTY_Gate SHALL 对 Q16a–Q16e 一律输出 `FAIL <问号>`（后两种情形对 Q16 也输出 `FAIL Q16`），并在日志中写明触发的情形。
9. THE TTY_Gate SHALL 只以 e3d-io 为其算出的框与所用余量事先判定了相交关系的 Probe_Element 作 Q16–Q16d 的体积（含 Q16c、Q16d 改动后所用的 Probe_Element），判定结果写入 Spec_Ledger；判据与输出格式同第三期需求 10 第 1、12 条：每问输出一行 `PASS <问号>` 或 `FAIL <问号>`，「列出」指该元素的 refno 或名字出现在该问的 `Q VAR` 输出中，「省略」指二者都不出现。
10. THE E3D_Gate_Set SHALL 继续全数 PASS：TTY_Gate 的既有 39 问、`alternate_write_gate.ps1`（含 Q15）与 `format0_gate.ps1`；加上 Q16 与 Q16a–Q16e 后 TTY_Gate 共输出 45 行 `PASS <问号>` 或 `FAIL <问号>`。
11. IF 某问所用 Probe_Element 经 e3d-io 事先判定的相交关系与该问所要求的不符，THEN THE TTY_Gate SHALL 不做该问的空间搜索，对该问输出 `FAIL <问号>`，并把不符的框与余量写入 Spec_Ledger。
12. IF E3D_Session 在 Q16–Q16e 某问中未产出该问的 `Q VAR` 输出（会话中途退出，或该问日志段含 `(2,536)` 或其他 E3D 错误号），THEN THE TTY_Gate SHALL 对该问输出 `FAIL <问号>`，不把未产出的回答计为「省略」，并在日志中写明该问的日志段。

### Requirement 10: 回归、兼容与文档

**User Story:** 作为下游 crate 的维护者，我想让第四期不破坏既有读写行为与公开接口，并让 MISSION 与发布说明如实写出分支树 SPAMAP 的来源，以便升级只需处理 CHANGELOG 列出的变化。

#### Acceptance Criteria

1. THE Build_Checks SHALL 在发布提交上以 `cargo test --no-fail-fast` 运行时 0 失败，且 `db448d8` 上通过的每条测试（实测基线 864 passed / 1 failed / 35 ignored，其中 861 passed 属纯 `db448d8` 源码、另 3 条属 1.2 的 `tests/write_stage11_off_compat.rs`）以同名继续通过；被删除、改名或改为 ignored 的基线测试须在 `CHANGELOG.md` 的 `Unreleased` 节逐条列出原名与替代测试名，ignored 总数不超过 35 加本期新增且注明原因的 ignored 条数；样本 skip 提示不超过 9 条，skip 不计为通过。
2. THE Build_Checks SHALL 在发布提交上使 `cargo clippy --all-targets` 0 error、warning 不超过 63 条，`cargo doc` 0 error、warning 不超过 26 条，且 `db448d8` 与发布提交之间有改动的 `.rs` 文件所报 warning 为 0 条；`tools/e3d/regression.ps1` 以 full 模式运行退出码为 0。
3. THE Transaction SHALL 保持公开 API 只做加法：0.5.0 中每个公开类型、公开方法的签名与 Write_CLI 的每个既有选项保持不变，默认 Spatial_Policy 仍为「要求」，新增的只有 Catalogue_Source 相关 API 与 Write_CLI 的 `--catalogue PATH`（可重复）；0.5.0 已有的公开 struct 若新增字段，该 struct 须标 `#[non_exhaustive]`，否则在 `CHANGELOG.md` 写明迁移方法。以下例外须在 `CHANGELOG.md` 逐条写明并附迁移方法：`Transaction::set_aabb` 对 Branch_Owner 由返回 `SpatialError::NotGeometric` 改为成功（签名不变，需求 7 第 4 条）；`RuleId::ALL` 的类型由 `[RuleId; 30]` 改为 `[RuleId; N]`（N 为本期登记后的规则数）；本期新标 `#[non_exhaustive]` 的公开 enum（如 `MissingReason`、`RecomputeCause`）与新增字段的未标 `#[non_exhaustive]` 的公开 struct（如 `spatial::check::Checked`）。这些改动落地之前，须在 Downstream_Crates 中搜索受影响类型的穷尽 `match`、结构体字面量与对 `RuleId::ALL` 长度的依赖；搜到任一处即与第 7 条冲突，先停下取得用户确认再继续。
4. THE Release_Docs SHALL 在 `CHANGELOG.md` 的 `Unreleased` 节各写一条：分支树 SPAMAP 维护（Member_Entry、Tube_Entry、Head_Entry）、Catalogue_Source API 与 `--catalogue`、Built_In_AABB 新增的情形（含 `MBXPOI` 点框情形），以及「写进 Branch_Tree 的批次在挂上 Catalogue_Source 后不再在默认 Spatial_Policy 下被整批拒写；未挂或目录不可达时仍按 Spatial_Policy 处理」这一行为变化。THE Release_Docs SHALL 在同一节另写三条与 0.5.0 的行为差异：未挂 Catalogue_Source、Spatial_Policy 为「跳过」且 Recompute_Set 含 Branch_Element 时，这些元素的旧条目被删去（需求 6 第 2 条）；Spatial_Policy 为「要求」下同类批次的拒写原因改为「未挂目录」；`Transaction::set_aabb` 对 Branch_Owner 改为成功（需求 7 第 4 条）。
5. THE MISSION SHALL 在 Out of scope 节写明 D1 所定的分支树框来源（Tube_Entry 与 Head_Entry 由 e3d-io 依目录 P_Point 与管径自算，须用目录几何集 GMRE / GMSE 原语的 Member_Entry 框由调用方给出），并把以下各项继续列为不做：目录几何集原语的包围盒求解、目录库的自动发现、目录库改动触发的 SPAMAP_Recompute、模型生成与渲染。
6. THE Release_Docs SHALL 在 `README.md` 中把 TTY_Gate 的门问数写为发布提交上 TTY_Gate 实际运行 PASS 的门问数，逐个列出 Q16 与 Q16a–Q16e，并以仓内相对路径引用本期每份 Phase_4_Evidence_Doc，每个路径在发布提交上指向存在的文件。
7. THE Downstream_Crates SHALL 不改源码即对新版本 `cargo check` 通过（检查方式同第三期需求 15 第 4 条）。
8. WHEN 调用方未挂 Catalogue_Source 且一个批次的 Recompute_Set 不含 Branch_Element，THE Transaction SHALL 在同一输入库与同一批次下写出与 0.5.0 逐字节相同的库文件，并返回与 0.5.0 相同的成功或拒写结果。
9. IF 第 1、2、6、7 条中任一检查在发布提交上未通过，THEN THE Release_Docs SHALL 不把 `CHANGELOG.md` 的 `Unreleased` 节改为版本号节，该提交不作为发布提交。

### Requirement 11: 本期不做与触发条件

**User Story:** 作为规划者，我想把本期不做的项与其纳入条件写清，以便触发条件出现时直接升级为下一件事。

#### Acceptance Criteria

1. THE Spec_Ledger SHALL 把下列 5 项列为本期不做，每项各占一条，写明三件事：可观察的触发条件（由谁、在何处、看到什么）、触发时由谁核实，以及触发后升级成的下一件事的名称。这 5 项是：`Transaction::delete` 删除整棵子树（触发：调用方书面要求随元素删除其后代）；类型 17 逐槽三方合并与冲突 576（触发：一次 Merge_Commit 中本批与 Merge_Latest 改了同一元素的同一个类型 17 属性）；`AttrValue` 加 `TextList`（触发：调用方书面要求写文本列表属性）；外部输入改动后重算引用它的元素（含 D4 的目录库改动；触发：Phase_4_Evidence_Doc 坐实 E3D_Core 在该改动所在的会话里重算这类条目，或一道门因此失败）；在 Branch_Tree 之外新增 Built_In_AABB noun（触发：调用方书面提出某个 noun 的自算需求，或第三期 D1 改选备选 B）。
2. WHERE D1 取推荐默认，THE Spec_Ledger SHALL 把「目录几何集（GMRE / GMSE 原语）的包围盒自算」列为本期不做，触发条件为用户改选 D1 备选 A；按第 1 条的格式写明核实者与下一件事。
3. WHERE D2 取推荐默认，THE Spec_Ledger SHALL 把「由 MDB / 系统库自动发现目录库」列为本期不做，触发条件为调用方书面提出不显式挂 Catalogue_Source 的需求；按第 1 条的格式写明核实者与下一件事。
4. IF 本期某道门的门问或某条测试因第 1–3 条所列任一不做项失败，THEN THE Phase_4_Workflow SHALL 先取得用户对范围变化的书面确认，再为该项在本 requirements.md 中补一条带验收标准的需求，纳入本期；在确认之前，该门问或该测试保持失败状态，不得标为 PASS，也不得改为 ignored。
5. IF 用户对第 4 条的范围变化不予确认，THEN THE Phase_4_Workflow SHALL 在 Spec_Ledger 的该项下记录失败的门问或测试名称、失败现象与用户的决定；该门问或测试只可按用户的决定处理（标 ignored 并写明原因，或从门中移除），且本期不得为该项新增需求。
6. WHEN 第 1–3 条中任一项的触发条件在本期内出现，且该项未导致第 4 条所述的失败，THE Phase_4_Workflow SHALL 在 Spec_Ledger 的该项下标记「已触发」，写明出现的日期、出处（调用方请求、Phase_4_Evidence_Doc 或门的名称）与看到的现象；该项保持不做，留作下一件事。
7. THE Phase_4_Workflow SHALL 使本期每个写侧提交（改动 `src/write/` 的提交）的父提交中已经有两样东西（第三期需求 2 第 1、2 条的顺序约束）：一是坐实该提交所实现规则、并通过 `tools/ida/check_evidence.ps1` 的 Phase_4_Evidence_Doc，二是读侧解码（Branch_Geometry_Reader 或 Branch_Codec 中对应该规则的代码及其测试）。
8. IF 某个写侧提交的父提交中缺第 7 条所列的 Phase_4_Evidence_Doc 或读侧解码，THEN THE Phase_4_Workflow SHALL 不把该提交并入 `write-path`，直到缺的那一项先行提交为止。
