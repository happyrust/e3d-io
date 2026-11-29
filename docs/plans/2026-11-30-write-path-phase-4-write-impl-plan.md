# 计划：写路径第四期（e3d-io-write）写入功能实现开发

状态：**评审通过**（2026-11-30 01:50，Plannotator 门 `approved`，无批注 → W-Q1～W-Q6 全按推荐项 A；W-Q6 推送在执行前仍须用户本人单独确认）→ S0 执行中
日期：2026-11-30
分支 / worktree：`write-path` @ `D:\work\plant-code\old\vendor\e3d-io-write`，HEAD `0c63c47`（领先 `github/write-path` 118 个提交，工作区干净）；`main` @ `D:\work\plant-code\old\vendor\e3d-io`，HEAD `fdf8ff1`（领先 `github/main` 21 个提交，工作区干净）；`Cargo.toml` 0.5.0。
依据：`.kiro/specs/write-path-phase-4-branch-spamap/{requirements,design,tasks}.md`；四份 `docs/evidence/2026-11-04-spamap-branch-{walk,member,tube,recompute}.md`；`main` 上的 `docs/plans/2026-11-29-write-path-audit-and-next-plan.md`；本次对 `src/write/`、`src/spatial/`、`src/bin/e3d-write.rs` 与 `tools/e3d/` 的只读源码复核（§1）。

## 0. 结论与路线

1. **承接边界。** 上一份计划（`2026-11-29`）已完成 `main` 收拾（P0）、离线回归基线恢复（P1.1/P1.2/P1.4）、`e3d-io-write` 重建与合入 `main`（P3.1–P3.4）、Off 金样重录（`54f1ff7`，116 条全过）、`POD` 缺管拒绝（Q9-A）、`DbElementParamEnv` 下游兼容别名（Q11-A）与样本根环境变量改造（Q12-A），当前 `write-path` 离线回归 1043 过 / 0 败 / 35 忽略。当时留待另起计划细化的是 **第四期写侧实现（W1–W3）、Q15 空叶修复、Q16 真机门禁与第 13 组收尾**。
2. **硬门槛关系（G1，需求 11.7 / 11.8）。** 任何改动 `src/write/` 的第四期功能提交（`9.2` 起），其父提交必须先具备通过 `check_evidence.ps1` 的四份 `Phase_4_Evidence_Doc` 与 0 失败、未跳过的读侧 Corpus 测试（`4.9`、`5.9`、`6.6`）。因此本计划把通往 `8.1` 的读侧收口列为前置阶段 **S0**，写侧主体按 **S1（W1 目录挂载）→ S2（Q15 空叶修复）→ S3（W2 `plan` 与 `Recompute_Set ⑧`）→ S4（W3 `e3d-write --catalogue`）→ S5（Q16 门禁与真 E3D 时段）→ S6（文档、全量回归与合流）** 推进。
3. **本次源码复核查清的六处关键实现细节（§1.2 I1–I6）**，均已在 §2 的详细设计中落定，避免实施期返工：
   - **I1 `HeadwardNeighbour` 语义分歧**：Core3D 源码跳过中途非断点 `ATTA`，指向朝头方向第一个链上成员，与需求 5.1 字面「紧邻的一个成员」不同；且「成员插入」「Branch_Owner 祖先位姿」两行源码未读穿，坐实前走 D7 `WholeTree`。
   - **I2 D1 下成员 `k = 0` 框分布**：`MBXCOM` 有效框全部取自目录几何集（`GMRE`/`GMSE`）或 `BEND` 缓存 GML，闭式可算的只有无效框回退 `MBXPOI` 点框；维持 D1 默认时几乎全部目录有效成员须由调用方给框，需在 `S0`（`6.7`）实测计数后确认。
   - **I3 `plan.rs` 按 `(refno, k)` 局部编辑与 `RecordItemPatch` 两处缺口**：现 `plan.rs` 按元素整删整插，且 `target.is_empty()` 时不发 `0x8000_0001` 记录槽补丁、`unused_aabb` 只看「未进集」；分支树须改为按进集 `EntryKind` 局部更新 `k`，对变为 `Remove` 的 `k = 1`（含退化为 0 条目的 `Branch_Owner`）照写 `0x8000_0001` 槽，「跳过」下缺值按元素整体删旧，`Branch_Owner` 给框恒入 `unused_aabb`。
   - **I4 `index_cow.rs:184` 空叶 panic（Q15 阻断根因）**：叶页条目删空时 `split_entries(vec![])` 返回单空块，`chunk[0].refno` 越界；对照 `keyed_cow.rs:448`，单空块沿用父页既有分隔键、不入 `extra`，在 `G1` 通过后单独一笔先红后绿修复即可解锁 Q15。
   - **I5 写侧 `StateDesignHost` 下 `POD` / `IPARAM` / `APAR` 的错误归类**：`6d4e4e6` 已让管外径缺失返回 `BranchGeometryError::Unevaluable`；写侧 `plan.rs` 将其映射为 A 类缺失（带 `catalogue_pml::render` 文本），「要求」拒整批、「跳过」删旧入 `skipped`，不产生错位条目。
   - **I6 `e3d-write` 校验与报告落点**：下游四项搜索全部 0 命中，全仓测试无 `BRAN` 上的 `NotGeometric` 断言；CLI 对重复 `--catalogue` 按规范化路径报错（严于 `Transaction::mount_catalogue` 的幂等去重），`--report` 顶层新增 `catalogues` 与 `branch_entries`。

---

## 1. 现状与源码复核

### 1.1 第四期任务矩阵（基于 `write-path` @ `0c63c47`）

叶子任务合计 104 项：已勾 44 项，未勾 60 项；13 个 Checkpoint 待逐组签收。

