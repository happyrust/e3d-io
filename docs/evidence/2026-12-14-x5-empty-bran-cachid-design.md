# X5 实验设计：空 BRAN 的 CACHID 单变量真机变体

2026-12-14 在 `wp/project-write-next` 的 `cb6c2c9` 设计实验。第 1 至 8 节保留当时的代码分析和假设，第 9 节记录修复前的 IO 对照。**第 10 节是 2026-12-17 的实机结果、现行规则和复验命令。**

## 执行前要先定的事

1. 实机实验使用能正常初始化的 E3D 3.1 环境。运行目录中的 `des.exe` 和 `core.dll` 必须存在。
2. `project-apply` 接受没有 head/tail 的 `create_branch`。传入显式头端时会自动选 HSTU，V2h 的 IO 对照需用 `batch` 控制。
3. V3 使用同批 `insert` 和 `delete` 还原实际操作。第 6 节中的 `create_branch` 替代输入只能验证最终为空的情形。判定 E3D 的触发条件仍需实机副本。
4. 原 N2 文档的 `[3072, 20765113]` 来源未找到。**禁止硬编码 20765113**，也不把任何单次观测值推广成新 BRAN 的固定初值。

## 1. CodeGraph 调用链与影响范围

在源码副本 `D:\e3dio-x5-codegraph-1797231991139` 上运行 `codegraph init`：346 文件、11,419 节点、45,623 边。原始关键输出：

```
$ codegraph callers carriers_to_raise
Callers of "carriers_to_raise" (1):
  function raised  src/write/cachid.rs:325

$ codegraph impact carriers_to_raise
Impact - 2 affected symbols: carriers_to_raise:156, raised:325

$ codegraph search BORN_RAISED
variable BORN_RAISED  src/write/cachid.rs:76  = ["SCTN"]
function a_new_sctn_is_born_raised_and_a_new_equi_is_not  src/write/cachid.rs:397

$ codegraph callers BORN_RAISED
function carriers_to_raise [references]  src/write/cachid.rs:156

$ codegraph impact BORN_RAISED
Impact - 3 affected symbols: BORN_RAISED:76, carriers_to_raise:156, raised:325

$ codegraph callers relocated_subtree_carriers
No callers found

$ codegraph callers cachid_carriers
No callers found (impact: Transaction::cachid_carriers, src/write/transaction.rs:1907)
```

CodeGraph 漏掉了带模块路径的调用（`cachid::carriers_to_raise(...)`），上面只列出单测里的调用者。生产调用点由文本检索补全：

- `src/write/transaction.rs:1939`：`Transaction::cachid_carriers` 调用 `cachid::carriers_to_raise`；`:1950` 调用 `relocated_subtree_carriers`；结果排序去重后由 `raise_cachid` 在 `:1987` / `:1992` 调用 `cachid::raise`。
- `cachid_carriers` 的调用者 CodeGraph 同样没找到。实际影响范围是整条事务提交路径，所有写 BRAN 的批次都经过它。
- `BORN_RAISED` 只在 `cachid.rs:168` 被引用。改它只影响 `carriers_to_raise` 对插入记录的判断和单测 `a_new_sctn_is_born_raised_and_a_new_equi_is_not`。

## 2. 源码核对：空 BRAN 与带成员 BRAN

- BRAN 在 `CARRIER_NOUNS` 里。插入载体时第 172 行要求 `!carrier`，不向上爬；BRAN 又不在 `BORN_RAISED`（只有 SCTN）。所以**空 BRAN 不被标记，不写 CACHID**。
- 带 ELBO：ELBO 不是载体，`Inserted` 从 owner 起爬，`nearest_carrier` 在同批次 `known` 中找到新 BRAN 并标记；`raise` 对缺字段写 `[0x03BF50D7, 0x0C000001, 1]`。与 W5 两侧都是 `[3072, 1]` 相符。
- V3 在 io 侧：同批次里新建又删除的 ELBO 不会出现在最终批次，按现有代码 io 不写 CACHID。E3D 是否把“插入过又删除”算作触发，正是 V3 要测的。
- 其他与 CACHID 或头字 10 有关的代码：`record.rs:244`（新草稿携带字 10 的一部分，其余编码时重算）、`record.rs:1504`（加成员时字 10 变化）、`record.rs:436-451`（内容比较排除 CACHID）、`claim.rs:23-138`（只抬 CACHID 不刷新 claim session）、`load.rs:29`（CACHID 为保留属性，用户 ops 不能写）、`session/compare.rs:217`、`session/content_diff.rs:1831`（diff 的 `header:10` 命名）。没有找到第二条生成 CACHID 值的路径；字 10 的显式字数只由显式字段长度派生。

