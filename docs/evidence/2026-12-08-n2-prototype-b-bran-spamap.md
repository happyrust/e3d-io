# 取证：原型 B，空 `BRAN` 与含 `FTUB` / `ELBO` `BRAN` 的 `SPAMAP` 11 字对拍

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N2，原型 B
规则：仅作 `--rules confirmed` 核验（无未坐实规则触发，未改 `src/core_rules.rs`）

## 环境

| 项 | 值 |
|---|---|
| e3d-io HEAD | `3908e3a`（`wp/project-write-next`） |
| 样本 | `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`（冻结样本，575 个文件完整） |
| E3D | `E:\reverse\e3d\shadow_e3d31_gen_model_test`，经 gen-model 的 `run_ams_c_entrymacro.bat` 启动 |
| 对拍 | `pwsh -File tools/e3d/project_parity.ps1 -Case tools/e3d/project_parity_cases/<场景> -Scratch D:\e3dio-parity-n2` |
| e3d-io 一侧 | `e3d-write project-apply`（沙箱单根） |

两个场景 E3D 均以退出码 `0` 正常结束，PML 错误数均为 `0`，在 `ams7999_0001` 上写出会话 `243`。`project-apply` 退出码均为 `0`。冻结样本哈希由脚本在跑前跑后核对一致。

## 1. 场景

| 场景 | 做什么 | 库 | 父节点与规格 | 成员 |
|---|---|---|---|---|
| `b-empty-bran-spamap` | 在存量 `PIPE =24383/66458` 下新建空 `BRAN /E3DIO-N2-B-EMPTY` | `ams7999` | `PSPE =13245/838763`（`/UAC1`）、`HSTU =13245/838807`（65mm） | 0 |
| `b-fitted-bran-spamap` | 同上，新建 `BRAN /E3DIO-N2-B-FITTED` 并插 1 个 `ELBO /E3DIO-N2-B-ELBO` | `ams7999` | `SPRE =13245/838941`（`/UAC1/CPE00508:EL,65,65`）、`LSTU =13245/838807` | `ELBO`（`ARRI 1`、`LEAV 2`）+ 首/尾隐含直管（`FTUB`） |

## 2. `SPAMAP` 11 字逐字对照（实测）

`e3d-descriptor spamap` 从 E3D 与 e3d-io 各自写出的 `ams7999_0001`（会话 `243`）读出的全部新建条目如下。两个场景中 `session-diff` 的 `SPAMAP` 表均报告 `diffs = 0`、`unexempted = 0`。

### `b-empty-bran-spamap`（表条目总数 23892 / 23892）

| 元素 | 侧 | key0..3 | box min (x, y, z) | box max (x, y, z) | flags |
|---|---|---|---|---|---|
| `BRAN 24383/101743`（`k=1`，Head `FTUB`） | E3D 3.1 | `[1399959587, 24383, 101743, 1]` | `[100000, 93048, 4294926883]` | `[120000, 93778, 4294927613]` | `2` |
| `BRAN 24383/101743`（`k=1`，Head `FTUB`） | e3d-io | `[1399959587, 24383, 101743, 1]` | `[100000, 93048, 4294926883]` | `[120000, 93778, 4294927613]` | `2` |

### `b-fitted-bran-spamap`（表条目总数 23893 / 23893）

| 元素 | 侧 | key0..3 | box min (x, y, z) | box max (x, y, z) | flags |
|---|---|---|---|---|---|
| `BRAN 24383/101743`（`k=1`，Head `FTUB`） | E3D 3.1 | `[1399959587, 24383, 101743, 1]` | `[100000, 93048, 4294926883]` | `[107050, 93778, 4294927613]` | `2` |
| `BRAN 24383/101743`（`k=1`，Head `FTUB`） | e3d-io | `[1399959587, 24383, 101743, 1]` | `[100000, 93048, 4294926883]` | `[107050, 93778, 4294927613]` | `2` |
| `ELBO 24383/101744`（`k=0`，`ELBO` + Leave `FTUB`） | E3D 3.1 | `[1399959587, 24383, 101744, 0]` | `[107050, 93048, 4294926883]` | `[108365, 94363, 4294927613]` | `2` |
| `ELBO 24383/101744`（`k=0`，`ELBO` + Leave `FTUB`） | e3d-io | `[1399959587, 24383, 101744, 0]` | `[107050, 93048, 4294926883]` | `[108365, 94363, 4294927613]` | `2` |

