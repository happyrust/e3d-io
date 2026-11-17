# Requirements Document

e3d-io 写路径——类型 18（UDASTB）按条目集合合并（write-path-uda-set-merge）

## Introduction

`docs/evidence/2026-11-16-write-path-vs-core-dll.md` §2.4 认定类型 18 是 e3d-io 写路径最大的真空洞：`core.dll` 的 `sub_5B0F1E0`（528 行）对集合属性做**按条目的三方调和**——`sub_5B0BF60` 拉 base/working/latest 三份条目表，`sub_5B06590` 两组差分，`sub_5B0A920` 调和，逐条 `sub_5AB91B0` 加 / `sub_5AB71B0`（4RCETA）删，写失败 23 → 记冲突 → 整次 576；而 e3d-io 的 `three_way_with_standing` 把集合字段整体当作一个属性，双方同改时整字段 writer-wins（PlainSaveWork）/ latest-wins（ExtractFlush）。

模板侧事实（2026-11-17 经 `e3d-descriptor describe` 实测 desvir/attlib）：类型 18 在设计库中**只有一个属性 `UDASTB`**，每个设计类 noun（ZONE/SITE/EQUI/STRU/PIPE/BRAN/PANE/ELBO/VALV…）恰有一个；`logical_count=1000`、`compact.storage_words=1001`（计数前缀 + 1000 容量）、`word_offset=0`（无隐式槽，只走显式流）。语料侧事实：装机 1000+ 库中**无任何元素的 UDASTB 设过值**——读侧 `Word` 形状已能按词往返，但真实合并语义无本机样本可验。

既有计划原把类型 18 列「不做 + 触发条件」（`docs/plans/2026-09-21-write-path-next-steps.md` §2 C：语料出现设值实例才做）。用户于 2026-11-17 主动将其提为本期需求——写路径补全的最后一块硬缺口，不再等触发条件。

术语沿用 `.kiro/specs/write-path-phase-3/requirements.md`：Corpus、Evidence_Doc、IB_Wrapper、E3D_Gate_Set、Spec_Ledger、E3D_Core、Target_IDB 同义。基线：`feat/write-commit-parity` @ `a14d6a6`（worktree `D:\work\plant-code\old\vendor\e3d-io-parity`）。

### Requirement 1: 集合存储与调和矩阵取证（先取证后写码）

**User Story:** 作为写侧开发者，我想在动代码之前先钉死三件事——类型 18 集合在显式流里的确切布局与条目序、`sub_5B0A920` 的调和矩阵（增增去重 / 增删 / 删删 / 同条目的裁决）、以及语料外是否存在真实设值样本，以便实现有 E3D 实证而不只是静态反汇编的流程印象。

#### Acceptance Criteria