## 3. 单变量对照

所有变体：冻结样本 `ams000\ams7999_0001`，同一父 `PIPE =24383/66458`，每次运行前由 project_parity.ps1 把数据库从 -Project 复制回来，单次 `SAVEWORK`，名字各不相同。端部全部取自 `b-empty-bran-spamap`（尾端 E 12000、TDIR W）。`b-fitted-bran-spamap` 的尾端是 E 10800 N 10141.29、TDIR N，与 empty 不同，所以 V3 只沿用它的 ELBO 行，不沿用它的尾端。

b-empty-bran-spamap 有 `HSTU`，**没有** `SPREF`、`HREF`、`TREF`。逐行对照（✓ 有，— 无）：

| 行 | b-empty | V1 | V2 | V2h | V3a | V3b |
|---|---|---|---|---|---|---|
| =24383/66458 | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| NEW BRAN 名 | /E3DIO-N2-B-EMPTY | /E3DIO-X5-V1-BRAN | …-V2-BRAN | …-V2H-BRAN | …-V3A-BRAN | …-V3B-BRAN |
| HPOS / HDIR / HBOR / HCON | ✓ | — | ✓ | ✓ | ✓ | — |
| HSTU =13245/838807 | ✓ | — | ✓ | — | ✓ | — |
| TPOS / TDIR / TBOR / TCON | ✓ | — | ✓ | ✓ | ✓ | — |
| NEW ELBO + SPRE/LSTU/ARRI/LEAV/POS/ORI | — | — | — | — | ✓ | ✓ |
| DELETE ELBO，回到 BRAN | — | — | — | — | ✓ | ✓ |
| SAVEWORK | 1 | 1 | 1 | 1 | 1 | 1 |

单变量对：V1↔V2（端部属性整组）、V2↔V2h（只差 HSTU）、V2↔V3a 与 V1↔V3b（只差插入并删除一个成员）。V2 与 b-empty 只差 NAME，用来确认能否复现 N2。

若 V3a 与 V3b 都缺 CACHID，再做二阶对照。先 SAVEWORK，再删除并 SAVEWORK，用来区分同批撤销和跨会话删除。IO 侧结果见第 9 节。

## 4. 观测字段与解码

每例在 E3D 与 io 两个副本上按 refno、名词 BRAN、owner `24383/66458` 以及名字块里的变体名定位 BRAN 记录（各例可能复用同一 refno，不能只按 refno）。记录：

1. **CACHID 是否存在**：显式块中找三字 `[0x03BF50D7, W, V]`。
2. **精确值**：`W >> 16` 应为 `0x0C00`（diff 里显示为 3072，是类型字，不是值）；`W & 0xFFFF` 应为 1（字数）；V 为值。三项原样记录；W 不符判为未判。不要只抄 diff JSON 的 `[3072,V]`。
3. **头字 10**：记录原值十六进制；成员引用占用的字数 `w & 0x3FFF`（一个 RefNo 占两个 32 位字，大成员列表可饱和）；显式字数 `(w >> 14) & 0x3FF`。这一拆分由已有样本 `0x200E0000→0/56`、`0x200D4000→0/53`、`0x200E0002→2/56` 反推，执行前先用这三条复核。仅增减 CACHID 且其余显式字段长度相同的情况下，显式字数相差 3。
4. 同时记录 session-diff 的 `header:10` 与 `explicit:CACHID` 两项、两侧 sesno 和 DB SHA-256。

## 5. 判别矩阵（E3D 侧）

