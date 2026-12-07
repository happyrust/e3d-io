# 取证：比对器认出 E3D 在起点上的认领写入，按表比较表根（A1 后续）

日期：2026-12-04
分支：`wp/a1-comparator-e3d-claims`，从 `wp/a2-parity-matrix` 0f50bdf 开出
改动：比较器（`src/session/content_diff.rs`、`src/bin/e3d-descriptor.rs`）与对拍运行器（`tools/e3d/parity_matrix.ps1`、`parity_gate.ps1` 的一行输出）。没有改 `src/write/`，没有加豁免行。全程离线，没有跑 E3D。

起因是 `docs/evidence/2026-12-04-parity-matrix-smoke.md` 的 D3 与 D4：两处差异不是 e3d-io 写错，是比较器的缺口。

## 输入

冒烟第二次运行留下的副本 `D:/e3dio-parity-matrix/<case>/{e3d_db,e3dio_db,diff.json}`，五个场景，先复制到 `D:/e3dio-cmp/saved/` 再用。第一次运行只留了 `diff.json`（`D:/e3dio-parity-matrix-logs/run1/`），没有副本，不能重比。A 边是 E3D，B 边是 e3d-io，两个运行器都这样传。

## 解码：rename 里的 27229 页，desc 等场景里的 27228 页

用 `e3d-descriptor page-words` 逐页对两份副本，页 27217 至 27229：

| 页 | 是什么 | E3D 副本与 e3d-io 副本的差别 |
|---|---|---|
| 27217 至 27225 | 会话 1214 写的记录页和表页 | 无 |
| 27226 | 会话 1214 的会话页 | 只有第 5 字 `LASTSP`：E3D 27229，e3d-io 27228 |
| 27227 | 会话 1214 认领树的根（类型 5，表哈希 7618377，第 1 层；会话页第 9 字指向它，两边都是 27227） | 只有第 9 字，即哨兵槽的子页号：E3D 27229，e3d-io 5158 |
| 27228 | 会话 1214 自己写的认领叶 | 无 |
| 27229 | E3D：认领叶（第 0 层，键 2 字、值 2 字，空 253 字）。e3d-io：自己这次会话的记录页（类型 7），不在起点里 | 不可比 |

E3D 的 27229 与 5158 只差第 17 字：第 2 槽（ZONE `24384/47`）的认领者，5158 上是 0，27229 上是 13，等于 E3D 这次会话第 505 字的 `RUNUM`。5158 本身两边相同，是会话 19 写的旧叶。

所以 rename 里 E3D 做的是：把 ZONE 所在的旧认领叶 5158 拷到起点会话末页之后的 27229，在拷贝上写入自己的认领者编号，把起点认领树的根从 5158 改指 27229，再把起点会话的 `LASTSP` 从 27228 提到 27229。认领树的根（会话页第 9 字）没有换，仍是 27227，改的是根里的子页号。

desc、delete-leaf、new-box 里，EQUI `24384/24776` 的认领项在会话 1214 自己的叶 27228 上，E3D 原地改了第 77 字，即第 17 槽的认领者：0 改成 10、9、11，与三次会话第 505 字的 `RUNUM` 逐个相同。27228 由根 27227 的 `24384/24700` 槽指向，在起点认领树里。new-equi 没有这样的写入。

## 两个新类

### `base_writer_claim`：起点页上 E3D 的认领写入

起点比较（`BaseDiff`）把不同的页分成两类：E3D 的认领写入（`writer_claims`），其余的（`unexplained`）。只有后者算未豁免。一页算认领写入，只能是下面三种之一，而且要逐字符合：

| 种类 | 页 | 只允许的差别 |
|---|---|---|
| `claim_owner` | 起点会话认领树里的叶（按 B 边起点的树走出的页集合） | 槽的认领者字，B 边为 0，A 边等于 A 边被比会话的 `RUNUM`（不为 0）；表头、键、会话字、空闲区都不变 |
| `claim_link` | 起点认领树里的内部页 | 槽的子页号，从树里的一片叶改指起点末页之后的一页；A 边那一页必须是那片叶（按 B 边读）只改了认领者的拷贝，规则同 `claim_owner` |
| `last_page` | 起点会话页 | 只有第 5 字 `LASTSP`，A 边大于 B 边，B 边等于起点末页 |

