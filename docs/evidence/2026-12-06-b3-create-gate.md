# 取证：B3 真机门禁，e3d-io 建的空库顶替 MDB 里的现成 DESI 库

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` §4 B3 的 live 一框
门禁：`tools/e3d/create_gate.ps1`（本次改写），起点 `fd5919e4d7844a43f1a9bbb28f5350c3a9e3af25`

## 做法

用户 2026-12-06 定：QB3 不走 ADMIN（本机 ADMIN 的 `CREATE DB`、`ADD`、`REVERT` 等修改命令一律报 `(47,15)`，见 `docs/evidence/2026-12-06-core-dll-db-create.md`），改为顶替项目里一本已经在 MDB 里的 DESI 库：系统库里这本库的名字、DBNO、文件号、所属 MDB 都不动，只换文件。

1. 冻结样本 `AvevaMarineSample` 拷成 `D:\e3dio-b3\project\AvevaMarineSample`（不含 `amspic`、`amsdrg`），前后跑 `tools/mission/check-samples.ps1`。
2. `e3d-mdb declare` 读副本的 `amssys`：`/ALL` 的第 0 项是 `*ACCOM/DESI`，DBNO 1112，DESI，可写，文件 `ams000\ams1112_0001`。
3. 原文件留底，`e3d-write create --dbno 1112 --sub-type 1` 写出 20 480 B 的新库，覆盖副本里的 `ams1112_0001`。
4. 真 E3D 3.1 Design（gen-model 的 `l3_suite --check-driver`，MDB `/ALL`）：`=9304/0`（DBNO 1112 的 WORLD），`Q MEM`，`NEW SITE /E3DIO-B3-GATE`，`SAVEWORK`，`Q SESSION`。
5. e3d-io 读回：`e3d-descriptor sessions` 与 `e3d-descriptor diff --from 2 --to 3 --content on`；Design 一半的日志里扫 E3D 错误码 `(n,m)`。

## 结果：PASS

| 判定 | 结果 |
|---|---|
| 库在 MDB 里 | `*ACCOM/DESI`，DBNO 1112，`/ALL` 第 0 项，DESI，可写 |
| 顶替 | 原文件 21391360 B，SHA-256 `A30A131F39994F626241FF971B37C52EB6929A97758801C40C52D61A28885056`；e3d-io 的文件 20480 B，SHA-256 `7AFDBDE84F3E155B6010ADC4A75AB3799E20284B085D0C3E1A305419EF3D2E31` |
| `Q MEM` 看到 WORLD | `B3-WORLD =9304/0 WORL /*`；`Q MEM` 列出 49 个成员（`/ALL` 里各库 WORLD 下的 SITE、APPLDW、TPWL，E3D 把同一 MDB 的 WORLD 合成一个看） |
| `NEW SITE` 与 `SAVEWORK` | `B3-NEW =17496/1 SITE`、`B3-SAVED`；`Q SESSION`：`Db ACCOM/DESI, number 1112 ... Last saved session number 3` |
| E3D 自己退出 | 是，写了 reason 15 的退出会话 4（`Saving Meta Data.`），没有被强杀 |
| e3d-io 读回 | 会话 1、2（e3d-io 写的）、3（`dpc`，`Default session comment`，RUNUM 4）、4（reason 15）；会话 2→3 共 3 处改动：插入 SITE `17496/1`（属主 `9304/0`，`NAME /E3DIO-B3-GATE`），WORL `9304/0` 的成员表加了它，MNUM `9304/1` 新增 `MAPCSV`、`MAPEXS` |
| E3D 错误码 | 0 行（Design 宏日志、driver 日志、`l3_suite` 输出） |
| 冻结样本 | 门禁前后全哈希不变 |

文件由 20 480 B 长到 69 632 B（34 页）。

## 看到的、对后续有用的

- **新元素进了第二个 extent。** e3d-io 建的库页 1 没有桶条目。E3D 在 WORLD 下建 SITE 时没有用主 extent（`9304`），而是开了 extent 2：refno `17496/1`（`17496 = 1112 | 2 << 13`），页 1 多了一条 `(17496, 4, 0)`，页 0 字 12 `NXTBKT` 由 2 变 3，MNUM 写入 `MAPEXS [1, 2]` 与 `MAPCSV`（18 个字，三个一组：`7000,1,274, 6890,1,280, 5052,1,190, 5053,1,134, 7351,1,116, 5054,1,48`，含义未查）。e3d-io 的 `Transaction` 对「页 1 不列任何 extent」的库沿用主 extent（AF-10 的规则），所以在 e3d-io 建的空库上直接插入，会与 E3D 分开。B4 往新库里灌元素前要先定这一条。
- 字 15（B1 推断的「主 extent 下一个 word1」）仍是 2，与「主 extent 没有再发号」一致。
- MNUM 的 `MAPCSV` 列出的是本项目其它几本库的 DBNO（7000、6890、5052、5053、7351、5054），像是 E3D 在第一次写这本库时记下的 MDB 相关信息，没有查证。

## 没有验证的

- 「ADMIN 建的同号空库」这一步（用户定为不再追）。顶替的是一本已有的库，系统库里它的记录不是 `CREATE DB` 新写的。
- `ACCESS` 只覆盖了 Multiwrite（`*ACCOM/DESI` 原文件页 0 的 `ACCMOD` 也是 1）。
- 顶替后其它库指向 DBNO 1112 原元素的引用全部悬空；本次 Design 会话里没有报错，没有专门检查。

## 复现

```powershell
pwsh -NoProfile -File tools/e3d/create_gate.ps1 -Keep
```

先拿构建锁、再拿真机锁（`setup-notes/e3d-io-write-coordination.md`）。结果在 `D:\e3dio-b3\results.json`，日志在 `D:\e3dio-b3\out\design\`；本次的副本跑完已删。