| V1 | V2 | V2h | 说明什么 |
|---|---|---|---|
| 有 | 有 | 有 | 新 BRAN 生来带 CACHID，与端部属性无关。支持把 BRAN 加进 BORN_RAISED（初值仍按观测 V 定，不预设）。 |
| 缺 | 有 | 有 | 端部几何/连接属性触发，HSTU 不是必要条件。下一步把 H* 与 T* 拆开。 |
| 缺 | 有 | 缺 | HSTU（规格引用）触发或参与触发。 |
| 缺 | 缺 | 缺 | 没复现 N2 的结果：判“环境未复现”，先核 DLL 与样本身份，不下规则结论。 |
| 有 | 缺 | 任意 | 自相矛盾，判未判，重跑。 |

| V3a / V3b | 说明什么 |
|---|---|
| 有，V=1 | 插入过的成员删掉后仍抬升一次，同会话至多一次。io 当前会漏写（最终批次里看不到这次插入）。 |
| 有，V=2 | 插入、删除各算一次，与“同会话至多一次”的现有规则冲突，需回看语料。 |
| 都缺 | 同会话插入删除相抵，或删除不算；此时再做二阶对照。 |
| 与对应的 V2 / V1 相同且为“有” | 结果被端部属性的触发掩盖，只能看 V3b。所以 V1 为“缺”时 V3b 是关键一例。 |

任何 V ≠ 1（尤其是大数）：只记录原值、DLL 身份和完整记录，不当作规则，不写进实现。

io 侧按当前代码的预期：五例都没有 CACHID。若 io 出现 CACHID，说明本文推演有误，先查实现。

## 6. 逐变体 PML 与配置

### V1

用例目录（工作树外新建）：`D:\e3dio-x5-cases\v1`；Scratch：`D:\e3dio-x5-v1`（每例独立；PID 文件由 project_parity.ps1 写为 `<Scratch>\<case>\runner-<token>.pid`）。

`e3d.pml`（交给 project_parity.ps1 包装）：

```
-- X5 V1: bare NEW BRAN, no end attributes, no members.
=24383/66458
NEW BRAN /E3DIO-X5-V1-BRAN
```

独立 TTY 宏（手工运行，`<RUN_TOKEN>` 换成新 GUID）：

```
ONERROR CONTINUE
ALPHA LOG "D:/e3dio-x5-v1/out/e3d.log" OVER
$P X5-BEGIN V1 <RUN_TOKEN>
=24383/66458
handle any
  $P X5-PML-ERR V1 line 1 $!!error.text
endhandle
NEW BRAN /E3DIO-X5-V1-BRAN
handle any
  $P X5-PML-ERR V1 line 2 $!!error.text
endhandle
SAVEWORK
handle any
  $P X5-PML-ERR V1 savework $!!error.text
endhandle
$P X5-END V1 <RUN_TOKEN>
ALPHA LOG END
FINISH
```

### V2

用例目录（工作树外新建）：`D:\e3dio-x5-cases\v2`；Scratch：`D:\e3dio-x5-v2`（每例独立；PID 文件由 project_parity.ps1 写为 `<Scratch>\<case>\runner-<token>.pid`）。

`e3d.pml`（交给 project_parity.ps1 包装）：

```
-- X5 V2: b-empty-bran-spamap with only NAME changed.
=24383/66458
NEW BRAN /E3DIO-X5-V2-BRAN
HPOS E 10000 N 9341.29 D 4004.8
HDIR E
HBOR 65
HCON FBD
HSTU =13245/838807
TPOS E 12000 N 9341.29 D 4004.8
TDIR W
TBOR 65
TCON FBD
```

独立 TTY 宏（手工运行，`<RUN_TOKEN>` 换成新 GUID）：

```
ONERROR CONTINUE
ALPHA LOG "D:/e3dio-x5-v2/out/e3d.log" OVER
$P X5-BEGIN V2 <RUN_TOKEN>
=24383/66458
handle any
  $P X5-PML-ERR V2 line 1 $!!error.text
endhandle
NEW BRAN /E3DIO-X5-V2-BRAN
handle any
  $P X5-PML-ERR V2 line 2 $!!error.text
endhandle
HPOS E 10000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V2 line 3 $!!error.text
endhandle
HDIR E
handle any
  $P X5-PML-ERR V2 line 4 $!!error.text
endhandle
HBOR 65
handle any
  $P X5-PML-ERR V2 line 5 $!!error.text
endhandle
HCON FBD
handle any
  $P X5-PML-ERR V2 line 6 $!!error.text
endhandle
HSTU =13245/838807
handle any
  $P X5-PML-ERR V2 line 7 $!!error.text
endhandle
TPOS E 12000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V2 line 8 $!!error.text
endhandle
TDIR W
handle any
  $P X5-PML-ERR V2 line 9 $!!error.text
endhandle
TBOR 65
handle any
  $P X5-PML-ERR V2 line 10 $!!error.text
endhandle
TCON FBD
handle any
  $P X5-PML-ERR V2 line 11 $!!error.text
endhandle
SAVEWORK
handle any
  $P X5-PML-ERR V2 savework $!!error.text
endhandle
$P X5-END V2 <RUN_TOKEN>
ALPHA LOG END
FINISH
```

