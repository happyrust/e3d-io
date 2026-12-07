# 取证：结构操作的写出与 E3D 3.1 对拍（A5）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A5；修复 AF-8、AF-9
场景：`tools/e3d/parity_cases/structure/`，起点为冻结样本 `ams8000_0001` 会话 1214

## 场景与结果

| 场景 | PML | 第一次真机（修复前） | 修复后 |
|---|---|---|---|
| `delete-with-members` | `DELETE STRU` 24384/48（下有 14 个后代） | FAIL：E3D 删了整棵子树，e3d-io 只删了 48；e3d-io 侧多 14 个元素，以及 `CLAIM` 12 项、`NAME` 4 项、`TYPEX` 14 项 | PASS |
| `move-primary` | 在 ZONE 24384/47 下 `INCLUDE =24384/24780`（EQUI，带一个 BOX） | FAIL：EQUI 在成员表里的位置不同；E3D 给 EQUI 自己加了 `CACHID [1]` | PASS |
| `move-box` | 在 EQUI 24384/24798 下 `INCLUDE =24384/24777`（BOX） | FAIL：只有成员位置不同 | PASS |
| `reorder` | `REORDER =24384/24780 BEFORE =24384/26482` | FAIL：E3D 重写了 EQUI 24780（新加 `CACHID [1]`），并把它的 `CLAIM` 会话号提到 1215 | PASS |
| `unname` | ZONE 24384/47 执行 `UNNAME` | PASS | PASS |

修复后最终验收：smoke 5/5、attrs 17/17、structure 5/5 全部 PASS，没有未豁免的差异；冻结样本的哈希在每次运行前后都不变。

## 结论

- **`INCLUDE` 把元素放在新属主成员表的最前面**（实测：两个移动场景，E3D 都把元素放在第 0 位）。这是场景文件写错了（原来写的是 `"at": "last"`），不是写入路径的差异。
- **AF-8：`DELETE` 删除整棵子树**（实测）。被删的后代在 `CLAIM`、`NAME`、`TYPEX` 三张表里的条目也一起删掉；`SPAMAP` 两边一致。这回答了计划台账里的问题：`Transaction::delete` 要删整棵子树。引用型成员表（`GROU`）的成员是引用，不是后代，不会被删（这条是推断）。
- **AF-9：载体在成员表里换了位置，它自己的 `CACHID` 加 1。** 移到别的属主（`move-primary`）和在原属主里重排（`reorder`）都实测如此。`move-primary` 里 E3D 只重写了两个 ZONE 和这个 EQUI，没有动它下面的 BOX，所以加 1 来自 EQUI 自己的移动。这也回答了 AF-3 场景 n 里分不清的问题。`reorder` 里 `CLAIM` 会话号被提高，是因为载体自身内容变了，按 AF-2 本来就会提高，不需要另外的规则。
- **不是载体的元素被重排时，什么都不加**（推断；`move-box` 移动的 BOX 不是载体，两边也一致）。

## 没有覆盖的

- **STRU 的移动和重排**（比如把 STRU 24384/48 用 `INCLUDE` 移走，或 `REORDER STRU 63`）：e3d-io 在默认的 `SpatialPolicy::Require` 下会拒写。原因是要重算 STRU 下面 SCTN、FRMW 等构件的 SPAMAP 包围盒，而 e3d-io 还算不出结构型材的包围盒。E3D 在 AF-2 的 g 场景里也重写了这些后代。这项留给 A7（分支树与 `SPAMAP`）。
- **SPAMAP 的 `unreachable` 报告**：删除现在会带走整棵子树，所以通过 `Transaction` 已经造不出"祖先被删、后代还留着"的孤儿元素。`tests/write_stage8_spamap_{merge,cli}.rs` 原来测这条路径的部分，改成断言另一边再改后代时会被 562 拒绝。`unreachable` 分支仍保留，用于其他写入者造成的孤儿元素，但已没有测试覆盖。
