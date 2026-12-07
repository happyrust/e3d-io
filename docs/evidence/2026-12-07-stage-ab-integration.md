# 取证：阶段 A 与阶段 B 联合集成验证（Stage A + Stage B）

日期：2026-12-07  
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` 阶段 A 与阶段 B 端到端集成验证与 AM 更新  
分支：`wp/stage-ab-integration`（只用于集成验证，不替代阶段 A 或阶段 B 的各个 PR）

## 合并基线

- 起点：`wp/b6-spamap`（`0ba09b8`，包含 B1 至 B6：建库取证、页 0/页 1 构造、`write::create`、流 `dump`/`load`、`AF-60..AF-66`、`compare-db` 整库重写往返与全库 `SPAMAP`）
- 合入：`wp/stage-a-integration`（`2123fc2`，包含 `#9..#13` 与 AM：引用表与 `GPITEM`/`GPREF`/`GROU` 联动、`NOZZ` `MBXCAT`、`SCTN` `MBXSTL` 目录扫掠框、中文与字符集 A8、`docs/write-status-matrix.md` 与 `tools/mission/status-matrix.ps1`）
- 合并提交：`ec5fa7a`（`git merge --no-ff 2123fc2`）。Rust 源码（`src/write/cachid.rs`、`src/write/spamap/plan.rs`、`src/write/transaction.rs`、`tests/golden/*.json`、`README.md`）均零文本冲突自动合并（手工在 `src/write/spamap/plan.rs` 补回一处 `match` 分支换行）；仅 `CHANGELOG.md` 与 `docs/plans/2026-12-03-full-database-write-out-plan.md` 两份文档存在可加性冲突，双方记录完整保留。

## 离线回归（Forge 工作树编译）

持 `D:/work/plant-code/cargo-test.lock`，在 `E:\Rust\.forge\bin\forge.exe` 默认 worktree 环境下执行：

- `forge.exe test --no-fail-fast -- --test-threads=4`：**176 个测试套件，1 303 通过 / 0 失败 / 35 忽略**（初轮 `1 301` 通过，独立审查修复后补增 `a_cachid_only_non_primary_carrier_never_refreshes_its_primary_owner` 与 `invalidated_given_box_for_catalogued_nozz_and_sctn_recomputes_not_invalidated` 共 `1 303` 通过）。阶段 A 的目录件 / 引用表 / 文本测试与阶段 B 的 `write_stage12_create`、`write_stage12_new_extent`、`write_stage12_load`、`rewrite_roundtrip_real`、`rewrite_spamap_real`（四本固定样本含 6 目录库自算）在同一代码树下全部通过。
- `cargo +stable clippy --lib --tests --bins`（配合 `CARGO_ENCODED_RUSTFLAGS=-C\x1flink-arg=/DEBUG:NONE` 绕过夜间版 `-Z threads=8` 配置）：**退出码 0**（全部改动文件 0 警告）。

## 真机 E3D 3.1 联合验证

持 `D:/work/plant-code/cargo-test.lock` 与 `D:/work/plant-code/e3d-live.lock`，在合并后统一定版二进制（`forge.exe build --bin e3d-descriptor --bin e3d-write --bin e3d-mdb`）上执行：

1. **整库重写与空间门禁（`tools/e3d/rewrite_gate.ps1 -Scratch D:\e3dio-int-ab-rewrite`）**：**PASS**
   - 目标库：`*MASTER/DESIN`（`ams8000_0001`，DBNO 8000），挂载 6 本 Marine 目录库，`--spatial require`。
   - `spamap-check --rules confirmed --all-authors`：`entries = 3 747`、`entries_k = 3 305/3 305`、`head = 560/560`、`tube = 2 315/2 315`、`member_built_in = 2 315/2 315`，反例 **0**。
   - E3D 3.1 Design 实机读回：**200 元素 / 35 noun / 8 103 行 `Q ATT` 0 行不同**；**8 组 Q13 / Q16 `WITHIN VOLUME` 查询命中完全一致**，0 条 E3D 错误。
2. **从零建库真机门禁（`tools/e3d/create_gate.ps1 -Scratch D:\e3dio-int-ab-create`）**：**PASS**
   - 以 `e3d-write create --dbno 1112 --sub-type 1`（20 480 B）顶替 `*ACCOM/DESI`（原 21 391 360 B）。
   - Design 正常进入 `/ALL`，识别 `WORL 9304/0 /*`（49 个 MDB 合并成员），新建 `SITE 17496/1` 并 `SAVEWORK` 到会话 3 且正常写入退出会话；`e3d-io` 读回 3 处改动，0 条 E3D 错误。
3. **受影响对拍场景族重跑（`tools/e3d/parity_matrix.ps1`）**：
   - 相比阶段 A 基线，阶段 B 新增 `create/atta-under-bran-same-extent` 与 `create/atta-under-bran-other-extent` 并修改了 `Transaction` 分配器、`CLAIM` 逻辑与 `SPAMAP` 规划器，故对受影响的 3 族共 48 个场景在联合代码上全量实机重跑；其余 5 族（`attrs`、`branch`、`structure`、`text`、`text/format0` 共 45 例）沿用阶段 A 集成分支同硬件真机运行结果。