### V2H

用例目录（工作树外新建）：`D:\e3dio-x5-cases\v2h`；Scratch：`D:\e3dio-x5-v2h`（每例独立；PID 文件由 project_parity.ps1 写为 `<Scratch>\<case>\runner-<token>.pid`）。

`e3d.pml`（交给 project_parity.ps1 包装）：

```
-- X5 V2h: V2 without HSTU.
=24383/66458
NEW BRAN /E3DIO-X5-V2H-BRAN
HPOS E 10000 N 9341.29 D 4004.8
HDIR E
HBOR 65
HCON FBD
TPOS E 12000 N 9341.29 D 4004.8
TDIR W
TBOR 65
TCON FBD
```

独立 TTY 宏（手工运行，`<RUN_TOKEN>` 换成新 GUID）：

```
ONERROR CONTINUE
ALPHA LOG "D:/e3dio-x5-v2h/out/e3d.log" OVER
$P X5-BEGIN V2H <RUN_TOKEN>
=24383/66458
handle any
  $P X5-PML-ERR V2H line 1 $!!error.text
endhandle
NEW BRAN /E3DIO-X5-V2H-BRAN
handle any
  $P X5-PML-ERR V2H line 2 $!!error.text
endhandle
HPOS E 10000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V2H line 3 $!!error.text
endhandle
HDIR E
handle any
  $P X5-PML-ERR V2H line 4 $!!error.text
endhandle
HBOR 65
handle any
  $P X5-PML-ERR V2H line 5 $!!error.text
endhandle
HCON FBD
handle any
  $P X5-PML-ERR V2H line 6 $!!error.text
endhandle
TPOS E 12000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V2H line 7 $!!error.text
endhandle
TDIR W
handle any
  $P X5-PML-ERR V2H line 8 $!!error.text
endhandle
TBOR 65
handle any
  $P X5-PML-ERR V2H line 9 $!!error.text
endhandle
TCON FBD
handle any
  $P X5-PML-ERR V2H line 10 $!!error.text
endhandle
SAVEWORK
handle any
  $P X5-PML-ERR V2H savework $!!error.text
endhandle
$P X5-END V2H <RUN_TOKEN>
ALPHA LOG END
FINISH
```

### V3A

用例目录（工作树外新建）：`D:\e3dio-x5-cases\v3a`；Scratch：`D:\e3dio-x5-v3a`（每例独立；PID 文件由 project_parity.ps1 写为 `<Scratch>\<case>\runner-<token>.pid`）。

`e3d.pml`（交给 project_parity.ps1 包装）：

```
-- X5 V3a: V2 + one ELBO deleted before the single SAVEWORK.
=24383/66458
NEW BRAN /E3DIO-X5-V3A-BRAN
HPOS E 10000 N 9341.29 D 4004.8
HDIR E
HBOR 65
HCON FBD
HSTU =13245/838807
TPOS E 12000 N 9341.29 D 4004.8
TDIR W
TBOR 65
TCON FBD
NEW ELBO /E3DIO-X5-V3A-ELBO
SPRE =13245/838941
LSTU =13245/838807
ARRI 1
LEAV 2
POS E 10800 N 9341.29 D 4004.8
ORI Y IS N AND Z IS U
DELETE ELBO
/E3DIO-X5-V3A-BRAN
```

独立 TTY 宏（手工运行，`<RUN_TOKEN>` 换成新 GUID）：

