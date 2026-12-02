# 计划：整库写出（从零建库，把我们的数据写成 E3D 3.1 数据库文件）

状态：草稿，待评审。本文件只是计划，没有实现。执行等用户明确说开始。
日期：2026-12-03
分支 / worktree：`write-path` @ `D:\work\plant-code\old\vendor\e3d-io-write`，HEAD `b9bdd17`，树与 `main`（`ff6682a`）相同。
依据：`README.md` 的「Write path」与「Not written」；`docs/adr/0001-e3d21-to-31-verified-carry-over.md`（「e3d-io 不能建库」）；`docs/plans/2026-09-21-write-path-next-steps.md` §1.3 与 §2 C；`.kiro/specs/write-path-phase-4-branch-spamap/tasks.md` 的「本期不做与触发条件」；本次的只读探查（§1.2）与规模探针实测（§1.3）。
流程：pstack 的 Multi-phase plan。一个 PR 一个改动，各带自己的证据。

---

## 0. 改什么

今天 `e3d_io::write` 只能往 E3D 建好的库上追加会话。本计划补三样：

1. 从零建一个空库。
2. 把一批元素按流灌进去。
3. 用「读出再重写」证明整库写出是对的。

做完以后，调用方给出元素流，e3d-io 写出一个真 E3D 3.1 打得开的库文件，不需要任何 E3D 建的文件做起点。

**完成判据（可证伪）**。对固定样本里的每本 DESI 库做「读出最新会话、从零建库、灌入、比对」：

- 读侧逻辑比对 0 处不同。
- 真 E3D 3.1 在项目副本里打开重写出的库，抽样元素的 `Q ATT` 输出与原库逐行相同。
- `spamap-check --rules confirmed` 的各项计数与原库相同。

---

## 1. 现状

### 1.1 有什么，缺什么

| 能力 | 现状 | 依据 |
|---|---|---|
| 往已有库追加会话（增删改、`NAME`、`TYPEX`、反向引用表、`CLAIM`、`SPAMAP`、三方合并） | 有 | `README.md`「Write path」 |
| 从零建库 | 没有 | ADR 0001；`src` 里搜建库函数 0 命中 |
| 整库灌入的入口（元素流或转储文件） | 没有。`e3d-write apply` 一次吃一个指令文件 | `src/bin/e3d-write.rs` |
| 读侧整库转储 | 没有。`e3d-descriptor extract` 一次一个 refno | `e3d-descriptor` 用法 |
| 两本库的逻辑比对 | 没有。现有的是同一本库两个会话之间的 `diff` 与 `session-diff` | 同上 |
| 门面上按给定 refno 插入 | 没有。原语 `write_element_session_with` 可以，但它不维护页 1 与 `SPAMAP` | `README.md` |
| 多 extent、UDA 三张表、extract 模型、compact 布局 | 拒写或不写 | `README.md`「Not written」 |

装机的 3.1 项目里 `_0002` 及以上的库文件是 0 个（实测）。所以多 extent 没有任何样本可以对照。

### 1.2 E3D 新建的空库长什么样（只读探查）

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

另有只含会话 1 的库可作第二类标本：`ams251423_0001`（NSEQ，16 384 B）、`amsmis`（MISC，14 336 B）。

现有证据文档里没有建库路径的取证（在 `docs/evidence` 里搜 `Create Initial`、建库例程名，0 命中）。

### 1.3 规模基线（实测）

`b9bdd17`，release，源是固定样本 `D:\e3dio-fixtures\phase3\ams8000_0001` 的临时副本，每档 3 轮取中位数。命令：`cargo run --release --example write_scale_probe -- --source <库> --n 10000,100000 --runs 3 --spatial off|require`。

| `SpatialPolicy` | 1 万元素 stage + commit | 10 万元素 stage + commit | 10 万 / 1 万 |
|---|---|---|---|
| `Off` | 41.3 ms | 249.2 ms | 6.11 |
| `Require` | 280.2 ms | 2 310.8 ms | 8.29 |