| 族 | 场景数 | 结果 | 耗时合计 / 单例最长 | 来源说明 |
|---|---:|---|---|---|
| `create` | 24 | **PASS 24** | 235.4 s / 10.9 s | 本轮联合重跑（含 `nozz-catalogued`、`sctn-catalogued*` 与 `atta-under-bran-*`） |
| `smoke` | 5 | **PASS 5** | 58.7 s / 13.5 s | 本轮联合重跑 |
| `references` | 19 | **PASS 19** | 210.2 s / 14.0 s | 本轮联合重跑 |
| `attrs` | 17 | **PASS 17** | 194.5 s / 15.4 s | 沿用阶段 A 结果（代码逻辑本轮测试验证未回退） |
| `structure` | 9 | **PASS 9** | 99.0 s / 12.4 s | 沿用阶段 A 结果 |
| `branch` | 6 | **PASS 6** | 65.2 s / 11.5 s | 沿用阶段 A 结果 |
| `text` | 8 | **PASS 6 / REFUSED 2** | 77.9 s / 11.1 s | 沿用阶段 A 结果 |
| `text/format0` | 5 | **PASS 4 / REFUSED 1** | 18.0 s / 4.0 s | 沿用阶段 A 结果 |
| **合计** | **93** | **PASS 90 / REFUSED 3 / FAIL 0** | — | 结果文件存放在 `docs/evidence/2026-12-07-stage-ab-integration/*.json` |

4. **冻结样本校验（`tools/mission/check-samples.ps1`）**：真机门禁前后均返回退出码 **0**，575 个冻结文件（`ams000` 452、`TES000` 117、`phase3` 6，连同 `e3d-io-samples` 全部 3 305 个文件）SHA-256 保持一致。

## 状态矩阵更新（AM）

- `tools/mission/status-matrix.ps1` 默认目录指向 `docs/evidence/2026-12-07-stage-ab-integration`。
- `docs/write-status-matrix.md` 将 `DB-01`（从零建库）与 `DB-02`（整库写出与 `SPAMAP` 重写）的「写」与「E3D 读回」由 `不写` / `无样本` 升级为 **`支持`**（按矩阵规则未列单一对拍样例目录时「E3D 对拍」为 `无样本`），并在 `TB-05`、`TB-08` 显式引用 `create/atta-under-bran-same-extent` 与 `create/atta-under-bran-other-extent`。

## 跨仓 B7 兼容性验证（在 `wp/stage-ab-integration` 集成提交 `af5379f` 上实测）

持 `D:/work/plant-code/cargo-test.lock`，将 `D:/work/plant-code/b7-stage/e3d-io` 临时切至 `af5379f`（验完即恢复至 `0ba09b8`，`b7-stage` 全部仓库工作区保持干净），在 Forge worktree 编译环境下实测四仓兼容结果：

- `e3d-sdk`（`c4ec059`）：`--lib`（4）、`compat_coverage`（3）、`geometry`（9）、`graphics_state`（4）、`real_db_gate`（11）、`write_transaction_real`（3）共 **34 通过 / 0 失败**；`--test conformance`（`scenarios_yaml_lists_s01_through_s12` 及 `s01, s02, s05..s12`）**11 通过 / 0 失败**（过滤已记录的既有 `S03`/`S04` 样本 1214 vs 1198 漂移）。
- `e3d-sdk-ffi`（`d0f0c16`）：`forge.exe test`（`tests/abi_real.rs`）**8 通过 / 0 失败**；`forge.exe build --release` 重编 `e3d_sdk_ffi.dll`（10 521 600 B）成功。
- `e3d-sdk-bindings` C#（`b0f40bd`）：`dotnet test ... --filter "DisplayName!~S03&DisplayName!~S04"` **16 通过 / 0 失败 / 0 跳过**（含 6 项非金样与 10 项含 S12 的金样一致性测试）。
- `e3d-sdk-bindings` Python（`b0f40bd`）：`maturin.exe develop --release` 重编后，`test_type_stubs` + `test_geometry_offline` + `test_real_gate` **16 通过 / 0 失败**，`test_conformance.py -k "not S03 and not S04"` **11 通过 / 0 失败**。

## 独立审阅与修复（`thermo-nuclear-review`）

- 针对首轮审阅发现的三项边界问题：
  1. `src/write/spamap/plan.rs`：目录化 `NOZZ`（`CATALOGUE_GEOMETRY`）与 `SCTN`（`SECTION_PROFILE`）在调用方 `given` 盒被并发移动作废后重新自算成功时不再误插 `MissingReason::Invalidated`，并统一处理 `NoWorld` 分支；新增回归测试 `tests/write_stage8_spamap_merge.rs::invalidated_given_box_for_catalogued_nozz_and_sctn_recomputes_not_invalidated`。
  2. `src/write/claim.rs`、`src/write/mod.rs`：新增 `TouchKind::CachidOnly`（严格限定 `!own_content_eq` 且成员列表未变），防止子树重定位或设计修改抬升非主载体（`GENPRI`、`TREAD`、`TRNCUR`）`CACHID` 时误刷其主属主 `CLAIM`，同时保留 `GROU` `MembersOnly` 的正常上爬行为。
  3. 同步收口 `CHANGELOG.md`、`README.md` 与 `docs/plans/2026-12-03-full-database-write-out-plan.md` 中并入时遗留的中期状态表述。