结论：空 `BRAN`、含 `FTUB` + `ELBO` `BRAN` 的 `SPAMAP` 11 个字与 E3D 3.1 **逐字完全一致**。

## 3. `e3d-descriptor spamap-check --rules confirmed`（实测）

对两条链路写出的 `ams7999_0001` 分别运行 `spamap-check --rules confirmed`（挂载 `/ALL` 全量 6 个 `CATA` 库，`--schema schema\e3d31`）：

| 范围 | 侧 | `authored` | `entries` | `counterexamples` | `misses` | `waiting` | 说明 |
|---|---|---:|---:|---:|---|---|---|
| `b-empty-bran-spamap` `--refno 24383/101743` | E3D / e3d-io | 1 | 1 | 0 | `[]` | 0 | `head` `1/1`、`entries_k` `1/1`、`coverage` `1/1`、`flags` `1/1`、`key0` `1/1` |
| `b-fitted-bran-spamap` `--refno 24383/101743` | E3D / e3d-io | 2 | 2 | 0 | `[]` | 0 | `head` `1/1`、`member_built_in` `1/1`、`tube` `1/1`、`entries_k` `2/2`、`coverage` `2/2`、`flags` `2/2`、`key0` `2/2` |
| `b-fitted-bran-spamap` 全库会话 `243` | E3D / e3d-io | - | 23893 | 0 | `[]` | 4740（存量旧记录 `unconfirmed:spamap.flags`） | 仅存量旧元素有待定项，本次新建无待定项、无反例 |

## 4. `session-diff` 中的非 `SPAMAP` 附带发现（实测）

`base`、`elements`、`table`、`page1` 在两个场景下均为 `0/0`。仅有以下记录级未豁免差异：

| 场景 | 元素 | 差异键 | E3D 3.1 | e3d-io | 归类与说明 |
|---|---|---|---|---|---|
| `b-empty-bran-spamap` | `BRAN 24383/101743` | `explicit:CACHID` 与 `header:10` | 写 `[3072, 20765113]`，`header:10 = 537788416` | 未写（`null`），`header:10 = 537739264` | 新观察：空 `BRAN` 下 E3D 写了 `CACHID`，而在 `b-fitted-bran-spamap` 同一父 `PIPE` 下新建带成员 `BRAN` 时记录 0 差异；成因尚未查 |
| `b-fitted-bran-spamap` | `ELBO 24383/101744` | `explicit:DELDSG` | `[3072, 914199]`（`FALS`，继承自属主） | `[3072, 3571404]`（`FALSE` 名词缺省） | NF-1 延伸：`create_branch` 目前只从 `PIPE` 向 `BRAN` 继承 15 个属性，未向 `BRAN` 子元件（如 `ELBO`）继续继承 `DELDSG` 等属性 |

## 没有证明的

- 仅覆盖单 `ELBO` 65mm（`/UAC1`）与空 `BRAN`；未覆盖带多个管件、`TEE`/`OLET`/`VALV` 或需 `member_given`（`G` 坐标盒）成员的分支。
- `b-empty-bran-spamap` 中 E3D 写入 `CACHID` 而 `b-fitted-bran-spamap` 未产生该差异的具体触发条件未分析 `core.dll`。

## 5. `ELBO DELDSG` 继承修后复跑（分支 `wp/project-write-next`）

改动在 `src/write/project.rs` 的 `ProjectContext::create_branch` 成员创建循环与 `tests/project_write.rs`（`create_branch_copies_deldsg_to_created_members`）：

- 若父 `PIPE` 继承集中包含 `DELDSG` 且新成员模板支持该属性，则将该值写入新建成员（`UnknownAttribute` 忽略）。

实测结果：

- 真机对拍 `project_parity.ps1 -Case tools/e3d/project_parity_cases/b-fitted-bran-spamap -Scratch D:\e3dio-parity-w3-b`：退出码 `0`，`ams7999_0001`（会话 `243/243`）报告 `base 0/0`、`elements 0/0`、`record 0/0`、`table 0/0`、`page1 0/0`（零差异、零未豁免差异）。
- `b-empty-bran-spamap` 上的 `explicit:CACHID = [3072, 20765113]` 按 W3 决策保留为未建模待查项，不加启发式规则。

