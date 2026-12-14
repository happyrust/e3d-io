# e3d-io 写入实现：下一步开发计划

- 日期：2026-12-08。状态：W0–W5 已提交并合入 `main`；下列原型状态按 `cb6c2c9` 核对。
- 基线：`main` 的 `b4f2735`（`v0.9.7`）。
- 来源：接 Factory Droid 会话 `3a16cf19`（写入实现，12 月 3 日到 6 日）。我读了它的首尾消息、两份计划文档和仓库现状，没有读它的全部 190 条消息。

## 0. 改什么

把「项目级写入与 BRAN 创建」从「离线测试通过」推进到「真机 E3D 3.1 验收通过」。做法是先补 12-07 计划阶段 1 的五项真机原型，再跑阶段 6 的真机门禁。这份文档只是计划，没有代码改动。

## 1. 初始快照（2026-12-08；不是 W5 完成后的状态）

| 事项 | 状态 | 依据 |
|---|---|---|
| 12-03 计划（整库写出）阶段 A | 全部合入 | PR #9、#10、#11、#12、#13、#14 都是 MERGED |
| 12-03 计划阶段 B | 全部合入 | PR #15 到 #23 都是 MERGED；执行记录最后一条是 12-07 的联合集成，1303 通过 |
| Droid 会话留下的 A7 缺口（10 个名词新建被拒写） | 应已补上 | `tools/e3d/parity_cases_blocked/` 里那 10 个场景已不在。这是从目录状态推的，没有重跑 |
| 12-07 计划阶段 2（项目写会话、路由、层级守卫） | 有实现和测试 | `src/write/project.rs`、`hierarchy.rs`；`tests/project_write.rs` 11 条通过 |
| 阶段 3（`SPEC` 选型、跨库 `HREF` / `TREF`） | 有实现和测试 | `src/write/spec_select.rs`；同一组测试里的跨库连接、锁冲突、单向连接用例 |
| 阶段 4（CLI 项目模式与拒绝用例） | 有实现和测试 | `tests/project_write_cli.rs` 4 条通过 |
| 阶段 1（五项真机原型 A 到 E） | 没有证据 | `docs/evidence/` 里没有对应的文件 |
| 阶段 6（真机门禁） | 脚本在，没有运行记录 | `tools/e3d/project_write_gate.ps1` |
| 阶段 5（GUI，`vendor/e3d-studio`） | 没看 | 门禁脚本要求 `e3d-studio.exe` 存在 |
| 被挡的对拍场景 | 剩 1 组 | `tools/e3d/parity_cases_blocked/gmre-less-bend` |

当天的验证：`cargo check --all-targets` 通过。`cargo test --lib --bin e3d-write --test project_write --test project_write_cli` 749 条通过，2 条忽略。

两处不一致：

- 12-07 计划的状态行写「准备进入阶段 1 原型实验」，代码却已经做到阶段 4。
- 阶段 2 到 4 的实现先于阶段 1 的原型。原型要回答的五个问题，代码里已经各选了一种做法。真机结果与代码不一致的地方要返工。

## 2. PR 列表与顺序

| PR | 一句话 | 依赖 | 可碰的文件 | 等评审 |
|---|---|---|---|---|
| N0 | 对账：更新 12-07 计划的状态行，加执行记录 | 无 | `docs/plans/2026-12-07-ams-project-write-branch-plan.md` | 否 |
| N1 | 原型 A 与 D：`compact` 父 `PIPE` 下建 `BRAN`；跨库 `CONN PH TO` | N0 | `tools/e3d/parity_cases/project/`（新）、`docs/evidence/` | 是 |
| N2 | 原型 B：空 `BRAN` 与带成员 `BRAN` 的 `SPAMAP` | N0 | `tools/e3d/spamap_probes/`、`docs/evidence/` | 否 |
| N3 | 原型 C：`CATA` 全量挂载与惰性挂载的耗时和内存 | N0 | `docs/evidence/`、一个探针脚本 | 否 |
| N4 | 原型 E：AMS `SPEC` 选型树普查 | N0 | `docs/evidence/`、一个只读探针 | 否 |
| NF-n | 原型查出的每条差异一个修复：先落失败的对拍场景，再修 | 对应的原型 | `src/write/` 里对应的文件 | 改写出字节的都要 |
| N5 | 阶段 6 门禁首跑 | N1、N2、NF-n | `tools/e3d/project_write_gate.ps1`、`docs/evidence/` | 是 |
| N6 | GUI（阶段 5）核实与补齐 | N5 | `vendor/e3d-studio` | 是 |