| 组 | 模块 / 阶段 | 已勾 | 未勾项与性质 |
|---|---|---|---|
| 1 | 基线与 Off 金样 | 2/3 | `1.3` 检查点；另 `phase3\ams7999_0001` 待重钉 |
| 2 | E0 Core 取证 | 12/14 | 四份文档均已 `check_evidence.ps1` PASS；差 `2.13` 真 E3D 分支重算实测、`2.14` 检查点 |
| 3 | R0 规则注册表 | 5/6 | 41 条规则与 `branch_recompute_row` 已齐（`93f3b8e`）；差 `3.6` 检查点 |
| 4 | R1 目录、宿主、几何读取 | 8/11 | 差 `4.9` 段成立 Corpus 测试（Property 5）、`4.10` 真 E3D P 点核对、`4.11` 检查点 |
| 5 | R2 编码、成员框、覆盖 | 9/10 | `BranchCodec`、`member_box`、`coverage_with_branches`、`5.9` 均已在树上；差 `5.10` 检查点 |
| 6 | R3 `spamap-check --catalogue` | 6/8 | 差 `6.7` 候选 Corpus 核对回填与 D1 计数（需用户）、`6.8` 检查点 |
| 7 | 规则坐实与 Corpus 归零 | 0/14 | `7.1–7.11` 11 条规则逐条坐实、`7.12` `confirmed` 下 waiting 归零、`7.13` 目录不可达确认（需用户）、`7.14` 检查点 |
| 8 | G1 取证门槛 | 0/2 | `8.1` 父提交核查与填表（含说明 `9dbaa87`、`14ce4b5`）、`8.2` 检查点 |
| 9 | **W1 `Transaction::mount_catalogue`** | 1/6 | `9.1` 下游搜索已勾（0 命中）；差 `9.2–9.5` 实现与测试（Property 15、16）、`9.6` 检查点 |
| 10 | **W2 `plan` 与 `Recompute_Set ⑧`** | 1/12 | `10.1` 下游搜索已勾（0 命中）；差 `10.2–10.11` 实现与测试（Property 13、14、17–22）、`10.12` 检查点 |
| 11 | **W3 `e3d-write --catalogue`** | 0/4 | `11.1–11.3` CLI 与报告实现及测试（Property 23、24）、`11.4` 检查点 |
| 12 | **Q16 TTY 门禁组** | 0/7 | `12.1–12.4` 离线脚本与自检、`12.5` 真 E3D 45 问 + Q15 + format0、`12.6–12.7` |
| 13 | **文档、全量回归与收尾** | 0/7 | `13.1–13.3` 文档、`13.4` full 回归、`13.5`（已裁决不做 `cargo check`）、`13.6–13.7` |

### 1.2 本次源码与证据复核发现

- **I1 `HeadwardNeighbour` 与未读穿的两行重算规则（`docs/evidence/2026-11-04-spamap-branch-recompute.md`）。**
  - 在队列模式下，`MPBXBR`（`n = 105`、`n = 222`）与 `MBXPAR`（`n = 59–73`）遇到非断点 `ATTA`（`v17 == 0`）既不接手也不清零待重算标志 `v11`，因此头向重算 `Tube_Entry` 的邻居是 **朝头方向第一个链上成员（非 ATTA 或 `SPKBRK` 断点 ATTA）**。若按需求 5.1 字面取原始成员表的紧邻项，隔着非断点 `ATTA` 时会漏算真正承载管段的链上成员（见 W-Q2）。
  - 队列模式下 `Head_Entry` 触发是条件性的（`MPBXBR n = 229–231`：某入队成员到头之间已无链上成员，或头侧最近成员入队）；在 `BranchRow` 四种 `Scope` 表达下归为 `(Trigger::Triggers, vec![Scope::OwnerHead])`（多算头管时若字节未变，净编辑为空，满足 Property 14「有差异的集合 ⊆ 触发集合」）。
  - `Branch_Member 的插入` 与 `Branch_Owner 祖先的 POS、ORI` 两行在 `recompute.md` 标为「未坐实」。按需求 5.6 与 D7，即使 `7.10`/`7.11` 落地，这两行若不补读 IDA 调用点，仍保持 `(Trigger::Unconfirmed, vec![Scope::WholeTree])`，不影响正确性与离线性质测试。
- **I2 D1 成员框在源码中的真实落点（`docs/evidence/2026-11-04-spamap-branch-member.md` 2.6 节）。**
  - `MBXCOM`（`0x102FD2BC`）只在两条路径产出有效框：目录几何集 `SCOM -> GMRE -> MBXCAT`（`GMRE`/`GMSE` 原语），或 `BEND` 在 `GMRE` 失败时走 `MBXGML` 缓存几何。唯一不读目录几何集的闭式路径是框无效时的 `MBXPOI` 零外扩点框（`min = max = 成员世界原点`，`flags = 0`）。
  - 因此在 D1 推荐默认下，`BUILT_IN_MEMBER_CASES` 只含 `MBXPOI` 点框情形；凡 `SPRE -> CATR -> SCOM -> GMRE` 可达的常规管件，写侧若调用方未 `set_aabb` 都会返回 `MissingReason::MemberBoxNeeded`。`6.7` 将统计全语料各 noun 落入 `NeedsCaller` 的精确数量交你确认（W-Q4）。
- **I3 `src/write/spamap/plan.rs` 与 `mod.rs` 接入分支树时的三处结构差异。**
  1. **按 `(refno, k)` 局部编辑**：现 `plan.rs:316, 379–386` 把 `old_by_refno.remove(&r)` 的全部条目整批删光再插入 `target`。分支树在 `Recompute_Set ⑧` 下可能只重算某成员的 `Tube_Entry`（`k = 1`）而不动其 `Member_Entry`（`k = 0`）（此时调用方不必为未重算的 `k = 0` 重新给框！）。因此未进集的 `k` 必须原样保留在表中，也不发 `RecordItemPatch`。
  2. **`k = 1` 变为 `Remove` 时的 `RecordItemPatch`**：现 `plan.rs:399` 写的是 `if !target.is_empty()` 才对消失的 `k` 发 `key0: 0x8000_0001`。对非分支元素（只有 `k = 0`，要么有条目要么被删/跳过）这没问题；但 `Branch_Owner` 只有 `k = 1`（`Head_Entry`），当头管从成立变为不成立（`KDisposition::Remove`）时，该 `Branch_Owner` 仍在库里且目标条目数为 0，旧 `k = 1` 槽必须写成 `0x8000_0001`（`src/write/spamap/mod.rs:136–137` 已支持按 `patch.k` 扩容并以 `0x8000_0001` 填充）。
  3. **`Branch_Owner` 上的 `unused_aabb`**：现 `plan.rs:297–301` 只把「不在 `set` 中」的 `given` 列入 `unused_aabb`。按需求 7.4 与 Property 18，给在 `Branch_Owner`（`records_its_members(noun)` 为真）上的框即使该 `Branch_Owner` 进了重算集也不使用，必须一并归入 `unused_aabb`，且不传给 `BranchCodec::encode_tree` 的 `given` 闭包。
