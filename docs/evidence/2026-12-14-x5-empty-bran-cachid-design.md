# X5 实验设计：空 BRAN 的 CACHID 单变量真机变体

2026-12-14 在 `wp/project-write-next` 的 `cb6c2c9` 设计实验。2026-12-17 已完成 IO 副本的五组对照及跨会话删除，结果见第 9 节。E3D 对照仍待运行，保留现有 BRAN 的 CACHID 写入规则。

## 执行前要先定的事

1. 真机解锁：需要已批准、DLL 身份可验证的 E3D 3.1 环境。静态复核记录里现存 `core.dll` 与 IDB 同目录那份 SHA 不同，执行时必须记录运行用的 DLL SHA-256。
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
4. 附带：session-diff 的 `header:10` 与 `explicit:CACHID` 两项、两侧 sesno、DB SHA-256、运行时 core.dll SHA-256。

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
=/E3DIO-X5-V3A-BRAN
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
=/E3DIO-X5-V3A-BRAN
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
=/E3DIO-X5-V3B-BRAN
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
=/E3DIO-X5-V3B-BRAN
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

## 7. 执行前检查清单

- [ ] 真机已解锁；记录 core.dll SHA-256，写明与 IDB 输入是否一致。
- [ ] 没有 `des` 进程（脚本会拒绝运行）。
- [ ] 每例用新的空 Scratch（`D:\e3dio-x5-v1` 等），不复用 N2/W5 目录。
- [ ] 用例目录在工作树外，例如 `pwsh -File tools/e3d/project_parity.ps1 -Case D:\e3dio-x5-cases\v1 -Scratch D:\e3dio-x5-v1`。
- [ ] 先跑 `-PrepareOnly` 确认 io 半边被接受；V1/V3b 不被接受时只跑 E3D 半边，并在结果里写明。
- [ ] 日志有 BEGIN/END 标记、PML-ERR 为 0、E3D 写出新 session，否则判未判。
- [ ] 按 §4 读盘，结果填进 §5，每例单独下结论。
- [ ] 运行后工作树 git status 与运行前一致。

## 8. 2026-12-14 设计阶段的工作

- 只读核对；未启动 E3D、未写数据库、未改 `src/write/`。
- CodeGraph 临时目录已删除；工作树 git status 前后一致，没有留下 `.codegraph/`。

## 9. 2026-12-17 的 IO 副本对照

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

以上结果只约束 IO 副本。实机初始化、签名检查及剩余验收条件见[写入验收记录](2026-12-17-write-validation.md)。保留原有豁免表，不使用 `20765113` 作为固定初值。