```text
N0 ─┬─> N1 ─┐
    ├─> N2 ─┼─> NF-n ─> N5 ─> N6
    ├─> N3 ─┤
    └─> N4 ─┘
```

N1 到 N4 没有共同文件。真机 E3D 同一时刻只能跑一个，所以 N1 和 N2 的真机部分排队。N3 和 N4 不用真机，可以同时做。

## 3. 各 PR

### N0 对账

- [x] 依赖：无。
- [x] 改动：12-07 计划的状态行改成实际进度，文末加执行记录，写明阶段 2 到 4 已有实现、阶段 1 还没做。
- [x] 结果：计划与代码一致。
- [x] 验证：逐条对 6 个出口标准，每条标「满足」「不满足」「没验」，附测试名或证据文件。

### N1 原型 A 与 D

- [x] 依赖：N0。
- [x] 改动：已覆盖 A 的 `wide PIPE` 场景，以及 D 的跨库 `CONN PH TO /NOZZ`、`CONN PT TO /TEE`。A 的 `compact PIPE` 按 Q5 标为 **AMS 无样本，不验**。
- [x] 结果：A、D 两份证据已落档（见下）；只对有样本的布局报告结论，不推断 `compact` 会否展宽。
- [x] 验证，自检：`parity_matrix_selfcheck.ps1` 已通过；这不等于替身已能离线建 `BRAN`。
- [x] D 真机：`project_parity.ps1` 经 `project-apply` 对拍两库，`NOZZ` / `TEE` 对端 `CREF` 有记录；NF-1、NF-3、NF-4 见下文。
- [ ] A 的项目入口：原型 A 的历史真机对拍走 `apply`，不能据此关闭 `project-apply` 验收；交 X3。性能不适用。

进度（2026-12-08）：

- 原型 A 已取证，见 `docs/evidence/2026-12-08-n1-prototype-a-bran-under-pipe.md`。4 个场景在 `tools/e3d/parity_cases/project/`。AMS 里没有 `compact` 的 `PIPE`，`compact` 一支做不了。
- e3d-io 一侧用的是 `e3d-write apply`，不是 `project-apply`。
- 场景自检：`parity_matrix_selfcheck.ps1` 通过。`-StandIn` 跑不了建 `BRAN` 的场景，替身那一半没有挂目录库，`create/bran` 也一样。
- 原型 D 已取证，见 `docs/evidence/2026-12-08-n1-prototype-d-cross-db-conn.md`。新脚本 `tools/e3d/project_parity.ps1` 比两个库并调 `project-apply`，场景在 `tools/e3d/project_parity_cases/`。连接端属性和对端 `CREF` 逐字相同。

### N2 原型 B

- [x] 依赖：N0。
- [x] 改动：两个 `SPAMAP` 探针，空 `BRAN` 与含 `FTUB` / `ELBO` 的 `BRAN`。
- [x] 结果：证据文档，写明 11 个字是否逐字相同。
- [x] 验证，真机：`e3d-descriptor spamap-check --rules confirmed` 零反例。有未坐实的规则分支时先取证，不在 `src/write/` 里写启发式。

### N3 原型 C

- [x] 依赖：N0。
- [x] 改动：一个探针，量 AMS `/ALL` 全部 `CATA` 库全量挂载与按引用惰性挂载的耗时和内存。
- [x] 结果：证据文档，附每种策略 5 次运行的中位数和范围，以及未挂载外部库时的报错。
- [x] 验证，性能：先量现在代码用的策略作基线。另一种策略慢于基线 2 倍以上就不换。

### N4 原型 E

- [x] 依赖：N0。
- [x] 改动：一个只读探针，统计 AMS 常用管道 `SPEC` 的 `SELE` 到 `SPCO` 树里出现的全部 `QUES` 类型和 `TANS` / `ANSW` / `MAXA` / `DANS` 用法。
- [x] 结果：证据文档，列出 `spec_select.rs` 已支持和没支持的 `QUES`。
- [x] 验证，单测：`selects_a1a_tube_and_elbow_on_real_ams_spec` 对 `STYP`、缺 `QUES`、`LIMB` 的未解多子分支断言 `Ambiguous`；不等于覆盖 24 类问题的所有分支。