- **I4 `src/write/index_cow.rs:184` 空叶越界（Q15 失败根因）。**
  - `tasks.md` 基线记录：`alternate_write_gate.ps1` 的 `q15_delete` 在一口气删光新插入的 `K = C - M` 个元素时，某个分裂出的索引叶页条目数降为 0，`split_entries(vec![])` 返回 `vec![vec![]]`，`index_cow.rs:184` 执行 `let min_key = chunk[0].refno;` 触发越界 panic。
  - 根因与修法：对照同仓 `src/write/keyed_cow.rs:448–456`，`min_key` 只在 `chunks.len() > 1` 的后续分片（`extra`）中被父页用作新分隔键；第一个分片（`first_page`）在父页里沿用原有槽位的 `entry.refno`（查找落入该空叶即返回 `None`，无需删除父页槽位，也不破坏 `choose_child` 不变式），而空 `rebuilt` 绝不会分裂出第二个分片。把 `chunk[0].refno` 改为 `chunk.first().map(|e| e.refno)`（`extra` 侧 `expect` 非空分片），即可在不改变任何非空叶写出字节的前提下消除该 panic。
- **I5 `StateDesignHost` 下跨库属性在写侧的行为（衔接 Q9）。**
  - `write-path` 上的 `6d4e4e6` 已保证：当目录件 P 点公式读取 `ATTRIB RPRO PLOD` / `ATTRIB POD` 且管件规格在目录库（`StateDesignHost` 只读设计库 `EndState`，留 `pipe_outside_diameter_miss()`）时，`BranchGeometry::p_point` 返回 `BranchGeometryError::Unevaluable { at, attr, text }`。
  - 在写侧 `plan.rs` 中（按 `design.md` Error Handling），`Unevaluable` 归为 A 类缺失（转入 `MissingReason`，携带目录元素、属性名与 `catalogue_pml::render` 文本）：`Require` 下整批拒写且库文件逐字节不变，`Skip` 下删去该元素旧条目并记入 `SpatialReport.skipped`。AMS 四本目录库 372 万条公式 0 条命中 `POD`，Q16 与 Corpus 往返测试完全不受阻；APS 支架目录库 `acp7320` 若在未给框/管径不可解时进入写侧，会安全拒写或跳过而非写错坐标。
- **I6 CLI 与下游兼容性复核（`src/bin/e3d-write.rs`、`tests/`）。**
  - `tasks.md` 的四项下游只读搜索（`3.1`、`6.1`、`9.1`、`10.1`）均已完成且 0 命中；全仓 `tests/` 搜索 `NotGeometric` 只命中 `tests/write_stage8_spamap_api.rs:20`（测的是 `ZONE`，不是 `BRAN`），因此 `9.3` 放宽 `set_aabb` 不会破坏任何既有测试。
  - `e3d-write.rs` 当前直接用 `TemplateProvider::open(desvir)`，未构造 `SchemaPack`；W3 在 `args.catalogues` 非空时调一次 `SchemaPack::open(&args.schema)` 传给 `tx.mount_catalogue` 即可。`--report` 顶层对象（`out.report`）新增 `"catalogues"` 与 `"branch_entries"` 两个数组字段，未给 `--catalogue` 时均输出 `[]`，0.5.0 既有字段保持原位原值（需求 8.4、8.7）。

---

## 2. 写侧详细设计

### 2.1 W1：目录挂载 API 与 `set_aabb` 放宽（需求 6、7.4）

1. **`Transaction` 字段与方法（`src/write/transaction.rs`）**
   - `Transaction<'a>` 新增私有字段 `catalogue: Option<Rc<CatalogueSource>>`（`open_at` 初始化为 `None`）。
   - 新增公开方法：
     ```rust
     pub fn mount_catalogue(
         &mut self,
         path: impl AsRef<Path>,
         schema: &SchemaPack,
     ) -> Result<&CatalogueMount, TransactionError>
     pub fn catalogues(&self) -> &[CatalogueMount]
     ```
   - 三项原子检查（失败时 `self.catalogue` 与事务其余状态完全不变）：
     1. `path` 不存在 → `SpatialError::Catalogue(CatalogueMountError::NotFound { path })`；
     2. `std::fs::canonicalize(&path)` 与 `std::fs::canonicalize(&self.path)` 相同 → `CatalogueMountError::SameAsDesign { path }`（在调 `CatalogueSource::mount` 之前拦住，保证设计库绝不进入 `CatalogueSource`）；
     3. 首次挂载时先在局部变量调 `CatalogueSource::new(schema)` 再 `mount(&path)`，都成功才写入 `self.catalogue = Some(Rc::new(source))`；后续挂载若 `Rc::get_mut` 可得则原地 `mount`（`CatalogueSource::mount` 内部先在临时槽验证，失败不污染 `mounts`）。
2. **`SpatialStage`、`SpatialReport` 与 `SpatialError`（`src/spatial/mod.rs`、`src/write/spamap/mod.rs`）**
   - `SpatialError`（已标 `#[non_exhaustive]`）加 `#[error(transparent)] Catalogue(#[from] CatalogueMountError)`。
   - `SpatialReport`（已标 `#[non_exhaustive]`）加 `pub catalogues: Vec<CatalogueMount>`；`SpatialStage::report()` 用 `self.catalogue.as_deref().map_or_else(Vec::new, |c| c.mounts().to_vec())` 填入，因此即使 `SpatialPolicy::Off` 或空重算集，已挂目录也会如实反映在 `SpatialReport.catalogues`（满足 Property 15）。
   - `Transaction::stage_batch` 把 `catalogue: self.catalogue.clone()` 传入 `SpatialStage`；`commit_observed` 遇 `WriteError::Moved` 循环重 `stage_batch` 时复用同一个 `Option<Rc<CatalogueSource>>`，不重新开库，钉住的 `sesno` 不变（需求 6.4）。
