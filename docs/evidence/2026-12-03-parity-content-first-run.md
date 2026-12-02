# 取证：对拍第一次比较会话写出的内容（`NEW EQUI` 场景）

日期：2026-12-03
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A1
规则：无。本文不涉及 `src/core_rules.rs`。没有开 IDA，证据都来自真 E3D 写出的文件。

## 环境

| 项 | 值 |
|---|---|
| E3D | `E:\reverse\e3d\shadow_e3d31_gen_model_test\des.exe`，经 `gen-model\target\debug\l3_suite.exe --check-driver` 驱动 |
| 起点 | 冻结样本 `D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams8000_0001`，最新会话 1214 |
| 场景 | `tools/e3d/parity_e3d.mac.template`：到 ZONE `/1RX03-MSUP`（`24384/47`），`NEW EQUI /E3DIO-PARITY`，`SAVEWORK` |
| 比较器 | `e3d-descriptor session-diff --page0 --content`，分支 `wp/a1-content-diff` |
| 真机运行 | 02:21（A0 的门禁，只比会话页与页 0）与 03:13（`--content`） |
| 日志 | `D:\work\plant-code\e3d-io-backup-20261202\logs\`：`22-a0-parity-gate.log`、`30-a1-content-on-a0-copies.json`、`32-a1-offline-recheck.json`、`33-a1-parity-gate.log`、`33-a1-parity-gate.diff.json` |

## 结论

旧门禁只比会话页和页 0，这个场景一直是 PASS。比到记录和表以后，同一次运行的两份文件有 5 处不同。

| # | 作用域 | 位置 | E3D | e3d-io | 定性 |
|---|---|---|---|---|---|
| 1 | record | ZONE `24384/47` 的成员表 | 新 EQUI 在第 0 位 | 在第 124 位 | 场景文件的错，已改 |
| 2 | record | EQUI `24384/26731` 的显式属性流 | `TYPEX`、`NAME` | `NAME`、`TYPEX` | 写入路径的差异，待修 |
| 3 | table | `CLAIM`，键 `24384/47`（ZONE） | `[0, 19]` | `[0, 1215]` | 写入路径的差异，待修 |
| 4 | table | `CLAIM`，键 `24384/26332`（DBMETA `/*METABLOB HASH`） | `[4, 301]` | `[0, 301]` | E3D 会话自己的状态，豁免 |
| 5 | table | `CLAIM`，键 `24384/26333`（DBMDAT） | `[4, 1198]` | `[0, 1198]` | 同上 |

`CLAIM` 的值是两个字：认领者、会话号（`src/index/claim.rs`）。

比下来相同的部分：

- 两边改动的元素都是 2 个，ZONE 重写、EQUI 插入。新元素的 refno 都是 `24384/26731`。
- 两条记录的记录头与隐式区逐字相同。EQUI 的隐式区是 22 个字，都是建元素时的缺省值，两边一致。
- `NAME` 表 1839 项、`TYPEX` 表 5945 项相同。另有 6 张表两边都没有写。
- 页 1 相同。
- 共同起点（会话 1214）的 27 227 页逐页相同。

### 1 新成员的位置

E3D 在属主处发 `NEW`，新元素进成员表的第 0 位。`tools/e3d/parity_ops.json` 的 `insert` 没有写 `at`，缺省是 `last`，所以 e3d-io 把它放在 125 个成员的最后。这是两边没有做同一个操作，不是写入路径的差异。已把场景改成 `"at": "first"`，改后这一处消失（`32-a1-offline-recheck.json`、03:13 的真机运行）。

### 2 `TYPEX` 与 `NAME` 的先后

两份文件里这条 EQUI 记录的显式块，直接读页 27229 的原始字：

```text
E3D     00CC6B3F 38000002 00000001 000B0D89   0009C18E 3C000005 0000000D 2F453344 494F2D50 41524954 59000000
e3d-io  0009C18E 3C000005 0000000D 2F453344 494F2D50 41524954 59000000   00CC6B3F 38000002 00000001 000B0D89
```

`00CC6B3F` 是 `TYPEX`，数据 `[1, 000B0D89]`（`EQUI`）。`0009C18E` 是 `NAME`，13 字节的 `/E3DIO-PARITY`。两边的属性与数据相同，先后相反。

e3d-io 这边的来历：`Transaction::insert` 先写调用方给的值和名字，`TYPEX` 在落盘时由 `reverse::ensure_typex` 追加在最后（`src/write/mod.rs`）。`src/write/transaction.rs` 里的注释说这是「the order E3D 3.1 itself writes」，与本次实测不符。

推断，没有验证：E3D 建元素时就写下 `TYPEX`，`NEW EQUI /名字` 里的名字是随后设的，所以 `TYPEX` 在前。只看了这一条记录。语料里 E3D 自己写的记录是什么顺序，没有统计。

### 3 属主的 `CLAIM` 会话号

ZONE `24384/47` 的记录在两边都被重写了（成员表 124 个变 125 个）。E3D 把它的 `CLAIM` 项留在会话 19，e3d-io 改成了当前会话 1215。

e3d-io 这边的规则写在 `src/write/claim.rs` 开头：记录被重写的主元素，会话号就提到当前会话；core 里的「是否真的变了」那道门（`sub_5B06C40`）没有实现，写了就算变了。

同一份 E3D 文件里有一个对照：退出时的 meta 会话 1216 改写了 DBMDAT `24384/26333` 的值，它的 `CLAIM` 会话号从 1198 变成了 1216。所以 E3D 在元素自己的属性变了的时候会提会话号。

推断，没有验证：`sub_5B06C40` 不把「只多了一个成员」算作改动。依据只有这一个场景。

### 4、5 E3D 对自己元数据元素的认领

用比较器在 E3D 那一份文件自己身上比相邻的会话，得到这两个元素的 `CLAIM` 值：

| 会话 | DBMETA `24384/26332` | DBMDAT `24384/26333` |
|---|---|---|
| 1214，起点 | `[0, 301]` | `[0, 1198]` |
| 1215，`SAVEWORK`，会话页的 `RUNUM` 是 4 | `[4, 301]` | `[4, 1198]` |
| 1216，`Saving Meta Data.` | `[0, 301]` | `[0, 1216]` |

E3D 的会话开着的时候，用自己的写入者编号认领这两个元数据元素，退出时释放。e3d-io 不是一个会话，不认领任何东西，保留原来的 0。这与 `RUNUM` 被豁免是同一个理由（决定 D2）。

豁免表加了两行，限定到这两个名词：`table	CLAIM:value:0@DBMETA`、`table	CLAIM:value:0@DBMDAT`。没有写成 `CLAIM:value:0`，那样会把所有元素的认领者都放过去。

## 页 0 的 `EXPNG`

A0 的真机运行（02:21）里 `EXPNG` 两边差 2：起点 2744，E3D 写完 2746，e3d-io 2744。03:13 这次页 0 只有 10、94、96 三个字不同，`EXPNG` 两边相同，E3D 没有动它。

两次运行的区别：02:21 那次工作目录是空的，整个项目是刚从冻结样本拷过来的；03:13 这次项目副本还在，只把 `ams8000_0001` 重置了。

推断，没有验证：`EXPNG` 动不动取决于项目副本里留着的用户状态，刚拷来的项目带着拷贝时的状态，E3D 第一次打开时清掉。它与场景里的操作无关。豁免表里这个字的理由原来写的是「退出时的 meta 会话加 1」，已补上这两次的实测值。

## 复现

```powershell
# 真机：E3D 与 e3d-io 各写一份，再比
pwsh -NoProfile -File tools/e3d/parity_gate.ps1

# 不起 E3D：拿上一次门禁留在 D:\e3dio-parity 的两份文件再比
e3d-descriptor session-diff --input-a D:\e3dio-parity\AvevaMarineSample\ams000\ams8000_0001 --session-a 1215 `
  --input-b D:\e3dio-parity\e3d_db --page0 --content --exempt-file tools\e3d\parity_exempt.tsv

# E3D 自己的相邻会话，看 CLAIM 的认领者怎么变
e3d-descriptor session-diff --input-a <E3D 那份> --session-a 1214 --input-b <同一份> --session-b 1215 `
  --content --exempt-file tools\e3d\parity_exempt.tsv
```

03:13 的真机结果：

```text
session   diffs=7     unexempted=0
page0     diffs=3     unexempted=0
base      diffs=0     unexempted=0
elements  diffs=0     unexempted=0
record    diffs=1     unexempted=1
table     diffs=3     unexempted=1
page1     diffs=0     unexempted=0
FAIL parity
```

未豁免的 2 处就是上表的第 2、3 条。

## 没有做的

- 第 2、3 条没有修。修之前各要先取证：第 2 条要统计语料里 E3D 写的记录中 `TYPEX` 相对其他显式属性的位置；第 3 条要在 IDA 里看 `sub_5B06C40`，再用一个「改 ZONE 自己的属性」的场景对照。
- 比较器不比位置。这次能看到的位置差别有：E3D 在页 27229 先写 ZONE 后写 EQUI，e3d-io 相反；会话页在 27243 与 27244。这些不计入结果。
- 只有 `NEW EQUI` 一个场景。其余操作要等 A2 的场景矩阵。
