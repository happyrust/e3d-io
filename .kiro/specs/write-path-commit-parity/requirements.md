# Requirements Document

e3d-io 写路径——提交期字段对齐（write-path-commit-parity）

## Introduction

2026-11-16 对 `core.dll` 的对比取证（`docs/evidence/2026-11-16-write-path-vs-core-dll.md`，IDB SHA-256 `18D5…92C` 只读、IDA 9.2、HEAD `e0fc6f7`）确认：e3d-io 写侧已覆盖本地写路径全部主体机制，但在提交期字段上存在若干与 `sub_5AE38B0`（会话页构造 + 页 0 提交段）不一致的字节级分歧。本期把这些分歧逐项对齐或显式决策，使 e3d-io 写的会话页 / 页 0 与 E3D 在同场景下写出的逐字相同（既定差异除外）。

既有计划已把类型 18/19、extract 模型、shared 模式、部分存盘、Central、多 extent 定为「不做 + 触发条件」（`docs/plans/2026-09-21-write-path-next-steps.md` §2 C、§6），触发条件至今无一命中，本期原样沿用、不排期。

术语沿用 `.kiro/specs/write-path-phase-3/requirements.md`：Corpus、Evidence_Doc、IB_Wrapper（`tools/ida/`）、E3D_Gate_Set、Spec_Ledger、E3D_Core、Target_IDB 同义。基线：HEAD `e0fc6f7`（0.4.0 + Phase 3 全量），TTY 39 问门 PASS。

### Requirement 1: parity 差分取证（先取证后写码）

**User Story:** 作为写侧开发者，我想在动代码之前先拿到「E3D 3.1 写出的会话页/页 0」与「e3d-io 写出的会话页/页 0」在同一 scratch 库副本上的逐字 diff，以便 D1/D2 决策与每个改写字都有 E3D 实证而不只是静态反汇编。

#### Acceptance Criteria

1. WHEN 本能力首个写侧提交落地，THE Phase_3_Workflow SHALL 使该提交的父提交中已有一份 Evidence_Doc，含一节「parity diff」：在同一 scratch 库副本上分别由 E3D 3.1（TTY SAVEWORK，已知操作序列）与 e3d-io（同操作序列）各提交一个会话后，两份会话页与两份页 0 的逐字比较表——每行字号、E3D 值、e3d-io 值、与 `sub_5AE38B0` 写表/条件分支的对应关系。
2. THE Evidence_Doc SHALL 满足 `.kiro/specs/write-path-phase-3/requirements.md` 需求 1 第 7–9 条（复现命令只经 IB_Wrapper/仓内脚本/cargo、每条 E3D_Core 行为附函数地址与 pseudocode 行号 `n`、IDB SHA-256 首尾各记一次、IDA 版本、HEAD 提交号）。
3. THE Evidence_Doc SHALL 含一节 Corpus 普查：全部样本库最新会话的 word 17–24 与 505–510 取值分布，回答「语料中 MEMEXT 为何可为 1、该值由哪类会话（普通 / Saving Meta Data / Central）留下」，并标注普查输入库清单与逐字节不变保证。
4. IF 某字段的 E3D 行为无法在取证中坐实（如 scratch 场景不触发），THEN THE Evidence_Doc SHALL 把该字段标为「未坐实」，写明假设与适用输入类别；对该字段的实现 SHALL 退回「沿用前页」并记录差异，不产生字节行为变化。

### Requirement 2: 页 0 提交字段对齐

**User Story:** 作为 e3d-io 的调用方，我想让本 crate 提交时写出的页 0 与 E3D 在同场景下写出的页 0 逐字一致，以便「Saving Meta Data」等 E3D 会话留下的计数器残留不被继续传播。

#### Acceptance Criteria

