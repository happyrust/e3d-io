# 元素流格式（`e3dio-dump/1`）

`e3d-descriptor dump` 写、`e3d-write load` 读的文件格式。一本库的一个会话写成一个流；把流灌进一本 DESI 库，就是在那本库上追加一个会话。计划：`docs/plans/2026-12-03-full-database-write-out-plan.md` §4「B4」。

状态：第 1 版，等用户评审。

## 一眼看懂

```jsonl
{"e3dio_dump": 1, "db_type": "DESI", "dbno": 8000, "session": 444, "source": "ams8000_0001"}
{"refno": "24384/1", "noun": "SITE", "owner": "/*", "name": "/SITE-A", "attrs": {"DESC": "主装置区"}}
{"id": "z1", "noun": "ZONE", "owner": "=24384/1", "name": "/ZONE-A1"}
{"id": "pump", "noun": "EQUI", "owner": "@z1", "name": "/P-101", "attrs": {"POS": "1000 2000 3000"}}
{"id": "b1", "noun": "BOX", "owner": "@pump", "attrs": {"XLEN": "300", "YLEN": "200", "ZLEN": "100"}}
{"id": "pipe", "noun": "PIPE", "owner": "@z1", "name": "/L-1"}
{"id": "bran", "noun": "BRAN", "owner": "@pipe", "attrs": {"HREF": "@pump", "TREF": "/P-102"}}
{"id": "g", "noun": "GROU", "owner": "...", "references": ["@b1", "=24384/1"]}
```

## 文件

- UTF-8，JSON Lines：一行一个 JSON 对象。空行跳过。开头的 BOM 去掉。没有注释。
- 第一行可以是**头**：带 `"e3dio_dump": 1` 的对象。`1` 是格式版本；别的版本号拒读。其余字段（`db_type`、`dbno`、`session`、`source`、`user`、`comment`）只是来历说明，`load` 不据此改变行为，只把 `user` / `comment` 当作命令行没给时的会话用户与备注。头只能在第一行。
- 其余每行是一个**元素**，按下节的字段。

## 元素行

| 字段 | 必填 | 值 | 说明 |
|---|---|---|---|
| `refno` | 与 `id` 至少一个 | `"w0/w1"` 或 `"=w0/w1"` | 元素的 refno。给了就照用（见「refno」） |
| `id` | 与 `refno` 至少一个 | 非空字符串 | 流内的名字，别处用 `@id` 指它。全流唯一 |
| `noun` | 是 | 名词名，如 `"BOX"` | 大小写不论。不能是 `WORL`、`MNUM`（每本库自带，见「不在流里的」） |
| `owner` | 是 | 元素指称（下节） | 属主。流内的属主必须在本行之前出现 |
| `name` | 否 | `"/NAME"` | 元素的 `NAME`。全流唯一，也不能与目标库已有的名字重 |
| `attrs` | 否 | 对象：属性名 → 文本 | 与 `e3d-write apply` 同一套解析（`write::value`）。值也可以是 `{"value": "…", "hunk": true}`，存成记录外的 hunk；传 `"unset"` 可显式去掉新建元素时的缺省显式字段 |
| `udas` | 否 | 对象数组 | 内联显式 UDA：每项为 `{"hash": u32, "type": u16, "text": "…"}`（类型 `0x3C00`/`0x2800`）或 `{"hash": u32, "type": u16, "words": [u32, …]}` |
| `aabb` | 否 | 六个数 `[xmin, ymin, zmin, xmax, ymax, zmax]` | 世界坐标毫米，与 `apply` 相同（强制覆盖） |
| `spamap` | 否 | 对象数组 `[{"k": u32, "aabb": [f64; 6], "flags": u32}, …]` | 源库 `SPAMAP` 兜底框：已坐实规则能自算的照旧自算，其余按 `MAPKEY` 编码流里的兜底框；空数组 `[]` 表示源库该元素确实无 `SPAMAP` 条目 |
| `references` | 否 | 元素指称的数组 | 只用于成员是引用的名词（`GROU`）：按数组顺序成为它的引用成员 |

别的字段拒读。`attrs` 里不能有 `NAME`（用 `name`）、`TYPEX`、`CACHID`、`SPAMAP`（写侧自己维护）。`UNIPAR` 可选：有 `DESP` 时若未单给 `UNIPAR`，写侧自动写成等长 `NONE`。

### 元素指称

`owner`、`references` 的每一项、以及引用型属性（存储类型 4、8、16、17）的值，都用同一种写法指一个元素：

