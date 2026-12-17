# 类型 18（UDASTB）集合合并取证（ida-bridge 实证 + 全库普查）

> 2026-12-17 更正。以下内容保留作历史分析。第 3 至 7 节有关磁盘布局、末字、零样本和未实现索引的结论已由[实库读写复验](2026-12-17-udastb-roundtrip.md)更新。原普查错误地比较裸类型 18。实际字段带计数，索引含末字，已在 12 个库的副本上复验。

日期：2026-11-18
任务：为 `three_way_with_standing` 的 type-18 显式字段双方同改场景取证 core.dll 的条目级调和机制，作为
`.kiro/specs/write-path-uda-set-merge/` 的实现依据。
承继：`docs/evidence/2026-11-16-write-path-vs-core-dll.md`（§2.4 初步解出 `sub_5B0F1E0` 为 type-18 调和入口，
本文将其完整展开到可实现粒度）。

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256 | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| IDA 版本 | `9.2` |
| 实例 | `idalib-64292` |
| HEAD | `a14d6a651a6dda91d5ea0361e592282199c40ce9` |

行号（n…）指 `pseudocode WHERE func_ea = …` 行号。

## 1. 分派面：type-18 不走通用属性合并

`sub_5B0ED40`（逐属性合并驱动，被 `sub_5B0FDC0` 元素级合并调用）按 changed-attr 三元组 `(hash, type, ?)`
分派，n121-134 与 n183-189 两处识别 `type==18` 后：

- 调 `sub_5B0F1E0(a1, attr_idx, v?, 0, flag, bufs)`；
- **`goto LABEL_39` 跳过通用属性合并 `sub_5B0D950`**——type-18 字段完全由 `sub_5B0F1E0` 自理，无整字段 LWW。

`sub_5B0F1E0` 亦被 `sub_5B0FDC0` 直接调用（第二调用点）。

## 2. 调和模式选择：`dword_6A54260`

`sub_5B18A20`（合并会话建立）n336-350 写该标志：

| mode（v10） | `dword_6A54260` |
|---|---|
| 1 | `v118 > v105`（`sub_5B15940` 取出的两个会话序数比较） |
| 3, 4 | 恒 1 |

`sub_5B0F1E0` n155：`!dword_6A54260 && !sub_5B0A920(...)`——**仅 flag==0（真三方调和路径）才跑 `sub_5B0A920`**
；flag==1 为单边/flush 类路径，只跑 diff 不跑调和。e3d-io 的 `PlainSaveWork` 三方合并对应 flag=0；
`ExtractFlush` 维持 committed 优先（与 flag=1 语义一致）。

## 3. 字段数据布局：变长记录串

`sub_5B0BF60`（拉取一侧视图，n44-56）：type 18 时按首字跳遍——`v15 += *v16`、总长 `+= *v16`——
即字段数据 = **`[len][…]` 长度前缀记录串，`len` 含长度字本身**，总词数 = 各记录 len 之和。

`sub_5AB4BB0`（记录定位器）逐记录验证：`a4 == v9-2`（len 相等）后按 `v9-2` 个 payload 字（len 字之后）
比较，**末字不参与匹配**——记录形如 `[len][key][payload…][trailer]`，trailer 不计入内容等同。
循环首迭代无条件比对一个 payload 字，故实际比较 `max(1, len-2)` 字：len=2 比 1 字（key），
len=1 恒匹配（退化）。

`sub_5B06590`（差分）n31-55：逐记录走 A 视图，对 B 视图定位（type 18 → `sub_5AB4BB0`，其余 →
`sub_5AB4C60` 线性）；未命中者把**记录 +1 处的字（key，即第一个 payload 字）** 去重收集进全局
`dword_6A54270`（n72-88，数组满时 `realloc +64` 扩容）。哨兵 `0x80000001` 只查非-18 扁平数组
（n42）——type-18 记录被物理移除，不留墓碑。

**推论**：集合差分粒度 = 整条记录；「改 payload」= 旧记录未命中（删）+ 新记录（加）；条目身份 = key。

## 4. 调和 replay：`sub_5B0A920`