3. **`Transaction::set_aabb` 放宽（`src/write/transaction.rs:359–373`）**
   - 原校验只放行 `matches!(imap_of(noun), 1 | 5 | 7)`。
   - 改为放行三类：`matches!(imap_of(noun), 1 | 5 | 7)`、`rules::records_its_members(noun)`（五个 `Branch_Owner` noun：照收，到 `plan` 列入 `unused_aabb`），或 `self.owner_of(refno)?` 存在且其 `draft_noun` 满足 `records_its_members`（`Branch_Member`：成员 noun 的 IMAP 可能不是 1/5/7，不看成员自身 IMAP）。其余非几何 noun（如 `WORL`、`SITE`、`ZONE`、`PIPE`、`EQUI`）仍返回 `SpatialError::NotGeometric`。

### 2.2 Q15 前置修复：`index_cow.rs` 空叶处理

- **位置**：`src/write/index_cow.rs:180–195`。
- **改动**：
  - `let chunks = self.split_entries(rebuilt);` 当 `rebuilt` 为空时返回单元素 `vec![vec![]]`。
  - 将 `let min_key = chunk[0].refno;` 改为 `let min_key = chunk.first().map(|e| e.refno);`。
  - `first_page` 丢弃 `min_key`（父内部节点保留原 `entry.refno` 分隔键，根叶为空时直接成为 0 条目根叶页）；`extra` 分片仅在 `rebuilt.len() > self.max_entries` 时出现，每个 `extra` 分片必非空，`min_key.expect("split chunk is non-empty")` 安全成立。
- **兼容性**：任何未把某叶删空的批次，生成的页号与每页字节与修改前逐位相同，116 条 Off 金样与 `main` 五份金样零变化。

### 2.3 W2：`Recompute_Set ⑧` 与 `plan.rs` 分支路径（需求 5.6–5.10、需求 7）

1. **原因与报告类型扩展（`src/spatial/mod.rs`）**
   - `MissingReason` 与 `RecomputeCause` 均加上 `#[non_exhaustive]`。
   - `MissingReason` 新增：
     - `NoCatalogue`
     - `CatalogueUnreachable { attr: &'static str, value: RefNo, cause: String }`（`Unevaluable` 也归入此类或以可读原因串表达，指明目录元素、属性与 `catalogue_pml::render` 文本）
     - `MemberBoxNeeded`
   - `RecomputeCause` 新增：`Branch { change: BranchChange, at: RefNo, kinds: Vec<EntryKind> }`。
2. **`branch_recompute` 算法（`src/write/spamap/plan.rs`，不读 `CatalogueSource`）**
   - 辅助判定：`is_branch_owner(state, r)` = `state.noun(r).is_some_and(rules::records_its_members)`；`branch_owner_of(state, r)` = 若 `is_branch_owner(state, r)` 则 `Some(r)`，否则 `state.owner(r).filter(|&o| is_branch_owner(state, o))`。
   - 遍历 `touched`（`end.drafts().keys()` ∪ `reordered`），识别九种 `BranchChange`：
     - 在 `end` 中归属 `Branch_Tree` 的改动：
       1. `MemberInserted`：`end.inserted(r)` 且 `end.owner(r)` 是 `Branch_Owner`；
       2. `MovedIn`：`moved` 且新 `owner` 是 `Branch_Owner`；
       3. `MemberReordered`：`reordered.contains(&r)` 且 `end.owner(r)` 是 `Branch_Owner`；
       4. `MemberAttr { attr }`：`!inserted`、仍在同一（或新）`Branch_Owner` 下，对 `changed_attrs(old, new)` 中每个满足 `recompute_row(noun, attr) != DoesNotTrigger`（及 `POS`/`ORI`/`SPRE`/`LSTU`/`LSRO`/`ARRI`/`LEAV`）的 `attr`；
       5. `OwnerPose`：`is_branch_owner(end, r)` 且 `changed_attrs` 含 `POS` 或 `ORI`；
       6. `OwnerAttr { attr }`：`is_branch_owner(end, r)` 且 `changed_attrs` 含非 `POS`/`ORI` 的分支头尾/规格重算属性；
       7. `AncestorPose`：`r` 的 `changed_attrs` 含 `POS`/`ORI`（或 `moved`），沿 `end` 下探（在 `Branch_Owner` 处停住收集该 `Branch_Owner`，不要求 `mpbox_walks_below(owner)` 为真）。
     - 在 `end.previous_state()` 中归属旧 `Branch_Tree` 的改动：
       8. `MemberDeleted`：`r` 被删（或其祖先被删）且旧 `owner` 是 `Branch_Owner`（树若未整棵被删，对旧树仍在 `end` 中的成员展开）；
       9. `MovedOut`：`moved` 且旧 `owner` 是 `Branch_Owner`。
   - 查 `core_rules::branch_recompute_row(owner_noun, change)` 展开 `(refno, EntryKind)`：
     - `Trigger::DoesNotTrigger` → 空；`Trigger::Triggers` 或 `Trigger::Unconfirmed` → 按 `Scope` 展开：
       - `Itself`：改动落在该成员时取 `(at, kind)`；
       - `HeadwardNeighbour`：按所用状态的成员表与 `spamap.branch.walk` 方向，取 `at` 朝头方向紧邻的目标成员（按 W-Q2 定稿口径：跳过中途非断点 `ATTA` 的第一个链上成员）；
       - `OwnerHead`：`(owner, EntryKind::Head)`；
       - `WholeTree`：树上全部现存成员的 `Member` + `Tube` 与 `(owner, Head)`。
   - 与第三期 `recompute_set`（①–⑦）合并：若某 `Branch_Element` 因 ①–⑦ 已在集合中，补齐其全部合法 `EntryKind`（成员补 `{Member, Tube}`，`Branch_Owner` 补 `{Head}`）；结果存为 `BTreeMap<RefNo, BTreeSet<EntryKind>>`，并同步把 `RecomputeCause::Branch { .. }` 去重记入 `causes`。
