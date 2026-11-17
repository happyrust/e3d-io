# Implementation Plan: write-path-commit-parity

## Overview

按「取证工具 → parity 取证 → 写侧对齐 → 门与回归」推进。T0 全是读侧子命令；T1 产出的 Evidence_Doc 是 T2–T4 任一写侧提交的父提交门槛；T5 收尾。凡依赖 E3D_Core 行为的结论只取 `docs/evidence/` 与 ida-bridge 实证，未坐实的字段退回「沿用前页」（需求 1.4）。

> **实现期修正记录（2026-11-17，真机 E3D 三次存盘实验修订 T2 语义）**：
> 页 0 计数器不是「提交时无条件清 0」——`sub_5AE38B0` n418-419 在提交点清零后，随后的 flush 还会按事件重填。实测：一次 `NEW EQUI` → `CLCCNT`=1、两次 → 2、一次 `NEW BOX`（非 primary，仅 claim Refresh）→ 1，即 **CLCCNT = 本会话增删元素数**（分派到 claims-manager 的 op 数；owner 成员表更新不分派）；`EXPNG` 为 expunge 计数（`db_expunge_user` 路径专属，普通 SAVEWORK 不动它，**保留**）；`HCCNT` 提交点清零 + 计划外高水位事件重计（e3d-io 一次性规划 append，写 0）。另坐实 E3D 退出时追加 `Saving Meta Data.`（reason 15）会话并把三计数器各再 +1——语料里 26 个非零页 0 的来源。

### 依赖

- 第 1 组（T0）先于第 2 组（T1）。
- 第 2 组先于第 3–5 组（写侧门槛）；2.4（E3D parity 实跑）依赖真 E3D 环境，环境不可达时降级为「脚本入库 + 待跑」并在 Evidence_Doc 标注。
- 第 3、4、5 组可并行。
- 第 6 组最后做。

## Tasks

- [x] 1. T0 取证工具（读侧，需求 1.1/1.3）
  - [x] 1.1 `e3d-descriptor page-words`
    - `--db <file> --page <n|latest>` 输出整页逐字 JSON；`latest` 解析为 `latest_ses_pgno`
    - 错误沿用 `Result<_, String>` 惯例
    - _Requirements: 1.1_
  - [x] 1.2 `e3d-descriptor session-tail-census`
    - `--input <file 或目录>…` 每库一行 JSON：`{path, sesno, session_page, comment_head, words_17_24, tail{…}}`；非库文件跳过、按路径排序、两次运行逐字节相同
    - _Requirements: 1.3_
  - [x] 1.3 `e3d-descriptor session-diff`
    - `--input-a/--input-b [--session-a/--session-b] [--page0] --exempt-file <tsv>`；JSON `diffs`/`unexempted`；全部豁免退出 0 否则 1
    - `tools/e3d/parity_exempt.tsv` 初值（字号 + 理由）
    - _Requirements: 1.1, 5.3_

- [x] 2. T1 parity 取证（需求 1 → Evidence_Doc）
  - [x] 2.1 Corpus 普查：`session-tail-census` 跑全部样本库
    - 452 库：字 17–24 全 0；`memext=1` 恰 23 库且全为 `reason=15`（`Saving Meta Data`/`SavePicture`）一一对应；`mempps`/`linkps` 恒 0；`runum` 各异（E3D 桶号）
    - _Requirements: 1.3_
  - [x] 2.2 attr10/attr12 可达性（页 0 字 14/15）
    - attr10/12/13 是打开库登记表槽位（`sub_5AF5820`），attr7 派生出主 extent 引用；语料页 0 字 14/15 已有固定值 → core 的条件写为重填同值，「不写、保留」字节等价 → 不实现
    - _Requirements: 2.2_
  - [x] 2.3 CLAIM owner 论证（T4 前置，纯文档）
    - 「e3d-io 不经 2GNE 领桶、桶表无条目 → owner=0 与 RUNUM=0 自洽」；E3D claim UI 解读可验则验，不可验标未坐实
    - _Requirements: 4.3_
  - [x] 2.4 E3D parity 实跑
    - `parity_gate.ps1` 跑通：E3D `NEW EQUI /E3DIO-PARITY` + SAVEWORK → 会话 1156；e3d-io 同 op → 1156；`session-diff` 全部差异落入豁免表（时间戳、DBVRSN、RUNUM=14、页序指针 5/9、退出 meta 会话污染的页 0 10/94/96）
    - _Requirements: 1.1_
  - [x] 2.5 落 `docs/evidence/2026-11-16-write-path-vs-core-dll.md`
    - 环境（IDB SHA-256 首尾、IDA 版本、HEAD）+ 结论（逐条带函数地址 / `pseudocode.n`）+ 复现命令 + 反例/未坐实
    - _Requirements: 1.2_

- [x] 3. T2 页 0 对齐（需求 2；语义经 2026-11-17 真机实验修正）
  - [x] 3.1 `src/meta/descriptor.rs` `at` 加 `CLCCNT = 0x178`、`HCCNT = 0x180` 常量（14/15 判为字节等价，不加）
  - [x] 3.2 `src/write/mod.rs` 页 0 提交块：`CLCCNT = 本会话 Insert+Delete 数`（claims-manager 分派 op 模型），`HCCNT = 0`，`EXPNG` 保留（expunge 计数）
    - _Requirements: 2.1, 2.4_
  - [x] 3.3 测试：`commit_counters_on_an_empty_session`（植非零 → 清零断言 + EXPNG 保留断言）与 `commit_clccnt_counts_element_inserts_and_deletes`（1 insert → 1；update-only → 0）
    - _Requirements: 2.3_

- [x] 4. T3 会话页对齐（需求 3）
  - [x] 4.1 `src/session/mod.rs` `at` 加 `POST_DATE = 0x44`（覆盖 17–24 区）；字表 17–19/20–24 注释已对齐
  - [x] 4.2 `src/write/session_page.rs` 17–24 显式清零 + RUNUM/MEMEXT/MEMPPS/LINKPS 显式 0；头部注释更新
    - _Requirements: 3.1, 3.2, 3.5_
  - [x] 4.3 测试：`commit_writes_session_tail_zeroes`（植非零前会话页 → 断言全 0 + `DbView` 读侧断言）
    - _Requirements: 3.4_

- [x] 5. T4 CLAIM owner 入档（需求 4）
  - [x] 5.1 Evidence_Doc 写入 D2 论证（无代码改动）
    - _Requirements: 4.1, 4.2, 4.3_

- [x] 6. T5 门与回归（需求 5）
  - [x] 6.1 `tools/e3d/parity_gate.ps1` + `parity_selfcheck.ps1` + `parity_e3d.mac.template` + `parity_ops.json`（59 assertions PASS）
    - _Requirements: 5.3_
  - [x] 6.2 全量回归：写侧全部测试 crate PASS（stage1–11、merge、scale、regression）；失败仅 golden 样本漂移（装机样本 E3D 续写），非回归
    - _Requirements: 5.1, 5.2_
  - [x] 6.3 golden 重录：5 分区按钉住 fixture（`53C66B32`）经 `record.ps1` 两遍录制；剔除键与历次相同（CLI 时钟键）
    - _Requirements: 5.2_
  - [x] 6.4 parity 门实跑 PASS（见 2.4）；「Saving Meta Data」后交替写：meta 会话不清计数器但正常 SAVEWORK 路径会清+重计，e3d-io 行为一致
    - _Requirements: 5.4_
