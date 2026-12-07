# 取证：NF-4，只改 `CREF` 时 E3D 不刷新属主的 `CLAIM`

日期：2026-12-08
任务：`docs/plans/2026-12-08-project-write-next-steps-plan.md` 的 NF-4
规则：无（本文不坐实 `src/core_rules.rs` 中的规则）

## 背景

原型 D 的两个跨库场景里，对端库的 `CLAIM` 表各差一项：对端元素的属主，E3D 不动，e3d-io 改成本次会话。这里用一个同库场景分开两种解释：是跨库写入特有的，还是只改连接属性就这样。

## 场景

`tools/e3d/parity_cases/project/nf4-cref-claim-same-db`，用 `parity_matrix.ps1` 在 ams8000 一个库里跑。

- setup：在 `EQUI =24384/24776` 下建一个 `NOZZ`（会话 1215）。
- E3D：只执行 `CREF =24384/2500`。
- e3d-io：`set` 同一个 `CREF`。

## 结果（实测）

- 记录差异 0。`CREF` 的写法两边一致。
- `CLAIM` 表里 `EQUI =24384/24776` 这一项：E3D 是 `[0, 1215]`，没动。e3d-io 是 `[0, 1216]`。
- 加上原型 D 的两例，三例都是只改 `CREF`，E3D 都不刷新属主的 `CLAIM`。所以这不是跨库特有的。

## 字典里的线索（实测）

`e3d-descriptor describe` 给出的字典字段里有 `CONNEX`。它为真的属性只有这些：`NOZZ` 的 `CREF`，`TEE` 的 `CREF`，`BRAN` 的 `HREF` 和 `TREF`。

## 推断

E3D 对只动连接属性（`CONNEX` 为真）的改动不刷新属主的 `CLAIM`。三个正例都是 `CREF`。`HREF` 和 `TREF` 没有单独验。

## 修法（没做）

`RecordDraft::own_claim_content_eq`（`src/write/record.rs`）现在只豁免 `CACHID`。要再豁免连接属性。`CREF` 在隐式区，要按名词模板的位置屏蔽对应的字，这个函数现在拿不到模板。这是改写出字节的修复，要评审。