进程峰值内存 114 至 118 MB，含夹具。

推断：门面逐个插入已经够快，整库灌入不必另写批量构树器。这只量到 10 万，100 万没有量。限制因素没有做剖析，`Require` 比 `Off` 慢 9.3 倍的那部分按页数看是 `SPAMAP` 树（1 万元素时 250 页、高 3）。

### 1.4 环境问题，会挡住每个 PR 的验收

- 冻结副本 `D:\e3dio-parity\project\ams000` 与 `D:\e3dio-fixtures` 在 12-02 又被整目录删掉。`phase3` 已从 `e3d-io-backup-20261129\fixtures-phase3.zip` 恢复，6 个文件的 SHA-256 与 `sample-freeze.json` 一致。冻结的 `ams000` 没有第二份。
- E3D 2.1 的装机样本 `D:\AVEVA\Projects\E3D2.1\AvevaMarineSample\ams000\ams8000_0001` 在 12-01 00:05 多了会话 20、21（备注 `collab acc lc create` / `delete`）。`tests/header_diagnostics_real.rs` 与 `tests/session_date_real.rs` 各有一条因此失败。离线回归 `20261202-231609-5eed24f6`：1100 过 / 2 败 / 35 忽略。
- `tools/e3d/q16_selfcheck.ps1` 的默认目录库路径指向不存在的冻结副本，真实批次那一段被静默跳过，报 `checks=64`。改指装机目录后是 `checks=96`。

---

## 2. PR 列表、顺序与依赖

落地顺序即下表顺序。每个 PR 从 `main` 开分支，除非「依赖」一列写着它要等谁。

| PR | 一句话 | 依赖 | 可碰的文件 | 等用户评审 |
|---|---|---|---|---|
| W0 | 样本与门禁环境修好 | 无 | `tools/golden/`、`tools/mission/`、`tools/e3d/q16_selfcheck.ps1`、`tests/common/`、两条失败的测试 | 否 |
| WM | 写侧实现状态矩阵 | 无，独立 | `docs/write-status-matrix.md`、`tools/mission/status-matrix.ps1`、`README.md` | 否 |
| W1 | 建库取证与 ADMIN 探针 | W0 | `docs/evidence/`、`tools/e3d/create_probe.ps1`、`tools/e3d/create_probes/` | 否 |
| W2 | 页 0、页 1 的构造（解析的逆） | W0，可与 W1 并行 | `src/meta/`、`tests/meta_roundtrip_real.rs` | 否 |
| W3 | `write::create` 与 `e3d-write create` | W1、W2 | `src/write/create.rs`、`src/write/mod.rs`、`src/write/session_page.rs`、`src/bin/e3d-write.rs`、`tests/write_stage12_create.rs`、`tools/e3d/create_gate.ps1` | 是 |
| W4 | 元素流格式、`dump` 与 `load` | W3 | `src/write/load.rs`、`src/write/transaction.rs`、`src/session/dump.rs`、两个 bin、`tests/write_stage12_load.rs`、`docs/dump-format.md` | 是 |
| W5 | 整库重写往返与 `compare-db` | W4 | `src/session/compare.rs`、`src/bin/e3d-descriptor.rs`、`tests/rewrite_roundtrip_real.rs`、`tools/e3d/rewrite_gate.ps1`、`docs/evidence/` | 否 |
| W6 | 整库的 `SPAMAP` | W5 | `src/session/dump.rs`、`src/write/load.rs`、`tests/rewrite_spamap_real.rs`、`tools/e3d/rewrite_gate.ps1` | 否 |
| W7 | e3d-sdk 门面 | W4 | 仓库 `vendor/e3d-sdk`：`src/database/workspace.rs`、`src/database/transaction.rs`、`tests/` | 是 |

```
W0 ─┬─> W1 ─┐
    └─> W2 ─┴─> W3 ─> W4 ─┬─> W5 ─> W6
                          └─> W7
WM（独立，随 W5 的计数回填）
```

