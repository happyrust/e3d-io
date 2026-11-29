# 计划：写路径现状审核与下一步开发

状态：**评审通过**（2026-11-29 17:40，Plannotator 门 `approved`，无批注 → Q1–Q5、Q7 全按推荐项；Q6 待用户回答；Q7 的推送在执行前再向用户确认一次）→ P0 完成（P0.4 留到 E3D 时段，§5）；P1.1、P1.2、P1.4 完成，P1.3 待 E3D 时段与 `l3_suite.exe`；P3.1–P3.4 已做，P3.5 做了 Off 金样重录与离线回归，P3.6 跑了漂移守卫（33 处漂移），并按 Q12-A 做了代码一步（测试可改读冻结副本），清单没有重录、等用户；Q9–Q12 是执行中新增的，Q9、Q11、Q12 已按推荐项做、待用户确认
日期：2026-11-29
分支 / worktree：`main` @ `D:\work\plant-code\old\vendor\e3d-io`，HEAD `19283af`，工作区有未提交改动（§1.2 F3）；`write-path` @ `14ce4b5`，没有 worktree（`e3d-io-write` 已于 11-19 清理）；`wip/worktree-archive-20261119/write` @ `c3f34ca`。`Cargo.toml` 0.5.0。
依据：`main` 上 `.kiro/specs/` 的 `write-path-phase-3`、`write-path-commit-parity`、`write-path-uda-set-merge` 三份 tasks.md；`write-path` 上的 `.kiro/specs/write-path-phase-4-branch-spamap/tasks.md`；`docs/plans/2026-10-07-write-path-phase-3-closeout-and-next-plan.md`；gen-model 仓库的 `docs/plans/2026-11-08-gpwl-gpset-group-nodes.md`；本次审核的检查（§1.3）。

## 0. 结论

1. 前三期、提交期对齐、UDASTB 集合合并和分组容器写入都已在 `main`。没做完的只有第四期（BRAN 与四个 HNGT noun 的分支树 SPAMAP）：停在 11-07，叶子任务 38/104 打勾，只存在于本机的 `write-path`。
2. 现在不能直接接着做第四期，有四件事要先收拾：`main` 工作区的在途改动（F3、F4），回归基线（F2），未推送的提交（F1、F9），`write-path` 与 `main` 的分叉（F5）。
3. 建议顺序：P0 收拾 `main` 工作区并提交 GPRFTY；P1 恢复回归基线；P2 推送；P3 重建 `e3d-io-write` 并把 `main` 合进 `write-path`；P4 第四期读侧收口并回 `main`；P5 第四期写侧与 Q16 门。P0 到 P2 不取决于第四期的去留，P3 起按 Q2 的选择走。

## 1. 审核

### 1.1 进度

| 阶段 | 状态 | 依据 |
|---|---|---|
| 第一至三期 | 完成，在 `main`（0.5.0，10-19 收口） | 第三期 tasks 118/118；10-17 全量回归 tests 855 / 0 / 35，TTY 全段 PASS；10-18 图形门 |
| 提交期对齐（`write-path-commit-parity`） | 完成，在 `main`（11-17） | tasks 25/25；`parity_gate.ps1` 真机对比 PASS |
| UDASTB 集合合并（`write-path-uda-set-merge`） | 代码完成，在 `main`（11-17）；没有 E3D 侧对照 | tasks 17/17，其中 1.5、3.4 记的是「不可行，降级未坐实」 |
| 分组容器写入（GPWL / GPSET / GPITEM） | 在 `main`（`f456aed`、`c51cc0a`、`3987a08`、`aef171a`）；GPRFTY 一笔未提交 | TTY 读回门 `group_gate.ps1`；计划文档在 gen-model 仓库 |
| 第四期 分支树 SPAMAP（`write-path-phase-4-branch-spamap`） | 停在 11-07，只在 `write-path` | 叶子任务 38/104，13 个检查点 0 个通过 |
| E3D Studio M1 | 计划文档记 10-17 收口（spec 58/58） | `vendor\e3d-studio` 不在原处（F10） |

第四期各组，已勾 / 叶子任务数：

| 组 | 内容 | 已勾 |
|---|---|---|
| 1 | 基线与 Off 金样 | 2/3 |
| 2 | E0 取证 | 12/14 |
| 3 | R0 规则注册 | 1/6 |
| 4 | R1 目录、设计侧、几何读取 | 8/11 |
| 5 | R2 编码、成员框、覆盖 | 8/10 |
| 6 | R3 核对 `--catalogue` | 5/8 |
| 7 | 规则坐实与 Corpus 归零 | 0/14 |
| 8 | G1 取证门槛 | 0/2 |
| 9–11 | 写侧 W1–W3 | 2/22，勾的两项是下游搜索 |
| 12 | TTY 门 Q16 | 0/7 |
| 13 | 文档、回归、收尾 | 0/7 |

11 条 `spamap.branch.*` 规则在 `src/core_rules.rs` 里全是 `Slot::Pending`，「规则坐实状态总表」与「取证门槛核查」两张表是空的。本期目标是 waiting 归零；11-05 台账的数没有变：`entries_k` 的 Corpus waiting 14,350，`spamap.coverage` 2,060。台账记的停因：安装目录的样本被 `aios-database.exe` 续写，样本重冻两次中止；2.13、4.10 需要真 E3D 会话。

### 1.2 发现

