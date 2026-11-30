# 第四期收口后的开发路线图与执行准则

状态：就绪（第四期十段真机回归 `passed`，`tty_verified = true`）
日期：2026-11-30
依据：`.kiro/specs/write-path-phase-4-branch-spamap/tasks.md`；十段真机回归存档 `D:\e3dio-regression\20261130-071855-72bcaa9f`；GitHub Issues `#1`、`#2`、`#3`、`#4`。

## 1. 当前验证基线

写路径第一至四期、提交期对齐、UDASTB 集合合并与分组容器写入均已合入本机 `main` 与 `write-path`。本轮十段全量回归在 `HEAD = ecfedd8ba708dc72f6c927c75d3f0a38413c14f7`、`PROPTEST_CASES=100` 下实测通过：

1. `tests`：`1065 passed / 0 failed / 35 ignored / skip_messages 9`（1219.8 s）。
2. 静态检查：`clippy` 警告 62（上限 63），`doc` 警告 24（上限 26），第四期新增与改动文件引入警告 0 条。
3. 离线门禁自检：`q13-offline`、`q14-offline`、`q15-offline`、`q16-offline` 与 `regression_selfcheck`（57 项）全部 0 退出。
4. 真 E3D 3.1 TTY 门禁：`write_gate` 45/45 全通过（258.9 s，含 `Q16` 至 `Q16e`），`alternate_write_gate` 5 轮与 `Q15`（`K = 170`）通过（72.1 s），`format0_gate` `E1` 至 `F5` 通过（10.6 s）。
5. 读侧第二独立来源核对：`tools/e3d/branch_ppoint_probe.ps1` 覆盖 17 种可达 `Branch_Member` noun、44 个元素、338 个 P 点，最大单轴绝对差 `0.000049 mm`（阈值 `0.1 mm`）。
6. 样本冻结守卫：`tools/mission/check-samples.ps1` 校验 575 个文件 SHA-256 全部一致。

## 2. 后续开发优先级与触发门（对应 GitHub Issues）

后续迭代不预先铺摊无调用方需求的功能，按以下四条可独立验收的轨道推进：

### 轨道 A：第四期人工签收、远端推送与 #1 关闭（对应 Issue #1、#2）

1. **人工确认项**：审阅并书面确认 `tasks.md` 7.13「目录不可达」成因表（默认 4 本 AMS 管道目录库下，`ams8000_0001` 不可达 334 处、`ams7999_0001` 不可达 7246 处，均由未挂载外部库引起）。
2. **推送与归档**：人工确认后执行 `git push github main write-path`，随即关闭 Issue `#1`。
3. **版本切发注意**：同机 `gen-model` 与 `e3d-model` 约 30 个工作树以路径依赖指向 `vendor/e3d-io` 并使用 `--locked` 构建。切发 `0.6.0` 前需同步更新下游主分支 `Cargo.lock`，避免破坏 `--locked` 任务。

### 轨道 B：分支局部重算规则坐实（7.10 / 7.11，对应 Issue #2）— 已完成（`c584261`、`8722ce9`）

1. **取证与真机对拍**：通过 `tools/ida/ib.ps1` 补读 `Core3D.dll` 的 `descases/VDESCR`（`0x101F1290` n = 19）、`descases/VDESR1`（`0x101F27F2` n = 15）、`descases/VDESI1`（`0x101F23F4` n = 20）与 `mapboxlib/MPBOX`（`0x102FB475` n = 98–168），并在真 E3D 3.1 TTY 会话跑通全部 6 组重算探针（`branch_mid_pos`、`branch_mid_delete`、`branch_mid_insert`、`branch_mid_reorder`、`branch_move_between`、`branch_ancestor_pos`）。其中真机与 `VDESR1` 共同确认同一树内 `reorder` 先调 `MPDEL` 把 `Branch_Owner` 入队触发 `WholeTree`，修正了原先仅看 `VDESRO` 的静态推测。
2. **规则落地**：`spamap.branch.queue`（`c584261`）与 `spamap.branch.recompute`（`8722ce9`）已全部填槽为 `Confirmed`，**全仓 `RuleId::ALL` 41/41 条规则全部达成 `Confirmed`**。单成员属性修改、插入与跨树移入不再要求未改动邻居重供 `k = 0` 包围盒（由 `q16_pos.json` 单指令批次钉住）。

### 轨道 C：状态宿主跨目录参数求值与 `PTMI` 混合点修复（对应 Issue #4）— 已完成

1. **跨目录 `POD`（`ATTRIB RPRO PLOD`）等价性钉板**：`StateDesignHost::with_catalogue` 已将跨库引用转发给 `CatalogueSource::get`。在挂载 `acp7320_0001` 与 AMS 管道目录库后，`ams8000_0001` 的 240 个与 `ams7999_0001` 的 3191 个 MDS 支撑 `ATTA` 全部完成 `POD` 求值；`tests/spamap_branch_design_host_real.rs::cross_catalogue_pod_formulas_match_dbelement_on_mds_supports` 与 `tests/spamap_branch_geometry_props.rs::a_point_whose_leave_tube_resolves_through_mounted_catalogue_evaluates_pod` 已将双端等价性与 `PDIS = 0.5 * OD` 精确值钉入回归。
2. **`PTMI` 混合点方向修复**：排查不可达诊断时发现 `BranchGeometry::local_point_pose` 将 `PTMI` 归入了 `PTCA` 的 `PTCD` 方向分支，而 `catvir.dat` 中 `PTMI` 模板声明的是笛卡尔坐标 `PX/PY/PZ` 加轴向规格 `PAXI`。修复后 `ams7999_0001` 的全部 `PTMI` 三通点（如 `24383/73933`）与 `ams8000_0001` 的 `STRT`（`24384/24939` 全部 7 个 P 点）均正常解出单位方向。
3. **剩余范围边界**：`ams7999_0001` 中引用 `dbno = 7600` 的 `HELE`（73）、`PCLA`（77）、`HROD`（14）、`SCLA`（4）因本机 AMS 项目不含 `dbno 7600` 库文件而保持诚实 `CatalogueUnreachable(NotMounted)`；支架 `SSREFE` 上溯属主读 `COMPRE` 分支留待有真实样本库时按需扩展。