W1 只动文档与探针脚本，W2 只动 `src/meta/`，两者没有共同文件。W5 与 W7 在不同仓库。其余都是串行。

有触发条件才开的三项见 §4。

---

## 3. 各 PR

每个 PR 只有在 unit、live、perf 三个框都勾上时才算验证过。某一框确实不适用时写 `n/a` 和原因，不删。

### W0 样本与门禁环境

- [ ] 依赖：无。需要用户先答 Q5。
- [ ] 文件：`tools/golden/snapshot.ps1`、`tools/mission/sample-freeze.json`、`tools/mission/check-samples.ps1`、`tools/e3d/q16_selfcheck.ps1`、`tests/common/sample_roots.rs`、`tests/header_diagnostics_real.rs`、`tests/session_date_real.rs`。
- [ ] 改动：样本根搬到不会被清掉的位置并重新记录冻结清单。空库标本 `ams0001_0001` 与两个只含会话 1 的库钉进固定样本。两条读 E3D 2.1 装机样本的测试改读钉住的副本；找不到未被写过的原件时，把断言限定到会话 19 及以前，并在测试里写明原因。自检脚本找不到目录库时报错退出，不再静默跳过。
- [ ] 看到的结果：`check-samples.ps1` 退出码 0。
- [ ] unit：`cargo test --test sample_roots --test header_diagnostics_real --test session_date_real`，0 失败。
- [ ] live：`tools/e3d/regression.ps1 -OfflineOnly` 状态 `offline_passed`；`q16_selfcheck.ps1` 输出 `checks=96`。
- [ ] perf：n/a，只动样本与脚本。

### WM 写侧实现状态矩阵

- [ ] 依赖：无。
- [ ] 文件：`docs/write-status-matrix.md`（新）、`tools/mission/status-matrix.ps1`（新）、`README.md`。
- [ ] 改动：一张表。行是存储类型 1 至 23、派生表、文件布局、事务操作、建库。列是读、写、真机验证、证据。格子只有四种值：支持、拒写、不写、无样本。
- [ ] 看到的结果：`README.md` 的 Not yet 与 Not written 两段改为指向这张表。「完整」变成可以数的格子。
- [ ] unit：`status-matrix.ps1` 校验每个格子引用的测试名与文档路径都存在，退出码 0。
- [ ] live：n/a，文档。
- [ ] perf：n/a。

### W1 建库取证与 ADMIN 探针

- [ ] 依赖：W0。
- [ ] 文件：`docs/evidence/2026-12-xx-core-dll-db-create.md`（新）、`tools/e3d/create_probe.ps1`（新）、`tools/e3d/create_probes/*.mac`（新）。
- [ ] 改动：坐实 E3D 建库写出的每一个字。ADMIN 宏在项目副本里建库并加进 MDB，命令族见 gen-model 的 `scripts/e3d/dblist.mac`（`CREATE DB <team>/<name> <TYPE> ... [DBNO <n>]`）。至少四个变体：两个不同 `DBNO` 的 DESI、一个非 DESI 类型、同一组参数建两次。逐字对比，分出常量字、随参数变的字、随时钟变的字、两次不同的字。IDA 侧找到建库例程与 `Create Initial elements` 的出处。
- [ ] 看到的结果：证据文档里一张表，`ams0001_0001` 的 211 个非零字每个都有含义、来源与地址。
- [ ] unit：n/a，没有代码。文档门禁 `tools/ida/check_evidence.ps1` 与 `tools/mission/compare-doc-xrefs.ps1` 通过。
- [ ] live：`create_probe.ps1` 在真 E3D 里跑通，产出不少于 4 个库文件，文件哈希记入证据文档。
- [ ] perf：n/a。
- 退路：ADMIN 的 TTY 自动化在本仓没有跑过，现有驱动登录的是 Design。跑不通时只用现成标本做静态对账，变体维度记为未坐实，W3 只支持标本覆盖到的参数。

### W2 页 0 与页 1 的构造