1. WHEN 本能力首个写侧提交落地，THE Phase_3_Workflow SHALL 使该提交的父提交中已有一份 Evidence_Doc，含：`sub_5B0F1E0` 调用链定位（谁按什么条件调它——是否两种 MergeMode 共用、是否仅双方同改才进），`sub_5B06590`/`sub_5B0A920` 的调和矩阵逐条展开（每条附 pseudocode 行号 `n`），条目增删原语 `sub_5AB91B0`/`sub_5AB71B0`/`sub_5AB4BB0`/`sub_5AB4C60` 对存储布局的假设（是否要求有序/去重），`sub_5B01340` B+ 树的语义（暂存去重索引 vs 盘上结构）。
2. THE Evidence_Doc SHALL 满足 `.kiro/specs/write-path-phase-3/requirements.md` 需求 1 第 7–9 条（复现命令只经 IB_Wrapper/仓内脚本/cargo、IDB SHA-256 首尾各记一次、IDA 版本、HEAD 提交号）。
3. THE Evidence_Doc SHALL 含一节设值普查：扩 Corpus 口径到 `D:\AVEVA\Projects\E3D3.1\` 下**全部库**（各 extent、UDA 库、系统库），解码显式流报告 type-18 字段设值分布；IF 任一库有设值实例 THEN 记录库路径与条目内容供对照样本。
4. WHEN 真 E3D 3.1 TTY 环境可达，THE Evidence_Doc SHALL 尝试在 scratch 库上附加 UDA（或等价产生 UDASTB 设值的操作）并 SAVEWORK，读回记录字节核对布局与条目序；IF TTY 无可行操作序列，THEN 标「未坐实」并写明 fallback 依据（IDA 证据 + 合成测试）。
5. IF 某细则无法坐实（如 `sub_5B0A920` 某分支的触发场景无法构造），THEN Evidence_Doc 标「未坐实」写明假设；对该细则的实现 SHALL 退回整字段现状语义并记录差异，不产生行为变化。

### Requirement 2: 按条目三方集合合并

**User Story:** 作为 e3d-io 的调用方，我想让两方各自增删了 UDASTB 条目的会话合并后得到按条目调和的结果，而不是一方整字段覆盖另一方，以便与 E3D `sub_5B0F1E0` 的行为一致。

#### Acceptance Criteria

1. WHEN `three_way_with_standing` 处理一个 `storage_type_code == 18` 的显式字段且 writer 与 latest 相对 base 各做了**不同**改动，THE Writer SHALL 按需求 1 坐实的调和矩阵做条目级合并：base→working 的增删与 base→latest 的增删复合，而不是整字段取一边。
2. WHEN 只一边相对 base 改了该字段，结果 SHALL 与现状一致（等于改了的那一边），本条不产生行为变化。
3. THE 合并结果中条目的存储序 SHALL 与 E3D 在同输入下写出的序一致（依需求 1 的条目序坐实——有序则保序、追加序则复现追加序）；无法坐实时退回需求 1.5 的「未坐实」条款。
4. WHEN 调和矩阵给出不可调和情形（如坐实存在），THE Writer SHALL 按矩阵裁决或落 `ClashSite::ExplicitAttribute`（沿用既有 clash 通道），不产生静默错误数据。
5. THE 实现 SHALL 对 MergeMode 两态与 `three_way_clashes` 预览函数行为一致——`sub_5B0F1E0` 若只服务其中一态，另一态维持现状并在 Evidence_Doc 注明。
6. 本条只覆盖 `storage_type_code == 18` 的显式字段；隐式区词级合并、其他类型数组字段（17 引用数组、14 记录、19 串表）维持现状。

### Requirement 3: 回归与验收门

**User Story:** 作为仓库维护者，我想让本期改动有对应测试与门，且对语料字节中性。

#### Acceptance Criteria

1. THE Phase_3_Workflow SHALL 提供 `cargo test` 覆盖调和矩阵的每条已坐实规则：构造合成 base/working/latest 集合字段（增增去重、增删、删删、双方同改集合、单边改、同改同结果），断言合并输出字段词；0 失败且未跳过。
2. WHEN 本期改动落地，THE E3D_Gate_Set SHALL 不回归（现有 TTY 39 问与 parity 门）；golden 预期零漂移——语料无 type-18 设值，若出现漂移须先查因而非重录。
3. IF 需求 1.4 的真机 UDA 附加可行，THEN parity 门 SHALL 加一场景：E3D 与 e3d-io 在同场景写 UDASTB 后 `session-diff` 比对记录字段；IF 不可行 THEN 以合成测试 + IDA 证据为验收口径并在 Evidence_Doc 注明。

### Requirement 4: 不做（重申触发条件，不排期）

**User Story:** 作为仓库维护者，我想让本期明确不做哪些相邻项，以免范围蔓延。

#### Acceptance Criteria

1. 读侧表示：不做 `DescriptorValue` 新变体——集合维持 `RawWords` 按词往返（D1）；UDA 目录/词典管理、`e3d-write apply` 的 UDASTB 设值语法：不做。
2. 类型 17 引用数组、类型 14 记录、类型 19/23 串表的集合语义合并：不做，各自挂「语料出现设值实例」触发条件。
3. `sub_5B01340` 若坐实为盘上结构而非暂存索引：超出本期，入档记录。
4. E3D 侧 UDA 附加的 TTY 操作本身不是交付物——只为 fixture 服务，不进 `e3d-write` 语法。

## 决策表

| # | 问题 | 推荐 | 备选 |
|---|------|------|------|
| D1 | 读侧 `DescriptorValue` 是否加集合变体 | **不加**——集合维持 `RawWords` 按词往返，merge 在字段词级运算；零读侧行为变化、零回归面 | 加 `WordSet` 变体——调用方友好，但丢顺序/重复信息且牵动 print/parse/全部 match 点 |
| D2 | 合并触发范围 | **仅双方同改时调和**——单边改维持现状语义（结果与调和等价），改动面最小 | 仿 core 无条件走调和路径——更贴 core 流程但多一层重算 |
| D3 | 验收 oracle | **合成词级测试为主 + 全库设值普查**；真机 UDA 附加若 TTY 可行则补 parity 场景 | 必须真机——风险高：TTY 附加 UDA 的操作序列未验证 |
| D4 | 条目序假设 | **取证定**——sub_5AB91B0/4C60 的插入原语是否保序决定合并输出序 | 先按存储序复现，E3D 样本到位再校准 |

## 验收闭环记录（2026-11-18）

- 需求 1：Evidence_Doc = `docs/evidence/2026-11-18-uda-set-merge.md`（分派面、调和模式、记录布局、
  差分/调和矩阵、普查、未坐实清单）。普查 1,002 库 / 22,174,975 元素 / type-18 设值 0。
- 需求 1.4（真机 fixture）：**不可行**——装机语料无一 populated UDASTB，无可附加定义；降级为
  合成测试 + IDA 证据验收（D3 预案）。记录于证据文档 §6/§7。
- 需求 2.3（条目序）：`sub_5AB91B0`/`sub_5AB71B0` 坐实为**按位**插/删，但 replay 精确位置序未逐
  指令还原且无真实样本可校——采用「committed 序 + writer adds 追加」确定序（reader 按 len 自
  界定，成员判定与序无关，差异不可见），按需求 1.5 记录差异于证据文档 §5/§7。
- 需求 2.4（不可调和分支）：矩阵唯一失败路径为写失败 23→576（IO 层），无语义冲突——未新增
  `ClashSite`；`three_way_clashes` 对可解析 type-18 不再报 `ExplicitAttribute`。
- 需求 3：13 个合成矩阵单测全过；lib 508 测零失败；写侧测试 crate 全过；clippy 新代码零警告；
  parity selfcheck 59 断言 PASS。golden 零漂移（语料无实例，合并路径在真实库上不触发）。
- `sub_5B01340` B+ 树索引：未决项，入档（需求 4.3）。