- **F1 第四期成果只有本机一份。** `github/write-path` 停在 `db448d8`（10-19），11-29 用 `git ls-remote` 核对过；`write-path` 之后的 52 个提交没有推送。清理 `e3d-io-write` 时存下的未提交改动在 `wip/worktree-archive-20261119/write`（`c3f34ca`），其中有一处修复不在 `write-path` 上：`BranchGeometry::p_point` 在 PBOR 求不出时拒绝，不再折成 0（需求 2.6），带一条测试和一行 CHANGELOG。同一提交里的 `tasks.md` 是过期的工作区副本，整份取用会把 15 项已勾任务改回未勾，并删掉 Spec_Ledger 的两节。
- **F2 写侧回归现在跑不绿。** 固定样本目录 `D:\e3dio-fixtures\phase3` 不在了，也没有设 `E3DIO_WRITE_FIXTURES`，`DbCopy::of` 会回落到安装目录的样本。`tests/golden/` 5 个文件的 80 条记录都录在 SHA-256 `53C66B32…2182` 的 `ams8000_0001` 上；安装目录那份现在是 `6BC6E7D5…`（11-23 16:13 被写过），这 80 处会报 sample drift。`D:\e3dio-parity\project\ams000\ams8000_0001` 与录制时逐字节相同。`ams5100_0001`、`ams251142_0001`、`TES023` 的安装原件与 11-06 台账的哈希一致。两份找不到副本：`spamap-4-20\ams8000_0001`（`F2BB27BD…`）和第四期钉的 `ams7999_0001`（`F5EFB619…`）。台账引用的 `D:\e3dio-regression`、`D:\e3dio-gui-gate`、`D:\e3dio-downstream-results-20261008`、`D:\Rust\target-phase4` 也不在了，第三期收口那轮回归的原始存档现在打不开。
- **F3 `main` 工作区有 103 个未提交文件（+12,422 / −3,062），其中 100 个只是一次 `cargo fmt`。** 把 HEAD 的版本用 rustfmt（1.12.0-nightly，`--edition 2021`）格式化后，这 100 个与工作区逐字节相同；它们的修改时间集中在 11-23 19:09:33–35。仓库没有 rustfmt 配置，已提交的代码也不按 rustfmt 排版。真实改动在 3 个文件，合计 +111 / −5：`src/write/group.rs` 新增 `insert_gpset_member_with_gprfty`（`gprfty` 非 0 时给新 GPITEM 写显式整数 GPRFTY）；`src/write/transaction.rs` 把 `noun_of` 由 `pub(crate)` 改为 `pub`；`tests/write_stage11_groups.rs` 新增一条用例。最后一次修改是 11-24 01:24。
- **F4 GPRFTY 是跨仓的在途改动，`main` 工作区是许多工作树共用的依赖。** gen-model 主工作树（`refactor` 分支）的 `src/data_interface/group_exec.rs` 已经在调 `insert_gpset_member_with_gprfty` 和 `Transaction::noun_of`，那边也没有提交。gen-model 约 30 个工作树的 `../vendor/e3d-io`，以及 e3d-model 各工作树和 e3d-sdk 的 `../e3d-io`，指的都是这一个 `main` 工作区，这里的改动会立刻进它们的构建。
- **F5 `write-path` 与 `main` 分叉 52 / 36。** 用 `git merge-tree` 模拟合并，3 个文件冲突：`CHANGELOG.md` 1 处；`src/bin/e3d-descriptor.rs` 2 处，两边各自加了子命令和 usage 行；`src/db_param_env.rs` 8 处。最后一个是难点：第四期的 `9dbaa87` 给 `DbElementParamEnv` 加了生命周期参数，把设计侧的辅助函数由收 `&DbElement` 改为收 `&dyn DesignHost`（+152 / −83）；`main` 分叉后在同一文件上有 11 个提交（+1310 / −61，e3d-model #45–#80 的修复）。`main` 工作区那次格式化如果被提交，冲突面还会扩大到两边都改过的其他文件。
- **F6 第四期的勾选与代码不一致。** 3.2、5.8、6.6 的代码已在分支上但没勾。3.3 只做了一部分：11 条规则已注册（`RuleId::ALL` 为 41 项），`BranchChange`、`BranchRow`、`branch_recompute_row` 还没有，所以 3.5 无从做起。`9dbaa87`、`14ce4b5` 改了 `src/write/spamap/end_state.rs`，给 `SpatialState` 的两个实现各加了 `expression_words`、`explicit_value` 两个只读方法；计划写的是过了 G1 门槛才动 `src/write/`，这一笔应记进 8.1 的核查表。
- **F7 `main` 上有两项「已勾」带保留条件，完整的 TTY 门在 11 月的写侧改动之后没有运行记录。** commit-parity 6.2 的全量回归当时有失败，归因为金样样本漂移，随后 6.3 重录了金样。UDASTB 合并没有 E3D 侧对照：装机 1002 个库里没有一个有值的 UDASTB，条目存储序取的是假设，按键的索引写入（`sub_5B01340`）没有实现。10-17 那轮全量回归之后，写侧又改过提交期页 0 计数器、会话尾字、类型 18 合并和分组写入；11-16、11-18 两份证据文档和这两份规格里没有 `regression.ps1` 全模式或 `write_gate.ps1` 的运行记录。
- **F8 分组容器写入缺文档。** `CHANGELOG.md` 没有条目，`docs/evidence/` 没有对应文档；`src/write/group.rs` 和 `tests/common/write_fixture.rs` 引用的 `docs/plans/2026-11-08-gpwl-gpset-group-nodes.md` 在 gen-model 仓库，不在本仓库的任何分支上。
- **F9 `main` 有 8 个提交没有推送。** `a14d6a6` 到 `19283af`，提交期对齐、UDASTB 合并、分组修复都在其中；`github/main` 停在 `718511b`。
- **F10 `vendor\e3d-studio` 不在原处。** M1 计划的执行记录写它是 `vendor/e3d-studio` 下本地 `git init` 的仓库，11-05 的台账还提到它。现在该目录不存在，D:\work、E:\work、D:\source、E:\source 和用户目录三层内也没有找到。

### 1.3 本次审核做了什么

只读检查：`git status`、`log`、`branch`、`merge-base`、`rev-list --left-right`、`diff --stat`、`ls-remote`；读上列 tasks.md 与计划文档、`~/.plannotator/feedback/e3d-io-write/index.jsonl`；`git merge-tree` 模拟合并；把 HEAD 的 103 个文件拷到系统临时目录用 rustfmt 格式化后与工作区逐字节比较，临时目录已删；对金样的样本和几份候选副本算 SHA-256；在 `vendor` 与 gen-model 里搜下游对相关接口的引用。

