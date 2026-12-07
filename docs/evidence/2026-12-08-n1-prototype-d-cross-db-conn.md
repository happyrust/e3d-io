# 取证：原型 D，跨库 `CONN PH TO /NOZZ` 与 `CONN PT TO /TEE`

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 N1，原型 D
规则：无（本文不坐实 `src/core_rules.rs` 中的规则；发现的差异列为 NF 项）

## 环境

| 项 | 值 |
|---|---|
| e3d-io HEAD | `41779d9` |
| 样本 | `D:\work\plant-code\e3d-io-samples\AvevaMarineSample`（冻结样本） |
| E3D | `E:\reverse\e3d\shadow_e3d31_gen_model_test`，经 gen-model 的 `run_ams_c_entrymacro.bat` 起 |
| 对拍 | `pwsh -File tools/e3d/project_parity.ps1 -Case tools/e3d/project_parity_cases/<场景>`（新脚本） |
| e3d-io 一侧 | `e3d-write project-apply`，只给沙箱一个根 |

`project_parity.ps1` 做两份工程沙箱。E3D 在一份上跑宏并 `SAVEWORK`，`project-apply` 在另一份上做同一件事。然后对 `dbs.txt` 里的每个库跑一次 `session-diff`。冻结样本的哈希在跑前跑后各核一次。

## 1. 场景

| 场景 | 做什么 | 本库 | 对端库 |
|---|---|---|---|
| `d-conn-ph-nozz` | `PIPE =24383/66458` 下 `NEW BRAN`，`CONN PH TO =24381/57710`，尾端手设 | ams7999 | ams7997（`NOZZ`） |
| `d-conn-pt-tee` | 同一个 `PIPE` 下 `NEW BRAN`，头端手设，`CONN PT TO =24381/179315` | ams7999 | ams7997（`TEE`） |

两个场景 E3D 都没有 PML 错误，都在两个库里各写了一个会话（ams7999 的 243，ams7997 的 524）。`project-apply` 退出码 0，报告里有一条对端提交（dbno 7997）。

## 2. 相同的部分（实测）

- 连接端的属性逐字相同。`d-conn-ph-nozz` 里新 `BRAN` 的头端属性没有任何差异，包括 `HSTU`。`d-conn-pt-tee` 里尾端属性没有任何差异。
- 对端元素的记录逐字相同。两个场景在 ams7997 里的记录差异都是 0，即 `NOZZ` 和 `TEE` 被写的 `CREF` 一致。
- 成员表元素集合、基线页、页 1 都没有未豁免差异。
- `SPAMAP` 表在两个库里都没有差异。

## 3. 不同的部分（实测）

| 差异 | 场景 | E3D | e3d-io | 归类 |
|---|---|---|---|---|
| `PIPE` 的 `members:order` | 两个 | 新 `BRAN` 在第 0 位 | 在第 2 位（排最后） | NF-3 |
| `BRAN` 的 `DELDSG`、`DSCO`、`DUTY`、`INSC`、`PTSP`，连带格式字 | 两个 | 抄父 `PIPE` 的值 | 名词缺省值或不写 | NF-1 |
| 对端库 `CLAIM` 表里对端元素属主那一项 | 两个 | 值不变（`[0, 65]`、`[0, 69]`） | 改成本次会话（`[0, 524]`） | NF-4 |
| `BRAN` 的 `HSTU`（隐式区 58、59 字，连带 `HSTU` 引用表） | `d-conn-pt-tee` | 不写 | 写 `13245/838807` | 场景不等价，见下 |

`HSTU` 那一条不算写路径的错。头端手设时，`project-apply` 会按 `PSPE` 给头端选管子规格。宏里只设了 `HPOS`、`HDIR`、`HBOR`、`HCON`，没有选管子规格。头端用 `CONN` 连接时 E3D 自己写 `HSTU`，两边一致。

## 4. E3D 拒绝的一次

实测。第一次选的 `TEE =24381/47004` 被 E3D 拒绝：`(7,40) Cannot find a P-point of an adjacent element to connect to.` 这个 `TEE` 自己设了 `ARRI` 和 `LEAV`。同一操作 `project-apply --dry-run` 也失败，但理由不同，说的是目录库没有挂载。两边都拒绝，理由没有对上，没有继续查。

## 5. 对写路径的影响

| 编号 | 差异 | 要定的 |
|---|---|---|
| NF-1 | 新建成员不继承属主的属性 | 见原型 A 的证据文档 |
| NF-3 | `create_branch` 把新 `BRAN` 排在成员表最后，E3D 在 `PIPE` 上 `NEW BRAN` 排第一 | 默认位置改不改，或者给操作加位置参数 |
| NF-4 | 对端库 `CLAIM` 表里对端元素属主的项被 e3d-io 改写 | E3D 不动这一项，e3d-io 要跟上 |

## 没有证明的

- 只验了一个 `NOZZ` 和一个 `TEE`，都是 `wide` 布局。AMS 里没有 `compact` 的对端。
- 带管件成员的 `BRAN` 没有验，那是原型 B。
- NF-4 只看到现象。`CLAIM` 表这一项的含义和 E3D 何时改它，没有查。
- 第 4 节两边拒绝理由不同，没有查。
## 6. 修后复跑（分支 `nf/branch-first-and-pipe-attributes`）

改动在 `src/write/project.rs` 的 `create_branch`：

- 新 `BRAN` 排在成员表第一位（NF-3）。
- 从父 `PIPE` 抄 14 个属性，`PSPE` 原来就抄（NF-1 的项目路径部分）。
- `NAME` 在抄完之后再写，和 E3D 记录里的顺序一致。

实测结果：

| 场景 | 本库 ams7999 | 对端库 ams7997 |
|---|---|---|
| `d-conn-ph-nozz` | `session-diff` 退出 0，零差异 | 只剩 `CLAIM` 那一项（NF-4） |
| `d-conn-pt-tee` | `session-diff` 退出 0，零差异 | 只剩 `CLAIM` 那一项（NF-4） |

- `d-conn-pt-tee` 的宏补了一行 `HSTU =13245/838807`，让 E3D 和 `project-apply` 选同一个头端管子规格。不补这一行时只差 `HSTU`。
- 离线测试 `cargo test --lib --bin e3d-write --test project_write --test project_write_cli`：749 过，0 失败，2 忽略。

没有证明的：

- 四个文本属性的先后（`DUTY`、`INSC`、`DSCO`、`PTSP`）只在一个 `PIPE` 上见过。我先试了「按父记录里的顺序抄」，真机对拍否定了它：父 `PIPE` 里是 `DUTY`、`DSCO`、`PTSP`、`INSC`。现在用的是 E3D 记录里见到的顺序。
- `e3d-write apply` 的 `insert` 没有改，`tools/e3d/parity_cases/project/` 的 4 个场景仍是 FAIL。
- NF-4 没有修。
- 没有加离线单测，靠这两个真机场景验。