- [ ] 依赖：W0。
- [ ] 文件：`src/meta/mod.rs`、`src/meta/descriptor.rs`、`src/meta/bucket.rs`、`tests/meta_roundtrip_real.rs`（新）。
- [ ] 改动：`DbDescriptor` 与 `BucketTable` 各加一个写成页的函数，是 `parse` 的逆。解析没有认字段的那些字原样带过。
- [ ] 看到的结果：固定样本里每个库文件的页 0 与页 1，解析后再写回，逐字节等于原页。
- [ ] unit：随机合法描述子往返的性质测试 256 例；全样本往返 0 例外，文件数打印在输出里。
- [ ] live：n/a，这个 PR 不产生 E3D 会读的文件。
- [ ] perf：n/a。

### W3 `write::create`：从零建空库

- [ ] 依赖：W1（知道每个字写什么）、W2（会写页 0 与页 1）。
- [ ] 文件：`src/write/create.rs`（新）、`src/write/mod.rs`、`src/write/session_page.rs`、`src/bin/e3d-write.rs`、`tests/write_stage12_create.rs`（新）、`tools/e3d/create_gate.ps1`（新）、`README.md`、`CHANGELOG.md`。
- [ ] 改动：`create_database(path, &CreateRequest)` 与 `e3d-write create`。请求里是库类型、`dbno`、页大小、`FORMAT`、用户、时钟。写出会话 1 和 `Create Initial elements` 会话（`WORL` 与 `MNUM`）。目标路径已存在就拒绝。
- [ ] 看到的结果：一个 20 480 B 的 DESI 库。`e3d-descriptor sessions` 报 2 个会话。`Transaction::open` 能在它上面开事务并提交。
- [ ] unit：用 `ams0001_0001` 的 `dbno`、用户、时钟做参数建库，与标本逐字比较，不同的字数为 0。W1 判定为两次不同、无法复现的字除外，并在测试里逐个列名。
- [ ] live：`create_gate.ps1`。ADMIN 在项目副本建一个同号空库，换成我们建的文件，真 E3D Design 进 MDB。三步都要过：`Q MEM` 看到 WORLD；E3D 在其下 `NEW SITE` 并 `SAVEWORK` 成功；e3d-io 读回 E3D 追加的会话。E3D 日志里没有 error。
- [ ] perf：n/a，10 页。
- 等用户评审：新公开 API 与新 CLI 子命令。

### W4 元素流格式、`dump` 与 `load`

- [ ] 依赖：W3。
- [ ] 文件：`src/write/load.rs`（新）、`src/write/transaction.rs`、`src/session/dump.rs`（新）、`src/bin/e3d-write.rs`、`src/bin/e3d-descriptor.rs`、`tests/write_stage12_load.rs`（新）、`docs/dump-format.md`（新）。
- [ ] 改动：一种元素流，JSON Lines，一行一个元素：`id` 或 `refno`、`noun`、`owner`、`name`、`attrs`、可选的 `aabb`。`attrs` 按属性名给文本值，与 `e3d-write apply` 用同一套解析。`e3d-descriptor dump` 把一本库的某个会话写成流。`e3d-write load` 把流灌进一本库，一次一个会话。属主先于成员。引用可以指向后出现的元素，所以分两遍，先铸号再设引用。门面加 `insert_with_refno`：流里带 `refno` 时照用，页 1 的计数器照常抬高。
- [ ] 看到的结果：`e3d-descriptor dump --db A > a.jsonl`，`e3d-write create --db B ...`，`e3d-write load --db B --dump a.jsonl`。
- [ ] unit：性质测试 256 例，随机树（不超过 2 000 个元素，含名字、引用、成员序）灌入后读回与流相等。坏流（成员先于属主、重名、未知属性、refno 撞号）整批拒写，文件字节不变。
- [ ] live：把 `tools/e3d/write_gate_ops` 里 8 200 个 BOX 的那一批改成流，灌进 W3 建的库，真 E3D 读回。`Q MEM` 计数为 8 200，抽 20 个 `Q ATT` 无错。
- [ ] perf：指标是 `load` 的 stage + commit 毫秒数与进程峰值内存。探针是 `write_scale_probe` 加一个走 `load` 的开关，另加 100 万一档。基线是 §1.3，开工时在当时的 `main` 上重量一遍。失败线：10 万超过基线的 2 倍，或 100 万比 10 万超过 15 倍，或 100 万时峰值内存超过 2 GB。
- 等用户评审：新 CLI、新文件格式。

