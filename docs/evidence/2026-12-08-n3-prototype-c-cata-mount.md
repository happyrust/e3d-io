# 取证：原型 C，`CATA` 全量挂载与按引用惰性挂载对比

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N3，原型 C
探针：`examples/cata_mount_bench.rs`（`--release` 构建）

## 1. 测试设计（对照 `benchmark-checklist`）

- **比较目标**：在 `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`（`AMS /ALL`，声明 6 个 `CATA` 库：`ams7000`、`ams6890`、`ams5052`、`ams5053`、`ams7351`、`ams5054`）上完成同一业务操作：解析 `/UAC1`、选型 `65mm` `HSTU` 与 `65mm` `STYP=ELA` `ELBO`、挂载写侧 `CatalogueSource` 并读取两件管件的 `CATR -> SCOM.PARA`。
- **变量隔离**：两条路径均关闭 `Dictionary::from_pack`（`config.load_dictionary = false`），排除词典加载对挂载测量的干扰。说明：默认开启 `load_dictionary = true` 时，`ProjectContext::open` 的 `open_ms` 实测约为 `206 ms`。
- **主机负载**：`AMD Ryzen 9 7950X 16-Core Processor`（16 物理核 / 32 逻辑核），采集时 CPU 负载约 `12%`。
- **运行方式**：预热各 1 次后，以独立释放子进程按 `eager, lazy` 交替运行各 **5 次**。峰值工作集由进程退出前通过 `K32GetProcessMemoryInfo` 实测 `PeakWorkingSetSize`。

## 2. 实测数据（5 次交替运行）

| 策略 | 总耗时中位数 (ms) | 总耗时范围 (ms) | 进程墙钟中位数 (ms) | 峰值内存中位数 (MiB) | `CATA` 挂载数（open / spatial） | 错误数 |
|---|---:|---:|---:|---:|---|---:|
| `eager`（现行全量挂载） | `54.18` | `51.74..61.28` | `69.24` | `26.57` | `6 / 6` | `0` |
| `lazy`（按需惰性挂载） | `28.79` | `27.34..29.67` | `41.25` | `20.66` | `1 / 1`（`ams6890` + `ams7000`） | `0` |

分阶段耗时拆解（中位数，ms）：

| 阶段 | `eager` | `lazy` | 差值 |
|---|---:|---:|---:|
| 扫描 + MDB 绑定 + 打开阶段（`open_ms` / `bind_ms`） | `40.05`（range `38.70..47.61`） | `27.64`（range `25.70..28.45`） | `-12.41` |
| `SPEC` 查找与选型（`select_ms`） | `0.91` | `1.26` | `+0.35` |
| 写侧 `CatalogueSource` 挂载 + `SCOM.PARA` 读取（`spatial_ms`） | `12.37`（range `12.03..13.22`） | `0.47`（range `0.42..0.48`） | `-11.90`（`~26x` 加速） |

正确性核对（每次均校验一致）：`uac1 = 13245/838763`，`hstu_spco = 13245/838807`，`hstu_catr = 15192/336437`（`PARA` len `3`），`elbo_spco = 13245/838941`，`elbo_catr = 15192/338274`（`PARA` len `5`）。

## 3. 瓶颈分析与端到端占比

1. **为什么 `lazy` 没有快到 5 倍（Limiter）**：实测 `lazy` 中有 `27.64 ms`（占 `96%`）花在 `bind_ms`（根目录扫描 `scan_roots`、读取 `amssys` MDB `CURD`、解析 `attlib`、`catvir.dat`），这部分在关闭词典与全量挂载后成为主导上限。
2. **现行路径差值的构成说明（含 `attlib.dat` 重复解析混淆因素）**：`eager` 沿用生产路径，共解析 `attlib.dat` 3 次（`open_db_set`、`ProjectContext::open` 内置 `CatalogueSource::new`、写侧独立 `CatalogueSource::new`），并挂载 2 遍全部 6 个 `CATA` 库（其中 `ams7351_0001` 达 `1.24 GB`）；而 `lazy` 在进程内仅解析 `attlib.dat` 1 次并通过 `CatalogueSource::new_with_attlib` 共享 `Arc<AttlibData>`。因此实测的约 `25.4 ms`（`12.4 ms + 11.9 ms`）与 `5.91 MiB` 峰值工作集差值同时包含「少挂 4–5 个 CATA 库」与「省去 2 次 `attlib.dat` 解析」两部分，证据报告未单独拆出全量挂载 + `new_with_attlib` 对照组的纯差值。
3. **端到端占比**：如果保持 `load_dictionary = true`（`~206 ms`）并包含实际 `create_branch` 会话写盘，这部分挂载与解析合计约占 `open + tx` 总耗时的 `10%~12%`。

## 4. 未挂载外部库时的报错（实测）

通过 `cata_mount_bench --mode probe-unmounted` 仅挂载 `ams6890_0001`（`dbno=6890`），不挂载 `ams7000_0001`（`dbno=7000`），向 `CatalogueSource::element` 查询 `CATR = 15192/336437` 与未知库号 `9999/1`：

- `Display`（外部未挂载库）：`13245/838807: CATR = 15192/336437 is unreachable: database 7000 is not mounted`
- `Debug`（外部未挂载库）：`CatalogueUnreachable { element: RefNo(13245/838807, dbno=5053), attr: "CATR", value: RefNo(15192/336437, dbno=7000), cause: NotMounted { dbno: 7000 } }`
- `Display`（未知库号）：`13245/838807: SPRE = 9999/1 is unreachable: database 1807 is not mounted`

## 5. 结论

- 结论（实测）：惰性挂载明显快于现行全量挂载（中位数 `28.79 ms` vs `54.18 ms`，快 `1.88x`；写侧 `CatalogueSource` 单独挂载快 `~26x`；峰值工作集低 `~5.91 MiB`），未触发「慢于基线 2 倍以上就不换」的否决线。
- 不过现行代码每轮额外损失仅约 `25 ms / 5.9 MiB`；是否在 W3 改写路径，或优先保留 `eager` 等后续统一按 `dbno` 缓存再切 lazy，交由 W3 计划决策决定（本阶段不改 `src/write/`）。