```
ONERROR CONTINUE
ALPHA LOG "D:/e3dio-x5-v3a/out/e3d.log" OVER
$P X5-BEGIN V3A <RUN_TOKEN>
=24383/66458
handle any
  $P X5-PML-ERR V3A line 1 $!!error.text
endhandle
NEW BRAN /E3DIO-X5-V3A-BRAN
handle any
  $P X5-PML-ERR V3A line 2 $!!error.text
endhandle
HPOS E 10000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V3A line 3 $!!error.text
endhandle
HDIR E
handle any
  $P X5-PML-ERR V3A line 4 $!!error.text
endhandle
HBOR 65
handle any
  $P X5-PML-ERR V3A line 5 $!!error.text
endhandle
HCON FBD
handle any
  $P X5-PML-ERR V3A line 6 $!!error.text
endhandle
HSTU =13245/838807
handle any
  $P X5-PML-ERR V3A line 7 $!!error.text
endhandle
TPOS E 12000 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V3A line 8 $!!error.text
endhandle
TDIR W
handle any
  $P X5-PML-ERR V3A line 9 $!!error.text
endhandle
TBOR 65
handle any
  $P X5-PML-ERR V3A line 10 $!!error.text
endhandle
TCON FBD
handle any
  $P X5-PML-ERR V3A line 11 $!!error.text
endhandle
NEW ELBO /E3DIO-X5-V3A-ELBO
handle any
  $P X5-PML-ERR V3A line 12 $!!error.text
endhandle
SPRE =13245/838941
handle any
  $P X5-PML-ERR V3A line 13 $!!error.text
endhandle
LSTU =13245/838807
handle any
  $P X5-PML-ERR V3A line 14 $!!error.text
endhandle
ARRI 1
handle any
  $P X5-PML-ERR V3A line 15 $!!error.text
endhandle
LEAV 2
handle any
  $P X5-PML-ERR V3A line 16 $!!error.text
endhandle
POS E 10800 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V3A line 17 $!!error.text
endhandle
ORI Y IS N AND Z IS U
handle any
  $P X5-PML-ERR V3A line 18 $!!error.text
endhandle
DELETE ELBO
handle any
  $P X5-PML-ERR V3A line 19 $!!error.text
endhandle
/E3DIO-X5-V3A-BRAN
handle any
  $P X5-PML-ERR V3A line 20 $!!error.text
endhandle
SAVEWORK
handle any
  $P X5-PML-ERR V3A savework $!!error.text
endhandle
$P X5-END V3A <RUN_TOKEN>
ALPHA LOG END
FINISH
```

### V3B

用例目录（工作树外新建）：`D:\e3dio-x5-cases\v3b`；Scratch：`D:\e3dio-x5-v3b`（每例独立；PID 文件由 project_parity.ps1 写为 `<Scratch>\<case>\runner-<token>.pid`）。

`e3d.pml`（交给 project_parity.ps1 包装）：

```
-- X5 V3b: V1 + one ELBO deleted before the single SAVEWORK.
=24383/66458
NEW BRAN /E3DIO-X5-V3B-BRAN
NEW ELBO /E3DIO-X5-V3B-ELBO
SPRE =13245/838941
LSTU =13245/838807
ARRI 1
LEAV 2
POS E 10800 N 9341.29 D 4004.8
ORI Y IS N AND Z IS U
DELETE ELBO
/E3DIO-X5-V3B-BRAN
```

独立 TTY 宏（手工运行，`<RUN_TOKEN>` 换成新 GUID）：