两个对称循环（n241+ 与 n106+）：对一侧视图的每条记录在另一视图/当前输出中定位，命中/未命中分支分别
走 `sub_5AB71B0(a2, pos+1, a3)`（按位删）或 `sub_5AB91B0(a2, pos, a3, record_ptr, &flag, buf, …)`（按位插）。
`dword_6A54270` 键表在两循环中查重（n142-147 / n277-282）——同一 key 只处理一次。

**唯一失败路径**：写失败 23 → `sub_5AE5E00(23, hash)` → 上抛 576（`sub_5B0BF60` n27-36 同模式）。
**无语义不可调和分支**——集合复合天然无冲突。

`sub_5B01340`（n172 / `sub_5B0A920` 调用点）：按 key 的 B+ 树索引写入，是字段数据之外的盘上索引结构
（与 2026-11-16 §2.4「UDA 条目对应独立 B+ 树的键」一致）。本期不实现——装机语料无任何 populated
UDASTB 可校验其必要性，记未决。

## 5. e3d-io 采用的等价模型

```
set_records(data)  : [len][…] 切分；len<2 或越界 → None（回退整字段逻辑）
                     len<2 的记录没有 key 的位置，见 GitHub #30
same(a, b)         : len 相等 ∧ 前 max(1, len-2) payload 字相等（trailer 不比对）
key(r)             : r[1]（len≥2 恒成立；写入与按键索引都走 set_records）
result             : latest 序遍历，丢「in base ∧ not in working」者（writer 删）；
                     再按 working 序追加 base 中定位不到的记录，key 去重（committed 先占位赢）
result 为空        : 字段整体不写（等价删除）
```

对照 core：result 集合 = `(base ∖ my_del ∖ their_del) ∪ my_adds ∪ their_adds`——与 diff+replay
序列的集语义相同；记录序取「committed 序 + writer adds」而非逐位 replay 的精确位置（未逐指令还原，
reader 层按 len 自界定、成员判定与序无关，差异不可见）。

## 6. 全库普查（`examples/uda_set_census.rs`）

```
cargo run --example uda_set_census --release -- "D:\AVEVA\Projects\E3D3.1"
```

| 项 | 值 |
|---|---|
| 库文件 | 1,002（`*_0001`，AvevaCatalogue / AvevaMarineSample / AvevaPlantSample / YCYK-E3D / ZDJ） |
| 元素记录 | 22,174,975 |
| `type_code==18 && !data.is_empty()` | **0** |

装机全语料无一 populated UDASTB：无真实设值样本可比对字节布局，**合成矩阵测试为验收 oracle**；
TTY fixture 不可构造（UDA 目录无现成定义可附加），标未坐实。

## 7. 未坐实清单

| 项 | 状态 |
|---|---|
| `sub_5AB91B0`/`sub_5AB71B0` 位置参数的精确语义（replay 的条目序） | 未逐指令还原；实现取确定序，集合语义一致 |
| `sub_5B01340` B+ 树是否随 UDASTB 设值必需落盘 | 未决——无真实样本；出现 populated 实例时再取证 |
| `dword_6A54260` 的 v118/v105 具体口径（`sub_5B15940` 返回值） | 只坐实比较关系与 mode 分派，未展开 |
| type-18 字段的真实字节布局（UDASTB 记录 payload 结构） | 无 populated 语料；记录壳层 `[len][key][…]` 已坐实 |
| TTY 附加 UDA 操作序列 | 未探明（无定义可附加） |

## 8. 复现命令

```powershell
# IDA 取证
tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B0ED40 ORDER BY n"
tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B0F1E0 ORDER BY n"
tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B06590 ORDER BY n"
tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B0A920 ORDER BY n"
tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5AB4BB0 ORDER BY n"
tools/ida/ib.ps1 exec --json --sql "SELECT func_ea, disasm FROM instructions WHERE disasm LIKE '%dword_6A54260%' AND mnemonic='mov'"

# 普查
cargo run --example uda_set_census --release -- "D:\AVEVA\Projects\E3D3.1"
```
