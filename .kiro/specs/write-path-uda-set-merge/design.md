# Design Document

e3d-io 写路径——类型 18（UDASTB）按条目集合合并（write-path-uda-set-merge）

## Overview

`three_way_with_standing` 的显式字段循环里，为 `type_code == 18` 的字段加一个条目级调和分支：双方都相对 base 改了同一集合字段且结果不同 → 按 `sub_5B0A920` 的调和矩阵做集合复合，而不是整字段取一边。

```mermaid
flowchart LR
  T0["T0 取证<br/>IDA 调和矩阵 + 全库设值普查 +（可选）TTY fixture<br/>需求 1"] --> T1["T1 写侧<br/>three_way_with_standing 集合调和分支<br/>需求 2"]
  T0 --> T2["T2 测试与门<br/>合成矩阵测试 + 回归<br/>需求 3"]
  T1 --> T2
```

T0 是 T1 的唯一硬依赖；T2 最后做。取证未坐实的细则按需求 1.5 退回现状，不产生行为变化。

## Architecture

### 改动面（已核实的布局事实）

- 显式字段线：`[hash][type_code<<16 | data_words][data…]`，`parse_explicit_fields()` 直接给出 `(hash, type_code, Vec<u32>)`——**判别字段类型不需要模板**。
- `UDASTB`：`storage_type_code=18`、`logical_count=1000`、`word_offset=0`——只在显式流出现，隐式区不动。
- 合并入口：`src/write/record.rs` `three_way_with_standing` 的 `touched` 循环（L1112–1131）。
- `three_way_clashes` 预览函数同路径。

### 写侧改动点（T1）

`touched` 循环当前逻辑：

```rust
if in_base == in_working { continue; }            // writer 没改 → latest 原样站住
if flush && value_of(&latest_fields, hash) != in_base { continue; }  // ExtractFlush: committed 赢
match in_working { /* writer 整字段覆盖 */ }
```

新增分支（D2：仅双方同改才调和）：

```rust
let in_latest = value_of(&latest_fields, hash);   // 现在总是需要
if in_base == in_working { continue; }
if flush && in_latest != in_base { continue; }
if in_latest != in_base && in_working.is_some_and(|(tc, _)| tc == SET_TYPE) {
    // 双方同改一个集合字段 → 条目级调和（按 T0 坐实的矩阵与序）
    merge_set_field(&mut merged_fields, hash, in_base, in_latest, in_working);
    continue;
}
match in_working { /* 原逻辑 */ }
```

`merge_set_field`（新私有函数，同文件）——T0 已坐实的语义：

**记录格式**（`sub_5B0BF60` n44-56 + `sub_5AB4BB0`）：字段数据 = `[len][key][payload…]` 变长记录串，`len` 含自身；`sub_5B0BF60` 按 len 跳遍累加总长即字段词数。**定位匹配**（`sub_5AB4BB0`）：`len` 相等 + 前 `max(1, len-2)` 个 payload 字相等——记录末字（trailer）不参与比较。**键**（`sub_5B06590` n72-88）：diff 去重表收集的是记录第 1 个 payload 字（key）；差分粒度 = 整条记录，"改 payload" = 删旧加新。

**调和矩阵**（`sub_5B06590` diff + `sub_5B0A920` replay）：

```text
my_adds     = working 中 base 按内容定位不到的记录（含同 key 不同 payload）
my_removes  = base 中 working 定位不到的记录
their_*     = 对称
result      = latest 序遍历时保留「未被 writer 删」的记录（in base ∧ in latest ∧ not in working → 删），
              再追加 my_adds 中 key 未占用的记录（key 去重，committed 先占位 ⇒ 同键 committed 赢）
result 为空 → 字段整体不写（等价于删除字段）
```

集合论下天然无冲突：`my_adds ∩ base = ∅`；同 key 双增由键去重裁为一条；语义失败路径只有写失败 23→576（IO 层），无不可调和分支 ⇒ **不新增 `ClashSite`**，且 `three_way_clashes` 对可解析 type-18 字段不再报 `ExplicitAttribute`（P5）。

**解析失败回退**：任一侧数据不能按 `[len][…]` 切出合法记录（len=0 或越界）→ `merge_set_field` 返回 `None` → 走原整字段逻辑（PlainSaveWork 下 writer 赢、ExtractFlush 下 committed 赢）。