### W5 整库重写往返（完成判据在这里兑现）

- [ ] 依赖：W4。
- [ ] 文件：`src/session/compare.rs`（新）、`src/bin/e3d-descriptor.rs`、`tests/rewrite_roundtrip_real.rs`（新）、`tools/e3d/rewrite_gate.ps1`（新）、`docs/evidence/2026-12-xx-rewrite-roundtrip.md`（新）。
- [ ] 改动：`e3d-descriptor compare-db A B`，比较两本库各自最新会话上的元素集合、属主、成员序、名字、每个描述子行的值、反向引用表的边。再加一条测试，对固定样本逐本做 `dump`、`create`、`load`（照用 refno）、`compare-db`。
- [ ] 看到的结果：一张表，每本库的元素数、属性行数、不同数。写不了的形态按类计数列出。每一类要么在这个 PR 里修掉，要么进状态矩阵记为拒写。数字回填 WM。
- [ ] unit：`compare-db` 对同一本库报 0 处不同。种一处差异（一个属性值、一个成员序、一条名字）各报 1 处。四本固定样本（`ams8000_0001`、`ams7999_0001`、`ams251142_0001`、`TES023`）重写后 0 处不同。
- [ ] live：`rewrite_gate.ps1`。项目副本里用重写出的 `ams8000_0001` 顶替原库，真 E3D 进 MDB。按 noun 分层抽 200 个元素取 `Q ATT`，与原库同一批的输出逐行比较，0 行不同。E3D 日志里没有 error。
- [ ] perf：指标是重写 `ams7999_0001`（61 MB）的总耗时与峰值内存。`main` 上没有这条路径，参照取同一本库 `dump` 的耗时，先量。失败线：重写耗时超过 `dump` 的 10 倍，或峰值内存超过 2 GB。

### W6 整库的 `SPAMAP`

- [ ] 依赖：W5。
- [ ] 文件：`src/session/dump.rs`、`src/write/load.rs`、`tests/rewrite_spamap_real.rs`（新）、`tools/e3d/rewrite_gate.ps1`。
- [ ] 改动：转储带上每个元素在源库里的世界框。灌入时，已坐实的规则能自算的照旧自算，其余用流里的框，两者都没有时按 `SpatialPolicy` 处理。
- [ ] 看到的结果：重写出的库跑 `spamap-check --rules confirmed`，各项计数与原库相同。
- [ ] unit：四本固定样本，重写前后 `entries_k`、`head`、`tube`、`member_built_in` 的一致数与总数相同，反例 0。
- [ ] live：在重写出的 `ams8000_0001` 上跑 Q13 与 Q16 的体积探针，列出的元素与原库相同。
- [ ] perf：`Require` 下重写 `ams7999_0001` 的耗时不超过 `Off` 下的 12 倍。§1.3 量到的比值是 9.3。

### W7 e3d-sdk 门面

- [ ] 依赖：W4。在仓库 `vendor/e3d-sdk`。
- [ ] 文件：`src/database/workspace.rs`、`src/database/transaction.rs`、`tests/write_transaction_real.rs`。C ABI 与 C#、Python 绑定跟随各自的生成脚本。
- [ ] 改动：`Workspace` 上建库的入口，和按流灌入的入口。
- [ ] 看到的结果：二次开发的调用方不碰 e3d-io 就能建库、灌入、读回。
- [ ] unit：临时目录里建库，灌 1 000 个元素，换新快照读回相等。
- [ ] live：Conformance 加场景 S12（建库并灌入），Rust、C#、Python 三个驱动得到同一结果。
- [ ] perf：用 W4 的失败线，经 SDK 一层后 10 万元素不超过 W4 实测值的 1.5 倍。
- 等用户评审：公开 API 与 ABI 版本。