### NF-n 修复

- [ ] 每条差异先落一个会失败的对拍场景，再修 `src/write/`。
- [ ] 改写出字节的修复都等评审。
- [ ] 验证：那个场景由 FAIL 变 PASS，全量离线测试 0 失败，冻结样本哈希不变。

已登记（2026-12-08，原型 A）：

- NF-1：新建成员不继承属主的属性。E3D 给新 `BRAN` 抄了父 `PIPE` 的 15 个属性。场景 `a-wide-pipe-1-member`、`a-wide-pipe-20-members`、`a-pipe-cascade-observe`。
- NF-2：同一会话新设的多个显式属性，顺序与 E3D 不同。场景 `a-pipe-cascade-e3d-set`。
- NF-3：`create_branch` 把新 `BRAN` 排在成员表最后，E3D 排第一。场景 `d-conn-ph-nozz`、`d-conn-pt-tee`。
- NF-4：对端库 `CLAIM` 表里对端元素属主的项被 e3d-io 改写，E3D 不动。场景同上。 同库探针 `nf4-cref-claim-same-db` 显示这不是跨库特有的：只改 `CREF` 时 E3D 就不刷新属主的 `CLAIM`，见 `docs/evidence/2026-12-08-nf4-cref-claim.md`。

状态（2026-12-09）：

- NF-1：`project-apply` 路径已修并合入（PR #24），W3 再补上 `create_branch` 向新建成员传播 `DELDSG`（`b-fitted-bran-spamap` 清零）。`e3d-write apply` 的 `insert` 不改。
- NF-2：已修（`src/write/batch.rs` 私有有序 JSON AST 保持 `"attrs"` 键序，`a-pipe-cascade-e3d-set` 真机对拍 `PASS 0/0`）。
- NF-3：已修并合入（PR #24）。
- NF-4：已并入 `main`（PR #25）。
- N2 原型 B：已完成，空 `BRAN` 与含 `ELBO`/`FTUB` `BRAN` 的 `SPAMAP` 11 字与 E3D 3.1 逐字一致，`spamap-check --rules confirmed` 0 反例（见 `docs/evidence/2026-12-08-n2-prototype-b-bran-spamap.md`）；`b-empty-bran-spamap` 的 `explicit:CACHID = [3072, 20765113]` 按无启发式原则暂保留待查。
- N3 原型 C：已完成，`lazy`（`28.79 ms` / `20.66 MiB`）较 `eager`（`54.18 ms` / `26.57 MiB`）快约 `25 ms / 5.9 MiB`；决策本轮 `ProjectContext` 仍保留全量挂载，避免跨 `CATA` 引用引入 `NotMounted` 回归风险（见 `docs/evidence/2026-12-08-n3-prototype-c-cata-mount.md`）。
- N4 原型 E：已完成，扫全 AMS `/ALL` 447 个 `SPEC`（24 种 `QUES`、最大深度 `7 <= 12`、`DANS = 0`），验证未作答或无 `QUES` 多子分支显式报 `Ambiguous`（见 `docs/evidence/2026-12-08-n4-prototype-e-spec-tree.md`）。

### N5 阶段 6 门禁首跑

- [x] 依赖：N1、N2 和它们带出的 NF。
- [x] 改动：`tools/e3d/project_write_gate.ps1` 拆出 `-IncludeGui` 开关（默认仅 CLI）、默认样本迁往冻结 `e3d-io-samples`、修复 `sessions` / `0x7FFFFFF2FFFFFFFF` 哨兵锁 / `spamap-check` 与 Forge 编译。
- [x] 结果：`docs/evidence/2026-12-08-n5-project-write-gate.md`，记录真机回读、`SAVEWORK`、跨库 `CREF`、旧基线合并与 `SPAMAP` 核对结果。
- [x] 验证，真机：`tools/e3d/project_write_gate.ps1` 退出码 `0`；E3D `NOZZLE` `*--* NO DATA INCONSISTENCIES *--*`、`SAVEWORK` 成功、`spamap-check --rules confirmed` `0` 反例、冻结样本 `575/575` 无改动。（`write_gate.ps1` 于 W5 全量回归跑。）

### N6 GUI

- [ ] 依赖：N5。
- [ ] 本轮按 Q2 暂不开展，后续单独排期核实 `vendor/e3d-studio`。

## 4. 已确认决策与 W0–W5 进度（2026-12-09）