### 轨道 D：成员 `k = 0` 目录几何集包围盒自算（D1 备选 A，对应 Issue #3）— 已完成

1. **取证与实现**：完整读穿 `Core3D.dll` `dbboxlib/MBXCAT`（`0x1036CC5C`，两趟 `OBST` 遍历）→ `dbboxlib/MBXCPR`（`0x10370AF4`）→ `pplib/Q*` / `dbboxlib/MBXSXT` / `MBXVER` / `QPPOS` / `QPDIR` / `DPARAM` 与 Core.dll `MBXADD` / `MBXPOI` / `MBXDSH` / `MBXSPH` / `MBXTOR` / `MBXSEC` / `MBXPYR` / `MBXSNO` / `MBXBOX` / `ORIMAT` / `ORTHOG` / `MTPOSE`，落于 `src/spatial/branch/cat_box.rs` 并接入 `BUILT_IN_MEMBER_CASES`（`mbxcat_catalogue_geometry`，保持 `Transaction::set_aabb` 显式给框优先，不改 `Transaction` 公开签名）。同步修正 `rules::sincos` 与 `axis_spec` 在 x64 Windows UCRT 下 `sin(±45°)` 1 ULP 偏差。
2. **全量对拍与真实 E3D 3.1 TTY 验收**：`e3d-descriptor spamap-check --rules confirmed` 逐 11 字核对全部达成 `0` 反例、`member_given = 0`：4 目录 Corpus 最新会话 `member_built_in` **7 076 / 7 076**（会话 640 **2 309 / 2 309**），全 8 目录挂载 `ams8000` **2 635 / 2 635**、`ams7999` **11 488 / 11 489**（唯一 1 条 waiting 为 `HELE 24383/72901` `DESP[3]` 缺失）。`tools/e3d/write_gate_ops/q16_{control,branch,pos,delete}.json` 移除人工 `aabb` 后，真实 AVEVA E3D 3.1 TTY `write_gate.ps1`（`Q0`–`Q16e` 全部 PASS，含 `Q16e` E3D `SAVEWORK` 后 `member_built_in 2/2` 11 字完全一致）与 `q16_selfcheck.ps1`（`96/96`）均一次通过。Corpus 中无 `GMRE` 的 `BEND` 为 `0` 例，保留 `BEND` `MBXGML` 路径诚实要求调用方给框。

## 3. pstack 工程纪律在本仓的落点

后续每条轨道的开发继续执行以下五条经本轮验证的 `pstack` 原则：

1. **Sequence Work into Verifiable Units（`principle-sequence-verifiable-units`）**：每次改动按「红灯测试 -> 最小实现 -> 单点门禁 -> 提交」成对推进，并在每段写侧改动后运行 `tests/write_stage11_off_compat` 守住 116 条无分支金样。跑 20 分钟全量 `regression.ps1` 之前，先单独跑通受影响的子门禁（如 `write_gate.ps1`、`alternate_write_gate.ps1`、`format0_gate.ps1`）。
2. **Prove It Works（`principle-prove-it-works`）**：编译通过与离线单测不替代真机验证。凡涉及记录字节、索引页分裂或 `SPAMAP` 编码的改动，均须在隔离副本上由真 E3D 3.1 TTY 会话读回或 `SAVEWORK` 对拍（`tty_verified = true`）。
3. **Fix Root Causes（`principle-fix-root-causes`）**：遇到缺陷时排查同构模块的全部同类写法。例如本轮修复 `index_cow.rs:184` 空子叶 `chunk[0]` 越界后，真机 `Q15` 进一步暴露同模板的 `named_cow.rs:172`，随后全仓扫描 `src/write/` 21 个文件确认无第三处残留。
4. **Model the Domain（`principle-model-the-domain`）**：所有 E3D 内核规则统一编码在 `src/core_rules.rs` 的类型化槽位与 `BranchRow` 表中，未坐实行自动退化为 `WholeTree` 或 `NeedsUnconfirmed`，禁止在 `src/write/` 散落启发式条件分支或引用候选规则（由 `the_write_side_never_names_candidates` 强制守卫）。
5. **Encode Lessons in Structure（`principle-encode-lessons-in-structure`）**：把踩过的环境陷阱固化进脚本与测试，而非口头叮嘱：
   - 装机样本漂移 -> `tests/sample_roots.rs` 编译期静态拦截 + `tools/mission/check-samples.ps1` SHA-256 守卫；
   - 隔离 `CARGO_TARGET_DIR` 下门禁找不到二进制 -> `q13_gate.ps1`、`q16_gate.ps1` 统一由 `cargo metadata` 的 `$targetDir` 解算路径；
   - 非 `AvevaMarineSample` 目录名的冻结副本启动 E3D -> 门禁脚本自动归一化副本叶目录名为 `AvevaMarineSample` 并显式传递 `L3_E3D_PROJECT_NAME`。
