# 取证：空库上 E3D 第一次插入元素时开新 extent 的规则（TASK-11）

日期：2026-12-07
任务：B3 门禁发现的写出差异（`docs/evidence/2026-12-06-b3-create-gate.md`「新元素进了第二个 extent」）
差异编号：AF-60 到 AF-65
真机场景：`tools/e3d/extent_probe.ps1`（本次新增，顶替方式与 `tools/e3d/create_gate.ps1` 相同）
离线测试草案：`tests/write_stage12_new_extent.rs`（两条测试，`#[ignore]`，等 B4 改分配器后去掉）

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64`（E3D 3.1 的 `core.dll`） |
| Core_IDB SHA-256（首条调用前） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| IDA 版本 | `9.2` |
| HEAD | `63207b1a49f001934d6593bca5978a728bce8427` |
| Core_IDB SHA-256（末条调用后） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| E3D | E3D 3.1 Design（shadow 安装 `E:\reverse\e3d\shadow_e3d31_gen_model_test`，gen-model 的 `l3_suite --check-driver`），项目 `AvevaMarineSample` 的副本，MDB `/ALL` |
| 冻结样本 | 三轮真机运行前后 `tools/mission/check-samples.ps1` 均通过 |

本轮新看的 `core.dll` 地址：`ATT_MAPEXS` 初始化 `sub_57095D0` @ `0x57095D0`、`ATT_MAPCSV` 初始化 `sub_57094F0` @ `0x57094F0`、全局 `?ATT_MAPEXS@@3QBVDB_Attribute@@B` @ `0x641D804`、`?ATT_MAPCSV@@3QBVDB_Attribute@@B` @ `0x641CDFC`、`DB_DB::setMetaData` @ `0x5912B60`。领桶两例程 `sub_5AEA9C0` @ `0x5AEA9C0`、`2GNE` = `sub_5AF7480` @ `0x5AF7480` 的伪代码沿用 `docs/evidence/assets/2026-10-05-s6b/ida/pseudocode.txt`（行号即该文件里的 n）。

## 结论

### 一句话

E3D 新元素的 refno 不看属主在哪个 extent，而看本会话领到的「桶」。会话第一次 NEW 时领桶：页 1 里第一个没人占用（第三字为 0）的条目；一个都没有时开新桶，桶号取页 0 字 12 `NXTBKT`，extent 字 `dbno & 0x1FFF | ((NXTBKT | dbno & 0x3E000) << 13)`，第一个 `word1` 是 1，`NXTBKT` 加一，页 1 追加一条。e3d-io 建的空库页 1 没有条目，所以 E3D 第一次 NEW 就开桶 2；DBNO 1112 得到 extent `17496 = 1112 | 2 << 13`。页 1 的 `(17496, 4, 0)` 是「下一个 `word1` 为 4、无人占用」：SITE 用了 1，E3D 退出时写的 `DBMETA`/`DBMDAT` 用了 2、3。

### AF-60：页 1 没有可领的桶时开新桶

- 状态：坐实（码证 + 三轮真机）。
- 码证：`sub_5AEA9C0` @ `0x5AEA9C0`（NEW 取号）n 35–38 先取会话槽 7 里的当前桶，为 `(0,0)` 时 n 192–200 在 QXMO 下调 `2GNE`；n 203–212 把领到的 `(word0, word1)` 交给新元素，并把 `word1 + 1` 写回槽 7，所以同一会话后续的 NEW 都在这个桶里连续发号，不再读页 1。`2GNE` @ `0x5AF7480`：n 47–66 页 1 已有本用户号的条目报 657；n 67–78 找第一个第三字为 0 的条目，取它的 `(word0, 计数器)`，第三字写本用户号，回写页 1；找不到时走 n 87 起：读页 0，`OWNEXT`（字 6）不是 -1 报 601，`v14 = 页0[12]`（`NXTBKT`）大于 0x1FFF 报 504；`页0[12] = v14 + 1`（n 113），新 extent 字 `dbno & 0x1FFF | ((v14 | dbno & 0x3E000) << 13)`（n 114），`word1 = 1`（n 117）；页 1 放不下报 514；页 1 追加 `(word0, 1, 用户号)`、字 2 加 3（n 130–133），`页0[96]`（`HCCNT`）加一（n 134），回写页 0 与页 1。
- 公式与主 extent 一致：页 0 字 14 是 `dbno & 0x1FFF | ((dbno & 0x3E000 | 1) << 13)`，即桶号 1；新库 `NXTBKT` 为 2，所以第一个新桶是桶 2。DBNO 1112：主 extent 9304、桶 2 = 17496；DBNO 7998：16190、24382；DBNO 251029：`0x78005495` = 2013287573（与冻结样本 `ams251029_0001` 页 1 一致）。与项目、MDB、其他库都无关，只由 DBNO 与 `NXTBKT` 决定。
- 真机（`tools/e3d/extent_probe.ps1`，结果见下表）：

| 场景 | 库 | Design 做的 | E3D 给的 refno | 页 1 前 → 后 | 页 0 变了的字（前 → 后） |
|---|---|---|---|---|---|
| B3 门禁（12-06） | e3d-io 建的 DBNO 1112 | NEW SITE，SAVEWORK | SITE `17496/1` | 无条目 → `(17496, 4, 0)` | 12：2 → 3（其余未记录） |
| V1 | e3d-io 建的 DBNO 7998 | NEW SITE S1、NEW ZONE Z1（S1 下）、NEW SITE S2，SAVEWORK；NEW SITE S3，SAVEWORK | S1 `24382/1`、Z1 `24382/2`、S2 `24382/3`、S3 `24382/4` | 无条目 → `(24382, 7, 0)` | 10：8 → 39；12：2 → 3；94：1 → 2；95：0 → 2；96：0 → 1 |
| V2 | e3d-io 建的 DBNO 1112，再由 e3d-io 写会话 3（WORLD 下一个 SITE，按现行规则得 `9304/2`） | NEW SITE，SAVEWORK | SITE `17496/1` | 无条目 → `(17496, 4, 0)` | 10：15 → 38；12：2 → 3；94：1 → 2；95：0 → 2；96：0 → 1 |
| V3 | 冻结样本 `ams8000_0001` 的副本 | NEW ATTA（BRAN `32576/2` 下），SAVEWORK | ATTA `24384/26731` | `(24384,26731,0) (32576,99,0)` → `(24384,26732,0) (32576,99,0)` | 10；94：0 → 2；95：2744 → 2746 |

- 规则稳定：同一会话里两个 SITE 和 SITE 下的 ZONE 连续取同一个桶的号（V1 的 1、2、3）；下一次 SAVEWORK 后的 NEW 仍在这个桶（4），不开桶 3。换 DBNO（7998）结果同形。V2 里主 extent 已经有 e3d-io 发的 `9304/2`，E3D 照样开桶 2，主 extent 不参与 NEW 取号。
- 计数器：E3D 的 SAVEWORK 把计数器提到会话内下一个号（S6b `after_save`），退出会话（reason 15，`Saving Meta Data.`）又在同一个桶里建 `DBMETA`（`/*METABLOB HASH`）与其下的 `DBMDAT`（AF-64），所以 V1 落在 7（1–4 是 S1–S3 与 Z1，5、6 是这两个元素），V2 与门禁落在 4。第三字退出后回到 0。
- 页 0：`NXTBKT`（字 12）由开桶加一，e3d-io 要写。`HCCNT`（字 96）：`2GNE` 开桶时加一，但 SAVEWORK 的提交点把它清零（e3d-io 的提交同样写 0，`src/write/mod.rs` 「Commit counters」一段），三例最终的 1 来自退出（V3 领的是旧桶，前后都是 1；S6b 三例 `after_save` 为 0、`after_e3d` 为 1）。`CLCCNT`（字 94）、`EXPNG`（字 95）随 E3D 的登录、提交与退出会话变，与开桶无关，本文不追。字 14（主 extent）、字 15（主 extent 计数器）不变。
- e3d-io 现状：`Transaction::allocate`（`src/write/transaction.rs`）对属主在主 extent 的元素用 `Allocator::first_growing_extent()`，页 1 没有条目时退回主 extent，所以在 e3d-io 建的空库上给 `9304/2`、`9304/3`……，页 1、`NXTBKT` 都不动（`tests/write_stage12_create.rs` 的 `a_new_database_opens_with_its_two_sessions_and_takes_a_transaction` 末尾还断言了「SITE 在主 extent」，改法落地后要翻过来）。

### AF-61：取号看会话的桶，不看属主的 extent

- 状态：坐实（码证 + V3）。
- `2GNE` 与 `sub_5AEA9C0` 的参数里没有属主；会话槽 7 一旦有桶，所有 NEW 都从它取号。V3：ATTA 的属主 BRAN 在 extent 32576（页 1 第二条），E3D 给的是第一个空闲桶 24384 的 `24384/26731`。e3d-io 现行 `allocate` 对属主不在主 extent 的元素沿用属主的 word0，会给 `32576/99`。
- 领哪个桶：页 1 按页内顺序第一个第三字为 0 的条目。e3d-io 的 `first_growing_extent` 取 word0 最小的条目；E3D 按桶号递增追加条目，两者在样本里一致，但应按页内顺序并跳过第三字非 0 的条目（别的写者正占着）。

### AF-62：MNUM 的 `MAPEXS` 与 `MAPCSV`

- 状态：内容坐实（样本 + 真机）；维护它的代码不在 `core.dll`（推断）。
- `MAPEXS`（报告名 `MapExtSes`）：`[1, n]`，`n` 是这次 SAVEWORK 所基于的会话号（新会话号减一）。门禁 `[1,2]`；V1 会话 3 写 `[1,2]`、会话 4 改为 `[1,3]`；V2（基会话是 e3d-io 写的 3）写 `[1,3]`。
- `MAPCSV`（报告名 `MapCSV`）：三个一组 `(DBNO, 1, 会话号)`，对 MDB 里每一本 E3D 打开了的目录库（类型 CATA，`e3d-mdb declare` 的 `styp` 2），按 MDB 列表的顺序，第三个数是那本库当时的最新会话号。门禁、V1、V2 都写同一串 18 个字：`7000,1,274, 6890,1,280, 5052,1,190, 5053,1,134, 7351,1,116, 5054,1,48`，与冻结样本里这六本库的最新会话号逐个相同（`ams7000_0001` 274、`ams6890_0001` 280、`ams5052_0001` 190、`ams5053_0001` 134、`ams7351_0001` 116、`ams5054_0001` 48）。`/ALL` 的 CATA 共 26 本，其余 20 本属于副本里没有的项目（`ZDJ`、`SCB`、`ACP`、`APS`），文件打不开，没进表（`*MDU/CATA` 7355 标为 APS 项目，`ams000` 里虽有 `ams7355_0001`，也没进表；按项目找文件是推断）。中间的 1 在所有样本里都是 1，推断是文件号（`EXTID`）。
- 什么时候写：MNUM 还没有 `MAPEXS` 时，第一次 SAVEWORK 写入两者；以后由同一个 E3D 进程继续保存时把 `MAPEXS` 的会话号跟到基会话（V1 会话 4），`MAPCSV` 不变。已有且落后的不更新：V3 上 `ams8000_0001` 的 `[1,6]` 在会话 1215 后仍是 `[1,6]`（其后的 1200 多个会话多数不是 E3D 写的）。只看到这三种情形，规则的其余部分（例如何时整体重算）没有查到。
- 码证：`core.dll` 只有两个属性对象的构造（`sub_57095D0` @ `0x57095D0`、`sub_57094F0` @ `0x57094F0`，按名字 `"MAPEXS"`、`"MAPCSV"` 建 `DB_Attribute`），全局 @ `0x641D804`、`0x641CDFC` 除构造外只有导出表引用。维护它们的是别的 DLL（空间图相关），本轮没有打开。
- e3d-io 能否离线算：能，前提是知道 E3D 会用哪个 MDB。`e3d-mdb declare` 给 MDB 顺序与类型，按项目代码找到每本 CATA 的文件、读最新会话号即可拼出 `MAPCSV`；`MAPEXS` 是 `[1, 基会话号]`。但这是 E3D 第一次保存时对环境拍的快照，e3d-io 灌入时并不知道日后用哪个 MDB 打开。建议：B4 灌入不写这两个属性，记为豁免（E3D 第一次 SAVEWORK 自己补上；门禁、V1、V2 里 E3D 接受没有它们的库，0 个错误码）；需要逐字对拍时再按上面的办法加一个可选步骤。

### AF-63：退出会话建 `DBMETA` / `DBMDAT`

- 状态：坐实（真机）。E3D 退出时（reason 15 会话，`DB_DB::setMetaData` @ `0x5912B60` 引用 `Saving Meta Data`）在库里建 `DBMETA`（`NAME /*METABLOB HASH`，属主 `0/0`）与其下 `DBMDAT`（`DBMVAL` 是一段十六进制文本，`DBMEXT` 346205803），号从本会话的桶取；已有时只改 `DBMDAT`（V3 改了 `24384/26333`）。这解释了页 1 计数器比 SAVEWORK 发出的号多 2。e3d-io 不需要模仿：它不写退出会话，E3D 下次退出时自己补。

### AF-64：页 0 字 15（主 extent 计数器）

- 状态：样本证 + 推断。字 15 在 DESI 库里多为 2，CATA、DICT 库里很大（`ams5053_0001` 927056，`ams5100_0001` 239），与主 extent 的最大 `word1` 加一对得上，是主 extent 的「下一个 `word1`」。原 `ams1112_0001` 为 3，说明历史上主 extent 里发过 `9304/2`。e3d-io 往主 extent 发号（现行规则，例如 V2 的 `9304/2`）时不提字 15。按 AF-60 改法落地后，e3d-io 不会再往 Multiwrite 库的主 extent 发号，这一条随之消失；非 Multiwrite（`ACCMOD` 不是 1）的库 E3D 是否用主 extent 与字 15，本轮没有验证。

### AF-65：读侧把字 12 当成会话页

- 状态：代码现状。`src/meta/descriptor.rs` 的字表把 +0x30（字 12，`NXTBKT`）读作 `session_page_no`（「最老会话的页」）。开桶后这个字由 2 变 3，门禁和三轮探针的读回都正常，没有看到影响；改分配器时顺手核对用到 `session_page_no` 的地方。

### e3d-io 应该怎么改（交 B4，`src/write/` 本轮未动）

1. `src/write/alloc.rs` `Allocator`：
   - `open` 保留页 1 条目的页内顺序和第三字（现在只把 `(word0, 计数器)` 放进 `BTreeMap`），并记下页 0 的 `NXTBKT`（字 12）、`OWNEXT`（字 6）与 DBNO。
   - 新增「会话桶」：第一次 `allocate` 时选定，之后每次都用它。选法与 `2GNE` 相同：页内顺序第一个第三字为 0 的条目，发号起点 `max(计数器, 该 extent 索引最大 word1 + 1)`（与现行 `seed` 一致）；没有时开新桶，word0 = `dbno & 0x1FFF | ((NXTBKT | dbno & 0x3E000) << 13)`，起点 1；`NXTBKT > 0x1FFF`、页 1 放不下（字 2 + 3 > 页字数 − 1）、`OWNEXT != -1` 时拒写（E3D 分别报 504、514、601）。
   - `first_growing_extent` 由「会话桶」取代。
2. `src/write/transaction.rs` `Transaction::allocate`：不再看 `owner.word0`，Multiwrite（页 0 字 4 `ACCMOD` 为 1）的库一律 `self.allocator.session_bucket()`；`ACCMOD` 不是 1 的库保持现状（没有验证）。`insert` 不用改。注意 `Transaction` 也被 `write::apply`（`e3d-write apply`）用，CLI 的号会跟着变，A3 等用到 `"given"` 的金样要看是否受影响。
3. `src/write/bucket.rs` `raised_page1`：会话桶是新开的时，往页 1 追加 `(word0, 本批最大 word1 + 1, 0)`、字 2 加 3（用 `BucketTable` 的 `entries.push` + `to_page`）；`raise` 现在「页 1 不列的 extent 不加条目」，新桶要例外。已有条目照旧只提计数器。
4. `src/write/mod.rs` 提交（「Commit counters」一段之前或同处）：开了新桶时页 0 字 12 加一；`HCCNT` 照旧写 0，`CLCCNT` 照旧。
5. 测试：去掉 `tests/write_stage12_new_extent.rs` 两条测试的 `#[ignore]`；把 `tests/write_stage12_create.rs` 末尾「SITE 在主 extent」的断言改成 `17496/1` 一类；`tests/write_stage10_bucket.rs` Property 27、`tests/write_stage9_alloc_{fast,real}.rs` 里「属主在主 extent 时落第一个会长的 extent」的断言要换成「落会话桶」（对已有页 1 的库两者通常相同，属主在 extent 3 时不同）。
6. `MAPEXS`/`MAPCSV`、`DBMETA`/`DBMDAT` 不写（AF-62、AF-63 记为豁免）。

### 没有验证的

- 非 Multiwrite 库（`ACCMOD` 0、2）的取号：`sub_5AEA9C0` 在槽 7 已有值时直接用，谁给这类库预置槽 7（是否是主 extent 与字 15）没查。
- 页 1 有条目但全被占用（另一个写者在线）时会开新桶，这是码证，没有真机复现。
- `MAPEXS`/`MAPCSV` 的完整维护规则（何时整体重算、`MAPCSV` 中间那个 1 的含义）。
- E3D 3.1 SAVEWORK 之后、退出之前的页 1 计数器本轮没有直接读到，用的是 S6b 的 `after_save`（计数器 = 会话内下一个号）。

## 复现命令

在仓库根执行。真机三条先拿构建锁（`-BinDir` 给出预编译的二进制时不需要）、再拿真机锁；每条跑 30 秒左右，结果在 `D:\e3dio-b3x\out`（`before\`、`after\`、`words.json`、`diff-*.json`、`mnum.json`、Design 日志），项目副本跑完即删。

```powershell
pwsh -NoProfile -File tools/e3d/extent_probe.ps1 -Variant V1
pwsh -NoProfile -File tools/e3d/extent_probe.ps1 -Variant V2
pwsh -NoProfile -File tools/e3d/extent_probe.ps1 -Variant V3
cargo test --test write_stage12_new_extent -- --ignored
cargo run --bin e3d-descriptor -- extract --schema schema/e3d31 --db D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams8000_0001 --refno 16192/1
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --timeout-s 600 exec --json -f tools/ida/b1_create_strings.py -c "_result_ = b1_strings(['MAPEXS','MAPCSV','Saving Meta Data'])"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x57095D0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x57094F0
powershell -NoProfile -File tools/ida/ib.ps1 xrefs 0x641D804
powershell -NoProfile -File tools/ida/ib.ps1 xrefs 0x641CDFC
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AF7480
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AEA9C0
powershell -NoProfile -File tools/ida/ib.ps1 env
```

V1 的 DBNO 7998 大于 `e3d-write create` 接受的 7000（ADMIN 的范围），而 `/ALL` 里 7000 以内、副本里有文件的可写 DESI 只有 1112。所以 V1 的顶替文件是 e3d-io 的 DBNO 1112 文件把 B1 列出的 11 个随 DBNO 的字（页 0 字 2、14，页 5–7、9 里 WORL/MNUM 的 refno 字）改成 7998 的值；脚本先核对这些字恰好在 B1 说的位置。

## 反例

- 门禁里页 1 的 `(17496, 4, 0)` 不能读成「新桶的计数器从 4 起」：V1 同一规则下是 7，差别全在 SAVEWORK 发了几个号；两者都比 SAVEWORK 发出的最大号多 3（多出的 2 个是退出时建的 `DBMETA`、`DBMDAT`）。
- 三例最终 `HCCNT` 为 1 不能当作「开桶要写 1」：V3 没开桶也是退出后为 1，S6b 的 `after_save` 是 0。
- `MAPCSV` 不是「本库引用了哪些目录库」：门禁、V1、V2 里新元素都没有目录引用，表一样；它跟着 MDB 走。
- V3 的 ATTA 号不能当作「属主在 extent 3 时 E3D 也会开新桶」：它领的是页 1 第一条，已有、空闲。