> 语义经 2026-11-17 真机实验修正：三计数器在 `sub_5AE38B0` 提交点（n418-419）清零后，随后的 flush 按事件重填——`v85[94]=v85[96]=0` 不是终值。实测：`NEW EQUI` → `CLCCNT` 1、两次 → 2、`NEW BOX` → 1（claims-manager 分派 op 模型：增删元素各计一次，owner 成员表更新不计）；`EXPNG` 由 `db_expunge_user` 路径独占（普通 SAVEWORK 不动）；退出 meta 会话把三者再 +1。

1. WHEN `StagedSession` 提交写页 0，THE Writer SHALL 把 word 94（CLCCNT）写为本会话的元素增删数（`Insert`+`Delete` 写入数），把 word 96（HCCNT）写为 0（e3d-io 一次性规划 append，不产生 core 的计划外高水位事件），并保留 word 95（EXPNG）原值。
2. WHEN 页 0 word 14/15（属性 7，`attr10==1 且 attr12≠1` 条件写）被评估，THE Evidence_Doc SHALL 给出 Corpus 各库页 0 中该条件相关字的取值分布与该条件是否可达的结论；IF 条件可达且 E3D 在该条件下写 14/15，THEN THE Writer SHALL 同义实现；IF 不可达，THEN SHALL 记录「不写」及其证据。
3. THE Phase_3_Workflow SHALL 提供 `cargo test` 断言：空会话提交后 `word[94]==0 且 word[96]==0` 且 `EXPNG` 保留植入值；一个含 1 个 `Insert` 的会话提交后 `word[94]==1`；update-only 会话提交后 `word[94]==0`，0 失败且未跳过。
4. 本条之外的页 0 字段（LSPGNO、EXT_NO、TMPLVN 取负）维持现状，本条不引入其它页 0 行为变化。

### Requirement 3: 会话页尾部（505–510）与 TRANSA/blob 区（17–24）显式写值

**User Story:** 作为仓库维护者，我想让新会话页的每个尾部字都是本写者显式决定的值，而不是沿用上一会话页留下的桶号 / extract 标记 / Central blob，以便 e3d-io 写的会话不冒认前写者的会话属性。

#### Acceptance Criteria

1. WHEN `build_session_page` 构造新会话页，THE Writer SHALL 显式写 word 505（RUNUM）、506（MEMEXT）、507（MEMPPS）、510（LINKPS）为 D1 决策值，不再从上一会话页沿用；word 508（BASESN）与 509（REASON）维持现状（显式传入）。
2. WHEN `build_session_page` 构造新会话页，THE Writer SHALL 显式写 word 17–24（TRANSA 字 17–19 + SessionPackage blob 区 20–24）为 D3 决策值，不再沿用。
3. WHEN 需求 1 的 Corpus 普查发现某样本库最新会话的 17–24 或 506/507/510 非零，THE Evidence_Doc SHALL 记录该库与该值来源会话类型；新写的会话页在对应字上 SHALL 取 D1/D3 决策值而非沿用值。
4. THE Phase_3_Workflow SHALL 提供一条 `cargo test` 测试：构造前会话页尾部含非零值（至少 MEMEXT=1、TRANSA 非零、blob 区非零各一例，可合成会话页）的输入，经 Transaction 提交后用读侧 `session.rs` 解码断言新会话页 505/506/507/510 与 17–24 均等于决策值，0 失败且未跳过。
5. 本条不改变会话页其余字段（链指针、DATE/UDATE、USER、DESC、DBVRSN、表目录、隐式区布局）的现有行为；`Moved` 冲突重试路径下重写规则同样适用。

### Requirement 4: CLAIM owner 取值

**User Story:** 作为 e3d-io 的调用方，我想让新主元素的 CLAIM 值 owner 字有明确依据，以便 E3D 读 claim 归属时语义明确。

#### Acceptance Criteria

