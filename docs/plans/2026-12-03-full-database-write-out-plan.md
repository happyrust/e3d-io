# 计划：写出 E3D 3.1 数据库文件（先把追加写入与 E3D 对拍做全，再从零建库整库写出）

状态：草稿第 2 版，待评审。本文件只是计划，没有实现。执行等用户明确说开始。
日期：2026-12-03
分支 / worktree：`write-path` @ `D:\work\plant-code\old\vendor\e3d-io-write`，树在计划文件之外与 `main`（`ff6682a`）相同。
依据：`README.md` 的「Write path」与「Not written」；`.kiro/specs/write-path-commit-parity/`；`tools/e3d/parity_gate.ps1` 与 `tools/e3d/parity_exempt.tsv`；`docs/adr/0001-e3d21-to-31-verified-carry-over.md`（「e3d-io 不能建库」）；`.kiro/specs/write-path-phase-4-branch-spamap/tasks.md` 的「本期不做与触发条件」；本次的只读探查与规模探针实测（§1）。
流程：pstack 的 Multi-phase plan。一个 PR 一个改动，各带自己的证据。
改版记录：第 1 版把从零建库排在最前。用户 2026-12-03 改定顺序：先做追加写入，并拿 E3D TTY 用 PML 操作后写出的内容做对比验证。第 2 版据此分成阶段 A 与阶段 B。

---

## 0. 改什么

**阶段 A（先做）：追加写入的 PML 对拍。** 追加写入仓库里已经有。缺的是成体系的对比：同一个操作，一边由 e3d-io 写，一边在 E3D TTY 里用 PML 做完再 `SAVEWORK`，比较两边这一个会话写出的全部内容。现在这样的对拍只有一个场景，只比会话页和页 0。阶段 A 把它扩成一张矩阵，并把查出的差异逐条修掉或定论。

**阶段 B（后做）：从零建库与整库写出。** 从零建一个空库，把一批元素按流灌进去，用「读出再重写」证明整库写出是对的。

**阶段 A 的完成判据（可证伪）**。对拍矩阵里每个场景要么 PASS，即两边写出的内容除豁免表里的字以外没有不同；要么在状态矩阵里有一行结论：已修、豁免并附证据、或拒写。没有「不同但没人管」的格子。

**阶段 B 的完成判据（可证伪）**。对固定样本里的每本 DESI 库做「读出最新会话、从零建库、灌入、比对」：读侧逻辑比对 0 处不同；真 E3D 3.1 打开重写出的库，抽样元素的 `Q ATT` 输出与原库逐行相同；`spamap-check --rules confirmed` 的各项计数与原库相同。

---

## 1. 现状

### 1.1 现有对拍覆盖到哪

| 门禁 | 做什么 | 是不是「同一操作两边写」 |
|---|---|---|
| `tools/e3d/parity_gate.ps1` | E3D TTY 在副本上 `NEW EQUI /E3DIO-PARITY` 并 `SAVEWORK`，`e3d-write` 在逐字节相同的另一份副本上提交同一个插入，`e3d-descriptor session-diff` 逐字比较两个会话页和页 0 | 是。只有这 1 个场景。记录、各张表、页 1 不比 |
| `tools/e3d/write_gate.ps1`（45 问） | e3d-io 写，真 E3D 读回 | 否，单向读回 |
| `tools/e3d/alternate_write_gate.ps1` | 两个写者轮流在同一文件上写 | 否，验的是互相能接着写 |
| `tools/e3d/spamap_probe.ps1` | E3D 改一处再 `SAVEWORK`，看它重算了哪些 `SPAMAP` 条目。探针 43 个：`branch` 6、`d2` 35、`d3` 2 | 一半。只看 E3D 一边，只看 `SPAMAP` |
| `tools/e3d/format0_gate.ps1` | e3d-io 在 `FORMAT` 0 的库里写中文，真 E3D 读回 | 否 |

豁免表 `tools/e3d/parity_exempt.tsv` 现有 17 个字：会话页 13 个（时间戳 8、引擎标记 2、`RUNUM`、`LASTSP`、`CLAIM` 根页号），页 0 4 个（`LSPGNO`、`CLCCNT`、`EXPNG`、`HCCNT`，都因为 E3D 退出时多写一个 meta 会话）。表头写明了纪律：只有两边都对、但确实写不出同一个值的字才能豁免。

`e3d-write apply` 能表达的操作：`insert`、`set`、`rename`、`delete`、`move`、`reorder`、`reference`、`unreference`。对拍矩阵的操作维度以这 8 种为准。

### 1.2 写侧有什么，缺什么

| 能力 | 现状 | 依据 |
|---|---|---|
| 往已有库追加会话（增删改、`NAME`、`TYPEX`、反向引用表、`CLAIM`、`SPAMAP`、三方合并） | 有 | `README.md`「Write path」 |
| 同一操作与 E3D 写出内容的成体系对比 | 只有 1 个场景 | §1.1 |
| 从零建库 | 没有 | ADR 0001；`src` 里搜建库函数 0 命中 |
| 整库灌入的入口、读侧整库转储、两本库的逻辑比对 | 没有 | `e3d-write` 与 `e3d-descriptor` 的用法 |
| 门面上按给定 refno 插入 | 没有。原语 `write_element_session_with` 可以，但它不维护页 1 与 `SPAMAP` | `README.md` |
| 多 extent、UDA 三张表、extract 模型、compact 布局 | 拒写或不写 | `README.md`「Not written」 |

装机的 3.1 项目里 `_0002` 及以上的库文件是 0 个（实测）。多 extent 没有样本可以对照。

### 1.3 E3D 新建的空库长什么样（只读探查，阶段 B 用）

标本：`D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams0001_0001`。DESI，dbno 1，20 480 B，即 10 页、每页 2048 B。2026-08-28 由本机的 E3D 建出。

- 两个会话在同一秒写出。会话 1 备注为空。会话 2 备注是 `Create Initial elements`。
- 会话 2 插入两条记录：`8193/0` 是 `WORL`，`NAME` 为 `/*`；`8193/1` 是 `MNUM`，`NAME` 为 `/**`。

| 页 | 内容 | 非零字（共 512） |
|---|---|---|
| 0 | 库头 | 62 |
| 1 | 桶表 `[1][0xFFFFFFFF][2]` | 3 |
| 2 | 会话 1 的树页，表 `0x00CC47DF` | 5 |
| 3 | 会话 1 的树页，表 `0x00743F49` | 5 |
| 4 | 会话页 1 | 26 |
| 5 | 数据页，两条记录 | 40 |
| 6 | 会话 2 的树页，表 `0x00CC47DF` | 12 |
| 7 | 会话 2 的树页，表 `0x0009C18E` | 12 |
| 8 | 会话页 2 | 39 |
| 9 | 会话 2 的树页，表 `0x00743F49` | 7 |

整个文件非零字 211 个。建库是一个可以逐字对账的小目标。树页、会话页、数据页现有写侧都会写。缺的是页 0、页 1，和这两个会话的固定内容。

另有只含会话 1 的库可作第二类标本：`ams251423_0001`（NSEQ，16 384 B）、`amsmis`（MISC，14 336 B）。现有证据文档里没有建库路径的取证。

### 1.4 规模基线（实测）

`b9bdd17`，release，源是固定样本 `D:\e3dio-fixtures\phase3\ams8000_0001` 的临时副本，每档 3 轮取中位数。命令：`cargo run --release --example write_scale_probe -- --source <库> --n 10000,100000 --runs 3 --spatial off|require`。

| `SpatialPolicy` | 1 万元素 stage + commit | 10 万元素 stage + commit | 10 万 / 1 万 |
|---|---|---|---|
| `Off` | 41.3 ms | 249.2 ms | 6.11 |
| `Require` | 280.2 ms | 2 310.8 ms | 8.29 |

进程峰值内存 114 至 118 MB，含夹具。

推断：门面逐个插入已经够快，整库灌入不必另写批量构树器。这只量到 10 万，100 万没有量。限制因素没有做剖析，`Require` 比 `Off` 慢 9.3 倍的那部分按页数看是 `SPAMAP` 树（1 万元素时 250 页、高 3）。

### 1.5 环境问题，会挡住每个 PR 的验收

- 冻结副本 `D:\e3dio-parity\project\ams000` 与 `D:\e3dio-fixtures` 在 12-02 又被整目录删掉。`phase3` 已从 `e3d-io-backup-20261129\fixtures-phase3.zip` 恢复，6 个文件的 SHA-256 与 `sample-freeze.json` 一致。冻结的 `ams000` 没有第二份。注意 `D:\e3dio-parity` 同时是 `parity_gate.ps1` 的默认工作目录，冻结副本放在门禁的工作目录下面本身就不稳。仓内脚本里没有找到删这两个根目录的语句，是谁删的还不知道。
- E3D 2.1 的装机样本 `D:\AVEVA\Projects\E3D2.1\AvevaMarineSample\ams000\ams8000_0001` 在 12-01 00:05 多了会话 20、21（备注 `collab acc lc create` / `delete`）。`tests/header_diagnostics_real.rs` 与 `tests/session_date_real.rs` 各有一条因此失败。离线回归 `20261202-231609-5eed24f6`：1100 过 / 2 败 / 35 忽略。
- `tools/e3d/q16_selfcheck.ps1` 的默认目录库路径指向不存在的冻结副本，真实批次那一段被静默跳过，报 `checks=64`。改指装机目录后是 `checks=96`。

