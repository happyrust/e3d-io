# 取证：整库 `SPAMAP` 重写与空间查询对拍（B6）

日期：2026-12-07  
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` §4「B6 整库的 `SPAMAP`」  
分支：`wp/b6-spamap`（基于 `wp/b5-rewrite` `834fabb`）

## 结论

四本固定 DESI 样本（`ams8000_0001`、`ams7999_0001`、`ams251142_0001`、`TES023`）经 `dump -> create -> load --spatial require`（挂入 6 本 Marine 目录库）整库重写后：

- `e3d-descriptor compare-db --include-spatial` 对四本库的元素 `SPAMAP` 属性与 `SPAMAP` B+ 树全量条目（合计 `28 270` 条）均报 **0 处不同**；`ams8000_0001` 在不挂目录库仅靠流内兜底框下同样报 **0 处不同**。
- `e3d-descriptor spamap-check --rules confirmed --all-authors` 核对重写前后 `key0`、`entries_k`、`flags`、`built_in_aabb` 与分支 `entries_k`、`head`、`tube`、`member_built_in`，**各项一致数与总数完全相等，反例均为 0**。
- 真机门禁 `tools/e3d/rewrite_gate.ps1`（以 `--spatial require` + 6 目录库重写 `ams8000_0001` 并顶替进 `AvevaMarineSample` 副本）：除 `200` 元素 / `35` noun / `8 103` 行 `Q ATT` 全量 0 差异外，在 E3D 3.1 Design 对原库与重写库跑 **8 组 Q13 / Q16 `WITHIN VOLUME` 查询**（涵盖 `BOX`、`CYLI`、`SCTN`、`BRAN`、`ELBO` 与 `FTUB` 管段），列出元素集逐条 **100% 一致**、**0 条 E3D 错误**、冻结样本 **575/575 一致**。
- 性能门禁在 `ams7999_0001`（61.54 MB，34 705 元素，23 891 条 `SPAMAP`）上以 `--release` 五轮交替实测：`Require` 无目录兜底整库重写中位 **3 628.06 ms**（`Off` 的 **1.172×**）；`Require` 挂载 6 本目录库全量自算中位 **5 101.79 ms**（`Off` 的 **1.648×**），均远低于 **12×** 失败线。

## 实现摘要

- `src/session/dump.rs`：打开源会话时通过 `read_spamap` 读取一次 `SPAMAP` 表，用已坐实 `word_sign` 解码每个条目并写出可选 `"spamap": [{"k": u32, "aabb": [f64; 6], "flags": u32}, ...]`；源库含 `SPAMAP` 表且属空间/分支成员但无条目时写 `"spamap": []`。
- `src/spatial/branch/codec.rs`：`MemberBoxPolicy::ForTargets` 新增可选 `fallback` 闭包，仅在已坐实规则 `member_box` 返回 `BoxAnswer::NeedsCaller` 时启用，保持目录几何与自算优先语义。
- `src/write/spamap/{mod.rs, plan.rs}`、`src/write/transaction.rs`：新增 `SpamapFallback` 与 `Transaction::set_spamap_fallback`，与调用方强制框 `set_aabb` 分离。`plan_stage` 优先执行已坐实规则与目录分支计算；当仅 `spamap.flags` 待定且内置 `BuiltInAabb` 已算得单条 `k=0` 包围盒时保留自算几何仅取流内 `flags`；其余未覆盖或待定规则条目通过 `SpamapCodec::encode_box` 按已坐实 `MAPKEY` 编码流内兜底框。
- `src/write/load.rs`、`src/bin/e3d-write.rs`、`docs/dump-format.md`：解析与校验 `"spamap"`（含 `k` 唯一性与盒范围检查），`e3d-write load` 新增可重复 `--catalogue <file>`。
- `src/session/compare.rs`、`src/spatial/check.rs`、`src/bin/e3d-descriptor.rs`：`compare-db --include-spatial` 除元素 `SPAMAP` 属性外同步逐项比对 `SPAMAP` B+ 树表（过滤不可达 refno）；`DatabaseCheckOptions` 与 `spamap-check` 新增 `all_authors` / `--all-authors` 以核验 `USER = "e3dio"` 重写会话写出的全部元素。
- `tests/write_stage12_load.rs`：`TES023` 往返用例从 `--spatial off` 升级为 `--spatial require`。

## 四本固定样本 `SPAMAP` 对拍（`tests/rewrite_spamap_real.rs`）

| 样本 | 目录库 | `SPAMAP` 条目数（orig / rewr） | `key0` | `entries_k` | `branch.head` | `branch.tube` | `branch.member_built_in` | 反例 | `compare-db --include-spatial` |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `ams8000_0001` | 6 本 | `3 747 / 3 747` | `3747/3747` | `3305/3305` | `560/560` | `2315/2315` | `2315/2315` | **0** | **0** |
| `ams8000_0001` | 0 本 | `3 747 / 3 747` | `3747/3747` | `987/3629` | `0/563` | `0/2639` | `0/2639` | **0** | **0** |
| `ams7999_0001` | 6 本 | `23 891 / 23 891` | `23891/23891` | `17022/17022` | `1340/1340` | `7254/7254` | `7254/7254` | **0** | **0** |
| `ams251142_0001` | 0 本 | `327 / 327` | `327/327` | `327/327` | `0/0` | `0/0` | `0/0` | **0** | **0** |
| `TES023` | 0 本 | `305 / 305` | `305/305` | `305/305` | `0/0` | `0/0` | `0/0` | **0** | **0** |

注：`tests/rewrite_spamap_real.rs`（10/10 通过）另行验证了：(1) `BOX` 在流内附带错误 `"spamap"` 时仍按已坐实规则自算真实几何；(2) 无内置规则且无 `"aabb"`/`"spamap"` 的 `EXTR` 在 `SpatialPolicy::Require` 下整批拒写不改字节、在 `Skip` 下写入并记入 `spatial.skipped`；(3) 修改单个 `BOX` 尺寸后 `compare-db --include-spatial` 能稳定报出 `SPAMAP` 表差异；(4) 越界 `spamap[].k`（如 `u32::MAX`）在写入槽位前即被拒绝而不发生 OOM 分配；(5) 并发合并下祖先位姿变动会将流内兜底框判为 `Invalidated` 并按 `SpatialPolicy::Require` 拒写。

全量离线回归：`cargo test --no-fail-fast '--' --test-threads=4`（174 个测试套件，1 281 过 / 0 败 / 35 忽略）；`cargo +stable clippy --all-targets` 对全部 B6 新增/修改文件 0 警告。

## 真机门禁（`tools/e3d/rewrite_gate.ps1`）

```powershell
pwsh -NoProfile -File tools/e3d/rewrite_gate.ps1 -Scratch D:\e3dio-b6
```

- 目标库：`AvevaMarineSample` MDB `/ALL` `*MASTER/DESIN`（`ams8000_0001`，`55 764 992` B → 重写 `2 830 336` B）；挂载 `ams5052/5053/5054/6890/7000/7351_0001`。
- `compare-db --include-spatial`：`6 639 / 6 639` 元素、`140 490` 属性行、`5 883 / 5 883` 反向边、`3 747 / 3 747` 空间条目，**0 处不同**；`spamap-check --rules confirmed --all-authors` 各项与原库完全一致且 0 反例。
- Design 抽样与错误：200 元素 / 35 noun / 8 103 行 `Q ATT` **0 行不同**，`driver_exit = 0 / 0`，0 E3D 错误，门禁前后 `tools/mission/check-samples.ps1` 575/575 一致。

### E3D 3.1 `WITHIN VOLUME` 实机对拍（原库 vs 重写库）

| 探针 | 类别 | 查询语句（Design PML） | 原库命中数 | 重写库命中数 | 差异 |
|---|---|---|---:|---:|---:|
| `Q13_BOX` | Q13 非分支 | `ALL BOX WITHIN VOLUME =24384/26550 5000` | 11 | 11 | **0** |
| `Q13_CYLI` | Q13 非分支 | `ALL CYLI WITHIN VOLUME =24384/24987 5000` | 96 | 96 | **0** |
| `Q13_SCTN` | Q13 非分支 | `ALL SCTN WITHIN VOLUME =24384/50 5000` | 126 | 126 | **0** |
| `Q16_BRAN_BRAN` | Q16 分支头 | `ALL BRAN WITHIN VOLUME =24384/3184 500` | 24 | 24 | **0** |
| `Q16_BRAN_FTUB` | Q16 分支管段 | `ALL FTUB WITHIN VOLUME =24384/3184 500` | 34 | 34 | **0** |
| `Q16_ELBO_ELBO` | Q16 分支组件 | `ALL ELBO WITHIN VOLUME =24384/2868 500` | 6 | 6 | **0** |
| `Q16_ELBO_FTUB` | Q16 分支管段 | `ALL FTUB WITHIN VOLUME =24384/2868 500` | 22 | 22 | **0** |
| `Q16_VALV_FTUB` | Q16 分支阀门段 | `ALL FTUB WITHIN VOLUME =24384/26236 500` | 7 | 7 | **0** |

## 性能实测（`ams7999_0001`，61.54 MB，`--release` 五轮交替）

按 `benchmark-checklist` 与 `principle-explain-the-number` 在 Windows 上以 `System.Diagnostics.Process` 对 34 705 元素库测五轮交替 `off`、`req_nocat`、`req_cat`（每轮依次运行 `dump`、`create`、`load`，全部退出码 `0`）；第 5 轮两项 `Require` 产物再经 `compare-db --include-spatial` 均验证 `diffs = 0`（`23 891 / 23 891` 条目）。

| 模式 | `dump` + `create` + `load` 墙钟五轮（ms） | 中位数（ms） | 相对 `Off` 倍数 | `load` 中位（ms） | 总 CPU 中位（ms） | `load` 峰值内存最大（MB） | 限制因素（Limiter） |
|---|---:|---:|---:|---:|---:|---:|---|
| `Off` (`--spatial off`) | `3420.84, 3085.74, 3146.33, 3095.61, 3058.49` | **3 095.61** | `1.000×` | 1 832.22 | 3 015.63 | 198.34 | 单核 CPU 受限（97.4% 满载） |
| `Require` 无目录（流兜底 + 内置自算） | `3628.06, 3726.42, 3667.31, 3545.84, 3530.14` | **3 628.06** | **1.172×** | 2 341.40 | 3 531.26 | 198.28 | 单核 CPU 受限（97.3% 满载） |
| `Require` 挂 6 本 Marine 目录库 | `5367.39, 5050.98, 5101.79, 4797.47, 6188.74` | **5 101.79** | **1.648×** | 3 892.08 | 5 000.00 | 198.31 | 单核 CPU 受限（98.0% 满载；目录树几何求值约占 `load` 增量 `2 060` ms） |
