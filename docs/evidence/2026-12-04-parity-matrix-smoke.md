# 取证：对拍矩阵 5 个冒烟场景的第一次真机运行（A2）

日期：2026-12-04
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A2
规则：无。没有改 `src/`，没有加豁免行。

## 环境

| 项 | 值 |
|---|---|
| E3D | `E:/reverse/e3d/shadow_e3d31_gen_model_test/des.exe`，经 `D:/work/plant-code/old/gen-model/target/debug/l3_suite.exe --check-driver` 驱动 |
| 起点 | 冻结样本 `ams8000_0001`，最新会话 1214，SHA-256 `B866295A…CD56`，两次运行前后都不变 |
| 运行器 | `tools/e3d/parity_matrix.ps1`，场景在 `tools/e3d/parity_cases/smoke/` |
| 比较 | `e3d-descriptor session-diff --page0 --content --exempt-file tools/e3d/parity_exempt.tsv`，豁免表与 `wp/af-fixes` 474baf2 相同 |
| 运行 | 2026-12-04 两次：第一次 57 秒，第二次 58 秒；输出在 `D:/e3dio-parity-matrix/`（第二次）与 `D:/e3dio-parity-matrix-logs/run1/`（第一次的 diff.json） |

## 结果

两次运行未豁免的差异逐条相同。表是第二次的，每格是「不同数/未豁免数」：

| 场景 | 结果 | 秒 | session | page0 | base | elements | record | table | page1 |
|---|---|---|---|---|---|---|---|---|---|
| delete-leaf | FAIL | 11.4 | 8/1 | 1/0 | 1/1 | 0/0 | 1/1 | 0/0 | 0/0 |
| desc | FAIL | 10.8 | 7/0 | 2/0 | 1/1 | 0/0 | 0/0 | 0/0 | 0/0 |
| new-box | FAIL | 10.8 | 8/1 | 4/0 | 1/1 | 0/0 | 1/1 | 2/0 | 0/0 |
| new-equi | PASS | 12.9 | 7/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 |
| rename | FAIL | 10.4 | 9/2 | 2/0 | 0/0 | 0/0 | 1/1 | 2/0 | 0/0 |

第一次的单场景墙钟是 10.4 至 11.6 秒。失败线是单场景 120 秒，没有一个接近。已豁免的 page0 与 table 差异两次不同（1 或 3 处、0 或 2 处），它们是 E3D 退出时的元会话与 DBMETA 认领，A1 的豁免表已经说明过。

两边改动的元素集合在 5 个场景里都相同（elements 0/0），新 BOX 的 refno、隐式区、`POS`、`XLEN` 与插入位置（属主成员表的第一位）都一致。

## 差异逐条

### D1 `CACHID`：真写入差异，归 AF-3

- 场景：delete-leaf、new-box。
- 位置：EQUI `24384/24776` 的记录，`explicit:CACHID`。
- E3D `[3072, 175]`，e3d-io `[3072, 174]`。
- 解读：E3D 改动 EQUI 下的几何（删一个 BOX、新建一个 BOX）时给 EQUI 的 `CACHID` 加 1，e3d-io 不维护它。与 `docs/evidence/2026-12-03-af2-claim-refresh.md` 的 c、h 两个场景一致。另一个任务（AF-3）正在离线查它，这里不修。

### D2 改名时 `NAME` 在显式属性流里的位置：真写入差异，新 AF 候选

- 场景：rename（`=24384/47`，`NAME /E3DIO-RENAMED`）。
- 位置：ZONE `24384/47` 的记录，`explicit:order`。
- E3D：`TYPEX, DESC, FUNC, DUNIO, #642951949, #688051939, NAME`。
- e3d-io：`TYPEX, NAME, DESC, FUNC, DUNIO, #642951949, #688051939`，即起点的顺序。
- 名字的值两边相同，只是先后不同。
- 解读：E3D 改一个已有的 `NAME` 时，把它从原位删掉，追加到显式属性流的末尾；e3d-io 原位改值。desc 场景里 EQUI 的记录两边一致，但这次没有核对 EQUI 起点上有没有 `DESC`，所以「改任何已有的显式属性都会挪到末尾」还是「只有 `NAME` 这样」没有答案。A4（改属性）场景族给每种存储类型改一个已有值，能回答。
- 建议开 AF-4。修之前先取证：在语料里找改过名的元素，看 `NAME` 是否总在末尾；加一个「改一个已有 `DESC`」的对照场景。

### D3 E3D 在起点会话的页上原地写入：不是 e3d-io 的写入差异，是比较器的缺口