以上三条已由 A0 处理（2026-12-03），结果见 §3 的 A0 一节。第三条里的 96 项当时用的是 11-30 的构建，A0 改成本树构建后重跑仍是 96 项。

---

## 2. PR 列表、顺序与依赖

落地顺序即下表顺序。每个 PR 从 `main` 开分支，除非「依赖」一列写着它要等谁。

### 阶段 A：追加写入的 PML 对拍

| PR | 一句话 | 依赖 | 可碰的文件 | 等用户评审 |
|---|---|---|---|---|
| A0 | 样本与门禁环境修好 | 无 | `tools/golden/`、`tools/mission/`、`tools/e3d/q16_selfcheck.ps1`、`tools/e3d/parity_gate.ps1`（只改默认目录）、`tests/common/`、两条失败的测试 | 否 |
| A1 | 对拍比较器：比较一个会话写出的全部内容 | A0 | `src/session/content_diff.rs`（新）、`src/bin/e3d-descriptor.rs`、`tests/session_content_diff.rs`（新）、`tools/e3d/parity_exempt.tsv` | 是 |
| A2 | 对拍矩阵运行器与 5 个冒烟场景 | A1 | `tools/e3d/parity_matrix.ps1`（新）、`tools/e3d/parity_matrix_selfcheck.ps1`（新）、`tools/e3d/parity_cases/smoke/`（新）、`tools/e3d/regression.ps1` | 是 |
| AM | 写侧实现状态矩阵 | A2 | `docs/write-status-matrix.md`（新）、`tools/mission/status-matrix.ps1`（新）、`README.md` | 否 |
| A3 | 场景族：建元素 | A2 | `tools/e3d/parity_cases/create/` | 否 |
| A4 | 场景族：改属性，每种存储类型一例 | A2 | `tools/e3d/parity_cases/attrs/` | 否 |
| A5 | 场景族：结构操作（删、移、重排、改名） | A2 | `tools/e3d/parity_cases/structure/` | 否 |
| A6 | 场景族：引用表与分组 | A2 | `tools/e3d/parity_cases/references/` | 否 |
| A7 | 场景族：分支树与 `SPAMAP` | A2 | `tools/e3d/parity_cases/branch/` | 否 |
| A8 | 场景族：中文与字符集 | A2 | `tools/e3d/parity_cases/text/` | 否 |
| AF-n | 每条查出的差异一个修复 PR：先落失败的对拍场景，再修 | 对应的场景族 | `src/write/` 里对应的文件 | 改写出字节的都要 |

```
A0 ─> A1 ─> A2 ─┬─> AM
                ├─> A3 ─┐
                ├─> A4 ─┤
                ├─> A5 ─┼─> AF-n（查出差异才有）
                ├─> A6 ─┤
                ├─> A7 ─┤
                └─> A8 ─┘
```

A3 至 A8 各占一个场景目录，没有共同文件，可以并行。修复 PR 改 `src/write/`，改同一个文件的要串行。真 E3D 同一时刻只跑一个门禁，所以 live 那一框排队跑。

### 阶段 B：从零建库与整库写出

| PR | 一句话 | 依赖 | 可碰的文件 | 等用户评审 |
|---|---|---|---|---|
| B1 | 建库取证与 ADMIN 探针 | A0 | `docs/evidence/`、`tools/e3d/create_probe.ps1`、`tools/e3d/create_probes/` | 否 |
| B2 | 页 0、页 1 的构造（解析的逆） | A0，可与 B1 并行 | `src/meta/`、`tests/meta_roundtrip_real.rs` | 否 |
| B3 | `write::create` 与 `e3d-write create` | B1、B2 | `src/write/create.rs`、`src/write/mod.rs`、`src/write/session_page.rs`、`src/bin/e3d-write.rs`、`tests/write_stage12_create.rs`、`tools/e3d/create_gate.ps1` | 是 |
| B4 | 元素流格式、`dump` 与 `load` | B3 | `src/write/load.rs`、`src/write/transaction.rs`、`src/session/dump.rs`、两个 bin、`tests/write_stage12_load.rs`、`docs/dump-format.md` | 是 |
| B5 | 整库重写往返与 `compare-db` | B4、A1 | `src/session/compare.rs`、`src/bin/e3d-descriptor.rs`、`tests/rewrite_roundtrip_real.rs`、`tools/e3d/rewrite_gate.ps1`、`docs/evidence/` | 否 |
| B6 | 整库的 `SPAMAP` | B5 | `src/session/dump.rs`、`src/write/load.rs`、`tests/rewrite_spamap_real.rs`、`tools/e3d/rewrite_gate.ps1` | 否 |
| B7 | e3d-sdk 门面 | B4 | 仓库 `vendor/e3d-sdk`：`src/database/workspace.rs`、`src/database/transaction.rs`、`tests/` | 是 |

```
A0 ─┬─> B1 ─┐
    └─> B2 ─┴─> B3 ─> B4 ─┬─> B5 ─> B6
                          └─> B7
```

阶段 B 在阶段 A 的 A2 过了之后才开工。B5 复用 A1 的比较器。有触发条件才开的三项见 §5。

---

## 3. 阶段 A 各 PR

每个 PR 只有在 unit、live、perf 三个框都勾上时才算验证过。某一框确实不适用时写 `n/a` 和原因，不删。

### A0 样本与门禁环境

- [x] 依赖：无。需要用户先答 QA1。（已答，选 A。）
- [x] 文件：`tools/golden/snapshot.ps1`、`tools/mission/sample-freeze.json`、`tools/mission/check-samples.ps1`、`tools/e3d/q16_selfcheck.ps1`、`tools/e3d/parity_gate.ps1`、`tests/common/sample_roots.rs`、`tests/header_diagnostics_real.rs`、`tests/session_date_real.rs`。
- [x] 改动：样本根搬到不会被清掉的位置并重新记录冻结清单，门禁的工作目录与冻结样本分开。两条读 E3D 2.1 装机样本的测试改读钉住的副本；找不到未被写过的原件时，把断言限定到会话 19 及以前，并在测试里写明原因。自检脚本找不到目录库时报错退出，不再静默跳过。
- [x] 看到的结果：`check-samples.ps1` 退出码 0。
- [x] unit：`cargo test --test sample_roots --test header_diagnostics_real --test session_date_real`，0 失败。
- [x] live：`tools/e3d/regression.ps1 -OfflineOnly` 状态 `offline_passed`；`q16_selfcheck.ps1` 输出 `checks=96`；`parity_gate.ps1` 在真 E3D 上重跑一次仍是 PASS，证明对拍的底座还能用。
- [x] perf：n/a，只动样本与脚本。

A0 的结果（2026-12-03，分支 `wp/a0-sample-env`，提交 `2ea8d23`、`61f81f2`、`88b07bc`、`7ab653f`、`53df9d9`，未推送）：