3. **分支树编码与编辑集合成（`src/write/spamap/plan.rs`）**
   - `unused_aabb` 判定：遍历 `stage.given.keys()`，设落盘号 `w = *remint.get(&g).unwrap_or(&g)`；若 `w` 既不在非分支重算集、也不在分支重算集，**或者 `is_branch_owner(end, w)` 为真**，或 `w` 是分支成员但重算集不含 `(w, EntryKind::Member)`，则将 `g` 列入 `unused_aabb`（排序去重）。
   - 分支元素优先于 `geometric(noun)` 分流：
     - 被删的 `Branch_Element`（`!exists`）或祖先阻断（`blocker.is_some()`）：沿用第三期逻辑，删光其全部旧条目，不读目录。
     - 现存 `Branch_Element` 按所属 `owner` 分组，**每棵有元素进集的 `Branch_Tree` 只处理一次**：
       - `stage.catalogue.is_none()`：该树所有进集元素记 `MissingReason::NoCatalogue`（不调 `BranchCodec`）。
       - `stage.catalogue.is_some()`：构造 `BranchCodec`（固定 `RuleSet::confirmed()`），以 `given` 闭包（仅对 `!end.given_invalidated(m)` 且非 `Branch_Owner` 的成员返回 `WorldAabb`）调用一次 `encode_tree(end, owner, &given_fn)`：
         - 若返回 `Err(CodecError)`（`Undecodable` / `OutOfRange`）：属于 B 类错误，在 `Require` 与 `Skip` 下均立即上抛 `SpatialError`。
         - 若返回 `Ok(encoded)`：对树上每个进集的 `(r, kinds)` 取 `encoded.elements[&r]`：
           - `Entries { by_k, member_box, .. }`：对未进集的 `k`（`0` 对应 `Member`，`1` 对应 `Tube`/`Head`），目标保留 `old` 中该 `k` 的原条目；对进集的 `k`，`KDisposition::Write(entry)` 放入 `target`，`KDisposition::Remove` 不放入 `target`（若 `old` 有该 `k`，则进入 `deletes` 并生成 `RecordItemPatch { refno: r, key0: 0x8000_0001, k }`）。`aabb` 来源记：`k = 0` 用了给框记 `AabbSource::Given`，自算/点框记 `BuiltIn`，`Branch_Owner` 头管记 `BuiltIn`（无条目时 `None`）。
           - `NeedsUnconfirmed(rules)` / `MissingInput(bm)`：记入该元素的 `reasons`（若 `given` 因合并失效导致落入 `MemberBoxNeeded`，在前面插入 `MissingReason::Invalidated`）。在 `Skip` 下，该元素的 `target` 清空（整元素删光旧 `k = 0` 与 `k = 1` 条目，旧有的每个 `k` 均发 `0x8000_0001` 槽补丁），记入 `SpatialReport.skipped`。
4. **合并（`Merge_Commit`）、重铸（`reminted`）与 `Moved` 重试（需求 7.8）**
   - `EndState::new(&previous, base.as_ref(), &rebased)` 在合并时天然以 `Merge_Latest` 为 `previous`、以重铸并 rebase 后的 `rebased` 构造 `Merged_State`，因此 `branch_recompute` 与 `BranchCodec::encode_tree` 直接在 `Merged_State` 上求成员表、相邻关系与新号键字。
   - `SPAMAP` 记录项在 `merge.rs` 中已豁免同属性冲突（第三期已建机制），分支元素写 `k = 0` / `k = 1` 两个槽沿用同一豁免，不算撞车。

### 2.4 W3：`e3d-write apply --catalogue` 与报告（需求 8）

1. **命令行解析（`src/bin/e3d-write.rs`）**
   - `USAGE` 加入 `[--catalogue <file>...]`，`Args` 加入 `catalogues: Vec<PathBuf>`。
   - `parse_args_from` 处理 `"--catalogue"`：缺值返回 `Failure::Usage`（退出码 2，未打开 `--db`）。
2. **挂载与前置校验（在 `Transaction::open_at` 之后、第 0 条指令之前）**
   - 当 `!args.catalogues.is_empty()` 时：
     1. 调 `fs::canonicalize(&args.db)` 得设计库规范路径；
     2. 打开 `SchemaPack::open(&args.schema)`（失败走 `Failure::Setup` 退出码 1）；
     3. 按命令行次序逐个检查 `cat_path`：
        - `!cat_path.exists()` → `Failure::Setup`（退出码 1，指明路径不存在）；
        - `fs::canonicalize(cat_path)` 与设计库相同 → `Failure::Setup`（退出码 1，指明与 `--db` 同一文件）；
        - 规范路径已在本轮 `seen_catalogues` 出现过 → `Failure::Setup`（退出码 1，指明重复路径，满足需求 8.3）；
        - 调 `tx.mount_catalogue(cat_path, &schema_pack)`，失败走 `Failure::Setup`（退出码 1，指明路径与原因）。
3. **报告与错误文案（`--report`）**
   - 原因格式化函数 `missing_reason_text(&MissingReason) -> String`（供拒写错误消息与 `spatial.skipped` 共用）：
     - `NoCatalogue` → `"未挂目录"`
     - `CatalogueUnreachable { attr, value, cause }` → `format!("目录不可达: {attr} = {value} ({cause})")`
     - `MemberBoxNeeded` → `"成员框须调用方给出"`
     - `Unconfirmed(rules)` → `format!("未坐实规则: {}", rules.join(", "))`
     - 第三期既有四项保持原有表达。
   - `out.report` 顶层新增两节（`--dry-run` 与真实提交均走同一提取函数，从 `staged.spatial()` / `commit.spatial` 生成；未给 `--catalogue` 且无分支条目时均为空数组 `[]`）：
     - `"catalogues"`: `report.catalogues.iter().map(|m| json!({ "path": m.path.to_string_lossy(), "sesno": m.sesno })).collect::<Vec<_>>()`（命令行挂载次序）；
     - `"branch_entries"`: 按 `refno` 升序过滤本批属于 `Branch_Element`（在 `EndState` 或 `base` 中为 `Branch_Owner` 或 `Branch_Member`）且 `registered` / `removed` 非空的元素，每个元素输出 `{ "refno": "W0/W1", "entries": [ { "key": [..4], "value": [..7], "k": key[3], "action": "register" | "remove" }, ... ] }`（同一 `refno` 内按 4 字键字典序排列）。

---

## 3. 分阶段实施步骤与提交序列

### 执行纪律（结合 pstack `/poteto-mode` 与本仓约束）