- 场景：desc、delete-leaf、new-box（base 1/1），rename（起点退到 1213）。
- desc、delete-leaf、new-box：起点会话 1214 的最后一页 27228（类型 5，第二个头字 7618377，与认领树页相同），E3D 的副本只改了一个字：第 77 字由 0 变成这次运行的 `RUNUM`。两次运行的六个值是 4、5、6 和 9、10、11，与每次会话页第 505 字的 `RUNUM` 逐个相同。e3d-io 的副本这一页没动。
- rename：E3D 在 27229 写了一页新页（类型 5，头字同为 7618377），并把会话 1214 的会话页（27226）第 5 字 `LASTSP` 原地由 27228 改成 27229。会话 1214 的会话页因此两边不同，比较器取不到 1214 作共同起点，退到 1213，比较页 2 至 27216，这些页相同。
- new-equi 没有这样的原地写入。
- 解读：四个有原地写入的场景，E3D 都改了一个 primary 自己的记录（EQUI 的 `DESC` 或 `CACHID`，ZONE 的 `NAME`）；new-equi 只改了 ZONE 的成员表。这与 AF-2 的取证相合：E3D 会话开着时认领它要改的 primary，把自己的写入者编号写进那个 primary 在起点会话认领树里的项。EQUI `24384/24776` 的认领项在会话 1214 自己的页 27228 上，E3D 原地改；ZONE `24384/47` 的认领项（会话 19）在旧会话的页上，E3D 另写一页，并把它算进会话 1214。这是 E3D 会话的状态，e3d-io 不是会话，不持有认领（决策 D2，`RUNUM` 豁免的同一理由），写不出同一个值。
- 这一条不能用豁免表处理：比较器规定共同起点的页不能豁免。要让这类场景能判 PASS，得改比较器，例如在起点比较时让认领树项的第一个字（认领者）按 `RUNUM` 放行，或换取起点的方法。这是 A1 的后续，要评审，不是 AF 修复项。

### D4 会话页上的表根页号：页的分配顺序不同，豁免候选

- 会话页的表目录从第 199 字开始：个数，然后每表三个字（名字哈希、根页号、区号）。这个库里前三个表是 `NAME`（#639374，根页号在第 201 字）、`TYPEX`（第 204 字）、`SPAMAP`（#230902453，第 207 字）。

| 场景 | 字 | 含义 | E3D | e3d-io |
|---|---|---|---|---|
| delete-leaf | 207 | `SPAMAP` 根页号 | 27235 | 27237 |
| new-box | 207 | `SPAMAP` 根页号 | 27236 | 27238 |
| rename | 7 | `INDEX` 根页号 | 27233 | 27232 |
| rename | 201 | `NAME` 根页号 | 27238 | 27237 |

- 三张表的内容两边相同：table 作用域按键值集合比 `NAME`、`TYPEX`、`SPAMAP`、`CLAIM`，未豁免 0 处。
- 解读：两边各自追加的页，先后不同，所以绝对页号不同。豁免表里第 5 字（`LASTSP`）与第 9 字（`CLAIM` 根）就是按这个理由豁免的。rename 的第 7、201 字正好各差 1，是 D3 里 E3D 多写的那一页把它后面的页都推后了一页。
- 没有加豁免行。若要加，三行都要写进 `parity_exempt.tsv` 并引用本文，等评审：第 7 字 `INDEX`，第 201 与第 207 字为表目录的根页号。表目录的位置随表的个数与顺序变，按字号豁免只在表目录相同的库上成立；更稳的做法是比较器按表名比较根页号以外的部分，这也是 A1 的后续。

## 去掉 D3、D4 以后

| 场景 | 剩下的未豁免差异 |
|---|---|
| new-equi | 无（PASS） |
| desc | 无 |
| delete-leaf | D1 `CACHID` |
| new-box | D1 `CACHID` |
| rename | D2 `NAME` 的位置 |

## 没有覆盖的

- E3D 在 rename 里新写的 27229 页是什么结构、会话 1214 的认领树根（第 9 字仍是 27227）是否指向它，没有解码。后续：已解码，27229 是旧认领叶 5158 的拷贝，根 27227 的第 9 字改指它；D3、D4 已由比较器的 `base_writer_claim` 与 `table_root_page` 两类处理，见 `docs/evidence/2026-12-04-comparator-e3d-claims.md`。
- `regression.ps1` 的全量模式有了 `parity` 一段，但这次只跑了离线回归。全量模式现在会在 `parity` 一段失败，原因就是上面四个 FAIL。