`claim_link` 与 `last_page` 是同一个动作，要一起成立：所有拷贝页排好序，必须正好是 B 边末页加 1 到 A 边新 `LASTSP` 的每一页。拷贝了却没算进起点，或提了 `LASTSP` 却没有拷贝，两边都退回未豁免。

认领写入只认 A 边。e3d-io 不持有认领，也从不原地写，所以 B 边在起点上的任何改动都是未豁免。A 边被比会话不说 `RUNUM`（或为 0），或起点没有认领树，起点上就什么都不认。

共同起点的选法也跟着改：候选会话页两边相同，或只差 A 边提高了的 `LASTSP`，都可以作起点；起点按 B 边的会话页读，比较范围到 B 边的末页。所以 rename 不再退到 1213，五个场景的起点都是 1214。只差 `LASTSP` 但不符合上表的起点会话页，在起点比较里是未豁免，不会被放过。

`session-diff` 的 `content.base` 现在有 `unexempted_count`（未解释的页数）、`first_unexempted_pages`、`base_writer_claim`（个数）与 `writer_claims`（每页的种类与改动的字）。`summary.scopes.base` 多一个 `base_writer_claim` 计数。

### `table_root_page`：会话页上的表根页号，表的内容相同

两个写入者追加页的先后不同，同一张表的根页号就不同。会话页按字比较时，下面这样的字移出 `unexempted`，放进 `session.table_root_page`（带表名）：

- 表目录里的根页号（第 200 + 3k + 1 字）：两边第 k 项是同一张表，两边都走过这张表，table 作用域里它一处不同都没有（连已豁免的差异都不能有）。两边表目录的项数不同，或第 k 项不是同一张表，就不认，因为字号随位置变。
- 第 7 字，`INDEX` 根：elements 作用域为空，即两边改了同样的元素、做法一样。这样两边索引的 RefNo 集合相同，索引项里剩下的是记录地址，那是摆放位置。

已被豁免表接受的字（第 5、9 字等）留在原处。表内容不同时，根页号的字仍是未豁免。

## 单元测试

`src/session/content_diff.rs` 新增 17 个，全是对着规则的输入输出：

- 认领写入的正例：叶上原地认领（desc 的形状）；拷贝、改指、提 `LASTSP`（rename 的形状）。
- 认领写入的反例：认领者写成别的数；同时改了会话字；不在起点认领树里的页；同样的改动在 B 边（e3d-io 边）；拷贝改了认领者以外的字；只提 `LASTSP` 没有拷贝；拷贝改指了却没算进起点；起点会话页还改了别的字；A 边没有写入者编号。
- 起点选择：只有 A 边提高的 `LASTSP` 能让两份会话页共享起点；降低、B 边提高、多改一字都不行。
- 表根的正例：SPAMAP 根不同而表相同；INDEX 根不同而 elements 为空。
- 表根的反例：表有差异；表只在一边走过或没有报告；表目录顺序不同；INDEX 根不同而 elements 不空。

## 重比：五个场景，改前与改后

命令就是 `parity_matrix.ps1` 第 5 步的那一行：`e3d-descriptor session-diff --input-a e3d_db --session-a 1215 --input-b e3dio_db --session-b 1215 --page0 --content --exempt-file tools/e3d/parity_exempt.tsv`。改前用 0f50bdf 的二进制在保存的副本上重跑，结果与第二次运行保存的 `diff.json` 的 summary 逐项相同。改后用新加的 `parity_matrix.ps1 -RediffOnly D:/e3dio-cmp/saved -Scratch D:/e3dio-cmp/rediff-after`。每格是「不同数/未豁免数」。

改前（0f50bdf）：