- **单代理到底**：全程不调用任何子代理，不切换模型，所有取证核对、编码、测试与门脚本均由当前会话直接完成。
- **可验证小步（先红后绿）**：每个功能或缺陷单元先把失败测试（或离线自检红灯）跑出来核实判别力，再写最小实现跑到绿灯，分清测试与实现边界；每完成一段跑 `tests/write_stage11_off_compat` 守住 116 条 Off 金样。
- **构建与样本隔离**：固定使用工具链自带的 `D:\Rust\.rustup\toolchains\nightly-x86_64-pc-windows-msvc\bin\cargo.exe`（避开 `D:\Rust\.cargo\bin\cargo.exe` 在 `cargo doc` 上的挂起问题）、独立 `CARGO_TARGET_DIR=D:\Rust\target-phase4`，以及 `E3DIO_SAMPLES_AMS000=D:\e3dio-parity\project\ams000`。
- **仓库特例覆盖 pstack 默认项**：保留所有 IDA 地址、行号与规则出处注释（禁用 `no-comments`）；不走 PR playbook，只在本机 `write-path` 提交，未经你本人确认绝不 `git push`。决策记录续写于 `e3d-io-write\.audit\`（已在 `.git/info/exclude` 忽略）。

### S0 样本冻结定稿与读侧收口（过 G1 门槛 `8.1`）

- **S0.1 定稿样本冻结清单（按 W-Q1，需你确认后才落盘）**：
  - 若选 W-Q1-A（推荐）：将 `D:\e3dio-parity\project\ams000\ams7999_0001` 钉入 `D:\e3dio-fixtures\phase3` 并更新 `MANIFEST.tsv`，生成 575 文件的 `tools/mission/sample-freeze.json`，跑 `check-samples.ps1 -RootMap` 与 `check-samples.selfcheck.ps1` 均退出 0 后提交。
- **S0.2 补齐读侧 Corpus 核对与计数（`4.9`、`6.7`）**：
  - 完成 `4.9`（`tests/spamap_branch_geometry_real.rs` 的 Property 5，先用 `candidates()` 跑）；
  - 完成 `6.7`：以冻结副本跑 `e3d-descriptor spamap-check --rules candidates --catalogue ...`，把五项计数、反例与目录不可达清单回填四份 `Phase_4_Evidence_Doc`，统计须调用方给框的 `Branch_Member` 分布写入 `Spec_Ledger`（触发 W-Q4 复核）。
- **S0.3 规则逐条坐实与 Corpus 归零（`7.1–7.13`）**：
  - 按 `7.1`（`walk`）→ `7.2`（`hngt_variants`）→ `7.3`（`atta_break`）→ `7.4`（`connect`）→ `7.5`（`member_box` + `BUILT_IN_MEMBER_CASES`）→ `7.6`（`tube_spec`）→ `7.7`（`tube_box`）→ `7.8`（`tube_condition` + Property 5/11 切 `confirmed()`）→ `7.9`（`flags`）逐条单提交落地，每笔提交前跑 `check_evidence.ps1` 与 `cargo test --test core_rules_registry`。
  - `7.10`（`queue`）与 `7.11`（`recompute`）按 W-Q2、W-Q3 处理：若真 E3D `2.13` 已跑则一并坐实已验证行；若按 W-Q3-A 先走离线，则保持 `Unconfirmed`（D7 `WholeTree` 回退）留到 S5 真 E3D 时段坐实。
  - 跑 `7.12`：以 `--rules confirmed` 核对四库最新会话与会话 640 的 `entries_k` 及 `coverage` waiting 归零，`5.9` Property 10 切 `confirmed()` 全过；若有目录不可达元素（`7.13`），列清单交你确认。
- **S0.4 过 G1 取证门槛（`8.1`、`8.2`）**：
  - 核查父提交已含四份 PASS 的证据文档与 0 失败未跳过的 `4.9`、`5.9`、`6.6`；填写 `Spec_Ledger`「规则坐实状态总表」与「取证门槛核查」（含 `9dbaa87`、`14ce4b5` 说明），勾 `8.1`、`8.2`。若 W-Q5 选 A，此时先快进/合回 `main` 一次。

### S1 W1：`Transaction::mount_catalogue` 与兼容基线（第 9 组）

1. **提交 1（`9.2`）**：实现 `Transaction::mount_catalogue`、`catalogues`、`SpatialStage.catalogue`、`SpatialReport.catalogues`、`SpatialError::Catalogue`。单测覆盖三类挂载错误与状态不变。
2. **提交 2（`9.3`）**：先写失败单测（`BRAN` / `HANG` 与 `Branch_Member` 调 `set_aabb` 当前报 `NotGeometric`），再放宽 `Transaction::set_aabb` 并确认 `ZONE` 仍报 `NotGeometric`；填写 `Spec_Ledger`「测试适配清单」（既有测试 0 条改名）。
3. **提交 3（`9.4` + `9.5`）**：新增 `tests/write_stage11_catalogue_api.rs`（Property 15、示例 5.7 外部改目录库会话号不变、示例 6.3 目录库只读哈希不变），扩充/复核 `tests/write_stage11_off_compat.rs`（补挂目录对照调用，验证 Property 16 的 116 条 Off 金样逐字节通过）。
4. **提交 4（`9.6`）**：更新 `tasks.md` 勾选与 `Spec_Ledger`「取证门槛核查」W1 行。

### S2 修复 `index_cow.rs` 空叶越界（解锁 Q15）

1. **提交 1（红灯测试）**：在 `src/write/index_cow.rs` `#[cfg(test)]` 新增测试：构造多层索引树后一次删空其中一个子叶的全部键，复现 `index_cow.rs:184` 越界 panic。
2. **提交 2（最小修复）**：按 §2.2 将 `chunk[0].refno` 改为 `chunk.first().map(|e| e.refno)`，跑 `cargo test --lib write::index_cow`、`write_stage10_bucket`、`write_stage11_off_compat` 全部通过。

### S3 W2：`plan` 接 `Branch_Codec` 与 `Recompute_Set ⑧`（第 10 组）