经 Plannotator 审批确认：
1. **Q1（NF-2 / NF-1 范围）**：本轮修 **NF-2**（同会话新设多显式属性顺序），NF-1 维持仅在 `project-apply`（`create_branch`）生效，不改动 `e3d-write apply` 的 `insert`。
2. **Q2（GUI `vendor/e3d-studio`）**：本轮仅聚焦 `e3d-io` Rust API 与 CLI，从 `tools/e3d/project_write_gate.ps1` 拆出 `e3d-studio` 单独排期。
3. **Q3（`gmre-less-bend`）**：不纳入本轮，继续按 D7 拒写。
4. **Q4（15 个旧工作树）**：本轮先保留，新建 `D:/work/plant-code/old/vendor/e3d-io-write`（分支 `wp/project-write-next`）开展开发。

2026-12-09 W0–W5（工作树、取证、修复与门禁）：
- **W0**（`3908e3a`）：建 Forge 工作树，`status-matrix.ps1` 修复（exit 0），补 NF-1/3/4 离线单测。
- **W1**（`3f5db4d`）：原型 B 真机 11 字 `SPAMAP` 逐字对拍通过。
- **W2**（`a4d0147`）：原型 C 性能评测与原型 E `SPEC` `QUES` 普查取证并补单测。
- **W3**（`f3aa55b`）：修复 NF-2 与 `create_branch` 新建成员 `DELDSG` 继承，`a-pipe-cascade-e3d-set` 与 `b-fitted-bran-spamap` 真机对拍均达 `0/0`。
- **W4**（`e848c43`）：重整 `tools/e3d/project_write_gate.ps1` 为默认仅 CLI 并通过阶段 6 真机门禁。
- **W5**：已提交 `cb6c2c9` 并合入 `main`。历史门禁与全量测试记录于 `docs/evidence/2026-12-08-n5-project-write-gate.md`（1348 通过、0 失败、35 忽略）。合入后的独立复审、门禁边界和按 NF 留给 X5 的项目见 `docs/evidence/2026-12-09-w5-independent-review.md`；不是合入前签核。

## 5. 还没有证明的事

- `b-empty-bran-spamap` 上 E3D 写 `CACHID = [3072, 20765113]` 而 `b-fitted-bran-spamap` 不产生该差异的 `core.dll` 触发条件（按无启发式原则保留待查）。
- `vendor/e3d-studio` GUI（按 Q2 单独排期核实）。
- `tools/e3d/parity_cases_blocked/gmre-less-bend`（按 Q3 继续按 D7 拒写）。

## 6. 执行记录

2026-12-14，分支 wp/project-write-next，基线 `cb6c2c9`（W5）之上 7 个本地提交，均未 push：

| 提交 | 范围 |
|---|---|
| `4c09679` docs(x0) | 记录 W5 独立复审，对齐各期计划 |
| `31fc2ad` test(x2) | 跨库 `TEE` 锁、只读与 `LREFO` 拒写测试 |
| `47a6a45` test(x4) | `parity_matrix -StandIn` 挂载 catalogue 库 |
| `1df995b` ci(gate) | 门禁拒绝非空或重叠的 `WorkRoot` 以及缺失的完整性脚本 |
| `8ffd5d4` docs(x5) | 空 `BRAN` 的 `CACHID` 静态审查与实验设计 |
| `7dfcc92` fix(nf) | 写入前拒绝大小写冲突的重复 `extra_attrs` 键 |
| `9a93d14` test(x3) | 原型 A 四组项目级对拍用例、`project_parity.ps1 -PrepareOnly` 离线路径、历史回放脚本与 fixture 契约测试 |

验证证据（离线，未启动 E3D）：

- nf 5/5、`project_write` 13/13、`project_write_cli` 7/7。
- `tools/mission/status-matrix.ps1` PASS（68 行，93 个有结果的用例）。
- `tools/mission/compare-doc-xrefs.ps1` missing=0。
- X3：`tools/e3d/test_project_parity_fixtures.ps1` 退出码 0，四组用例 OK；`project_parity.ps1 -PrepareOnly` 在新建空 Scratch 上对四组用例各跑一次，都输出 `PREPARED`，退出码 0。这一步只跑 `project-apply --dry-run`，不给出 E3D 对拍结论。

X1 审计结论：无需抢救。

未完成：X3 四组用例的真机对拍需要启动 E3D，不在本轮范围。