**字段缺失 = 空集**：一侧把字段整个删掉 = 该侧记录集为空，参与同一公式（latest 删字段 ⇒ 所有 base 记录视作被 latest 删，只剩 my_adds）。

**`MergeMode`**（`sub_5B18A20` n336-350 坐实）：`dword_6A54260` — mode 1 `flag = (v118 > v105)`；mode 3/4 恒 1。`sub_5B0F1E0` n155：仅 `flag==0`（三方调和路径）才跑 `sub_5B0A920`；flag==1 是单边/flush 类路径，不做调和。e3d-io 对应：ExtractFlush 维持 committed 优先（既有早退），调和分支只在 PlainSaveWork 生效——与 core 一致。

## Components and Interfaces

### 取证工具（T0，`examples/` 探针，不加常驻子命令）

- `examples/uda_set_census.rs`：按 `IndexCursor` 逐 extent 遍历每个库的全部元素记录，`parse_explicit_fields` 找 `type_code==18 && !data.is_empty()`；每库一行 JSON `{path, set_fields, entries_total, samples}`；目录输入按 `spamap-census` 惯例递归收集 `*_0001` 等库文件、按路径排序、输出确定性。无需模板——字段线自描述。
- IDA 取证（`tools/ida/ib.ps1`，只读）：`sub_5B0F1E0` 调用者 → `sub_5B06590`/`sub_5B0A920` 逐分支 → `sub_5AB91B0`/`sub_5AB71B0`/`sub_5AB4BB0`/`sub_5AB4C60` 的存储序假设 → `sub_5B01340` 语义。
- 真机 fixture（可选，`tools/e3d/`）：TTY 附加 UDA 的操作序列若探明，进 `parity_ops.json`/宏复用 parity_gate 框架；不可探明标「未坐实」。

### 写侧（T1）

| 文件 | 改动 |
|---|---|
| `src/write/record.rs` | `three_way_with_standing` touched 循环加集合调和分支 + `merge_set_field` 私有函数 + `SET_TYPE = 18` 常量（命名随仓库风格） + 单测（`#[cfg(test)]` 模块扩，沿文件内既有 `three_way_*` 测试风格） |
| `src/record/descriptor.rs` | 仅在 `Word` 形状或 `RawWords` 文档处补一句「18 = UDASTB 集合，写侧按条目调和」指路注释（无行为变化；可选） |

无新数据结构：`Vec<u32>` 进出，`merge_set_field` 纯函数可单测。

## Correctness Properties

| # | 性质 | 验证 |
|---|---|---|
| P1 | 集合复合正确性：result = committed 序保留（未被 writer 删者）+ my_adds（key 去重）；增增同键 committed 赢、删删双删 | 13 个合成矩阵单测逐行断言输出词向量 |
| P2 | 单边改不变：in_base == in_latest 时结果 = working 字段，字节同现状 | 单测 + 既有 three_way 测试不回归 |
| P3 | 非 18 字段零变化：调和分支要求三方现存视图的 type_code 全为 `18<<10` | 单测负例 + 全量回归 |
| P4 | 匹配语义忠实：len 相等 + 前 max(1,len-2) payload 字相等；trailer 不参与匹配；key = payload[0] | 单测（trailer 差异不算删除） |
| P5 | `three_way_clashes` 与 `three_way_with_standing` 对同输入一致：可解析 type-18 不报 clash，不可解析仍报 | 单测 |
| P6 | golden 零漂移：普查坐实语料无设值实例（1002 库 / 2217 万元素 / set_fields=0） | 全量回归，golden 不重录 |
| P7 | （未坐实）真机 parity：装机语料无一 populated UDASTB，无法构造 E3D 侧 oracle——合成测试即验收 oracle | 记录在证据文档 |

### 不作为性质的条款

- TTY 附加 UDA 操作序列本身：为 fixture 服务的取证手段，不构成产品行为。
- `sub_5B01340`（type-18 字段的 B+ 树索引写入）：合并输出落盘时 core 另建按 key 的 B+ 树索引（`sub_5B0A920` n172 调用点）——本期只调和字段数据本身；B+ 树页是否需随 UDASTB 设值一并写，待出现真实设值样本再取证，Evidence_Doc 记录为未决。
- core 按位 replay 的精确位置序（`sub_5AB91B0`/`sub_5AB71B0` 的位置参数语义）未逐指令还原：实现采用「committed 序 + writer adds 追加」的确定序——记录集语义一致；位置序差异对 reader 不可见（记录按 len 自界定，成员判定与序无关）。
