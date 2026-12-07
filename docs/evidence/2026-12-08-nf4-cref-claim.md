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
## `HREF` 和 `TREF` 的补验（实测）

场景 `nf4-href-claim-same-db` 和 `nf4-tref-claim-same-db`：setup 建一个 `NOZZ`、一个 `PIPE` 和它下面的 `BRAN`，然后只改 `BRAN` 的 `HREF`（或 `TREF`）指向那个 `NOZZ`。

- `CLAIM` 表里 `BRAN` 自己那一项：E3D 是 `[0, 1215]`，没动。修前 e3d-io 是 `[0, 1216]`。所以 `HREF`、`TREF` 和 `CREF` 一样。
- 另有一个和 `CLAIM` 无关的差异：E3D 手设 `HREF` 时会顺带改 `NOZZ` 和它的 `EQUI`（回写对端）。`e3d-write apply` 的 `set` 不做这件事，那是 `project-apply` 的职责。所以这两个场景修后仍是 FAIL，只是 `CLAIM` 不再差。

## 修复（分支 `nf/claim-ignores-connection-references`）

`src/write/mod.rs` 在给改动分类时，先把旧记录里 `CREF`、`HREF`、`TREF` 的字换成新记录的值再比。这样只动这三个属性的改动和只动 `CACHID` 的改动归为一类，不刷新 `CLAIM`。位置按名词模板找。`CREF` 在 `NOZZ` 上的存储类型码是 4，不是引用表用的 16，所以不能用 `reverse::set_reference`。

修后实测：

| 场景 | 修前 | 修后 |
|---|---|---|
| `d-conn-ph-nozz`（跨库） | 对端库差 `CLAIM` 一项 | 两个库都是 `session-diff` 退出 0 |
| `d-conn-pt-tee`（跨库） | 对端库差 `CLAIM` 一项 | 两个库都是 `session-diff` 退出 0 |
| `nf4-cref-claim-same-db` | FAIL，差 `CLAIM` 一项 | PASS |
| `nf4-href-claim-same-db`、`nf4-tref-claim-same-db` | 差 `CLAIM` 一项和回写对端 | 只剩回写对端那一处 |

离线测试 749 过，0 失败。

没有证明的：

- 只处理属性在隐式区、记录是 `wide` 布局的情况。显式流里的连接属性没有见过，遇到时仍按有改动处理。
- 按属性名判，没有读字典的 `CONNEX` 标志。标志为真的属性目前只见到这三个。
- 没有加离线单测。