```
ONERROR CONTINUE
ALPHA LOG "D:/e3dio-x5-v3b/out/e3d.log" OVER
$P X5-BEGIN V3B <RUN_TOKEN>
=24383/66458
handle any
  $P X5-PML-ERR V3B line 1 $!!error.text
endhandle
NEW BRAN /E3DIO-X5-V3B-BRAN
handle any
  $P X5-PML-ERR V3B line 2 $!!error.text
endhandle
NEW ELBO /E3DIO-X5-V3B-ELBO
handle any
  $P X5-PML-ERR V3B line 3 $!!error.text
endhandle
SPRE =13245/838941
handle any
  $P X5-PML-ERR V3B line 4 $!!error.text
endhandle
LSTU =13245/838807
handle any
  $P X5-PML-ERR V3B line 5 $!!error.text
endhandle
ARRI 1
handle any
  $P X5-PML-ERR V3B line 6 $!!error.text
endhandle
LEAV 2
handle any
  $P X5-PML-ERR V3B line 7 $!!error.text
endhandle
POS E 10800 N 9341.29 D 4004.8
handle any
  $P X5-PML-ERR V3B line 8 $!!error.text
endhandle
ORI Y IS N AND Z IS U
handle any
  $P X5-PML-ERR V3B line 9 $!!error.text
endhandle
DELETE ELBO
handle any
  $P X5-PML-ERR V3B line 10 $!!error.text
endhandle
/E3DIO-X5-V3B-BRAN
handle any
  $P X5-PML-ERR V3B line 11 $!!error.text
endhandle
SAVEWORK
handle any
  $P X5-PML-ERR V3B savework $!!error.text
endhandle
$P X5-END V3B <RUN_TOKEN>
ALPHA LOG END
FINISH
```

各例 `dbs.txt`：

```
# BRAN's database
ams000\ams7999_0001
```

V1、V3b 的 `project.json`（name 换成对应变体名）：

```json
{"target":"24383/66458","ops":{"kind":"create_branch","name":"/E3DIO-X5-V1-BRAN"}}
```

V2、V2h、V3a 的 `project.json`（name 换成对应变体名；HSTU 不在 io 的 create_branch 参数里，V2h 照用）：

```json
{"target":"24383/66458","ops":{"kind":"create_branch","name":"/E3DIO-X5-V2-BRAN","head":{"mode":"explicit","pos":[10000.0,9341.29,-4004.8],"dir":[1.0,0.0,0.0],"bore":65.0,"con":"FBD"},"tail":{"mode":"explicit","pos":[12000.0,9341.29,-4004.8],"dir":[-1.0,0.0,0.0],"bore":65.0,"con":"FBD"}}}
```

## 7. 执行检查清单

- [x] 确认运行目录中的 `des.exe` 和 `core.dll` 存在，只在没有其他设计会话时启动。
- [x] 使用有归属标记的独立副本。逐例还原所列库，隔离当次报告。
- [x] 每例先跑 IO 预演并比较前后哈希，确认 E3D 与 IO 副本起点相同。
- [x] 检查当次 BEGIN/END 标记、PML 错误和 E3D 新增的业务会话。
- [x] 按第 4 节读盘，结果汇总在第 10 节。运行日志和副本置于工作树外。

## 8. 2026-12-14 设计阶段的工作

- 只读核对；未启动 E3D、未写数据库、未改 `src/write/`。
- CodeGraph 临时目录已删除；工作树 git status 前后一致，没有留下 `.codegraph/`。

## 9. 2026-12-17 修复前的 IO 副本对照

在冻结 AMS 的独立副本上用 `project-apply` 执行批次，每例从库 7999 的会话 242 开始，在 PIPE `24383/66458` 下创建 BRAN `24383/101743`。预演后库哈希不变，正式提交得到会话 243。读取新会话的原始记录，以 RefNo、父管和名称定位，解码第 10 号头字和显式字段，再与 `e3d-descriptor extract` 逐项比对。模板给出的零值不算显式 CACHID。

| 输入 | HSTU | 最终 ELBO | 头字 10 | 成员字数 / 显式字数 | 显式 CACHID |
|---|---|---|---|---|---|
| V1 裸分支 | 0/0 | 无 | `0x20084000` | 0 / 33 | 无 |
| V2 两端齐全 | 13245/838807 | 无 | `0x20084000` | 0 / 33 | 无 |
| V2h 省略 HSTU | 0/0 | 无 | `0x20084000` | 0 / 33 | 无 |
| V3a 在 V2 中同批增删 | 13245/838807 | 已撤销 | `0x20084000` | 0 / 33 | 无 |
| V3b 在 V1 中同批增删 | 0/0 | 已撤销 | `0x20084000` | 0 / 33 | 无 |
| FIT 保留成员 | 13245/838807 | 24383/101744 | `0x20090002` | 2 / 36 | `[0x03BF50D7, 0x0C000001, 1]` |
| 在 FIT 后另开会话 244 删除 | 13245/838807 | 已删除 | `0x20090000` | 0 / 36 | `[0x03BF50D7, 0x0C000001, 2]` |