1. **提交 1（`10.2`）**：`src/spatial/mod.rs` 扩展 `MissingReason` 与 `RecomputeCause` 并加 `#[non_exhaustive]`。
2. **提交 2（`10.3` + `10.4`）**：在 `src/write/spamap/plan.rs` 实现 `branch_recompute` 及模块内 256 例纯内存 proptest（Property 13，对照需求 5.6 直译参考实现）。
3. **提交 3（`10.5` + `10.6`）**：实现 `plan.rs` 分支树编码、按 `(refno, k)` 局部编辑、`k = 1` 删除槽补丁、`Branch_Owner` `unused_aabb`、`Skip` 整元素删旧，以及 `Merge_Commit` / `reminted` / `Moved` 下的分支树处理。
4. **提交 4（`10.7` + `10.8`）**：新增 `tests/write_stage11_branch_model.rs`（Property 17 提交模型、Property 18 调用方给框、Property 21 dry run 一致）与 `tests/write_stage11_branch_refuse.rs`（Property 19 四种缺值拒写与跳过，核对库文件 SHA-256 不变）。
5. **提交 5（`10.9` + `10.10` + `10.11`）**：新增 `tests/write_stage11_branch_merge.rs`（Property 20 合并与 `Moved` 重试）、`tests/write_stage11_branch_rows.rs`（Property 14 单行批次触发范围）、`tests/write_stage11_branch_native.rs`（Property 22 `ams8000` 3 个与 `ams7999` 219 个原生有头管 BRAN 抽样复刻往返）；跑 `write_stage11_off_compat` 确认 116 条金样不变。
6. **提交 6（`10.12`）**：第 10 组检查点与台账记录。

### S4 W3：`e3d-write apply --catalogue` 与报告（第 11 组）

1. **提交 1（`11.1` + `11.2`）**：扩展 `src/bin/e3d-write.rs`（`--catalogue` 解析、前置规范路径判重/判同 `--db`/挂载、报告顶层 `catalogues` 与 `branch_entries`、中文原因文本）及 `spatial_tests` 内的 CLI 解析 proptest（Property 23 解析部分）。
2. **提交 2（`11.3` + `11.4`）**：新增 `tests/write_stage11_branch_cli.rs`（Property 23 真跑部分、Property 24 报告 `branch_entries` 等于读回 11 字差集、`--dry-run` 一致、示例 8.1/8.6，未传 `--catalogue` 与 0.5.0 逐字节相同），过第 11 组检查点。

### S5 Q16 门禁脚本与真 E3D 集中时段（第 12 组）

1. **离线部分（不需真 E3D，紧接 S4 完成，1–2 笔提交）**：
   - `12.1`：编写 `tools/e3d/write_gate_ops/q16_{control,branch,pos,delete,probes}.json`（从 `ams5052` / `ams7351` 选取门用项目实有目录件，用 `branch-geometry` 离线验证 `Q16_Branch` 至少 3 成员、管段 ≥ 500 mm、有 `Head_Entry` 且各 `Probe_Element` 相交关系带余量成立）；
   - `12.2`：扩展 `write_gate.mac.template`（`Q16`、`Q16a–Q16d`）与 `write_gate_e3d_saves.mac.template`（`Q16e`）；
   - `12.3` + `12.4`：实现 `q16_gate.ps1`、`q16_checks.ps1`（由 `write_gate.ps1` 点源）与离线自检 `q16_selfcheck.ps1`（覆盖列出/省略、级联 FAIL、预判不符、缺 `Q VAR`、含错误号、`Q16e` 11 字不符），并把 `q16-offline` 接入回归离线检查。