---

## 4. 有触发条件才开的项

| 项 | 内容 | 触发条件 | 为什么现在不做 |
|---|---|---|---|
| W8 离线登记 | e3d-io 用 `sysvir` 模板改系统库，在 `amssys` 里加 DB 元素并挂进 MDB | 要在没有 E3D 的机器上交付整个项目 | ADMIN 建库时在系统库里写了哪些元素与表还没有取证 |
| W9 非 DESI 库 | CATA、DICT、PROP 等类型的建库与重写往返 | 要写出的数据里有目录或字典 | Q2 的推荐项是先只做 DESI。模板 20 份都在仓内，路径是通的 |
| W10 无样本的形态 | 多 extent、UDA 三张表、compact 布局、extract 模型 | 拿到带这种形态的真库 | 没有 E3D 写出的样本，就没有可以对照的东西 |

---

## 5. 待定问题（每题第一项为推荐）

- **Q1 「我们的数据」从哪来。** A（推荐）先不绑定来源。W4 的元素流是唯一入口，谁有数据谁写适配器。第一个适配器是读侧（W5），第二个是 e3d-sdk（W7）。B 直接对接某一个库，请指明是哪一个：gen-model 的库、e3d-sdk 的内存模型，或别的。
- **Q2 范围。** A（推荐）先只做 DESI。B DESI 加目录库。C 全部库类型。
- **Q3 新库怎么进项目。** A（推荐）ADMIN 宏建一个同号空库，再用我们写的文件顶替。这需要一台有 E3D 的机器。B 完全离线，e3d-io 自己改系统库，即 W8。
- **Q4 会话历史。** A（推荐）整库写出只有建库的两个会话加一个灌入会话，源库的历史不带。B 逐会话重放。
- **Q5 样本放哪里（W0）。** A（推荐）`D:\work\plant-code\e3d-io-samples\`。请同时说明 `D:\e3dio-parity` 与 `D:\e3dio-fixtures` 是被什么清掉的。B 维持 D 盘根目录。
- **Q6 refno。** A（推荐）流里带 `refno` 就照用，用于重写与迁移；不带就铸新号，用于新数据。B 一律铸新号，另给一张新旧对照表。

---

## 6. 不做

- 不动 `main` 工作区。约 30 个工作树按路径依赖它。
- 不重放会话历史。不写 E3D 2.1。
- 没有样本的形态不实现，只在状态矩阵里记拒写与触发条件。
- 2026-11-30 混合版留下的三项增量（`SSLC`、无 `GMRE` 弯管自算、二维型材拒写）不在本计划里。它们各自要先有 E3D 侧的样本。备份在 `D:\work\plant-code\e3d-io-backup-20261202\`。

---

## 7. 还没有证明的事

- ADMIN 的 TTY 自动化在本仓没有跑过。W1 的 live 是第一次。
- E3D 是否接受一个不是 ADMIN 建的库文件顶替同号库。推断可以，依据是它接受 e3d-io 追加的会话。W3 的 live 才是证明。
- 页 0 里有没有每库唯一、无法复现的字。W1 的「同一组参数建两次」才知道。
- 100 万元素的耗时与内存没有量过。
- ADMIN 的完整性检查能不能用 TTY 驱动，没有查。能用就加进 W3 与 W5 的 live。
- 「我们的数据」里有没有元素流表达不了的东西，要等 Q1 答了才能查。

---

## 8. 执行记录

- 2026-12-03：计划起草。§1.2 与 §1.3 的数字来自当日实测，日志在 `D:\work\plant-code\e3d-io-backup-20261202\logs\09-scale-probe-*.log`。没有写任何实现代码。
