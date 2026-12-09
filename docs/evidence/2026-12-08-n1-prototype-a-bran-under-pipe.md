# 取证：原型 A，在存量 `PIPE` 下新建 `BRAN`

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N1，原型 A
规则：无（本文不坐实 `src/core_rules.rs` 中的规则；发现的差异列为 NF 项）

## 环境

| 项 | 值 |
|---|---|
| e3d-io HEAD | `e292f7d` |
| 样本 | `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`（冻结样本，449 个库文件） |
| E3D | `E:\reverse\e3d\shadow_e3d31_gen_model_test` |
| 驱动 | gen-model `target\pbs-acc\release\l3_suite.exe`（2026-11-08 构建） |
| 对拍 | `pwsh -File tools/e3d/parity_matrix.ps1 -Cases tools/e3d/parity_cases/project -Scratch D:\e3dio-parity-n1 -L3Exe <上面的驱动>` |
| e3d-io 一侧 | `e3d-write apply`（单库事务），不是 `project-apply` |

每个场景 E3D 都自己正常退出，并写了原因 15 的退出会话。冻结样本的哈希由脚本在跑前跑后各核一次。

## 1. AMS 样本里没有 `compact` 布局的 `PIPE`、`NOZZ`、`TEE`

实测。新增的只读普查 `examples/layout_census.rs` 按格式字（隐式区第 10 字）判布局，与 `Transaction::layout_of` 同一判法。

```text
cargo run --release --example layout_census -- D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000
TOTAL files=449 skipped=0  PIPE wide=978  NOZZ wide=749  TEE wide=491  compact=0
```

结论：原型 A 的 `compact` 一支在 AMS 上没有样本，做不了。写路径拒绝改写 `compact` 记录这条规则，在 AMS 上不会被这三种元素触发。别的工程没有普查。

## 2. 在 E3D 写的 `wide` `PIPE` 下 `NEW BRAN`

实测。两个场景的父 `PIPE` 都是样本里 E3D 自己写的。

| 场景 | 父 `PIPE` | 已有成员 | 结果 | 未豁免差异 |
|---|---|---:|---|---:|
| `a-wide-pipe-1-member` | `/1RX-3AH0`（`=24384/2499`） | 1 | FAIL | 3 |
| `a-wide-pipe-20-members` | `/1RX-3051`（`=24384/2528`） | 20 | FAIL | 3 |

- 成员表、页 0、基线、表、页 1 都没有未豁免差异。新 `BRAN` 排在成员表第一位，两边一致。父 `PIPE` 的记录没有差异。
- 3 条差异都在新 `BRAN` 的记录上：隐式区第 69、70 字（`PSPE`）和显式属性 `DELDSG`。
- E3D 写的值等于父 `PIPE` 的值。`/1RX-3AH0` 的 `PSPE` 是 `=13244/109359`，`DELDSG` 是 `FALS`；E3D 的新 `BRAN` 是 `13244`、`109359` 和 `914199`（`FALS` 的哈希）。e3d-io 写的是 `0`、`0` 和 `3571404`（`FALSE` 的哈希，名词缺省值）。

## 3. E3D 把父 `PIPE` 的哪些属性抄给新 `BRAN`

实测。场景 `a-pipe-cascade-observe`：setup 建一个 `PIPE`，带 17 个非缺省属性。E3D 在它下面 `NEW BRAN`。e3d-io 一侧只设 `NAME`，所以 E3D 抄过去的每个属性都成为一条差异。

| 属性 | `PIPE` 上的值 | 新 `BRAN` 上 E3D 写了吗 | 差异键 |
|---|---|---|---|
| `PSPE` | `=13244/109359` | 写了 | `implicit:69`、`implicit:70` |
| `ISPE` | `=13244/109359` | 写了 | `implicit:71`、`implicit:72`，另有 `ISPE` 引用表多一项 |
| `TSPE` | `=13244/109359` | 写了 | `implicit:73`、`implicit:74` |
| `BUIL`、`SHOP` | `true`、`true` | 写了 | `implicit:12` 为 3 |
| `LNTP` | `ABCD` | 写了 | `implicit:51` 为 612415 |
| `TEMP` | 123 | 写了 | `implicit:54` |
| `PRES` | 4.5 | 写了 | `implicit:56` |
| `CCEN`、`CCLA` | 7、8 | 写了 | `implicit:60`、`implicit:61` |
| `DELDSG` | `TRUE` | 写了 | `explicit:DELDSG` |
| `DSCO`、`DUTY`、`INSC`、`PTSP` | 文本 | 写了 | `explicit:` 各一条 |
| `TPRESS` | 6.5 | 没写 | 无差异 |
| `PLANU` | 文本 | 没写 | 无差异 |