新增的只有备份目录 `D:\work\plant-code\e3d-io-backup-20261129\`（§5）和本文件。

**没有编译，没有跑 cargo 测试，没有起 E3D。** 文中的测试数字都取自台账和证据文档，没有复跑。

## 2. 计划

标「需用户」的步骤要用户本人确认，标「需真 E3D」的步骤要一个 E3D 时段，其余步骤代理可以直接做。

### P0 收拾 `main` 工作区，提交 GPRFTY

- P0.1 还原只被格式化的 100 个文件（按 Q1）。另外 3 个文件逐个换成「HEAD 加真实改动」的版本，补丁是备份目录里的 `main-real-changes-on-HEAD.patch`。顺序是先还原 100 个，再逐个替换 3 个，全程不出现缺少 `insert_gpset_member_with_gprfty` 的中间状态（F4）。
  - 验收：`git status --porcelain` 只剩这 3 个文件；`git diff --shortstat` 为 3 files, +111 / −5；这 3 个文件经 rustfmt 后与备份里 `real-changes\working-copy\` 的对应文件逐字节相同。
- P0.2 测 GPRFTY：`cargo test --lib write::group` 与 `cargo test --test write_stage11_groups`。分组用例读 `aps250218_0001` 的安装原件，没有金样记录，不受 F2 影响。
  - 验收：0 失败，没有样本缺失的跳过提示；`gprfty_is_stored_only_when_the_caller_passes_a_nonzero_noun_hash` 在通过的用例里。
- P0.3 补证据与文档（F8）：
  - 新写 `docs/evidence/2026-11-29-group-write.md`，按 `tools/ida/EVIDENCE_TEMPLATE.md`：GPREF 走隐式槽；GPRFTY 是显式整数，只在目标 noun 是 TUBI 时写；`DB_PseudoGroupSITEM::putAtt`（`Core3D.dll` `0x108BAB50`）与 `getAtt`（`0x108B4700`）的结论；11-08 与 11-23 两次 TTY 读回门的结果（存档 `D:\e3dio-parity\gp-gate-verify`）。IDA 结论经 `tools/ida/ib.ps1` 重新读一遍再写，不照抄代码注释。
  - `CHANGELOG.md` 的 Unreleased 加分组容器写入一条：`insert_gpwl`、`insert_gpset`、`insert_gpset_member`、`insert_gpset_member_with_gprfty`、`set_gpset_rules`、`Transaction::noun_of` 公开、`e3d-group-gate`、`tools/e3d/group_gate.ps1`。`README.md` 的写侧 API 表同步。
  - 代码里对 `docs/plans/2026-11-08-gpwl-gpset-group-nodes.md` 的两处引用写明它在 gen-model 仓库。
- P0.4 （需真 E3D，可后置）GPRFTY 的 E3D 侧读回：在 scratch 副本上给一个 TUBI 目标写 GPRFTY，`group_gate.ps1` 加一问读回。E3D 不可达时在证据文档里记「未坐实」，不挡 P0.5。
- P0.5 提交两笔：代码与测试一笔，证据与文档一笔。只 `git add` 明确路径。gen-model 那一半由它自己的会话提交。

### P1 恢复回归基线

- P1.1 恢复固定样本目录：建 `D:\e3dio-fixtures\phase3`，把 `D:\e3dio-parity\project\ams000\ams8000_0001` 拷进去，再跑 `tools/golden/snapshot.ps1`（不带 `-Refresh`）钉其余三个并重写 `MANIFEST.tsv`。
  - 验收：`MANIFEST.tsv` 四行；`ams8000_0001` 的 SHA-256 与 `tests/golden/*.json` 的 `source_sha256` 相同；另三个与 11-06 台账的哈希相同（`E333695C…`、`57F5076B…`、`CDB87F44…`）。
  - `spamap-4-20\ams8000_0001` 先按缺失处理：重做要真 E3D 会话和 `3CAB5D7D…` 那份原件，`regression.ps1` 的 skip 上限 9 已经含它。
- P1.2 离线回归：`pwsh -NoProfile -File tools/e3d/regression.ps1 -OfflineOnly`，用单独的 `CARGO_TARGET_DIR`，不与别的会话的构建抢同一个目录。
  - 验收：tests 0 失败、ignored ≤ 35、skip 提示 ≤ 9；clippy ≤ 63；doc ≤ 26；Q13、Q14、Q15 离线判定 PASS。数字记入 `docs/evidence/2026-11-xx-baseline-restore.md`。
  - 有失败时先分清是样本漂移还是代码（金样的两种报错不同），不重录金样。
- P1.3 （需真 E3D）全量回归一轮：`regression.ps1` 全模式加 `regression_verify.ps1 -RequireTTY`（F7）。
  - 验收：全段 PASS，存档目录写进证据文档。
- P1.4 防再丢：固定样本目录和回归存档这次是整目录消失的。固定样本在 `D:\work\plant-code\` 下留一份压缩副本，`MANIFEST.tsv` 的内容抄进证据文档。目录放哪里按 Q4。

### P2 推送（需用户）

- 推 `main`、`write-path`、`wip/worktree-archive-20261119/write` 到 `github`，按 Q7。`write-path` 与存档分支是纯备份性质，可以先推；`main` 在 P0、P1.2 之后推。
- 发版按 Q5。

### P3 第四期复工准备（Q2 选 A 或 B 才做）

- P3.1 重建 worktree：`git worktree add ..\e3d-io-write write-path`，路径与原来相同。第四期的全部工作在这里做，不在 `main` 工作区切分支（F4）。
- P3.2 把 `main` 合进 `write-path`，merge，不 rebase。冲突 3 个文件（F5）：
  - `CHANGELOG.md`：两边条目并存。
  - `src/bin/e3d-descriptor.rs`：两边的子命令和 usage 行并存。
  - `src/db_param_env.rs`：以 `main` 的版本为底，重做 `9dbaa87` 的改造。`main` 分叉后新加的函数里走设计侧的要一并改造；`main` 每一笔修复的语义不动。
  - 验收：两边各自原有的测试全部通过，0 失败；`tests/spamap_branch_design_host_real.rs` 通过；e3d-model 主 crate 与各工作树以 path 覆盖指向本 worktree 后 `cargo check --offline` 通过。`DbElementParamEnv` 多了生命周期参数，e3d-model 的 `src` 里有 75 处引用它。
- P3.3 捡回存档里的修复（F1）：只取 `c3f34ca` 的 `src/spatial/branch/geometry.rs`、`src/spatial/branch/mod.rs`、`tests/spamap_branch_geometry_props.rs` 和 CHANGELOG 那一行。不取 `tasks.md` 和 `ib_tmp.txt`。
- P3.4 台账校正（F6）：3.2、5.8、6.6 核对后补勾并写提交号；3.3 补 `BranchChange`、`BranchRow`、`branch_recompute_row`，3.5 写回退单测；`end_state.rs` 那一笔记入「取证门槛核查」表的说明。
- P3.5 重做基线：在合并后的提交上重跑 1.1 的 Build_Checks 与回归，重录 1.2 的 Off 金样（原金样录在旧的固定样本上），重钉 `ams7999_0001`，过 1.3 检查点。
- P3.6 样本来源按 Q3 处理后，再跑漂移守卫 `tools/mission/check-samples.ps1`。

### P4 第四期读侧收口并回 `main`（Q2 选 A）

- 不需 E3D 的部分：4.9、6.6 的 Corpus 测试；6.7 用候选在 Corpus 上核对并回填证据；7.1–7.11 逐条坐实，每条一次提交完成四件事；7.12 在 `--rules confirmed` 下核对 waiting 归零；8.1 门槛核查。
- 需真 E3D 的部分集中成一个时段：2.13 分支重算实测，4.10 P 点位置核对。可以与 P0.4、P1.3 排在同一个时段。
- 需用户：7.13 目录不可达元素确认；6.7 的 D1 改选。
- 期间 `main` 上 `src/db_param_env.rs` 每有新提交就合进 `write-path` 一次，不攒。
- 验收：按 tasks 7.12 与 8.1 的判据；第 1–8 组检查点全勾；「规则坐实状态总表」11 行填齐。
- 回 `main`：读侧不改 `src/write/` 的写行为，坐实并过 8.1 后就合回 `main`，不等写侧。合并前跑 P1.2 的离线回归和下游 `cargo check`。

### P5 第四期写侧、Q16 门与收尾

- 第 9–11 组（`Transaction::mount_catalogue`、plan 与 Recompute_Set ⑧、`e3d-write apply --catalogue`），第 12 组 Q16 TTY 门，第 13 组文档回归收尾，按 tasks.md 原顺序。
- 开工条件：P4 完成。8.1 通过。Q2 选 A 时另起计划细化并过 Plannotator；选 B 时接着 P4 做，整期完成后再合回 `main`。

### 依赖

P1.1 不依赖 P0。P1.2 在 P0.5 与 P1.1 之后。`main` 的推送在 P1.2 之后。P3 依赖 P1.2 与 Q2，P4 依赖 P3，P5 依赖 P4。P0.4、P1.3 与 P4 的 E3D 部分可以排在同一个 E3D 时段。

## 3. 待定问题（每题第一项为推荐）

- **Q1 `main` 工作区那次 `cargo fmt`。** A（推荐）还原，仓库维持现在的排版；B 采纳 rustfmt：现在仍先还原，等 `write-path` 合并完成后单独一个提交全仓格式化，加 `rustfmt.toml` 和 `.git-blame-ignore-revs`。
- **Q2 第四期。** A（推荐）复工，分两段：先做读侧收口并回 `main`（P3、P4），写侧（P5）另起细化；B 复工，照原计划在 `write-path` 上整期做完再合并；C 挂起：只做 P0–P2，`write-path` 推送留档，在 tasks.md 的 Spec_Ledger 记暂停点。
- **Q3 测试样本来源。** A（推荐）读侧 Corpus 也改读冻结副本：加一个环境变量把样本根从安装目录换到冻结副本（`D:\e3dio-parity\project\ams000` 是 11-11 的整目录拷贝，452 个文件），安装目录不再作测试输入；B 维持读安装目录，每次重冻前由用户停掉 `aios-database.exe`。
- **Q4 固定样本与回归存档放哪里。** A（推荐）原位置不变（`D:\e3dio-fixtures\phase3`、`D:\e3dio-regression`），另在 `D:\work\plant-code\` 下留副本；B 改到 `D:\work\plant-code\` 下，测试用 `E3DIO_WRITE_FIXTURES` 指过去。请同时说明这几个目录是被什么清掉的。
- **Q5 发版。** A（推荐）P0、P1.2 之后发 0.6.0：Unreleased 里有新增接口；B 不发版，只推送。
- **Q6 `vendor\e3d-studio` 的去向（F10）。** 需要用户回答。如果它没有远端又被清掉了，要另议。
- **Q7 推送（需用户）。** A（推荐）现在就推 `write-path` 与存档分支，`main` 等 P0、P1.2 之后；B 全部等 P1.2 之后一起推；C 暂不推送。
- **Q8 回归用哪个 cargo（2026-11-29 执行中新增）。** `D:\Rust\.cargo\bin\cargo.exe`（huacnlee/cargo 0.103.0-1，2026-11-16）跑 `cargo doc` 会在可执行目标上卡住，工具链自带的 cargo 不会，见 `docs/evidence/2026-11-29-baseline-restore.md`。A（推荐）`regression.ps1` 不改，跑回归时把工具链的 `bin` 目录放在 PATH 最前面；B 改 `regression.ps1`，让它直接用 rustup 工具链里的 cargo；C 由用户换掉或升级 `D:\Rust\.cargo\bin\cargo.exe`。
- **Q9 `POD` 取不到时第四期读侧怎么办（2026-11-29 合并时新增，已按 A 做，待用户确认）。** 状态宿主只读一本库，管的目录件在目录库里时 `ATTRIB POD` 取不到；按 `main` 的口径它答顶替值并留一笔 `pipe_outside_diameter_miss()`，`BranchGeometry` 不看这一笔。合并前这种公式是拒绝。A（推荐）先在 Corpus 上普查 P 点公式有没有引用 `POD` / `RPRO PLOD`：有，就让 `BranchGeometry` 在留了这一笔时拒绝；没有，只在台账记下；B 让状态宿主能换到目录库的元素上（`host_for` 接上 `CatalogueSource`），`POD`、`IPARAM`、`APAR` 在写侧一并能答，这是改设计；C 维持现状。当天收到的是无人值守的自动回复，按 A 做了：普查的结果是「有」（AMS 四本目录库没有，`acp7320_0001` 有 2 604 条），读侧已改成拒绝（`write-path` 上 `edb2d0f`、`6d4e4e6`），见 §5。B 没有做。
- **Q10 分组测试的样本没有钉住（2026-11-29 合并时新增）。** `tests/write_stage11_groups.rs` 复制 `aps250218_0001`，它不在 `tools/golden/snapshot.ps1` 的清单里，取的是装机目录的文件。A（推荐）把它加进清单并钉进 `phase3`，然后把这 8 条补进 Off 金样；B 维持现状，分组批次不进金样。
- **Q11 `DbElementParamEnv` 的生命周期参数（2026-11-29 合并时新增，已按 A 做，待用户确认）。** `9dbaa87` 加的这个参数让 e3d-model 3 处、gen-model 6 处编译不过。A（推荐）在 e3d-io 里保住旧名字：带生命周期的结构体改名 `DesignHostParamEnv`，`DbElementParamEnv` 是它 `'static` 的别名，下游不用改（`write-path` 上的 `d11c9d8`）；B 保持带参数，合回 `main` 时由下游各处补写；C 不动，只记台账。当天问过用户，收到的是无人值守的自动回复，按 A 做了；用户不同意可以整笔撤掉。
- **Q12 P3.6 怎么做（2026-11-29 执行中新增；A 的代码一步已做，待用户确认；重录清单没有做）。** Q3 定的是 A：测试改读冻结副本。现状：`tests/` 下 66 个文件、162 行直接写着 `D:\AVEVA\…` 的路径（`ams000` 109 行、`acp000` 14 行、`TES000` 5 行），多数是各文件自己定义的常量；`tools/mission/` 的守卫和清单只在 `write-path` 上。冻结副本 `D:\e3dio-parity\project\ams000` 还在：452 个文件，是独立拷贝（不是硬链接），最后写入 11-11 12:50；装机目录有 30 个文件在 11-23 16:13 又写过。A（推荐）全量：在 `main` 上一笔机械改动，`tests/common` 加一个按环境变量取样本根的函数（没设时仍是装机目录），`ams000` 与 `TES000` 两个根下的字面路径都改成经它取；合进 `write-path` 后，以冻结副本为根重录 `sample-freeze.json`，再跑守卫。只有这样，守卫通过才等于「回归读的字节没变」。B 只改第四期 Corpus 的入口（`tests/common/catalogue.rs`、`tests/common/corpus.rs` 和用到它们的测试），改动小，但其余测试仍读装机目录，守卫通过不代表回归可比。C 不改代码，Q3 改选 B：照旧读装机目录，重录清单，之后 E3D 每写一次守卫就报一次。三种做法里重录清单都要用户同意，我不自己重录。当天问过用户，收到的是无人值守的自动回复，按 A 做了代码一步，见 §5；用户不同意可以整笔撤掉（`main` 上 `18423b8`、`a15b62a`）。做法与上面写的有一处不同：不是运行期的函数，是编译期取值，这样各测试文件顶上的常量不用动，换根时 cargo 自动重编测试。

## 4. 不做

- 不重录金样：P1 用与录制时相同的样本恢复。
- 不清 clippy / doc 警告基线，不改第四期的 D1–D5，不改下游源码。
- 不在源 AMS / TES / APS 项目上写入或起图形会话；不结束不是自己启动的进程（`aios-database.exe`、`des.exe`）。
- 不在 `main` 工作区切分支。
- UDASTB 合并的未坐实项（条目存储序、`sub_5B01340` 索引写入）本计划不处理：装机语料没有有值的 UDASTB，等出现真实样本再开。
- gen-model 那一半的分组改动不在本计划内。

## 5. 执行记录

- 2026-11-29：审核与备份。备份在 `D:\work\plant-code\e3d-io-backup-20261129\`：`e3d-io-refs.bundle`（`main`、`write-path`、存档分支的完整历史，`git bundle verify` 通过）；`main-worktree-full.patch`（工作区全部未提交改动，对工作区反向套用与对 HEAD 正向套用的检查都通过）；`main-real-changes-on-HEAD.patch`（只含 GPRFTY 的真实改动，能套在 HEAD 上，套上后经 rustfmt 与工作区这 3 个文件经 rustfmt 的结果逐字节相同）；`README.txt`。没有编译，没有跑测试。
- 2026-11-29 **P0.1 完成。** 先复核：工作区相对 HEAD 的差异与备份补丁逐字节相同，100 个文件仍只是格式化。`git restore --worktree` 还原这 100 个（清单 `fmt-only-files.txt` 在备份目录）；另 3 个文件换成「HEAD 加 `main-real-changes-on-HEAD.patch`」的内容。验收：`git status --porcelain` 只剩 3 个文件；`git diff --shortstat` 为 3 files, +111 / −5；3 个文件经 rustfmt 后与备份的工作区副本逐字节相同。
- 2026-11-29 **P0.2 完成。** `cargo test --offline --lib write::group` 2 过 / 0 败；`cargo test --offline --test write_stage11_groups` 8 过 / 0 败，含 `gprfty_is_stored_only_when_the_caller_passes_a_nonzero_noun_hash`；没有样本缺失的跳过提示。日志在备份目录 `logs\`。
- 2026-11-29 **P0.3 完成。** `docs/evidence/2026-11-29-group-write.md`，`tools/ida/check_evidence.ps1` PASS。经 `tools/ida/ib.ps1` 重读了 putAtt（`0x108BAB50`）、getAtt（`0x108B4700`）和 `DB_Element::hashValue`（core.dll `0x593DD00`），用 `e3d-descriptor describe` 读了 GPITEM 模板。Core_IDB 没有实例开着，按脚本提示起了一个 idalib 实例，取证后关掉；两个 IDB 的 SHA-256 首尾相同。CHANGELOG、README 补了条目，三处对 gen-model 计划文档的引用写明了仓库。重读时读出两点代码注释里没有的内容，都在证据文档里记为未坐实：
  - putAtt 有两处拒绝（消息 (2, 856) 与环引用），e3d-io 没有照做。
  - E3D 判断隐含管身问的是元素句柄的类型（`DB_Element::type(target) == NOUN_TUBI`）。隐含管身没有自己的记录，按 refno 读记录头的 noun 读不出 TUBI。gen-model `group_exec.rs` 的 `implied_tube_noun` 是按记录头的 noun 判断的，需要 gen-model 那边确认它的目标是怎么指向隐含管身的。
- 2026-11-29 **P0.5 完成。** `b73ddf8`（代码与测试）、`371f057`（证据与文档）。P0.4（E3D 侧读回 `GPRFTY`）没做，留到 E3D 时段。
- 2026-11-29 **P1 还没开始。** 用户要求先用 pstack 的流程在 `e3d-io-write` 上演示一段开发，下面两步提前做了。
- 2026-11-29 **P3.1 完成。** `git worktree add ..\e3d-io-write write-path`，工作树在 `14ce4b5`，干净。动手前在这个提交上跑了 `spamap_branch_geometry_props`：11 过 / 0 败。
- 2026-11-29 **P3.3 完成。** `write-path` 上两笔：`ee215f1` 先落失败的回归测试，在 `14ce4b5` 的实现上失败（点 `13244/51050` 返回了 `bore_mm` 为 0.0 的整个 P 点）；`e49f6e3` 是修复。都原样取自 `c3f34ca`，没有取其中的 `tasks.md` 和 `ib_tmp.txt`。验证：回归测试由失败变为通过；`spamap_branch_geometry_props` 12 过；相邻的 `geometry_real` 7、`codec_real` 4、`design_host_real` 5、`check_props` 5、`check_cli` 6，与修复前相同；`cargo test --lib spatial::branch` 40 过。同类写法两处没动，还没有失败用例：`geometry.rs` 590 行的点号、`codec.rs` 348 行的 noun。日志在备份目录 `logs\demo-0*.log`，决策日志在工作树的 `.audit\phase4-pickup.tsv`（已写进 `.git/info/exclude`，不入库）。
- 2026-11-29 构建目录的观察：`main` 工作区和 `e3d-io-write` 的测试产物都落在 `D:\Rust\.cargo\targets\e3d-io-4cdf8b52` 下。两边同时构建会不会互相等锁没有试过；P3.2 起在工作树里构建时设单独的 `CARGO_TARGET_DIR`。
- 2026-11-29 **P1.1、P1.4 完成。** `D:\e3dio-fixtures\phase3` 已恢复，四个样本加 `MANIFEST.tsv`，哈希见 `docs/evidence/2026-11-29-baseline-restore.md`；压缩副本在备份目录。另外恢复了 `D:\work\plant-code\plant-io\test-file` 的两个夹具，取自 `pdms-io-fork.bundle`。这一项计划里没有列，是第一次回归跳过 43 条时查出来的：原来的 `plant-io` 检出已经不在，34 处测试因此跳过。
- 2026-11-29 **P1.2 完成。** 第三次运行 `offline_passed`（`8c3cf6c`，存档 `D:\e3dio-regression\20261129-192007-b95895a7`）：tests 916 过 / 0 败 / 35 忽略，跳过 9；clippy 62；doc 24；q13、q14、q15 离线自检通过；AMS、TES、golden 前后不变；没有重录金样。为此在 `main` 上提交了两笔：`4cd6dd0` 把 `a_moved_ftub_reads_as_a_500mm_change_in_pos` 的选择条件收紧到 FTUBE（10-24 之后样本里又有别的「up 500mm」会话，测试取错了会话）；`8c3cf6c` 修掉 11 月新增的 5 条文档链接警告（29 条降到 24 条，上限 26）。三次运行的经过和原因都在证据文档里。
- 2026-11-29 回归用的 cargo：`D:\Rust\.cargo\bin\cargo.exe` 跑 `cargo doc` 会在可执行目标上卡住，第二次运行卡了 14 分钟，按进程号结束的是我自己启动的那个进程。第三次运行改用工具链自带的 cargo，脚本没有改。见 Q8。
- 2026-11-29 **P1.3 做不了。** `l3_suite.exe` 在三个预期位置都不存在，要先从 gen-model 编出来，还要一个 E3D 时段。
- 2026-11-29 **P3.2 完成。** `main`（`f0b37be`）合进 `write-path`，合并提交 `96e02e7`，在 `e3d-io-write` 工作树里做，构建用工具链自带的 cargo 和工作树自己的 `target`。冲突是四个文件，比 F5 多一个 `tests/session_diff_real.rs`：我在 `4cd6dd0` 修的那条测试，`write-path` 早在 `f5febe0` 用另一种办法修过（改读钉住的快照），两样都留。`src/db_param_env.rs` 以 `main` 为底重做 `9dbaa87`；为 `POD` 问目标在不在那一步，先在 `8823c6b` 给 `DesignHost` 加了 `element_exists`。设计表的行留作 `DbElement`，没有照 `9dbaa87` 装箱。
- 2026-11-29 **合并撞出 Off 金样，P3.5 的这一项提前做了。** `tests/golden/off_compat_phase4.json` 录在 `db448d8` 与旧样本 `CD926F69…` 上；`main` 的五份金样已在 `53C66B32…` 上重录，会话尾的写法也改过。同一个副本要同时过两份金样，合并提交上 88 个测试因此失败，git 不报这种冲突。处理：在停在 `f0b37be` 的临时工作树里（没有第四期代码，只多一个未跟踪的 `tests/write_stage11_off_compat.rs`）用 `record.ps1` 按首录的 33 个目标重录，保留 117、剔除 165，与首录的两个数相同；按台账的规则手工删去 1 条偶然保留的随机用例，入库 116 条（`54f1ff7`），键集合与原金样相同。合并后的代码逐条比对通过，即第四期的代码没有改变这 33 个目标写出的字节。临时工作树已删。
- 2026-11-29 **合并后的回归。** `write-path` `d11c9d8`，工作树干净，`tools/e3d/regression.ps1 -OfflineOnly`：`offline_passed`，存档 `D:\e3dio-regression\20261129-211135-5f6cad61`。tests 1038 过 / 0 败 / 35 忽略，跳过 9（与 `main` 的 9 条是同一批）；clippy 62；doc 24；q13、q14、q15 离线自检通过；AMS、TES、golden 前后不变。对照：合并前 `write-path`（`e49f6e3`）894 / 83 / 35，`main` 916 / 0 / 35，合并提交 `96e02e7` 944 / 88 / 35。真 E3D 的三段门禁没有跑。
- 2026-11-29 **合并时核出的四件事。**
  - `9dbaa87` 的改造在 `DbElement` 一侧并不是语义不变：保温选件链上某个成员的记录读不出时，原来 `IPARAM` 答不上，改造后答成 0，与 `iparam` 文档写的约定相反。先落失败的测试（`f617773`），再恢复原来的行为（`64738d8`）。
  - `DbElementParamEnv` 多出的生命周期参数让下游编译不过，见 Q11。已按 A 做（`d11c9d8`）：e3d-model 在 `vendor` 下的三个检出（`main` `88be3a7`、`e3d-model-wt-hnut`、`wt-e3d-model-a11-opaque`）以 paths 覆盖指向 `e3d-io-write`，`cargo check --offline --locked` 通过，构建产物在 `D:\e3dio-tmp\downstream-check\`，没有改它们的文件。P3.2 验收里写的「各工作树」没有做全：另外七个 e3d-model 工作树在别的 `vendor` 目录下，没有检查；gen-model 只做了搜索，没有跑 `cargo check`。第四期台账记着用户 2026-11-05 的裁决：13.5 不对下游跑 `cargo check`；这次只对 e3d-model 做了，在新的构建目录里一次约三分钟。
  - `POD` 在第四期读侧取不到时拿顶替值，见 Q9。没有处理，现状由 `f74f4dc` 的三条测试钉住。
  - `main` 的分组测试复制的样本没有钉住，见 Q10。Off 金样因此没有纳入它的 8 条。
- 2026-11-29 合并后还有两笔小改动。`4dfb5a5`：合并后 clippy 是 64 条，超过上限 63，多出的 2 条在第四期自己的文件里，清掉后回到 62。§4 说不清 clippy 基线，这两条不在基线里。`b641fe8`：PBOR 那条 CHANGELOG 从 0.5.0 一节挪到 Unreleased；`e49f6e3` 从存档提交取这一行时连位置一起取了，这是我在 P3.3 没有核对到的。
- 2026-11-29 `e3d-io-write` 工作树里没有被 git 忽略的 `evidence/`，6 条测试因此跳过。从主工作树复制了两个 TTY 采样目录过去（不入库），跳过提示回到 9 条。
- 2026-11-29 合回 `main` 之前要确认的一件事：`src/db_param_env.rs` 的注释说 e3d-model 有一个读取集合的护栏按这个文件的文本扫描读点。它怎么认读点我没有看。`DesignHost` 改造把 `get_element("CREF")` 这类调用换成了 `reference("CREF")`，要在 e3d-model 那边跑一次护栏。
- 2026-11-29 **没有做。** P3.4 台账校正；P3.5 里的重钉 `ams7999_0001`（装机文件 11-23 又写过，现在是 `3C5A8BFA…`，台账钉下的 `F5EFB619…` 已不在）、1.1 的真 E3D 部分与 1.3 检查点；P3.6。`spamap-4-20\ams8000_0001` 仍然缺。`write-path` 比 `github/write-path` 多 107 个提交，没有推送。这一段的分支备份是备份目录里的 `e3d-io-refs-after-p3.2-p3.5.bundle`。
- 2026-11-29 **P3.4 完成。** `write-path` 上两笔：`93f3b8e` 在 `src/core_rules.rs` 补上 3.3 缺的 `BranchChange`、`Scope`、`BranchRow`、`branch_recompute_row` 和 3.5 的回退单测（两个槽位有一个未坐实时，每一行都回退到整棵树）；`6dbc499` 是台账：3.2、3.3、3.4、3.5、5.8、6.6 补勾并写提交号。与计划写的有两处不同：提前动过 `src/write/` 的是两笔（`9dbaa87`、`14ce4b5`），不是一笔，都记进了「取证门槛核查」；3.4 核对下来也已做完，一并补勾。检查点 3.6、5.10、6.8 没有勾，留给用户。叶子任务现在 44 勾 / 60 未勾。回归（`6dbc499`）：`offline_passed`，存档 `D:\e3dio-regression\20261129-214048-6910d146`，tests 1039 / 0 / 35，跳过 9，clippy 62，doc 24。
- 2026-11-29 **Q9 按 A 做了，待用户确认。** 普查用仓库的 `genmodel_expr_dialect_probe` 扫了五本目录库，输出在备份目录 `logs\q9-pod-census\`。第四期夹具挂的四本 AMS 目录库（`ams5052` / `5053` / `5054` / `7351`，公式共 3 722 860 条）没有一条提到 `POD`、`PLOD` 或 `LOD`。MDS 支架目录库 `acp7320_0001`（171 214 条）里，设计表 `DATA.PPRO = ( ATTRIB POD )` 1 441 条，P 点 noun 上经 `ATTRIB RPRO PLOD` 引用它的公式 2 604 条，最多的是 `PTAX.PDIS` 1 555 条。所以 AMS 语料碰不到，APS 的支架碰得到。处理在 `write-path` 上三笔：`edb2d0f` 先落失败的测试（`acp7320` 的 `SCOM /AN02-12.300`，点 10 是 `PDIS = ( 0.5 * ATTRIB RPRO PLOD )`，读侧答了一个位置在 `[0, 0, 0]` 的 P 点）；`6d4e4e6` 是修复，`BranchGeometry` 求值之后看 `pipe_outside_diameter_miss()`，留了那一笔就报 `Unevaluable`；`ea32ccc` 是台账。取舍：每一笔都拒绝，包括在设计库里就能定下来的几种（没有 `LSTU`、`COMPRE` 为空）。那几种 E3D 是有答案的，`main` 在支撑件和管件上对过，风管件那一支没有接，所以没有放行；代价是这些情形读侧不答。要收回来就是 Q9 的 B，没有做。新测试读装机的 `AvevaCatalogue\acp000\acp7320_0001`，文件不在时跳过；`tests/reference_table_real.rs` 读的是同一个文件。回归（`6d4e4e6`）：`offline_passed`，存档 `D:\e3dio-regression\20261129-222814-47c57237`，tests 1040 / 0 / 35，跳过 9，clippy 62，doc 24。
- 2026-11-29 **P3.6 只做了只读的一步：跑漂移守卫。** `tools/mission/check-samples.ps1` 退出码 1，33 处与 11-05 的清单不符。装机 `ams000` 30 个文件（19 个大小变了，11 个大小没变、哈希变了），其中有第四期夹具直接挂的 `ams5052` / `5053` / `5054` / `7351`，还有 `ams7999`、`ams8000`、`amscom`、`amssys`。`D:\e3dio-fixtures\phase3` 3 处：`ams7999_0001` 不在；`ams8000_0001` 是 `main` 11 月改钉后的 53 764 096 B，清单记的还是 34 177 024 B；`MANIFEST.tsv` 也不同（清单记 873 B，现在 703 B）。`TES000` 没有漂移。输出在备份目录 `logs\p3.6-check-samples.log`。清单没有重录。守卫自己的提示是：漂移的样本集上不要跑回归、不要录金样。今天的各次回归和 Off 金样重录都在跑守卫之前，是照计划 P3.5 在前、P3.6 在后的顺序做的。Off 金样的源是 `phase3` 下四个钉住的样本，哈希与 `main` 五份金样里记的相同；回归读的装机文件是今天的字节，与 11-05 的基线不可比。重冻之后要不要重做这两项，由用户定。做法见 Q12。
- 2026-11-29 **还没有做（更新）。** P3.5 里的重钉 `ams7999_0001`、1.1 的真 E3D 部分、1.3 检查点；P3.6 的改读冻结副本与重录清单（Q12）；P4、P5。P4 的 Corpus 核对要在样本定下来之后做，所以现在卡在 Q12 上。`write-path` 在 `ea32ccc`，比 `github/write-path` 多 112 个提交；`main` 比 `github/main` 多 17 个（含记这几条的这一笔）；都没有推送。这一段的分支备份是备份目录里的 `e3d-io-refs-after-q9.bundle`。
- 2026-11-30 **Q12 按 A 做了代码一步，待用户确认。** `main` 上两笔：`18423b8`（测试）与 `a15b62a`（回归脚本）；合进 `write-path` 的合并提交是 `ab0dd28`，冲突只有 `CHANGELOG.md`，另把第四期夹具 `tests/common/catalogue.rs` 的目录库目录改为经样本根取。
  - 做法：`tests/common/sample_roots.rs` 定义两个根，编译期读 `E3DIO_SAMPLES_AMS000` / `E3DIO_SAMPLES_TES000`，没设就是装机目录。51 个测试文件 103 处、库的单元测试 7 处字面路径改成经它取；逐行核对过，没设变量时每个路径与原来逐字相同。`tests/sample_roots.rs` 不许 `tests/` 与 `src/` 的代码行再把这两个装机目录写全，改写前它报 53 个文件 110 行。
  - 回归脚本：`tools/e3d/regression.ps1 -AMSProject <目录>` 把它做前后快照的根交给测试；变量与参数不一致时在建存档目录之前退出；`results.json` 与 `summary.md` 记下用的是哪两个根。用法：`tools\e3d\regression.ps1 -OfflineOnly -AMSProject D:\e3dio-parity\project`。
  - 回归，装机根：`main` `a15b62a` 919 / 0 / 35（存档 `D:\e3dio-regression\20261129-234755-6c58b607`），比原来的 916 多的 3 条是 `tests/sample_roots.rs`；`write-path` `ab0dd28` 1043 / 0 / 35（`20261130-000116-45ff967e`）。
  - 回归，冻结副本 `D:\e3dio-parity\project\ams000`：`main` 919 / 0 / 35（`20261129-233704-f8d2c91a`，提交前的工作区）；`write-path` `ab0dd28` 1043 / 0 / 35（`20261130-001149-3f974a02`）。测试日志里装机的 3.1 `ams000` 出现 0 次；冻结副本 452 个文件前后哈希不变；第四期的七个目标全过。四轮都是跳过 9、clippy 62、doc 24。
  - 顺带查清：冻结副本里的 `ams8000_0001` 与 `phase3` 钉住的是同一份（53 764 096 B、`53C66B32…`）。
  - 第一次用冻结根跑时有 1 条失败（`write_regression_gate`，存档 `20261129-232432-6d555bb9`）：回归自检在外层导出了变量的环境里起运行器，被新加的一致性检查拒绝。自检改为不继承这两个变量，另加一次「变量指着别处就该退出」的检查。
  - 不在范围内：`AvevaCatalogue`、`AvevaPlantSample`、E3D 2.1 安装目录下的样本，`examples/`，`tools/` 里其余脚本的默认路径。`TES000` 没有冻结副本，仍读装机目录（它没有漂移）。
  - 没有做：`sample-freeze.json` 没有重录，守卫仍报 33 处。重录前要用户定三件事：`ams000` 的根是否用 `D:\e3dio-parity\project\ams000`；`TES000` 用装机目录还是另做一份拷贝；`phase3` 按现状录（`ams7999_0001` 不在）还是先重钉。冻结副本里的 `ams7999_0001` 是 61 270 016 B、`A9CF3ECD…`，可以作重钉的来源。
  - 重录意味着什么：把守卫的 `ams000` 映射到冻结副本再跑（`check-samples.ps1 -RootMap`，只读，输出在备份目录 `logs\p3.6-check-samples-frozen-copy.log`），报的是同样那 30 个文件。也就是说冻结副本是 11-11 的状态，这 30 个文件在 11-05 到 11-11 之间已经变过；重录等于把基线从 11-05 换到 11-11。`main` 的五份金样和 `phase3` 的 `ams8000_0001` 本来就在 11-11 的状态上，第四期的测试在这个状态上全过；第四期证据文档里已经记下的 Corpus 数字是 11-07 之前在当时的冻结状态上量的，重录后要在 P4 里重量一遍。
- 2026-11-30 **还没有做（更新）。** 重录冻结清单（等用户）；P3.5 里的重钉 `ams7999_0001`、1.1 的真 E3D 部分、1.3 检查点；Q10；P4、P5。P4 的 Corpus 核对要在清单重录之后做。`write-path` 在 `0c63c47`，比 `github/write-path` 多 118 个提交；`main` 比 `github/main` 多 20 个（含记这几条的这一笔）；都没有推送。这一段的分支备份是备份目录里的 `e3d-io-refs-after-q12.bundle`。