| 写法 | 指的是 |
|---|---|
| `@id` | 流里 `id` 为它的元素 |
| `=w0/w1`（或 `w0/w1`） | 流里 `refno` 为它的元素；没有就是目标库里已有的元素 |
| `/NAME` | 流里 `name` 为它的元素；没有就是目标库里已有的元素 |
| `/*` | 目标库的 `WORL` |
| `nulref` | 空引用（只用于属性值） |

`owner` 指流里的元素时，那个元素必须在本行**之前**；指目标库已有的元素没有这个限制。引用型属性和 `references` 可以指流里**任何位置**的元素，包括后面的。

### 成员次序

同一属主下的元素，在流里的先后就是它们在属主成员表里的先后（每个都排到已有成员之后）。

## `load` 的语义

- 一次 `load` 写一个会话。整个流要么全写进去，要么一个字节都不写：任何一行出错，库文件字节不变，报告指出第几行和原因。
- 先通读整个流做检查，再分两遍写：
  1. 第一遍按行序插入每个元素（名词、属主、名字），给每个元素定下 refno；
  2. 第二遍设每个元素的 `attrs`、`udas`、`aabb`、`spamap`、`references`。所以引用可以指后出现的元素。
- 拒读拒写的流（举例）：成员先于属主；`id`、`refno` 或 `name` 在流内重复，或 `name` 与目标库已有的名字重；`refno` 与目标库已有的元素撞号，或不属于目标库（`dbno` 不同）；未知名词、未知属性、属性值解析不了；JSON 坏了；未知字段。
- `SPAMAP`、页 1 计数器、`NAME` / `TYPEX` / 反向引用表、`CACHID` 都由写侧照常维护，与 `apply` 一样。`--spatial require|skip|off` 与 `apply` 同义，缺省 `require`；挂载目录库请传可重复的 `--catalogue <file>`。

### refno

- 流里给了 `refno` 就照用；页 1 的计数器照常抬高到用过的号之上。
- 没给的由写侧铸新号。铸号之前先把流里所有给定的 refno 预留，所以新铸的号不会撞上后面给定的号。
- `--renumber`：把流里每个 `refno` 都当成名字，全部铸新号，流内指向它们的 `=w0/w1` 跟着改。用于灌进 `dbno` 不同的库（迁移）。

## `dump` 写什么

`e3d-descriptor dump --db <库> [--session N] [--schema <目录>] [--out <文件>]`：

- 头一行，然后从 `WORL` 起按成员表先序走（先属主，再按成员次序走每个成员），每个元素一行。
- 每行都写 `refno`、`noun`、`owner`（属主是 `WORL` 时写 `/*`，否则写 `=w0/w1`）、有名字时写 `name`。
- `attrs`：值与新建同名词元素时的缺省值不同的属性，文本用读侧的 `Display`（与 `write::value` 互逆，`tests/value_text_round_trip.rs` 证过；类型 17 引用数组按引用展开成 `=w0/w1 …`）；若新元素的 chunk-2 显式缺省字段在源记录里并不存在（E3D 读作 `unset`），则导出为 `"unset"`。不写 `NAME`、`TYPEX`、`CACHID`、`SPAMAP`，以及可通过 `DESP` 自动推导的全 `NONE` `UNIPAR`。hunk 写成 `{"value": …, "hunk": true}`。
- `udas`：记录显式流里的内联 UDA（哈希大于 `0x171FAD39`）。
- `GROU` 的引用成员写成 `references`，不当作子元素走。
- `spamap`：源库含 `SPAMAP` 表时导出各元素的 `{k, aabb, flags}` 条目（无条目但属空间或分支成员的元素写 `"spamap": []`）；灌入在 `require` 下优先按已坐实规则（及挂载目录库）自算，未覆盖或待定条目再回退到流里的 `spamap` 兜底框。
- 写不出文本的值让 `dump` 拒绝并指出元素与属性：例如存的是公式的值或以 hunk 存放的 UDA。

## 不在流里的

- `WORL` 与 `MNUM`：每本库建库时就有（`e3d-write create`），流里不写、不能写。`WORL` 自己的属性第 1 版不导出。
- 会话历史：只有某一个会话的状态（计划 §7，用户决定不重放）。
- 只做 DESI 库。

## 例子

```text
e3d-descriptor dump --db ams8000_0001 --out a.jsonl
e3d-write create --db B --dbno 8000 --sub-type 1
e3d-write load --db B --dump a.jsonl
```