- 样本根：`D:\work\plant-code\e3d-io-samples\`，下面是 `AvevaMarineSample\ams000`（452 个文件）、`TEST\TES000`（117）、`phase3`（6）。固定样本目录只在 `tests/common/sample_roots.rs` 定义一处（`PINNED_DIR`）。新增的守卫测试做过反向验证：放 3 行写死目录的代码，报出 3 行，注释行不报。
- 冻结清单用新增的 `tools/mission/record-samples.ps1` 重录，`check-samples.ps1` 退出码 0，真机门禁跑完后再查仍是 0。与 11-30 的清单逐文件对比：`ams000` 422 个相同、30 个不同（13 个长度变了，17 个等长但内容不同），`TES000` 与 `phase3` 全部相同。旧的冻结 `ams000` 没有第二份，新的是装机目录在 12-03 00:50 的样子，`ams8000_0001` 由 53,764,096 字节变为 55,764,992 字节。在旧副本上量过的数字，只有按会话号读的还能直接比。
- E3D 2.1 样本没有未被写过的原件。`header_diagnostics_real` 改读会话 19，`session_date_real` 只问引擎标记以 `2_28_` 开头的会话。
- unit：四个目标 15 条全过（`sample_roots` 4、`header_diagnostics_real` 3、`session_date_real` 3、`branch_catalogue` 5），库内相关 28 条全过。`record-samples.selfcheck.ps1` 27 项、`check-samples.selfcheck.ps1` 26 项、`regression_selfcheck.ps1` 57 项全过。
- live，离线回归：`offline_passed`，`D:\e3dio-regression\20261203-015337-8db3f2ae`，`53df9d9`，工作区干净。1103 过 / 0 败 / 35 忽略，跳过提示 9 条，clippy 0 警告，doc 25 警告，三处完整性检查不变。上一次是 1100 / 2 / 35，多出的 3 条是修好的 2 条加新增的守卫 1 条。
- live，Q16 自检：`checks=96`，用的是本树的 debug 构建。缺目录库或缺固定样本目录时退出码 1，`-SkipRealBatches` 时报 `checks=64` 并写明原因。12-02 报的那次 96 项用的是 `D:\Rust\target-phase4\release` 里 11-30 的构建，不是当时的代码。
- live，真机对拍：`parity_gate.ps1` PASS，约 15 秒。E3D 写出会话 1215（`EQUIPMENT /E3DIO-PARITY`），随后是 meta 会话 1216；e3d-io 写出会话 1215。会话页 7 个字不同（5、9、16、29、503、504、505），页 0 4 个字不同（10、94、95、96），都在豁免表里，未豁免 0。日志在 `D:\work\plant-code\e3d-io-backup-20261202\logs\22-a0-parity-gate.log`。`l3_suite.exe` 用的是 `gen-model\target\debug` 那份（12-02 22:50 构建），能驱动门禁。
- 比计划多碰的文件，原因都是旧目录写死在那里：`tests/branch_catalogue.rs`、`tests/sample_roots.rs`、`tests/write_stage11_off_compat.rs`（注释）、`src/spatial/branch/catalogue.rs` 与 `src/write/spamap/end_state.rs`（只动单元测试里的样本路径）、`tools/e3d/regression.ps1`、`tools/e3d/branch_ppoint_probe.ps1`、`tools/e3d/spamap_probe.ps1`（注释）、`CHANGELOG.md`。`parity_gate.ps1` 除默认目录外还多找一处 `l3_suite.exe`，并打印起点库的路径。

A0 没有做的：

- `phase3\spamap-4-20\ams8000_0001` 这份固定样本更早就丢了，没有副本，`tests/spamap_codec_real.rs` 有 1 条因此跳过，是 9 条跳过提示之一。恢复要在真 E3D 上重跑探针并重钉哈希。
- 是什么删了 `D:\e3dio-fixtures` 与 `D:\e3dio-parity\project`，还不知道。
- 其余门禁（`write_gate`、`alternate_write_gate`、`format0_gate`、`spamap_probe` 等）自己的默认项目仍是装机目录，工作目录仍在 D 盘根下。经 `regression.ps1` 全量模式跑时，前三个拿到的是冻结副本。

### A1 对拍比较器

- [x] 依赖：A0。
- [x] 文件：`src/session/content_diff.rs`（新）、`src/bin/e3d-descriptor.rs`、`tests/session_content_diff.rs`（新）、`tools/e3d/parity_exempt.tsv`。
- [x] 改动：`e3d-descriptor session-diff` 加 `--content`。输入是两份起点逐字节相同的库副本，和各自要比的那个会话。比五样：
  1. 这个会话改动的元素集合（插入、删除、重写）及新元素的 refno。
  2. 每条改动记录的字，逐字比：记录头、隐式区、显式项、成员表。
  3. 各张表在这个会话上的内容，按键值集合比，不比页号：`NAME`、`TYPEX`、类型 16 与 17 的反向引用表、`CLAIM`、`SPAMAP`。
  4. 页 1 桶表的计数器。
  5. 会话页与页 0，沿用现有的逐字比较。
  豁免表加三个作用域：`record`、`table`、`page1`。纪律不变，每行要有理由。
- [x] 看到的结果：一份 JSON 报告，按作用域给出不同数与未豁免数。退出码 0 当且仅当未豁免数为 0。
- [x] unit：同一个文件与自己比，0 处不同。种三处差异，各报恰好 1 处：翻转一条记录的一个字；去掉一个 `NAME` 键；改一条 `SPAMAP` 值。
- [x] live：`parity_gate.ps1` 改用 `--content` 在真 E3D 上跑现有的 `NEW EQUI` 场景。结果要么 PASS 且豁免表不增加，要么每条新差异都列成发现（这个场景以前只比过会话页和页 0，记录与表是第一次比）。
- [x] perf：n/a，一次比一个会话。（实测：这个场景比一次 0.14 秒，含起点 27,227 页的逐页比较。）
- 等用户评审：`e3d-descriptor` 的新旗标与报告格式。（还没评审，没有合入。）

A1 的结果（2026-12-03，分支 `wp/a1-content-diff`，等用户评审）：

- 比较器在 `src/session/content_diff.rs`，命令是 `e3d-descriptor session-diff --content [--base N]`。它先检查两份副本的共同起点逐页相同（计划里没有这一项，是加的前提检查），再比改动的元素集合、记录、表、页 1，加上原有的会话页与页 0。报告末尾的 `summary` 按作用域给出不同数与未豁免数。
- 与计划的两处出入，要评审：
  - 记录不是「整条逐字比」。记录头里的两个地址字、块怎么切、记录在页内的先后属于位置，不比。记录头其余的字和隐式区逐字比；成员表按「只有一边有」和「顺序不同」报；显式属性按属性名报，顺序另报一处。这样一个成员从表尾挪到表头是 1 处不同，不是 125 处。
  - 豁免键多了一种写法 `CLAIM:value:0@DBMETA`，把表的豁免限定到某个名词的元素。只有一边改动的元素、只有一边有的表项、起点的页不同，这三样不能豁免。
- unit：库内 18 条，`tests/session_content_diff.rs` 5 条，全过。同一会话写两份副本比出 0 处不同，文件与自己比 0 处不同；翻转记录的一个字、去掉一个 `NAME` 键、改一条 `SPAMAP` 值，各报恰好 1 处。通用的表遍历与三个专用读取器（`NAME`、`CLAIM`、`SPAMAP`）数出的项数相同。命令行的退出码 0、1、2 各有断言。clippy 0 警告。
- 离线回归（计划没有要求，加跑的）：`offline_passed`，`D:\e3dio-regression\20261203-032143-b200b3eb`，提交 `d4f67d6`，工作区干净。1126 过 / 0 败 / 35 忽略，比 A0 的 1103 多 23 条，就是新加的 18 条与 5 条。clippy 0 警告，doc 25 警告，三处完整性检查不变。
- live（03:13，真 E3D，约 12 秒）：FAIL，未豁免 2 处。这个场景以前只比会话页和页 0，一直是 PASS。第一次比到记录和表，共 5 处不同，逐条的依据在 `docs/evidence/2026-12-03-parity-content-first-run.md`：
  1. 新成员的位置。E3D 在属主处 `NEW` 插在最前，场景文件写的是最后。场景文件的错，已把 `parity_ops.json` 改成 `"at": "first"`。
  2. 新 EQUI 的显式属性顺序。E3D 是 `TYPEX`、`NAME`，e3d-io 是 `NAME`、`TYPEX`。真差异，开 AF-1。
  3. `CLAIM` 里属主 ZONE 的会话号。E3D 留在 19，e3d-io 改成 1215。真差异，开 AF-2。
  4. 与 5. `CLAIM` 里 DBMETA、DBMDAT 的认领者。E3D 会话开着时是 4，退出后回到 0。这是 E3D 会话自己的状态，豁免表加了两行，等评审。
- 没有差异的部分：两边改动的元素与新 refno 相同，两条记录的记录头与隐式区逐字相同，`NAME` 1839 项与 `TYPEX` 5945 项相同，页 1 相同，起点 27,227 页相同。§8 里「E3D 建元素时自己填的缺省值」那一条，在 EQUI 上已经有了答案：隐式区 22 个字两边一致。
- 比计划多碰的文件：`src/session/mod.rs`（声明模块）、`tools/e3d/parity_gate.ps1`、`tools/e3d/parity_ops.json`、`tools/e3d/parity_selfcheck.ps1`、`docs/evidence/2026-12-03-parity-content-first-run.md`、`CHANGELOG.md`。
- `parity_gate.ps1` 现在是 FAIL，要等 AF-1 与 AF-2 修好才会回到 PASS。它还不在 `regression.ps1` 里（那是 A2 的事），所以回归不受影响。

### A2 对拍矩阵运行器与冒烟场景

- [x] 依赖：A1。
- [x] 文件：`tools/e3d/parity_matrix.ps1`（新）、`tools/e3d/parity_matrix_selfcheck.ps1`（新）、`tools/e3d/parity_cases/smoke/`（新）、`tools/e3d/regression.ps1`。
- [x] 改动：把 `parity_gate.ps1` 的一个场景推广成按目录跑。一个场景一个目录，里面三个文件：
  - `e3d.pml`：E3D 在 `SAVEWORK` 之前执行的 PML，指令行写法沿用 `spamap_probe.ps1` 的 `-- setup:`、`{{SETUP0}}`。
  - `ops.json`：同一个操作写给 `e3d-write apply` 的指令。
  - `setup.json`（可选）：两份副本都先由 e3d-io 写入的前置状态。
  运行器对每个场景：从钉住的样本重置两份副本，写前置状态，E3D 一边经 `l3_suite --check-driver` 执行，e3d-io 一边 `apply`，然后 `session-diff --content`。输出每个场景的 PASS 或 FAIL 与一份 `results.json`。`regression.ps1` 的全量模式加一段 `parity`。
  冒烟场景 5 个：`NEW EQUI`（现有）；`NEW BOX` 并设 `POS` 与 `XLEN`；改一个已有元素的 `DESC`；删一个叶子元素；改名。
- [x] 看到的结果：一条命令跑完一个目录下的全部场景，打印一张「场景、结果、各作用域的不同数」的表。
- [x] unit：`parity_matrix_selfcheck.ps1` 用存好的日志验证判定逻辑；种一个必败的场景，运行器退出码为 1；每个场景的 `ops.json` 在钉住的样本上 `e3d-write apply --dry-run` 通过。
- [x] live：5 个冒烟场景在真 E3D 上跑完。每个要么 PASS，要么差异列入发现清单并开出 AF 修复项。
- [x] perf：指标是每个场景的墙钟时间。参照是 11-30 分支探针的实测，6 个探针约 80 秒。失败线：单个场景超过 120 秒，或 40 个场景的矩阵超过 30 分钟。
- 等用户评审：场景目录的格式定下来以后，后面六个场景族都按它写。

### AM 写侧实现状态矩阵

- [x] 依赖：A2。
- [x] 文件：`docs/write-status-matrix.md`（新）、`tools/mission/status-matrix.ps1`（新）、`README.md`。
- [x] 改动：一张表。行是操作、存储类型 1 至 23、派生表、文件布局、建库。列是读、写、E3D 读回、E3D 对拍、证据。格子只有五种值：支持、有差异、拒写、不写、无样本。「E3D 对拍」一列由 `parity_matrix.ps1` 的 `results.json` 生成。
- [x] 看到的结果：`README.md` 的 Not yet 与 Not written 两段改为指向这张表。「完整」变成可以数的格子。
- [x] unit：`status-matrix.ps1` 校验每个格子引用的测试名、场景目录与文档路径都存在，退出码 0。
- [x] live：n/a，文档。它引用的 live 结果来自各场景族。
- [x] perf：n/a。

AM（2026-12-06，`wp/stage-a-integration`）：68 行。「写」一列 支持 49、有差异 0、拒写 8、不写 8、无样本 3（`reverse::set_reference_array` 改为整宽后 TB-09 由有差异转为支持）；「E3D 对拍」一列 支持 42、拒写 8、不写 8、无样本 10，来自阶段 A 集成运行（五个分支合在一起，八族 91 个场景真机 PASS 88、REFUSED 3，没有差异，AF-50 到 AF-59 未用；`docs/evidence/2026-12-06-stage-a-integration.md`）。`status-matrix.ps1` 还要求 `parity_cases/` 下每个场景都有结果、都被某一行引用；植入一个不存在的测试名、文档路径或第六种格值，各报一条、退出码 1。
### A3 至 A8 场景族

六个 PR 形状相同，各加一个目录的场景。每个场景是一个操作，只改一件事。

| PR | 目录 | 场景（初版清单，按 QA2 调整） |
|---|---|---|
| A3 建元素 | `create/` | 层级：`SITE`、`ZONE`、`EQUI`、`SUBE`。基本体：`BOX`、`CYLI`、`CONE`、`DISH`、`SNOU`、`PYRA`、`CTOR`、`RTOR`、`NOZZ`。结构：`STRU`、`FRMW`、`SCTN`、`PANE`。管道：`PIPE`、`BRAN`。每个场景建一个元素，只设名字，用来比 E3D 建元素时自己填的缺省值 |
| A4 改属性 | `attrs/` | 每种存储类型一例：实数、整数、word、引用、引用数组、逻辑、文本、位置与方向数组、串列表、超长数组（hunk）。另加「设回缺省」一例 |
| A5 结构操作 | `structure/` | 删叶子；删带成员的元素；移到另一个属主；同属主内重排；改名；去掉名字 |
| A6 引用表与分组 | `references/` | 改一个类型 16 的引用并删去被引用的元素；类型 17 的引用数组增减一槽；`GROU` 加成员与去成员；`GPWL` / `GPSET` / `GPITEM`，含 `GPRFTY` |
| A7 分支树与 `SPAMAP` | `branch/` | 分支中间插一个成员、删一个、移一个、改 `POS`，挂目录库；无 `GMRE` 的光滑 `BEND`；目录件带 `SSLC` 原语的成员 |
| A8 中文与字符集 | `text/` | `FORMAT` 1 的库里写中文 `NAME` 与 `DESC`；`FORMAT` 0 的 `TES023` 里写同样的内容；超长 `DESC` |

每个场景族 PR 的复选框：

- [ ] 依赖：A2。
- [ ] 文件：只有自己的场景目录。不改 `src/`。
- [ ] 改动：加场景。查出差异时不在这个 PR 里修，开 AF 修复项。
- [ ] 看到的结果：状态矩阵里这一族的格子有了值。
- [ ] unit：每个场景的 `ops.json` 在钉住的样本上 `--dry-run` 通过；每个 `e3d.pml` 能被运行器渲染。
- [ ] live：这一族在真 E3D 上跑完，每个场景有 PASS 或 FAIL 的结果和报告文件。E3D 拒绝的操作记为「E3D 拒绝」，这时要求 e3d-io 也拒写。
- [ ] perf：用 A2 的失败线。

A7 里的两个场景同时是 11-30 混合版两项增量的预言机：无 `GMRE` 弯管的自算框，和 `SSLC` 原语。这两个场景过了，那两项才有资格进主干。

A5 的「删带成员的元素」直接回答台账里挂着的一项：`Transaction::delete` 要不要删整棵子树。看 E3D 写出了什么就知道。

### AF-n 修复项

- [ ] 依赖：查出差异的那个场景族。
- [ ] 文件：`src/write/` 里与该差异对应的文件，和一条离线测试。
- [ ] 改动：一条差异一个 PR。第一个提交是失败的对拍场景和复现它的离线测试，第二个提交是修复。修不了、或两边都对但确实写不出同一个值的，改为在豁免表加一行并附证据文档。
- [ ] unit：离线测试由红变绿；`tests/write_stage11_off_compat` 的 116 条金样不变，变了就逐条列出并等用户确认后再重录。
- [ ] live：该场景在真 E3D 上由 FAIL 变 PASS；`write_gate.ps1` 的 45 问不回退。
- [ ] perf：`write_scale_probe` 的 10 万档不超过 §1.4 基线的 1.2 倍。
- 等用户评审：改变写出字节的修复都要。

已开出的修复项：

| 项 | 差异 | 查出它的场景 | 状态与取证摘要 |
|---|---|---|---|
| AF-1 | 新建并命名的元素，显式属性流里 `TYPEX` 与 `NAME` 的先后与 E3D 相反 | `NEW EQUI` | 已合入 `wp/af3-cachid-bump` |
| AF-2 | 属主只多了一个成员时，e3d-io 把属主的 `CLAIM` 会话号提到当前会话，E3D 不动 | `NEW EQUI` | 已合入 `wp/af3-cachid-bump` |
| AF-3 / AF-4 | `CACHID` 抬高与显式字段增删重写顺序 | `smoke` 与 `attrs` | 已合入 `wp/af3-cachid-bump`（9/9 PASS） |
| AF-5 | `4SCEA` 显式零值省略/删除（`4RCEDA`，受描述子字 6 bit 1 约束）与类型 19 / hunk 改写后移 | `attrs/desc-empty-zero`、`attrs/text-list-rokeys`、`attrs/hunk-desc-rewrite` | 已在本轮修复并转绿（15/16 PASS） |
| AF-6 | 写 `EQUI.DESP` 时，E3D 同步写入 `explicit:UNIPAR`（长度匹配的 `640481` 字数组） | `attrs/desp-real-array` | 已修（2026-12-06）：`Transaction` 写 n 个值的 `DESP` 前先写 `UNIPAR [NONE×n]`；语料里 `DESP` 与 `UNIPAR` 同在时项数一律相等（`examples/unipar_census.rs`）；带单位的输入拒写；真机 PASS |
| AF-7 | 修改既有载体 `EQUI.NUMB` 时 E3D 将自身 `CACHID` 加 1，而 `PURP` / `BUIL` 不动（仅 `NUMB` 的字典 `DCHC=4`，`PURP`/`BUIL` 为 `0`） | `D:\e3dio-af3\a4-live-red` `int-numb` on `24384/24776` | 已修（2026-12-06）：载体自身属性改动按字典 `DCHC`=4 触发（`NUMB`、`DESP`、`CREF` 实测触发，`NAME`、`DESC`、`PURP`、`BUIL` 为 0 实测不触发；`POS`/`ORI` 为 3，未触发是推断）；新场景 `attrs/int-numb-carrier` 真机 PASS；smoke + attrs 22/22 PASS |
| AF-8 | `DELETE` 删除整棵子树，e3d-io 只删顶层元素 | `structure/delete-with-members` | 已修（2026-12-06）：`Transaction::delete` 删整棵子树（不进入 `GROU` 等引用型成员表）；真机 PASS（`docs/evidence/2026-12-06-a5-structure.md`） |
| AF-9 | 载体被移动或重排时，E3D 给它自己的 `CACHID` 加 1 | `structure/move-primary`、`structure/reorder` | 已修（2026-12-06）：`cachid` 对移动或重排的载体自身加 1；真机 PASS |
| AF-10 | WORL 下新建的元素，E3D 放进页 1 的第一个会增长的 extent，e3d-io 原来放在主 extent | `create/site` | 已修（2026-12-06）：`Transaction::allocate` 把主 extent 改成页 1 的第一个 extent；推翻 phase-3 Property 27 里"主 extent 插入不提高计数器"的说法（`docs/evidence/2026-12-06-a3-create.md`）。**已被 AF-61 取代（2026-12-07）**：E3D 不看属主的 extent，取号看会话领到的桶；`create/site` 的 24384 恰好是页 1 第一个空闲条目 |
| AF-11 | 新建的 SCTN，E3D 写 `CACHID` 1，e3d-io 不写 | `create/sctn` | 已修（2026-12-06）：`cachid::BORN_RAISED`；新 EQUI、SUBE 不带（`docs/evidence/2026-12-06-a7-structure-create.md`） |
| AF-12 | 移动或重排 STRU 时，E3D 给 STRU 自身和子树里每个载体（SCTN、PNOD）`CACHID` 加 1，子树载体的 `CLAIM` 不动 | `structure/move-stru`、`structure/reorder-stru` | 已修（2026-12-06）：`cachid::relocated_subtree_carriers`；`CLAIM` 保持原由 B4 `own_claim_content_eq` 与联合集成的 `TouchKind::CachidOnly` 保障；真机 PASS |
| AF-13 | 块跨页、续块只剩 1 个数据字时，E3D 补一个 0 字（块不短于 7 字），e3d-io 不补 | `structure/reorder-stru` | 已修（2026-12-06）：`BlockCursor::place_block`；Corpus 1 285 050 个尾块最短 7 字 |
| AF-14 | 重排的成员不是载体时，E3D 给它所在的最近载体 `CACHID` 加 1（FTUB 之于 BRAN、BOX 之于 EQUI），e3d-io 原来不加 | `branch/mid-reorder`、`structure/reorder-box` | 已修（2026-12-06）：`cachid::carriers_to_raise` 对重排的非载体从属主起找最近载体（`docs/evidence/2026-12-06-a7-branch.md`） |
| AF-20 | E3D 接受 `GPITEM` 的 `GPREF =<ref>` 与 `SITEM`（含 `ILEA TUBE OF`，写 `GPRFTY` 710633），e3d-io 因字典导出没有 `GPREF` 而拒写、也没有 `SITEM` | `references/gpitem-*`、`gpref-*`、`gprfty-*`、`ref16-change-delete` | 已修（2026-12-06）：`dictionary::UNLISTED_WRITABLE`；`SITEM` 按 `putAtt` 写 `GPREF` 与 `GPRFTY`；隐含管身以起点 `SPAMAP` 的 `k` 1 条目为证（6/6 与 E3D 一致），否则拒写；真机 PASS（`docs/evidence/2026-12-06-a6-references.md`） |
| AF-21 | `DELETE` 一个元素时，E3D 连带删去本库 `GPREF` 指向它的 `GPITEM` | `references/gpref-delete-target` | 已修（2026-12-06）：`Transaction::delete` 按起点 `GPREF` 表与本事务的 `GPITEM` 找持有者，按当前 `GPREF` 判断；真机 PASS |
| AF-22 | `DELETE` 一个元素时，E3D 把它从本库每个 `GROU` 的引用成员表里去掉 | `references/grou-delete-member` | 已修（2026-12-06）：`Transaction::delete` 扫一次本库引用型成员表名词（`GROU`）；真机 PASS |
| AF-23 | E3D 3.1 写显式类型 17 引用数组（`MDSYSF`）按描述子整宽（21 字，未用的对为 0），e3d-io 只写有的几对 | `references/ref17-*` | 已修（2026-12-06）：`attr::set_attribute` 把作为值给出的数组补齐到 `wide.storage_words`，读回的原字原样写回；`reverse::set_reference_array` 经用户评审也改为整宽（重录 `off_compat_phase4` 一条，`E4B44469…` → `A4B05E07…`，长度不变）；语料 2,822 个紧凑字段不是 PML 赋值写出的（`examples/ref_array_census.rs`）；真机 PASS |
| AF-24 | 给元素改字典 `DCHC` 4 的自身属性时，E3D 给它子树里每个载体 `CACHID` 加 1，载体的 `CLAIM` 不动（ZONE 设 `ISPE`：500 SCTN、248 PNOD） | `references/ispe-populated-zone` | 已修（2026-12-06）：`cachid::relocated_subtree_carriers` 对设计改动也遍历子树，子树载体由 `own_claim_content_eq` / `TouchKind::CachidOnly` 保持 `CLAIM`；载体自身改动连带子树是推断；真机 PASS |
| AF-60 | 页 1 没有可领的桶时，E3D 开新桶（桶号取页 0 字 12 `NXTBKT`，页 1 追加条目，`NXTBKT` 加一）；e3d-io 原来在空库上沿用主 extent | `tests/write_stage12_new_extent.rs`（离线，按真机 V1/V2 的号） | 已修（2026-12-07，B4）：`Allocator::session_bucket`、`bucket::raised_page1` 追加条目、提交时写 `NXTBKT`（`docs/evidence/2026-12-07-b3-new-extent.md`） |
| AF-61 | E3D 取号看会话领到的桶（页 1 按页内顺序第一个未被占用的条目），不看属主的 extent；e3d-io 原来按属主 extent 取号 | `create/atta-under-bran-other-extent` | 已修（2026-12-07，B4）：Multiwrite 库的 `Transaction::allocate` 一律用会话桶；取代 AF-10 |
| AF-62 | E3D 的 SAVEWORK 给 MNUM 写 `MAPEXS` / `MAPCSV` | B3 门禁、TASK-11 探针 | 豁免（`tools/e3d/parity_exempt.tsv`），不写 |
| AF-63 | E3D 的退出会话建 / 改 `DBMETA` / `DBMDAT` | 同上 | 豁免：门禁只比 SAVEWORK 会话 |
| AF-66 | BRAN 下新建或删除主元素（`ATTA`）时，E3D 保持属主 BRAN 的 `CLAIM` 会话不变，e3d-io 因属主 `CACHID` 抬升把属主刷新为本会话 | `create/atta-under-bran-other-extent`、`create/atta-under-bran-same-extent` | 已修（2026-12-07，B4）：与 extent 无关。`RecordDraft::own_claim_content_eq` 忽略 `CACHID`（联合分支补 `TouchKind::CachidOnly` 区分非主载体纯 `CACHID` 抬升），`StageContext::reordered` 显式刷新被重排元素最近主元素的 `CLAIM`（取代 `claim_kept`）；`docs/evidence/2026-12-07-b4-af66-claim.md` |

A5（`structure/`，8 个场景）真机 8/8 PASS：A7 补上无目录 SCTN、PNOD、SNOD 的包围盒后新增 `move-stru`、`reorder-stru`、`reorder-box`，修 AF-12、AF-13 后转绿。
A6（`references/`，19 个场景）真机 19/19 PASS（修 AF-20 至 AF-24 后）；`ISPE` 设在有子孙的 ZONE 上的场景先因子树 `SPAMAP` 算不出被拒写，合并 A7 的包围盒后移回，查出并修了 AF-24。冻结样本里没有 `GROU`、没有非零 `GPRFTY`，这两样以 E3D 在场景里写出的为准（`docs/evidence/2026-12-06-a6-references.md`）。
A7（`branch/`，6 个场景）真机 6/6 PASS：分支中间删、改 `POS`、重排、插入成员，成员在两根 BRAN 间移动，以及由 SSLC 原语组成的斜接 BEND（补上 `MBXCPR` 的 SSLC / NSSL）；修 AF-14。无 `GMRE` 的光滑 BEND 需要 `MBXGML`，e3d-io 尚未实现，按 D7 拒写，场景在 `tools/e3d/parity_cases_blocked/branch/gmre-less-bend/`（`docs/evidence/2026-12-06-a7-branch.md`）。
带目录的 NOZZ（`create/nozz-catalogued`）由 `MBXCAT` 求框，Corpus 可达的 11 个逐字相符，真机 PASS（`docs/evidence/2026-12-06-a7-catalogued-nozzle.md`）。带 SPRE 的 SCTN 由 `MBXSTL` 沿 SCTN 扫掠目录型材求框，Corpus 可达的 1 985 个逐字相符，`create/sctn-catalogued`、`create/sctn-catalogued-tos`、`structure/move-sctn-catalogued` 真机 PASS（`docs/evidence/2026-12-06-a7-sctn-profile.md`）；SREC、SANN 原语与 PLAX 为 p-line 引用或表达式的 SPRO 仍拒写。无 `GMRE` 的光滑 BEND 仍拒写。
A8（`text/`）：`FORMAT 1`（`ams8000_0001`）8 个场景真机 6 PASS、2 REFUSED（121 个字符的 `DESC`，E3D 报 `(2,9)`，e3d-io 同样拒写）；`FORMAT 0`（`text/format0/`，`TES023`）5 个场景 4 PASS、1 REFUSED（无转义形式的 U+2013，E3D 报 `(2,89)`）。没有查出写入差异，AF-30 到 AF-39 未用。中文经宏送进 E3D 要求宏带 UTF-8 BOM，运行器为此加了 `-MacroEncoding`；`TES000` 不是 AMS 结构，运行器加了 `family.json` 与 launcher 路径；E3D 拒绝的操作用 `expect.json` 标记（`docs/evidence/2026-12-06-a8-text.md`）。
A3（`create/`）：19 个场景真机 19/19 PASS（后于 B4 增补 `atta-under-bran-{same,other}-extent` 为 24/24 PASS）。原先因 `SPAMAP` 包围盒算不出而被拒写的 10 个名词全部解开：CONE、DISH、SNOU、PYRA、CTOR、RTOR、NOZZ 首次即 PASS；SCTN 修 AF-11 后 PASS；PANE（无成员不写条目）与 BRAN（挂目录库）PASS（`docs/evidence/2026-12-06-a7-primitive-aabb.md`、`docs/evidence/2026-12-06-a7-primitive-create.md`、`docs/evidence/2026-12-06-a7-section-aabb.md`、`docs/evidence/2026-12-06-a7-structure-create.md`）。`tools/e3d/parity_cases_blocked/create/` 已空（仅 `branch/gmre-less-bend` 留待 `MBXGML`）。

---

## 4. 阶段 B 各 PR

### B1 建库取证与 ADMIN 探针

- [x] 依赖：A0。
- [x] 文件：`docs/evidence/2026-12-06-core-dll-db-create.md`（新）、`tools/e3d/create_probe.ps1`（新）、`tools/e3d/create_probes/*.mac`（新）。
- [x] 改动：坐实 E3D 建库写出的每一个字。ADMIN 探针按计划实施，因本机 ADMIN 对 `CREATE`/`ADD`/`REVERT` 一律报 `(47,15) CP: Syntax error`，触发退路并用 `core.dll` IDA 与两本 ADMIN 样本（`ams0001_0001`、`aps0101_0001`）逐字坐实 `ams0001_0001` 全部 211 个非零字。
- [x] 看到的结果：`docs/evidence/2026-12-06-core-dll-db-create.md`（211 个非零字全部归属：155 常量、16 参数、28 时钟、11 环境、1 `RUNUM`）。
- [x] unit：n/a，文档与探针脚本。
- [x] live：`tools/e3d/create_probe.ps1` 已运行并记录 ADMIN `(47,15)`，触发计划退路。
- [x] perf：n/a。
- 结果（2026-12-06，PR #16）：ADMIN 在本机对 `CREATE DB`、`ADD`、`REVERT` 等修改命令一律报 `(47,15)`，走了退路。`ams0001_0001` 的 211 个字全部有含义、来源与地址，第二份标本是 `aps0101_0001`（DBNO 101）；四个变体没有跑成。用户定：不再追 ADMIN，依赖 ADMIN 的变体记为永久未坐实；QB3 改为顶替现成库（见 §6 QB3）。`docs/evidence/2026-12-06-core-dll-db-create.md`。

### B2 页 0 与页 1 的构造

- [x] 依赖：A0。
- [x] 文件：`src/meta/mod.rs`、`src/meta/descriptor.rs`、`src/meta/bucket.rs`、`tests/meta_roundtrip_real.rs`（新）。
- [x] 改动：`DbDescriptor::to_page` 与 `BucketTable::to_page` 写成页函数，未命名保留字原样带过。
- [x] 看到的结果：全样本页 0 与页 1 解析后写回逐字节一致。
- [x] unit：`tests/meta_roundtrip_real.rs` 通过（含随机合法描述子 256 例往返与全固定样本 0 例外）。
- [x] live：n/a。
- [x] perf：n/a。

### B3 `write::create`：从零建空库

- [x] 依赖：B1、B2。
- [x] 文件：`src/write/create.rs`（新）、`src/write/mod.rs`、`src/write/session_page.rs`、`src/bin/e3d-write.rs`、`tests/write_stage12_create.rs`（新）、`tools/e3d/create_gate.ps1`（新）、`README.md`、`CHANGELOG.md`。
- [x] 改动：`create_database(path, &CreateRequest)`、`database_image(&CreateRequest)` 与 `e3d-write create`。
- [x] 看到的结果：20 480 B DESI 库，`e3d-descriptor sessions` 报 2 个会话，`Transaction::open` 可在其上开事务并提交。
- [x] unit：`tests/write_stage12_create.rs` 通过，除 `DBVRSN` 与会话 2 `RUNUM` 外逐字匹配 `ams0001_0001` 与 `aps0101_0001`。
- [x] live：`create_gate.ps1`。~~ADMIN 在项目副本建一个同号空库~~（QB3 改法，用户 2026-12-06：本机 ADMIN 的修改命令报 `(47,15)`，改为顶替副本里一本已在 MDB 里的 DESI 库，不经 ADMIN），换成我们建的文件，真 E3D Design 进 MDB。三步都要过：`Q MEM` 看到 WORLD；E3D 在其下 `NEW SITE` 并 `SAVEWORK` 成功；e3d-io 读回 E3D 追加的会话。E3D 日志里没有 error。
  - 结果（2026-12-06）：PASS。顶替 `/ALL` 的 `*ACCOM/DESI`（DBNO 1112），Design 看到 WORLD `9304/0`，建 SITE `17496/1` 并存为会话 3，E3D 自己退出并写了 reason 15 的会话 4，e3d-io 读回 3 处改动，E3D 错误码 0 行，冻结样本不变。E3D 把这个 SITE 放进了新开的 extent 2（页 1 多一条桶条目，MNUM 写 `MAPEXS`/`MAPCSV`），e3d-io 的事务对页 1 为空的库沿用主 extent，B4 已按 AF-60 至 AF-66 统一。`docs/evidence/2026-12-06-b3-create-gate.md`。
- [x] perf：n/a，10 页。
- 等用户评审：PR #17（已提交未合入）。

### B4 元素流格式、`dump` 与 `load`

- [x] 依赖：B3。
- [x] 文件：`src/write/load.rs`（新）、`src/write/transaction.rs`、`src/session/dump.rs`（新）、`src/bin/e3d-write.rs`、`src/bin/e3d-descriptor.rs`、`tests/write_stage12_load.rs`（新）、`docs/dump-format.md`（新）。
- [x] 改动：元素流 `JSON Lines`、`e3d-descriptor dump`、`e3d-write load`、`Transaction::insert_with_refno`、`reserve_refno`，以及 AF-60、AF-61、AF-66（会话领桶取号与属主 `CLAIM` 一致）。
- [x] 看到的结果：`dump`、`create`、`load` 闭环及真机 `load_gate.ps1` / `atta-under-bran-*` 全通。
- [x] unit：`tests/write_stage12_load.rs`（含 256 例随机树与 10 类坏流拒写、`TES023` 往返）与 `tests/write_stage12_new_extent.rs` 全部通过。
- [x] live：`tools/e3d/load_gate.ps1`（8 200 BOXes 在新库站位 `*ACCOM/DESI`，Design 列出全部 8 200 并读取 20 个零错误）与 `atta-under-bran-{same,other}-extent` 真机通过。
- [x] perf：`write_scale_probe --mode load`（10 万 `Off` 188 ms / `Require` 1 376 ms；100 万 2.3 s / 16.5 s，峰值 1.36 / 1.85 GiB）。
- 等用户评审：PR #19（已提交未合入）。

### B5 整库重写往返（阶段 B 的完成判据在这里兑现）

- [x] 依赖：B4，和 A1 的比较器。
- [x] 文件：`src/session/compare.rs`（新）、`src/bin/e3d-descriptor.rs`、`tests/rewrite_roundtrip_real.rs`（新）、`tools/e3d/rewrite_gate.ps1`（新）、`docs/evidence/2026-12-07-rewrite-roundtrip.md`（新）。
- [x] 改动：`e3d-descriptor compare-db A B`，比较两本库各自最新会话上的元素集合、属主、成员序、名字、每个描述子行的值、内联显式 UDA、反向引用表的边。再加一条测试，对固定样本逐本做 `dump`、`create`、`load`（照用 refno）、`compare-db`。
- [x] 看到的结果：见 `docs/evidence/2026-12-07-rewrite-roundtrip.md`。四本固定样本与 `AvevaMarineSample/ams8000_0001` 暴露的 5 类问题（`DBNO > 7000`、类型 17 引用数组 `RawWords`、非 `NONE` 的 `UNIPAR`、源记录省略的 chunk-2 显式缺省字段、内联显式 UDA）已全部修复并转绿；未见无法写出的公式或 hunk UDA。
- [x] unit：`compare-db` 对同一本库报 0 处不同。种一处差异（一个属性值、一个成员序、一条名字、缺省显式字段、内联 UDA）各报 1 处。四本固定样本（`ams8000_0001`、`ams7999_0001`、`ams251142_0001`、`TES023`）重写后 0 处不同（`tests/rewrite_roundtrip_real.rs` 11/11 通过）。
- [x] live：`rewrite_gate.ps1`。项目副本里用重写出的 `ams8000_0001` 顶替原库，真 E3D 进 MDB（`/ALL`）。按 noun 分层抽 200 个元素（覆盖 35 个 noun）取 `Q ATT`，与原库同一批的 8 103 行输出逐行比较，0 行不同。E3D 日志里 0 行错误，冻结样本 575/575 不变。
- [x] perf：指标是重写 `ams7999_0001`（61.27 MB）的总耗时与峰值内存（`--release` 五轮交替）。`dump` 中位 1 129.8 ms，整库重写中位 2 810.0 ms（2.49× `dump` ≤ 10× 线），峰值内存 195.85 MB（≤ 2 GB 线）。

### B6 整库的 `SPAMAP`

- [x] 依赖：B5。
- [x] 文件：`src/session/dump.rs`、`src/write/load.rs`、`src/write/transaction.rs`、`src/write/spamap/{mod.rs,plan.rs}`、`src/spatial/branch/codec.rs`、`src/spatial/check.rs`、`src/session/compare.rs`、`src/bin/{e3d-write.rs,e3d-descriptor.rs}`、`tests/rewrite_spamap_real.rs`（新）、`tests/write_stage12_load.rs`、`tools/e3d/rewrite_gate.ps1`、`docs/dump-format.md`、`docs/evidence/2026-12-07-rewrite-spamap.md`（新）。
- [x] 改动：转储带上源库每个元素的 `SPAMAP` 条目（含空标记 `[]`）。灌入时优先用已坐实的规则（含挂载目录库）自算；仅 `flags` 待定且内置 `Aabb` 已算得单条 `k=0` 时沿用自算框、其余未覆盖或待定条目用流里的兜底框按已坐实 `MAPKEY` 编码，两者都没有时按 `SpatialPolicy` 处理；`e3d-write load` 支持 `--catalogue`，`compare-db --include-spatial` 同时核对 `SPAMAP` B+ 树。
- [x] 看到的结果：见 `docs/evidence/2026-12-07-rewrite-spamap.md`。四本固定样本重写前后跑 `spamap-check --rules confirmed --all-authors` 各项一致数与总数相同、反例 0，`compare-db --include-spatial` 全量 0 差异。
- [x] unit：`tests/rewrite_spamap_real.rs`（10/10 通过）验证四本样本（含挂目录与无目录模式）、自算优先于流兜底、双缺按 `Require/Skip` 拒写或跳过、`compare-db --include-spatial` 单盒差异检出、越界 `spamap[].k` 拒写及并发合并祖先位姿使兜底失效；全量离线套件 174 套件 / 1 281 过 / 0 败 / 35 忽略。
- [x] live：`tools/e3d/rewrite_gate.ps1`（`--spatial require` 挂 6 本目录库），原库与重写后 `ams8000_0001` 在真机 E3D 3.1 下除 200 元素 / 8 103 行 `Q ATT` 0 差异外，8 组 Q13（`BOX` 11、`CYLI` 96、`SCTN` 126）与 Q16（`BRAN` 24 / `FTUB` 34 / `ELBO` 6 / `FTUB` 22 / `VALV->FTUB` 7）`WITHIN VOLUME` 查询结果 0 差异、0 错误，冻结样本 575/575 不变。
- [x] perf：`ams7999_0001`（61.54 MB，`--release` 五轮交替）：`Off` 中位 `3 095.61 ms`、`Require` 无目录中位 `3 628.06 ms`（**1.172×**）、`Require` 挂 6 本目录中位 `5 101.79 ms`（**1.648×** ≤ 12× 线），`load` 峰值内存 `198.31 MB`。

### B7 e3d-sdk 门面

- [x] 依赖：B4。在 `happyrust/e3d-model`、`happyrust/e3d-sdk`、`happyrust/e3d-sdk-ffi` 与 `happyrust/e3d-sdk-bindings`（`D:\work\plant-code\b7-stage\`）。
- [x] 文件：`e3d-sdk`（`src/database/workspace.rs`、`src/database/transaction.rs`、`tests/write_transaction_real.rs`、`tests/conformance.rs`）；`e3d-sdk-ffi`（保持 `ABI_VERSION = 2` 新增 `e3d_workspace_create_database` / `e3d_workspace_load_stream` / `e3d_transaction_load_stream` 及 `include/e3d_sdk.h`、`tests/abi_real.rs`）；`e3d-sdk-bindings`（C# P/Invoke / XML Doc / S12 驱动与 Python `PyO3` / `.pyi` / S12）；`e3d-model`（`S12-create-and-load-stream` 与 `S12-{initial,append,bad}.jsonl`）。
- [x] 改动：`Workspace::create_database`、`Workspace::load_stream` 与 `Transaction::load_stream`（中途失败即作废事务防止局部提交）。
- [x] 看到的结果：二次开发调用方跨 Rust / C / C# / Python 无需直接依赖 `e3d-io` 即可建库、按流灌入与读回。
- [x] unit：`e3d-sdk` `write_transaction_real` 3/3（1 000 元素往返、重编号、部分失败拒写）、`e3d-sdk-ffi` `abi_real` 8/8、全量 clippy 与 `doc -D warnings` 0 警告。
- [x] live / conformance：`S12-create-and-load-stream` 在 Rust、C#、Python 全部得到一致结果（`S03`/`S04` 为既有的外置样本会话数 1214 vs 1198 漂移）。
- [x] perf：`100 000` 元素五轮 `--release` 交替实测：`e3d-io` 直接 B4 中位 `28 928.37 ms`，经 `e3d-sdk` B7 中位 `29 708.16 ms`（**1.0270×**，远低于 1.5× 上限）。
- 等用户评审：PR `e3d-model#192`、`e3d-sdk#1`、`e3d-sdk-ffi#1`、`e3d-sdk-bindings#1`（已提交未合入）。

---

## 5. 有触发条件才开的项

| 项 | 内容 | 触发条件 | 为什么现在不做 |
|---|---|---|---|
| 离线登记 | e3d-io 用 `sysvir` 模板改系统库，在 `amssys` 里加 DB 元素并挂进 MDB | 要在没有 E3D 的机器上交付整个项目 | ADMIN 建库时在系统库里写了哪些元素与表还没有取证 |
| 非 DESI 库 | CATA、DICT、PROP 等类型的对拍、建库与重写往返 | 要写出的数据里有目录或字典 | QB2 的推荐项是先只做 DESI。模板 20 份都在仓内，路径是通的 |
| 无样本的形态 | 多 extent、UDA 三张表、compact 布局、extract 模型 | 拿到带这种形态的真库，或能用 PML 让 E3D 写出这种形态 | 没有 E3D 写出的样本，就没有可以对照的东西 |
| 两个写者并发改同一元素的对拍 | 合并结果与 E3D 自己的合并逐项比较 | 追加写入要在有人同时用 E3D 改库的环境里跑 | 要同时驱动两个 E3D 会话，现有驱动没有这个能力 |

---

## 6. 待定问题（每题第一项为推荐）

### 阶段 A 开工前要定

- **QA1 样本放哪里（A0）。** A（推荐）冻结样本放 `D:\work\plant-code\e3d-io-samples\`，门禁的工作目录另放，两者不再共用一个根。请同时说明 `D:\e3dio-parity` 与 `D:\e3dio-fixtures` 是被什么清掉的。B 维持 D 盘根目录。
- **QA2 场景的优先顺序与 noun 清单（A3 至 A8）。** A（推荐）按 §3 的表，顺序是建元素、改属性、结构操作、引用与分组、分支树、中文。B 你给一份「我们的数据」实际会写的 noun 与属性清单，按它排。
- **QA3 对比到哪一层。** A（推荐）比一个会话写出的内容：记录逐字，各表按键值集合，会话页、页 0、页 1 逐字，带豁免表。B 整文件逐字节相同。B 做不到：两边分配页的顺序不同，现有豁免表已经记了 `LASTSP` 与 `CLAIM` 根页号两处。

### 阶段 B 开工前再定

- **QB1 「我们的数据」从哪来。** A（推荐）先不绑定来源。B4 的元素流是唯一入口，谁有数据谁写适配器。第一个适配器是读侧（B5），第二个是 e3d-sdk（B7）。B 直接对接某一个库，请指明是哪一个。
- **QB2 范围。** A（推荐）先只做 DESI。B DESI 加目录库。C 全部库类型。
- **QB3 新库怎么进项目。** A（推荐）ADMIN 宏建一个同号空库，再用我们写的文件顶替。这需要一台有 E3D 的机器。B 完全离线，e3d-io 自己改系统库。
  - 改法（用户 2026-12-06，`analysis/stage-b-decisions.md`）：本机 ADMIN 的修改命令不可用，不再追。用 e3d-io 写的文件顶替项目里一本已在 MDB 里、可写的现成 DESI 库（门禁用 `/ALL` 的 DBNO 1112），系统库里这本库的记录不动。
- **QB4 会话历史。** A（推荐）整库写出只有建库的两个会话加一个灌入会话，源库的历史不带。B 逐会话重放。
- **QB5 refno。** A（推荐）流里带 `refno` 就照用，用于重写与迁移；不带就铸新号，用于新数据。B 一律铸新号，另给一张新旧对照表。

---

## 7. 不做

- 不动 `main` 工作区。约 30 个工作树按路径依赖它。
- 不在源项目上写入或起会话。所有对拍都在副本上跑，跑前跑后校验源文件的哈希。
- 不为了让对拍通过而加豁免。豁免表每加一行都要有证据文档。
- 不重放会话历史。不写 E3D 2.1。
- 没有样本的形态不实现，只在状态矩阵里记拒写与触发条件。
- 2026-11-30 混合版留下的三项增量（`SSLC`、无 `GMRE` 弯管自算、二维型材拒写）不单独排期。前两项的预言机在 A7 里，过了再谈进主干。备份在 `D:\work\plant-code\e3d-io-backup-20261202\`。

---

## 8. 还没有证明的事

- 现有对拍只比过会话页和页 0。记录与各张表逐项比下来有没有差异，没有人量过。A1 的 live 是第一次。
- E3D 建元素时自己填哪些缺省值，e3d-io 的 `insert` 是否填得一样。A3 才知道。这是我预期差异最多的地方，是猜测。
- 两边铸出的 refno 在所有场景下是否相同。Q14 与 Q15 验过分配规则，没有逐场景比过。
- 页 0 的 `EXPNG` 在 A0 的真机对拍里两边差 2：起点 2744，E3D 写完是 2746，e3d-io 是 2744。豁免表写的理由是退出时的 meta 会话加 1，另外的 1 从哪来没有查。猜测是 E3D 打开库时处理了拷贝时带过来的状态（冻结副本的最新会话 1214 不是 meta 会话），没有验证。A1 的真机运行（03:13）里它两边相同，E3D 没有动它；那次的项目副本是上一次留下的，只重置了 `ams8000_0001`。这与猜测相符，仍然不是证明。
- ADMIN 的 TTY 自动化在本仓没有跑过。B1 的 live 是第一次。
- E3D 是否接受一个不是 ADMIN 建的库文件顶替同号库。推断可以，依据是它接受 e3d-io 追加的会话。B3 的 live 才是证明。
- 页 0 里有没有每库唯一、无法复现的字。B1 的「同一组参数建两次」才知道。
- 100 万元素的耗时与内存没有量过。

---

## 9. 执行记录

- 2026-12-03：第 1 版起草。§1.3 与 §1.4 的数字来自当日实测，日志在 `D:\work\plant-code\e3d-io-backup-20261202\logs\09-scale-probe-*.log`。没有写任何实现代码。
- 2026-12-03：用户改定顺序，先做追加写入并与 E3D TTY 的 PML 写入对比。第 2 版分成阶段 A 与阶段 B，§1.1 是对现有对拍门禁的只读盘点。
- 2026-12-03：用户定了 QA1、QA2、QA3（都选推荐项），从 A0 开始执行。A0 做完：分支 `wp/a0-sample-env`，5 个代码提交加 1 个文档提交，未推送。结果与没做的事写在 §3 的 A0 一节。离线回归 `20261203-015337-8db3f2ae` 为 `offline_passed`（1103 / 0 / 35），真机对拍 PASS。两件纠正：12-02 报的 Q16 自检 96 项不是当时的代码跑的；新的冻结 `ams000` 与 11-30 那份有 30 个文件不同。§8 去掉了 `l3_suite.exe` 一条（已验证能驱动门禁），加了 `EXPNG` 差 2 的一条。
- 2026-12-03：A1 做完，等评审。分支 `wp/a1-content-diff`，未推送，未合入。比较器第一次比到记录和表，现有的 `NEW EQUI` 场景由 PASS 变成 FAIL：5 处不同，1 处是场景文件的错（已改），2 处是 E3D 会话自己的状态（豁免，待评审），2 处是写入路径的真差异，开成 AF-1 与 AF-2。结果写在 §3 的 A1 一节。
- 2026-12-04：A0、A1 后续（`base_writer_claim` 与 `table_root_page`）、A2 以及 AF-1 至 AF-4 保留在 `wp/af3-cachid-bump` 分支（尚未合入 `github/main`）；已在 `e0cee2f` 将远程 `github/main`（`74a95dd` / `v0.6.0`）合入 `wp/af3-cachid-bump`。随后在 `E:\reverse\e3d\shadow_e3d31_gen_model_test\core.dll` 应用 `swupdate` 退出补丁并恢复 `parity_matrix.ps1` 干净退出判定（`-QuitGraceSeconds 30`，提交 `47202a1`），`smoke`（5 例：`delete-leaf`、`desc`、`new-box`、`new-equi`、`rename`）与 `attrs`（4 例：`desc-grown`、`desc-shrunk`、`name-desc-grown`、`name-same-words`）真机对拍全部 PASS（9/9，单场景 9.5 至 12.9 秒，均产出 reason 15 退出会话，页 1 字 5 归零，0 未豁免差异，日志见 `D:\e3dio-af3\live-9of9-smoke\results.json` 与 `D:\e3dio-af3\live-9of9-attrs\results.json`）。并在 `d9685d8` 将 P0 FH 哨兵锁偏移从 `0x7FFFFFF6FFFFFFFF` 修正为 `0x7FFFFFF2FFFFFFFF`（对齐 `core.dll` `FHSWIT` `QXMO` `@ 0x5B90720`）且补充 `LockFileEx` 并发写拒斥测试，审查通过提交 `edf4fd8` 并快进本地 `write-path`。
- 2026-12-04（晚）：清理早期已合入 worktree（`e3d-io-af`、`e3d-io-af2`、`e3d-io-af4`）与 4 个空残留目录。在 `parity_matrix.ps1` 的 `setup.json` 前置构建步骤使用 `--spatial skip`（被比对的 `ops.json` 仍严格保持 `--spatial require`），经三轮迭代红灯探针确立 12 个 A4 新增用例并提交红灯基线 `710f109`（`D:\e3dio-af3\a4-live-red` 以 `int-numb` 跑在 `EQUI 24384/24776` 时顺带暴露 AF-7 并定位 `desc-unset`/`text-list-rokeys` PML 语法，`a4-live-red2` 核实无子件 `ZONE` 上的 `int-numb`、`DESC UNSET` 与 `hunk-desc-rewrite`，`a4-live-red-rokeys` 核实 `ROKEYS[1]`/`ROKEYS[2]`）。完成 AF-5（`7d6056b`：在 `src/write/attr.rs` 与 `src/write/record.rs` 实现 `4SCEA` 规则 1 与规则 3），`attrs` 全量 16 例真机绿灯对拍（`D:\e3dio-af3\a4-live-green\results.json`）实测 15/16 PASS、1/16 FAIL（仅 `desp-real-array` 暴露未修 AF-6）、0 ERROR、0 INVALID，16 个场景全部产出 reason 15 退出会话且页 1 归零。随后补齐 `RawWords` 显式零值、`write_stage4_set_attribute` / `value_text_round_trip` 对 `4CEIL` 预置零项的对齐检验及 `write_stage2_hunks` 金样哈希重录（受 AF-5 规则 3 重写 `IPARAM` hunk 后移影响）。
- 2026-12-07：完成 B5 整库重写往返（分支 `wp/b5-rewrite`，基于 `wp/b4-load` `47a2a77`）。实现 `src/session/compare.rs`（复用 `content_diff` 表遍历与 LCS 成员序对比）及 `e3d-descriptor compare-db`；修复并打通五类真实数据库形态：`create.rs` `DBNO_RANGE` 扩至 `1..=0x3_FFFF`、`dump.rs` 解码类型 17 引用数组 `RawWords`、保留非 `NONE` `UNIPAR`（`Transaction::set_unipar` 与流延迟写入）、显式导出源记录省略的 chunk-2 缺省属性为 `"unset"`（修 `BEND.CLUTCH` / `WELD.WELDTY`）以及流与写入支持内联显式 UDA（`set_text_uda` / `set_raw_uda`）。四本固定样本 `rewrite_roundtrip_real` 全部 0 差异，`ams7999_0001`（61 MB）`--release` 五轮中位重写 2 810 ms（2.49× `dump`）、峰值内存 195.85 MB，`tools/e3d/rewrite_gate.ps1` 在真机 E3D 3.1 下 200 元素 / 35 noun / 8 103 行 `Q ATT` 逐行 0 差异通过；证据文档 `docs/evidence/2026-12-07-rewrite-roundtrip.md`。
- 2026-12-07：完成 B6 整库 `SPAMAP`（分支 `wp/b6-spamap`，基于 `wp/b5-rewrite` `834fabb`）。`dump` 导出源库 `"spamap"` 条目（含 `[]` 空标记），`load` 新增 `Transaction::set_spamap_fallback` 与 `--catalogue` 选项（已坐实规则与目录分支自算优先，未覆盖或待定规则用流内兜底框按已坐实 `MAPKEY` 编码），`compare-db --include-spatial` 同步核对 `SPAMAP` B+ 树，`spamap-check` 新增 `--all-authors`。四本固定样本在 `rewrite_spamap_real`（10/10 通过）全部 `0` 反例、全计数一致、空间表 `0` 差异；`ams7999_0001` `--release` 五轮交替测得无目录 `1.172× Off`、挂 6 目录 `1.648× Off`（≤ 12× 线）；`tools/e3d/rewrite_gate.ps1` 真机 E3D 3.1 在 200 元素 / 8 103 行 `Q ATT` 0 差异之外再通过 8 组 Q13/Q16 `WITHIN VOLUME` 查询 0 差异与 575/575 冻结样本校验；证据文档 `docs/evidence/2026-12-07-rewrite-spamap.md`。
- 2026-12-07：完成 B7 跨四仓门面与绑定（`e3d-model#192`、`e3d-sdk#1`、`e3d-sdk-ffi#1`、`e3d-sdk-bindings#1`）。`e3d-sdk`（35/35 + 100k `--release` 1.0270×）、`e3d-sdk-ffi`（8/8，保持 `ABI_VERSION = 2`）、C# 与 Python 绑定以及 `S12-create-and-load-stream` 一致性测试全部通过并完成独立审查。
- 2026-12-07：完成阶段 A + 阶段 B 联合集成验证（分支 `wp/stage-ab-integration`），合并 `wp/stage-a-integration`（`2123fc2`）与 `wp/b6-spamap`（`0ba09b8`），升级 `docs/write-status-matrix.md` 的 `DB-01`/`DB-02` 及 `TB-05`/`TB-08` 覆盖，复跑 Forge 全量离线测试（176 套件 / 1 303 通过 / 0 失败 / 35 忽略）、真机 `rewrite_gate.ps1`、`create_gate.ps1`、受影响三族 48 例对拍（93 例总计 90 PASS / 3 REFUSED / 0 FAIL）、B7 跨仓兼容性验证与 `status-matrix.ps1` 全检；独立 `thermo-nuclear-review`（`550af1b2`）复审 0 Blocking / 0 Medium；证据文档 `docs/evidence/2026-12-07-stage-ab-integration.md`。
