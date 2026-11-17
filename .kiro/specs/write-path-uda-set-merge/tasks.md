# Implementation Plan: write-path-uda-set-merge

## Overview

按「取证 → 写侧调和 → 测试与门」推进。T0 的 Evidence_Doc 是 T1 写侧提交的父提交门槛；T2 收尾。凡依赖 E3D_Core 行为的结论只取 `docs/evidence/` 与 ida-bridge 实证，未坐实的细则退回「整字段现状语义」（需求 1.5）。

### 依赖

- 第 1 组（T0）先于第 2 组（T1）：调和矩阵与条目序未坐实前不动 `record.rs`。
- T0.3（TTY fixture）依赖真 E3D 环境；不可达时降级为「未坐实」记录，不阻塞 T1。
- 第 3 组（T2）最后做。

## Tasks

- [x] 1. T0 取证（需求 1 → Evidence_Doc）
  - [x] 1.1 `examples/uda_set_census.rs` 设值普查探针
    - 逐 extent `IndexCursor` 遍历、`parse_explicit_fields` 找 `type_code==18 && !data.is_empty()`；目录输入递归收集库文件、按路径排序、逐字节确定输出
    - 跑 `D:\AVEVA\Projects\E3D3.1\` 全树（含 UDA 库/系统库）；有设值实例则记录路径与条目内容
    - **结果**：1002 库 / 22,174,975 元素 / `set_fields` 全为 0——装机语料无一 populated UDASTB（AvevaCatalogue、AvevaMarineSample、AvevaPlantSample、YCYK-E3D、ZDJ 全零）
    - _Requirements: 1.3_
  - [x] 1.2 IDA：`sub_5B0F1E0` 调用面
    - `sub_5B0ED40` 按属性类型分派：type 18 → `sub_5B0F1E0` 且 `goto LABEL_39` 跳过通用属性合并 `sub_5B0D950`（两处调用点 n132/n185，arg5=0/1）
    - 调用者：`sub_5B0ED40`（逐属性驱动）与 `sub_5B0FDC0`（元素级合并）
    - `dword_6A54260` 调和标志（`sub_5B18A20` n336-350）：mode 1 `flag=(v118>v105)`、mode 3/4 恒 1；`sub_5B0F1E0` n155 仅 `flag==0` 才跑 `sub_5B0A920` 调和——e3d-io 三方合并对应 flag=0；ExtractFlush 对应 flag=1 单边路径（维持 committed 优先）
    - _Requirements: 1.1, 2.5_
  - [x] 1.3 IDA：`sub_5B06590` 差分 + `sub_5B0A920` 调和矩阵
    - `sub_5B06590`：逐记录（`[len][…]`，按 len 跳）对另一视图做内容定位（type 18 → `sub_5AB4BB0`），未命中者的 **key 字**（记录 +1 处，n72-88）去重收集进 `dword_6A54270`
    - `sub_5B0A920`：双向循环 replay——按定位结果 `sub_5AB91B0` 插 / `sub_5AB71B0` 删，键去重防双加；唯一失败路径 = 写失败 23 → `sub_5AE5E00` → 576（IO 层），**无语义不可调和分支**
    - `sub_5AB4BB0` 定位：len 相等 + 前 `max(1, len-2)` payload 字相等（末字 trailer 不参与）；len=1 恒匹配（退化）
    - _Requirements: 1.1_
  - [x] 1.4 IDA：条目原语存储序假设
    - `sub_5AB91B0(a2, pos, a3, record_ptr, …)` 按位插、`sub_5AB71B0(a2, pos+1, a3)` 按位删——精确位置序未逐指令还原（无真实样本可校验），实现取「committed 序 + writer adds 追加」的确定序
    - `sub_5B01340`：`sub_5B0A920` n172 调用点，按 key 的 B+ 树索引写入——字段数据调和之外的盘上索引结构，本期不实现，标未决
    - 墓碑哨兵 `0x80000001` 只存在于**非 type-18** 的扁平数组路径（`sub_5B06590` n42）；type-18 记录物理删除不留墓碑
    - _Requirements: 1.1, 2.3_
  - [x] 1.5 真机 fixture（可选）→ **不可行，降级「未坐实」**
    - 装机全语料无一 populated UDASTB（1.1），无可参考的真实设值字节布局；TTY 附加 UDA 需要 UDA 定义库支撑，装机样本中 UDA 目录无现成定义可附加——构造不出 E3D 侧 oracle，合成测试即验收 oracle（D3）
    - _Requirements: 1.4_
  - [x] 1.6 落 `docs/evidence/2026-11-18-uda-set-merge.md`
    - 环境头 + 矩阵逐条（函数地址 + n 行号）+ 普查结果 + 复现命令 + 未坐实清单
    - _Requirements: 1.2_

- [x] 2. T1 写侧调和（需求 2）
  - [x] 2.1 `three_way_with_standing` touched 循环：`in_latest` 总是取出；三方现存视图 `type_code` 全为 `18<<10` 且双方同改 → `merge_set_field`
    - 单边改、非 18 字段、ExtractFlush 外层规则全部不变；结果空 → 字段整体不写
    - _Requirements: 2.1, 2.2, 2.5_
  - [x] 2.2 `merge_set_field` + `set_records`：记录切分（len 自界定，非法 → None 回退整字段）、匹配（len + 前 max(1,len-2) payload 字）、key 去重、committed 序 + writer adds
    - 无语义冲突分支 → 未新增 `ClashSite`；`three_way_clashes` 对可解析 type-18 不再报 `ExplicitAttribute`
    - _Requirements: 2.1, 2.3, 2.4_
  - [x] 2.3 `SET_TYPE_CODE = 18 << 10` 常量（`REFERENCE_TYPE_CODE` 同区）
    - _Requirements: 2.6_

- [x] 3. T2 测试与门（需求 3）
  - [x] 3.1 `record.rs` `#[cfg(test)]`：13 个合成矩阵测试——disjoint adds、双删交、writer 删 vs committed 留、同键 committed 赢、payload 编辑 = 删+加、trailer 不匹配、双方字段删除、空结果弃字段、不可解析回退、单边改、ExtractFlush、clash 一致性
    - _Requirements: 3.1_
  - [x] 3.2 `three_way_clashes` 一致性用例（P5）：可解析不报、不可解析（len 越界）仍报 `ExplicitAttribute`
    - _Requirements: 3.1_
  - [x] 3.3 全量回归：lib 508 测 0 失败；write_commit_parity / stage3_merge / stage6_merge / stage4_set_attribute / regression_gate / stage6_{cli,set_by_name,spread,transaction} 全过；clippy 新代码零警告
    - golden 零漂移（语料无 type-18 实例，合并路径在真实库上不触发）
    - _Requirements: 3.2_
  - [x] 3.4 真机 parity 场景 → **不可行（同 1.5）**：无 E3D 侧 oracle 可构造；豁免表无新增条目
    - _Requirements: 3.3_
  - [x] 3.5 tasks/spec 收尾：Evidence_Doc 完成项、未坐实清单回写 requirements（验收闭环记录节）
    - _Requirements: 1.5_
