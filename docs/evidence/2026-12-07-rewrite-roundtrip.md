# 取证：整库重写往返与 `compare-db`（B5）

日期：2026-12-07
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` §4「B5 整库重写往返」
分支：`wp/b5-rewrite`（基于 `wp/b4-load` `47a2a77`）

## 结论

四本固定 DESI 样本（`ams8000_0001`、`ams7999_0001`、`ams251142_0001`、`TES023`）经 `dump -> create -> load --spatial off`（保留 `refno`）整库重写后，`e3d-descriptor compare-db` 对全部元素集合、属主、`WORL` 及元素成员序 / 引用成员序、解码后的 `NAME`、除 `CACHID` 与 `SPAMAP` 外的全部描述子属性值、内联显式 UDA 与全部 5 张反向引用表（合计 37 027 条边）均报 **0 处不同**。

真机门禁 `tools/e3d/rewrite_gate.ps1` 将重写后的 `ams8000_0001` 顶替入 `AvevaMarineSample` 副本，在 E3D 3.1 Design（`/ALL` MDB）按 noun 分层抽取 **200 个元素**（覆盖 **35 个 noun**），与原库同批输出的 **`Q ATT` 共 8 103 行**逐行比对，**0 行不同**、**0 条 `B5-ERROR`**、**0 行 E3D 错误码**；门禁前后 575 个冻结样本哈希一致。

性能门禁在 `ams7999_0001`（61.27 MB，34 705 元素）上实测：`--release` 五轮交替测试，`dump` 中位耗时 **1 129.8 ms**，整库重写中位耗时 **2 810.0 ms**（`dump` 1 127.5 ms + `create` 6.5 ms + `load` 1 661.1 ms），为 `dump` 耗时的 **2.49 倍**（远低于 10 倍失败线），进程峰值内存 **195.85 MB**（远低于 2 GB 失败线）。

## 四本固定样本对拍结果（`tests/rewrite_roundtrip_real.rs`）

| 样本 | 原库字节数 | 原库 SHA-256（前 16 位） | DBNO / 格式 | 可达元素数（orig / rewr） | 不可达索引元素（orig / rewr） | 导出条目（attrs+udas） | 比对属性行 | 反向表 / 边数（orig / rewr） | `compare-db` 不同数 |
|---|---:|---|---|---:|---:|---:|---:|---:|---:|
| `ams8000_0001` | 53 764 096 | `53C66B3218574393` | `8000` / `FORMAT 1` | 6 639 / 6 639 | 2 / 0 (`DBMETA`/`DBMDAT`) | 44 759 | 135 236 | 5 / 5 883 / 5 883 | **0** |
| `ams7999_0001` | 61 270 016 | `A9CF3ECDD14E2E3A` | `7999` / `FORMAT 1` | 34 705 / 34 705 | 2 / 0 (`DBMETA`/`DBMDAT`) | 209 163 | 632 541 | 5 / 30 638 / 30 638 | **0** |
| `ams251142_0001` | 305 152 | `57F5076B9AB35E53` | `251142` / `FORMAT 1` | 946 / 946 | 0 / 0 | 2 717 | 6 375 | 5 / 496 / 496 | **0** |
| `TES023` | 288 768 | `CDB87F444680019E` | `1035` / `FORMAT 0 → 1` | 318 / 318 | 0 / 0 | 1 789 | 2 416 | 5 / 10 / 10 | **0** |

注：`ams8000_0001` 与 `ams7999_0001` 原库末次会话均含 E3D 退出写入的 reason 15 元数据（`DBMETA`/`DBMDAT`，属主 `0/0`，`WORL` 不可达）；`load` 不搬运这类退出会话对象。`compare-db` 默认跳过随会话变化的 `CACHID` 与由 B6 负责的 `SPAMAP`（可用 `--include-spatial` 打开 `SPAMAP` 校验），其余全部描述子属性与内联显式 UDA 均逐项核对。

## 暴露并修复的形态问题清单

| 类别 | 样本分布（元素 / 值计数） | 现象 | 修复方式 |
|---|---|---|---|
| `DBNO > 7000` 建库受限 | `ams8000_0001` (`8000`)、`ams7999_0001` (`7999`)、`ams251142_0001` (`251142`) | `src/write/create.rs` 的 `DBNO_RANGE` 原限制为 `1..=7000`（ADMIN 交互上限），拒绝重写此三库 | 扩至 DABACON 18-bit 上界 `1..=0x3_FFFF`（262 143）；更新 `tests/write_stage12_create.rs` 边界测试 |
| 类型 17 引用数组 `RawWords` | `ams251142_0001` 87 项（如 `CWBRAN 2013287686/4 TCREF`） | 显式类型 17 解码为 `RawWords([count, w0, w1, …])`，`dump` 报错拒写 | `src/session/dump.rs` 新增 `decode_type17_ref_array_words` 按 `count` 展开为 `=w0/w1 …` 引用列表并归一化空数组 |
| 非 `NONE` 单位的 `UNIPAR` | `ams8000_0001` 2 228 项（其中 4 项含 `DIST`）、`ams7999_0001` 5 845 项 | 原将 `UNIPAR` 整体列入 `RESERVED_ATTRIBUTES`，重灌丢失 `DIST` 等量纲字 | 新增 `Transaction::set_unipar`（绕过交互字典对 `UNIPAR` 的省略），`dump` 对无法由 `DESP` 推为全 `NONE` 的 `UNIPAR` 照实导出，`load` 在应用 `DESP` 后写入 |
| 源记录省略的 chunk-2 显式缺省字段 | `ams8000` 736 项、`ams7999` 1 977 项、`ams251142` 391 项（如旧记录缺少 `BEND.CLUTCH` / `WELD.WELDTY`） | `RecordDraft::from_template` 会种入 `AUTO` / `MANU`，而源记录未写时 E3D `Q ATT` 报 `unset` | `dump` 检出模板有种而源记录无该显式字段时导出 `"unset"`（`load` 调用 `remove_explicit`）；`compare-db` 对 chunk-2 种入字段将 `TemplateDefault` 视作 `None` |
| 内联显式 UDA 值（`hash > 0x171FAD39`） | `ams8000` 165 元素 / 526 项、`ams7999` 1 625 元素 / 4 553 项（如 `:H-SECTCODE`、`:3D_SJRY`） | 仅靠 `desvir.dat` 模板的导出/重灌跳过显式流里的 UDA，E3D `Q ATT` 读成 `unset` | 流格式新增可选 `"udas"` 字段；`Transaction` 新增 `set_text_uda` / `set_raw_uda`；`compare-db` 核对内联显式 UDA；若遇 hunk 型 UDA 则 `dump` 明确拒写 |

四本样本与 `AvevaMarineSample/ams8000_0001` 上均无拒绝/未写入项（公式值、`UDA` B+ 树表及 hunk UDA 在此五库上计数均为 `0`）。

## 真机门禁（`tools/e3d/rewrite_gate.ps1`）

```powershell
pwsh -NoProfile -File tools/e3d/rewrite_gate.ps1
```

| 项 | 实测结果 |
|---|---|
| 目标库 | `AvevaMarineSample` MDB `/ALL` `*MASTER/DESIN`（DBNO `8000`，`ams8000_0001`） |
| 原库 / 重写文件 | 原 `55 764 992` B（`B866295A...`）→ 重写 `2 656 256` B（`096B71B9...`） |
| `compare-db`（真机前校验） | `6 639 / 6 639` 元素、`135 236` 属性行、`5 883 / 5 883` 反向边、**0 处不同** |
| E3D Design 抽样策略 | 按排序后的 noun 轮转分层抽样 **200 个元素**，覆盖 **35 个 noun** |
| E3D `Q ATT` 逐行对拍 | 200 个元素共 **8 103 行** `Q ATT` 输出（原库 vs 重写后）**0 行不同**、0 `B5-ERROR`、driver exit 0 / 0 |
| E3D 错误码 `(n,m)` | 0 行（含 Design 宏日志及两轮全量日志） |
| 冻结样本一致性 | 门禁前后 `tools/mission/check-samples.ps1` 均通过（575 文件全量一致） |

## 性能实测（`ams7999_0001`，61.27 MB，`--release` 五轮交替）

测试环境：32 逻辑核 Windows（`System.Diagnostics.Process` 实测单次 CLI 进程墙钟耗时、CPU 时间 `TotalProcessorTime` 及 `PeakWorkingSet64`）；第五轮重写产物 `12 597 248` B 再经 `compare-db` 验证得 `total_diffs = 0`（34 705 / 34 705 元素，632 541 属性行，30 638 / 30 638 边）。

| 指标 | 五轮明细 | 中位数 | 范围 | 判定与限制因素（Limiter） |
|---|---|---:|---|---|
| `dump` 基准墙钟耗时 | `1131.1, 1125.0, 1129.8, 1138.8, 1108.3` ms | **1 129.8 ms** | `1 108.3 – 1 138.8` ms | 单核 CPU 受限（CPU 1 109–1 125 ms，约 98% 单核满载） |
| `dump` 峰值内存 | `18.32, 18.27, 18.27, 18.33, 18.25` MB | **18.27 MB** | `18.25 – 18.33` MB | — |
| 整库重写总耗时（`dump + create + load`） | `2776.0, 2810.0, 2801.8, 2858.8, 2839.8` ms | **2 810.0 ms** | `2 776.0 – 2 858.8` ms | **2.49× `dump`**（≤ 10× 线）；`load` 约 1 661 ms 单核 CPU 受限（CPU 1 609–1 656 ms，约 97% 满载） |
| 整库重写峰值内存 | `195.86, 195.84, 195.85, 195.88, 195.85` MB | **195.85 MB** | `195.84 – 195.88` MB | 远低于 2 GB 上限 |