| 场景 | 结果 | 起点 | session | page0 | base | elements | record | table | page1 |
|---|---|---|---|---|---|---|---|---|---|
| delete-leaf | FAIL | 1214 | 8/1 | 1/0 | 1/1 | 0/0 | 1/1 | 0/0 | 0/0 |
| desc | FAIL | 1214 | 7/0 | 2/0 | 1/1 | 0/0 | 0/0 | 0/0 | 0/0 |
| new-box | FAIL | 1214 | 8/1 | 4/0 | 1/1 | 0/0 | 1/1 | 2/0 | 0/0 |
| new-equi | PASS | 1214 | 7/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 |
| rename | FAIL | 1213 | 9/2 | 2/0 | 0/0 | 0/0 | 1/1 | 2/0 | 0/0 |

改后（本分支）：

| 场景 | 结果 | 起点 | session | page0 | base | elements | record | table | page1 | 归类而不判失败 |
|---|---|---|---|---|---|---|---|---|---|---|
| delete-leaf | FAIL | 1214 | 8/0 | 1/0 | 1/0 | 0/0 | 1/1 | 0/0 | 0/0 | 27228 `claim_owner`（第 77 字 9/0）；第 207 字 `SPAMAP` 根 |
| desc | PASS | 1214 | 7/0 | 2/0 | 1/0 | 0/0 | 0/0 | 0/0 | 0/0 | 27228 `claim_owner`（第 77 字 10/0） |
| new-box | FAIL | 1214 | 8/0 | 4/0 | 1/0 | 0/0 | 1/1 | 2/0 | 0/0 | 27228 `claim_owner`（第 77 字 11/0）；第 207 字 `SPAMAP` 根 |
| new-equi | PASS | 1214 | 7/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 | 无 |
| rename | FAIL | 1214 | 9/0 | 2/0 | 2/0 | 0/0 | 1/1 | 2/0 | 0/0 | 27226 `last_page`（第 5 字 27229/27228）；27227 `claim_link`（第 9 字 27229/5158）；第 7 字 `INDEX` 根；第 201 字 `NAME` 根 |

改后剩下的未豁免差异：

| 场景 | 剩下的 |
|---|---|
| new-equi | 无（PASS） |
| desc | 无（PASS） |
| delete-leaf | D1：EQUI `24384/24776` 的 `explicit:CACHID`，E3D `[3072, 175]`，e3d-io `[3072, 174]` |
| new-box | D1：同上 |
| rename | D2：ZONE `24384/47` 的 `explicit:order`，`NAME` 在 E3D 里移到末尾 |

这正是冒烟取证里「去掉 D3、D4 以后」那张表。rename 起点改成 1214 以后，record 与 table 两个作用域的结果没有变（record 1/1 仍是 D2，table 2/0 仍是已豁免的 DBMETA、DBMDAT 认领）。

第一次运行没有副本，只能看它的 `diff.json`：未豁免的差异与第二次逐条相同（冒烟取证已说明），已豁免的 page0 与 table 计数不同，是 E3D 退出时的元会话。

## 没有覆盖的

- 实测只有两种形状：认领项在起点会话自己的叶上（原地改），或在根直接指向的旧叶上（拷一片叶、改根里一个子页号）。认领树更深时 E3D 会不会连内部页一起拷、一次会不会拷好几片叶，没有实测；规则允许几片拷贝连号排在起点末页之后，但内部页的拷贝不认，遇到会判失败。
- 认领者在起点上必须是 0。起点上已被别的写入者认领的 primary，E3D 再认领会是什么样，没有实测，按现规则判失败。
- `INDEX` 根是按 elements 作用域判的，没有逐项走两边的索引树。
- 没有跑真机。真机全量 `parity_matrix.ps1` 现在预期 desc、new-equi PASS，delete-leaf、new-box、rename 仍 FAIL，原因是 D1、D2，要等 AF-3、AF-4。
- 没有跑 `regression.ps1` 和 `cargo doc`。