1. WHEN `plan_claim_edits` 为新主元素产生 `ClaimEdit::Set`，其 owner 字 SHALL 取 D2 决策值；`Refresh` 维持保留原 owner，`Remove` 不受影响。
2. IF D2 决策为「取页 1 桶号」，THEN THE Writer SHALL 从页 1 `BucketTable` 读得 e3d-io 自身桶号；IF 桶表无 e3d-io 条目，THEN SHALL 按设计阶段依据 `sub_5B0C760`/`2GNE` 证据定的行为处理（写 0 或拒绝提交），并在 Evidence_Doc 记录依据。
3. IF D2 决策为「写 0」，THEN THE Evidence_Doc SHALL 记录「e3d-io 不经 2GNE 领桶、桶表不留条目，故 owner=0 与 RUNUM=0 自洽」的论证，并注明 E3D claim UI 对该值的解读是否经 TTY 门验证。

### Requirement 5: 回归与验收门

**User Story:** 作为仓库维护者，我想让本期每项改动都有对应门与测试，且不为通过而重录 golden。

#### Acceptance Criteria

1. WHEN 本期每个需求的末个写侧提交落地，THE E3D_Gate_Set SHALL 在该提交上全数 PASS（现有 TTY 39 问不回归）。
2. IF 本期改动使任一 golden 期望字节变化（预期：仅在会话页 505–510/17–24 非零沿用的样本上产生差异），THEN 变更提交 SHALL 附逐库变化清单（库、字数、字段归属），且 golden 重录前经用户确认；禁止为重录而重录。
3. THE Phase_3_Workflow SHALL 提供至少一条新门问或自动化断言覆盖 parity diff：e3d-io 写的会话页与 E3D 同场景写的会话页逐字比较，差异字只许出现在豁免清单内（DBVRSN tag 字 4/204–211、时间戳字 197/200、sesno 相关字 2/3/6/508、以及按 D2 决定的 owner/RUNUM 字）。
4. WHEN e3d-io 在一个最新会话为 E3D 写的会话（普通或「Saving Meta Data」）之后的库上提交，新会话页字段行为 SHALL 与第 2、3 条相同——即交替写场景不产生残留传播。

### Requirement 6: 不做（重申触发条件，不排期）

**User Story:** 作为仓库维护者，我想让本期明确不做哪些已知空洞，以免范围蔓延。

#### Acceptance Criteria

1. 类型 18（UDASTB）集合合并、类型 19：不做。触发 = 语料出现设了值的实例。
2. shared 模式就地刷新会话页（`attr12==2`）、部分存盘（DPSWRK/DPSWAB）、Central SessionPackage、extract flush 端到端、DWRTPG 外部整页写、多 extent：不做，触发条件同 `docs/plans/2026-09-21-write-path-next-steps.md` §2 C。
3. E3D 退出时写的「Saving Meta Data」会话：不做；本期只保证 e3d-io 落在其后时正确写字段。
4. CLAIM 表搬运（属性 17≠0 的 extract 场景）：不做，同第 1 类触发。

## 决策表

| # | 问题 | 推荐 | 备选 |
|---|------|------|------|
| D1 | 会话尾 505/506/507/510 写什么 | **全 0**——core 普通存盘实参即 0；e3d-io 无桶无 extract，0 是诚实值 | 沿用前页（现状，会冒认前写者）；RUNUM 取页 1 桶号（绑 D2） |
| D2 | CLAIM owner 与 RUNUM 是否取桶号 | **不取，写 0**——e3d-io 不经 2GNE 领桶，与 S6b「桶表不留条目」自洽 | 取桶号——更像 E3D，但要处理桶未登记/已占用情形，且与 S6b 语义牵连 |
| D3 | 会话页 17–24 区 | **显式清零**——阻止 Central blob 残留传播；语料中本为 0，字节中性 | 沿用前页（现状） |
| D4 | parity diff 取证先行还是直接改 | **先行**——给 D1/D2 经验依据，并坐实 MEMEXT=1 / blob 的来源会话类型 | 直接按 `sub_5AE38B0` 静态证据改（94/96 清零可先行，无争议） |