2. **真 E3D 准备与集中执行（需一个真 E3D 时段）**：
   - 前置构建：在 `gen-model` 编译或定位 `l3_suite.exe`，导出 `run_ams_c_entrymacro.bat` 与 `launch_detached.ps1` 到 `D:\e3dio-tmp\launcher\`；运行前对源装机目录做哈希快照。
   - **批次 E1（读侧实测补齐）**：跑 `2.13`（`spamap_probe.ps1` 分支模式：改中间成员 `POS`、删中间成员）回填 `recompute.md`，若坐实则补 `7.10`/`7.11`；跑 `4.10`（`branch_ppoint_probe.ps1` ≥ 20 个成员 P 点各轴差 ≤ 0.1 mm）回填 `member.md`；（可选顺带完成 `main` 上遗留的 P0.4 `GPRFTY` 读回）。
   - **批次 E2（写侧门禁集 `12.5`）**：跑 `write_gate.ps1`（45 问全 PASS：既有 39 问 + `Q16`、`Q16a–Q16e`）、`alternate_write_gate.ps1 -Rounds 5`（含修复空叶后的 `Q15` PASS）、`format0_gate.ps1` PASS；核对源项目前后哈希不变，填写 `Spec_Ledger`「Probe 预判与门耗时」与 `12.6`、`12.7`。

### S6 文档、全量回归与收尾合流（第 13 组）

1. **提交 1（`13.1–13.3` + `13.6`）**：更新 `CHANGELOG.md`（四项新能力、三项行为差异、四项兼容迁移说明）、`MISSION.md`（D1 分支框来源与不做项）、`README.md`（45 问门禁、`--catalogue`、四份证据相对路径），定稿 `Spec_Ledger`（含 7 项不做项触发条件表；`13.5` 按 2026-11-05 用户裁决记「不做全量下游 `cargo check`」，附 P3.2 已跑过的 3 个 `e3d-model` 检出与 `gen_read_set.py` 读取集合核查结论）。
2. **提交 2（`13.4` + `13.7`）**：跑 `tools/e3d/regression.ps1`（离线 `PROPTEST_CASES=100` 先跑一轮；真 E3D 时段内跑 full 模式 + `regression_verify.ps1 -RequireTTY`），核对 0 失败、ignored ≤ 35、skip ≤ 9、clippy ≤ 63、doc ≤ 26、本期改动 `.rs` 文件 0 warning。
3. **合回 `main` 与发版（按 W-Q5 与上一份计划 Q5）**：在主工作树 `D:\work\plant-code\old\vendor\e3d-io` 干净状态下合入 `write-path`，复跑离线回归；按 Q5-A 落 `0.6.0` 版本号；等你本人确认后推送（W-Q6）。

---

## 4. 测试与验收总表

| 阶段 | 测试 / 门禁目标 | 覆盖性质 / 条款 | 通过判据 |
|---|---|---|---|
| S0 | `core_rules_registry`、`check_evidence.ps1` ×4、`spamap_branch_{geometry,codec}_real`、`spamap_coverage_real` | Property 3、5、10、11；G1（11.7） | 41 规则校验过；`confirmed()` 下 `entries_k` 与 `coverage` waiting = 0、0 反例 |
| S1 | `write_stage11_catalogue_api`、`write_stage11_off_compat` | Property 15、16；6.1–6.6、7.4 | 挂载序列与只读哈希全过；116 条 Off 金样逐字节相等 |
| S2 | `write::index_cow::tests`、`write_stage10_bucket` | Q15 空叶回归 | 子叶删空 0 panic，读回索引一致，金样不变 |
| S3 | `plan::tests`、`write_stage11_branch_{model,refuse,merge,rows,native}` | Property 13、14、17–22 | 内存 256 例 + 库副本 16/100 例全过；拒写/dry-run 前后库哈希不变 |
| S4 | `e3d-write` 内单测、`write_stage11_branch_cli` | Property 23、24；8.1–8.7 | 退出码 2/1/0 精确对应；`branch_entries` 等于新旧会话 11 字差集 |
| S5 | `q16_selfcheck.ps1`；真机 `write_gate.ps1`、`alternate_write_gate.ps1`、`format0_gate.ps1` | 需求 2.8、5.4、9.1–9.12 | 离线自检 0 败；TTY 45/45 PASS、alternate 5 轮 + Q15 PASS、format0 PASS |
| S6 | `tools/e3d/regression.ps1`（`-OfflineOnly` 及 full） | 需求 10.1–10.9 | 0 failed，clippy ≤ 63，doc ≤ 26，改动 `.rs` 0 warning，源样本哈希不变 |

---

## 5. 待定问题（每题第一项为推荐）

- **W-Q1 样本冻结清单与 `ams7999_0001` 钉板（解锁 S0.1，承接上一轮候选 A）。**
  - **A（推荐）**：先把冻结副本 `D:\e3dio-parity\project\ams000\ams7999_0001`（61 270 016 B，`A9CF3ECD…`）钉入 `D:\e3dio-fixtures\phase3`，再以「冻结副本 `ams000` + 装机 `TES000` + 5 样本 `phase3`」录制 575 文件的 `tools/mission/sample-freeze.json` 入库。这样 `10.11`（219 个原生有头管 BRAN 往返）与读侧 `5.9` 共用同一份钉死快照，不会回落装机目录。
  - **B**：直接采用上一轮已备好的 574 文件 `sample-freeze.candidate-A.json`（不含 `phase3\ams7999_0001`），`ams7999_0001` 等写到 `10.11` 时再钉。
  - **C**：先把装机 `TES000` 也拷一份冻结副本到 `D:\e3dio-parity\project\TES000`，三棵根全走冻结副本再录清单。
- **W-Q2 `HeadwardNeighbour` 与需求 5.1 的措辞分歧（§1.2 I1）。**
  - **A（推荐）**：按 Core3D `MPBXBR`/`MBXPAR` 源码实证，微调 `requirements.md` 5.1 与 `design.md` 409 行措辞，把 `HeadwardNeighbour` 明确写为「朝头方向第一个链上成员（跳过非断点 ATTA）」，使重算范围与 E3D 真机一致、不漏算跨 ATTA 的管段。
  - **B**：不改需求文本，`spamap.branch.queue` 保持 `Unconfirmed`，写侧按 D7 回退 `WholeTree`（写出字节同样正确，仅单成员改动时整树重算）。
- **W-Q3 真 E3D 时段到来前的推进边界。**
  - **A（推荐）**：先一口气做完所有离线可验证工作：S0 的 `4.9`、`6.7`、`7.1–7.9`、`7.12`（此时 `queue`/`recompute` 暂走 D7 `WholeTree` 回退，编码侧 9 条规则全部坐实，满足 `8.1` 对写侧编码规则的门槛），接着完成 **S1、S2、S3、S4 以及 S5 的离线门脚本 `12.1–12.4`**；最后在一个集中的真 E3D 时段跑完 `2.13`、`4.10`、`12.5` 与 `13.4` full 回归。
  - **B**：在 `2.13` 与 `4.10` 真 E3D 实测完成之前停在 `8.1` 前，不进入 S1–S4。
- **W-Q4 D1（成员 `k = 0` 框来源）在 `6.7` 计数后的处理预案（§1.2 I2）。**
  - **A（推荐）**：`6.7` 跑出计数后写入台账并报给你；默认维持现行 D1（管段框与头管框自算、`MBXPOI` 点框自算、需 `GMRE`/`GMSE` 目录几何集的成员框由调用方 `set_aabb` 给出），先跑通第四期全套闭环。
  - **B**：在 `6.7` 后暂停写侧，先扩充 D1 备选 A（在 `e3d-io` 内实现目录几何集 `GMRE`/`GMSE` 原语包围盒自算）。
- **W-Q5 合回 `main` 的节奏（承接上一份计划 Q2）。**
  - **A（推荐）**：分两段合回——S0 读侧坐实过 `8.1` 后先合回 `main` 一次；S1–S6 写侧与门禁完成后再合回 `main` 并准备 `0.6.0`。
  - **B**：在 `write-path` 上把 S0–S6 全部做完后一次性合回 `main`。
- **W-Q6 推送时机（承接 Q7，需你本人明确指令）。**
  - **A（推荐）**：继续只做本地提交并刷新 `D:\work\plant-code\e3d-io-backup-20261129\*.bundle` 备份，等你本人明确说「推」再推送 `main` 与 `write-path`。
  - **B**：评审通过后先把当前 `main`（+21）与 `write-path`（+118）推到 `github` 留档。

---

## 6. 不做

- 不做需求 11 列明的七项范围外工作：`Transaction::delete` 级联删子树、类型 17 逐槽三方合并与冲突 576、`AttrValue::TextList`、目录库改动触发重算（D4）、分支树外新增 `Built_In_AABB` noun、未改选 D1 前的 `GMRE`/`GMSE` 原语求框、由 MDB/系统库自动发现目录库（D2）；按 `13.6` 填齐每项的可观察触发条件。
- 不在 G1（`8.1`）通过前向 `write-path` 提交 `9.2` 及之后的写侧功能改动。
- 不清全仓既有 clippy（62）/ doc（24）历史警告基线（但保证本期改动的 `.rs` 文件 0 新增 warning），不改下游仓库源码。
- 不向装机源项目（`D:\AVEVA\Projects\E3D3.1\...`）写入或直接起图形/TTY 会话，不结束非本会话启动的 `aios-database.exe` / `des.exe`。