15 个抄了，2 个没抄。`BUIL` 与 `SHOP` 共用一个字，两位都置上这一点是推断，没有单独拆开验。格式字（`header:10`）和会话页第 222 字也不同，是多写了属性带来的。

对照场景 `a-pipe-cascade-e3d-set`：E3D 自己在 `PIPE` 上设 `TPRESS` 和 `PLANU`，再 `NEW BRAN`。新 `BRAN` 上没有任何差异。所以这两个属性没被抄，不是 e3d-io 的存法造成的。

## 4. 字典的 `CASC` 标志

- 实测。`e3d-descriptor describe` 给出每个属性的字典字段。`PIPE` 与 `BRAN` 共有且 `CASC` 为真的属性有 23 个：`BUIL` `CASR` `CCEN` `CCLA` `DELDSG` `DSCO` `DUTY` `FLUR` `INPRTR` `INSC` `ISPE` `LNTP` `MATR` `OUPRTR` `PLANU` `PRES` `PSPE` `PTSP` `SHOP` `SLOREF` `TEMP` `TPRESS` `TSPE`。
- 实测。抄了的 15 个都在这 23 个里。`TPRESS` 和 `PLANU` 也在里面，却没被抄。在这 17 个属性上，没有哪个字典字段能把抄了的和没抄的分开。
- 推断。`CASC` 为真是被抄的必要条件，不是充分条件。
- 实测。`core.dll` 里读这个字段的函数是 `DB_Attribute::casc(void)`，地址 `0x58cf160`。谁调用它、判据是什么，没有读。
- 没测的 6 个：`CASR` `FLUR` `INPRTR` `MATR` `OUPRTR` `SLOREF`。它们要有效的引用目标。

## 5. 附带发现：同一会话里新设的显式属性的顺序

实测，场景 `a-pipe-cascade-e3d-set`。E3D 先设 `TPRESS` 再设 `PLANU`，记录里的顺序是 `TPRESS`、`PLANU`。e3d-io 写成 `PLANU`、`TPRESS`。这是该场景唯一一条未豁免差异。

## 6. 对写路径的影响

| 编号 | 差异 | 现状 |
|---|---|---|
| NF-1 | 新建成员不继承属主的属性 | `e3d-write apply` 的 `insert` 一个都不继承。`project-apply` 的 `create_branch` 只继承 `PSPE`（`src/write/project.rs` 549 到 551 行） |
| NF-2 | 同一会话新设的多个显式属性顺序与 E3D 不同 | 见第 5 节 |

NF-1 的范围要先定：这里只验了 `PIPE` 到 `BRAN`。`CASC` 是字典里的通用标志，别的属主与成员（`EQUI` 到 `NOZZ`、`STRU` 到 `FRMW` 等）很可能同样继承，但没有验。

## 没有证明的

- 原型 D（跨库 `CONN PH TO /NOZZ`、`CONN PT TO /TEE`）没有做。`parity_matrix.ps1` 一次只比一个库，`project-apply` 要工程目录，需要新的对拍脚本。
- `project-apply` 没有和 E3D 对拍过。本文 e3d-io 一侧全是 `e3d-write apply`。
- 被抄属性的完整名单和判据没有坐实，见第 4 节。
- 驱动是 11-08 的旧构建。4 个场景的退出判定都正常，但它没有跟上 12-06 的源码改动。

## 7. NF-2 修后复跑（分支 `wp/project-write-next`）

改动在 `Cargo.toml` 与 `src/write/batch.rs`：

- 在 `src/write/batch.rs` 新增私有有序 JSON AST（`OrderedJson` + `serde::Deserialize`），在不开启全局 `serde_json/preserve_order` 的前提下保持每条 `insert` / `set` 指令里 `"attrs"` 键的原始输入顺序。
- 新增单测 `write::batch::tests::from_json_str_preserves_attr_key_order`。

实测结果：

- 真机对拍 `parity_matrix.ps1 -Cases tools/e3d/parity_cases/project -Only a-pipe-cascade-e3d-set -Scratch D:\e3dio-parity-w3-nf2 -L3Exe D:\work\plant-code\incr-live-20261203\tools\bin\l3_suite.exe`：`PASS`（`session 10/0`、`page0 4/0`、`base 0/0`、`elements 0/0`、`record 0/0`、`table 2/0`、`page1 0/0`），所有未豁免差异清零。