第 6 节的原生 `create_branch` 替代输入也能提交。五个空分支均为 `0x200D4000`，无显式 CACHID。其写入的显式字段与上表批次不同。V2h 实际读到自动选择的 HSTU `13245/838807`，因此不能用这个替代输入隔离 HSTU 的影响。

[工程 CLI 回归](../../tests/project_write_cli.rs)覆盖五组批次、同批删除和跨会话删除。固定样本路径后，在工作树根目录运行下列命令。

```powershell
$env:E3DIO_SAMPLES_AMS000 = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000'
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline --test project_write_cli -- x5_empty_branches committed_elbow_then_delete batch_deletes_a_new_elbow
```

上表保留修复前的结果。修复后的最小批次与等价实机输入见下一节。

## 10. 2026-12-17 实机结果与修复

### 对照输入

[六组夹具](../../tools/e3d/parity_cases/project/)从同一份 AMS 库 7999 的会话 242 出发。E3D 和 IO 各提交一次到 243，BRAN 为 `24383/101743`，父 PIPE 为 `24383/66458`。低层批次需要写出 E3D 继承的 PSPE、DELDSG 以及 DUTY、INSC、DSCO、PTSP 中的文本 `|unset|`，按 `at=first` 插入。设置端点时包含 LHEA、LTAI，弯头位姿包含 POSI、ORIL。第 9 节的最小批次省略了这些字段，不能直接用来比较记录长度或是否生成头段。

在 `206ab82` 上从两端保存的新增会话解码记录，再与 `extract` 比对。以大端方式从 page 1 的字节偏移 16 读取下一编号。下表数值两侧相同。“无”表示显式块内找不到该字段，模板读值为 0。

| 夹具 | 头字 10 | 成员字数 / 显式字数 | 显式 CACHID | page 1 字 4 | 原始差异 / 未豁免 |
|---|---|---:|---:|---:|---:|
| x5-v1 裸分支 | `0x200D4000` | 0 / 53 | 无 | 101744 | 9 / 0 |
| x5-v2 两端、HSTU 与有效直管 | `0x200E0000` | 0 / 56 | 1 | 101744 | 12 / 0 |
| x5-v2h 省略 HSTU | `0x200D4000` | 0 / 53 | 无 | 101744 | 9 / 0 |
| x5-v3a 直管，同批撤销 ELBO | `0x200E0000` | 0 / 56 | 1 | 101745 | 12 / 0 |
| x5-v3b 裸分支，同批撤销 ELBO | `0x200E0000` | 0 / 56 | 1 | 101745 | 9 / 0 |
| x5-fit 保留 ELBO | `0x200E0002` | 2 / 56 | 1 | 101745 | 15 / 0 |

六例均通过七域对拍。共 66 项原始差异，仅 session 53 项、page0 13 项。八组附加实机对照也通过，共 90 项原始差异，仅 session 74 项、page0 16 项。两段有效直管长 2,000 和 6,000 mm，均有显式 CACHID 1。错位、零长、首尾同向、缺尾端、仅给 HSTU、长度 0.5 mm 六种输入均无显式 CACHID。写入器复用空间计算已有的头段判定，没有从这几个样本推导新的长度阈值。

**V2 的历史波动仍须保留。** 修复前四次运行使用相同操作文件，去掉日志路径与每次的起止标记后，宏内容也相同。按顺序从 E3D 记录读到 21028089、10279161、1、1。两次更早的对照读到 20766713 和 20766521。大数与 1 共用类型字 `0x0C000001`，原始记录和描述器读数一致。变动原因未确定。上表只反映指定批次的观测，对拍继续比较精确值，未给 CACHID 增加豁免。

**修复后再次复现波动。** 用新的两份 AMS 副本连续四次运行 `x5-v2`，每轮恢复到相同的 7999 库会话 242。各次操作文件相同，宏去掉运行标记与路径后也相同。四轮双方都只写到业务会话 243。IO 的分支记录逐字节相同，E3D 第三次的原始显式 CACHID 为 `0x005CDBB9`，类型字与其他三次相同，读回值为 6,085,561。其余字段与第一次 E3D 读回一致。

| 复测 | E3D 显式值 | IO 显式值 | 原始差异 / 未豁免 | 结果 |
|---|---:|---:|---:|---|
| 1 | 1 | 1 | 12 / 0 | 通过 |
| 2 | 1 | 1 | 12 / 0 | 通过 |
| 3 | 6085561 | 1 | 13 / 1 | 仅 `record` 下的 `explicit:CACHID` 不同 |
| 4 | 1 | 1 | 12 / 0 | 通过 |

这四次重复不计入六组夹具与八组几何对照的主批次。第三次如实返回 1。保留该差异和原有豁免。E3D 随后能打开第四轮 IO 副本，修改同一分支描述并保存到会话 244。读回显式值仍为 1，空间检查通过。

附加几何对照沿用 `b-empty-bran-spamap` 的父管、端部孔径、连接型式、方向和 HSTU，每例使用独立名称。下表坐标为东、北、上，单位为 mm。仅 HSTU 一例以 V1 的低层批次为起点，其余用 `create_branch`。

| 变体 | 相对原始直管的变化 | 显式 CACHID |
|---|---|---:|
| s-straight | 只改名称 | 1 |
| s-second | 头端改为 (3000, 1000, 500)，尾端改为 (9000, 1000, 500) | 1 |
| s-skew | 尾端北向坐标改为 10000 | 无 |
| s-zero | 尾端与头端重合 | 无 |
| s-reverse | 尾端方向改为东 | 无 |
| s-head-only | 省略整个尾端 | 无 |
| s-hstu-only | 只给 V1 增加 HSTU `13245/838807` | 无 |
| s-short | 尾端东向坐标改为 10000.5 | 无 |

### 代码与回归

- `74c7b11` 在[空间计划](../../src/write/spamap/plan.rs)为新建 BRAN 实算出 Head 的 k=1 条目时，才对仍为空且没有显式 CACHID 的草稿[初始化一次](../../src/write/cachid.rs)。仅使用外部回退条目不会触发此路径。
- `a556958` 在[事务](../../src/write/transaction.rs)中记录同批撤销成员的所属新 BRAN。完成成员解析后只处理仍然存活的空分支。两次撤销、保留其他成员、整支删除、已生成头段均有回归。优化版在第 9 节的最小输入中，V1、V2、V2h 仍无显式值，V3a、V3b 和 FIT 为 1。另起会话 244 删除 FIT 的弯头后读到 2。
- `40a85ff` 修复 V3a、V3b 的 page 1 差异。撤销弯头后记录已消失，成功提交仍须消耗自动发出的 `24383/101744`。旧 IO 会留下下一编号 101744。现在与 E3D 一样为 101745。提交时在写锁内核对物理计数器，即使 page 0 未前进也不能重复发号。另测迁移时指定的编号、预留号、旧基线合并和不提交时的行为，见[桶计数回归](../../tests/write_stage10_bucket.rs)。

### 复验

在工作树根目录用 PowerShell 7 运行。先按[验收记录](2026-12-17-write-validation.md)设置 `$project`、`$install` 和 `$work`。同一批次复用已标记的两份私有副本，每例还原所列库，已有结果保留。备好足够空间，发生错误时保留当次目录并检查结果。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline --test write_stage10_bucket
if ($LASTEXITCODE) { throw 'Bucket tests failed' }
cargo test --locked --offline --test project_write_cli -- empty_branch_cache cancelled_elbows x5_empty_branches committed_elbow_then_delete batch_deletes_a_new_elbow
if ($LASTEXITCODE) { throw 'BRAN tests failed' }
$scratch = Join-Path $work 'x5'
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw 'Frozen input check failed' }
try {
    foreach ($name in 'v1','v2','v2h','v3a','v3b','fit') {
        pwsh -NoProfile -File tools/e3d/project_parity.ps1 -Project $project -InstallDir $install -Scratch $scratch -Case "tools/e3d/parity_cases/project/x5-$name" -WaitForIdleSeconds 150
        if ($LASTEXITCODE) { throw "Inspect x5-$name and its databases before continuing" }
    }
} finally {
    pwsh -NoProfile -File tools/mission/check-samples.ps1
    if ($LASTEXITCODE) { throw 'Frozen input changed' }
}
```
