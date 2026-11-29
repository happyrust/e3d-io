# Design Document

## Overview

本期把 e3d-io 提交期写出的页 0 与会话页字段对齐到 `core.dll` `sub_5AE38B0`（证据：`docs/evidence/2026-11-16-write-path-vs-core-dll.md` §2.2）。两条约束沿用 Phase_3_Workflow：一是先取证后写码——parity diff（E3D vs e3d-io 同场景逐字比较）与 Corpus 普查落在首个写侧提交的父提交里；二是「沿用前页」的字段全部改显式写值，值取无桶写者的诚实值（D1–D3），取证坐实不了的字段退回沿用并记录（需求 1.4）。CLAIM owner 维持写 0（D2），本期只补论证、不改代码。

### 切片与依赖

```mermaid
flowchart TD
  T0["T0 取证工具：page-words · session-tail-census · session-diff<br/>需求 1.1 / 1.3"] --> T1["T1 parity 取证：E3D vs e3d-io diff + Corpus 普查 + attr10/attr12 可达性<br/>需求 1 → Evidence_Doc"]
  T1 --> T2["T2 页 0：CLCCNT / HCCNT 常量 + commit 清零（+ 14/15 若可达）<br/>需求 2"]
  T1 --> T3["T3 会话页：17–24 与 505/506/507/510 显式写值<br/>需求 3"]
  T1 --> T4["T4 CLAIM owner = 0 论证入档<br/>需求 4"]
  T2 --> T5["T5 门：parity 断言 + 39 问回归 + golden 清单<br/>需求 5"]
  T3 --> T5
  T4 --> T5
```

- T0 全是读侧，可先落地；T1 产出的 Evidence_Doc 是 T2–T4 任一写侧提交的父提交门槛（需求 1.1，沿用 Phase_3_Workflow）。
- T2、T3、T4 互不依赖，可并行；T5 依赖三者全部落地。
- 取证发现某字段行为与 §「会话页写字表」预期不同时（如 E3D 在 scratch 上给 506 写非零），以取证为准修订本表，并把差异记进 Evidence_Doc「未坐实」节——需求 1.4。

## Architecture

### 落点

| 位置 | 内容 | 理由 |
|---|---|---|
| `src/bin/e3d-descriptor.rs` | 新子命令 `page-words`、`session-tail-census`、`session-diff` | 沿用只读诊断 CLI；parity 与普查都是读侧活，`pages_mut().get_page()` 已有原页读先例 |
| `tools/e3d/parity_gate.ps1`、`parity_checks.ps1`、`parity_selfcheck.ps1`、`parity_e3d.mac.template`、`parity_write.ops` | parity 取证脚本兼真机门 | 沿用 `*_gate / *_checks / *_selfcheck / *.mac.template` 组织（`q13_gate` 等） |
| `docs/evidence/<date>-commit-parity.md` | Evidence_Doc | 按 `tools/ida/EVIDENCE_TEMPLATE.md`，含 parity diff 表、Corpus 普查、attr10/12 可达性、CLAIM owner 论证 |
| `src/meta/descriptor.rs` `pub(crate) mod at` | `CLCCNT = 0x178`、`HCCNT = 0x180` 常量（14/15 可达时另加） | 页 0 字偏移集中地 |
| `src/write/mod.rs` | 页 0 提交块加两行 `put_be_word(94→0, 96→0)` | `sub_5AE38B0` n419–420 无条件清零 |
| `src/session/mod.rs` `at` | `POST_DATE = 0x44`、`TRANSA = 0x50` 常量；字表补 17–19 行 | 读写共用偏移表，两端的字表不漂移 |
| `src/write/session_page.rs` | `build_session_page` 显式写 17–24 与 505/506/507/510 | D1 / D3 |
| `src/write/claim.rs` | **无改动**；D2 = 写 0 是现状 | 论证只进 Evidence_Doc（需求 4.3） |

### parity 取证流水线（T0/T1）

```mermaid
flowchart LR
  S["样本库 → 两份 scratch 副本 A / B"]
  S -->|"A: E3D TTY 跑 parity_e3d.mac<br/>固定操作 + SAVEWORK + 退库"| E["P_E 会话页 + 页 0<br/>（含开库/退库的 meta 会话）"]
  S -->|"B: e3d-write apply parity_write.ops<br/>同操作 + commit"| W["P_W 会话页 + 页 0"]
  E --> D["session-diff 逐字比较 + 豁免表"]
  W --> D
  D --> EV["Evidence_Doc：parity 表 + 普查 + 可达性 + owner 论证"]
```

- 固定操作选现有门脚本能表达的最小确定性集：一轮普通 SAVEWORK（可含一个 `NEW WORL` 级元素改动）。E3D 侧 `parity_e3d.mac` 与 B 侧 `parity_write.ops` 保持同语义；A 副本另记一轮「开库即退」的 `Saving Meta Data` 会话，供普查判断 meta 会话对 17–24 / 505–510 的影响。
- parity 比较对象是会话页整页（512 字）与页 0。A/B 副本同源、操作相同，页号分配预期相同；真正预期会不同的字集中在豁免表（见下）。
- `session-diff` 豁免表不入代码，放 `tools/e3d/parity_exempt.tsv`（版本管理）：每行一个字号 + 豁免理由。初值按需求 5.3：DBVRSN tag（4、503/504 区按实测）、时间戳（13–16、26–29）、sesno 相关（1、2、3、5、6、508）、以及 D2 决定的 505（E3D 写桶号、e3d-io 写 0）。T1 按实测增删并记理由。
- Corpus 普查：`session-tail-census` 对全部样本库的最新会话页输出字 17–24、505–510、REASON 与注释前缀，按注释/REASON 分类（普通 SAVEWORK vs `Saving Meta Data` vs 其它），回答 MEMEXT=1 与非零 blob 的来源会话类型。
- attr10/attr12 可达性：从 `sub_5AE38B0` n413–417 的 attr 索引追 db block 字段赋值者（`ib.ps1 exec` 查 `pseudocode`/`xrefs`），判定「普通单 extent 本地写」是否可达；可达且 E3D 该条件写 14/15 → T2 同义实现；不可达 → Evidence_Doc 记「不写」。

### 会话页写字表（`build_session_page` 最终态）

按 `sub_5AE38B0`（证据 §2.2）与 D1/D3：

| 字 | 字段 | 现行为 | 新行为 | 依据 |
|---|---|---|---|---|
| 4 | OWNSES | 沿用前页 | 不变 | core a11 参数；主库恒 `0xFFFFFFFF` |
| 17–19 | —（DATE 后未命名区） | 沿用 | **显式 0** | core 新页分配即 0；语料均 0 → 字节中性 |
| 20–24 | TRANSA / SessionPackage blob 区 | 沿用 | **显式 0** | D3；Native 路 `v84` 为 0 |
| 505 | RUNUM | 沿用 | **显式 0** | D1/D2：e3d-io 不经 2GNE 领桶 |
| 506 | MEMEXT | 沿用 | **显式 0** | D1：普通 SAVEWORK 实参 a15=0 |
| 507 | MEMPPS | 沿用 | **显式 0** | D1：a18=0 |
| 508 | BASESN | 显式传参 | 不变 | 已对齐 |
| 509 | REASON | 显式 0 | 不变 | 已对齐 |
| 510 | LINKPS | 沿用 | **显式 0** | D1：a17 或 0 |

`session_page.rs` 头部注释（第 8–10 行「`RUNUM`, `MEMEXT`, `MEMPPS`, `LINKPS` carried」）与第 213 行注释同步更新；`session/mod.rs` 的字表补 17–19 行，使读写字表仍一一对应。

### 页 0 写字表（commit 最终态）

| 字 | 字段 | 现行为 | 新行为 | 依据 |
|---|---|---|---|---|
| 10/11 | LSPGNO / EXT_NO | 指向新会话页 | 不变 | 已对齐 |
| 9 | TMPLVN | 正值取负 | 不变 | 已对齐 |
| 94 | CLCCNT | 沿用 | **本会话 Insert+Delete 数** | n418 清零后经 claims-manager 分派 op 重计（真机：1 EQUI→1、2 EQUI→2、1 BOX→1；owner 成员表更新不计） |
| 95 | EXPNG | 沿用 | **保留** | expunge 计数器，`db_expunge_user` 路径独占（普通 SAVEWORK 不动，真机实测） |
| 96 | HCCNT | 沿用 | **显式 0** | n419 清零 + 计划外高水位事件重计；e3d-io 一次性规划 append 无事件 |
| 14 / 15 | primary_extent_ref | 不写 | **不写（字节等价）** | n413–417：attr10==1 且 attr12≠1 时重填同一固定值 |

### CLAIM owner（T4）

`claim.rs` 的 `ClaimEdit::Set { owner: 0, .. }` 维持现状。Evidence_Doc 记两段论证：e3d-io 不经 2GNE 领桶、页 1 桶表不留条目（S6b），故 owner=0 与 RUNUM=0 自洽；E3D claim UI 对 owner=0 的解读若经 TTY 门可验则记验证结果，不可验标「未坐实」——不影响行为，因备选行为（取桶号）需要一套 e3d-io 不参与的桶管理。

## Components and Interfaces

### `e3d-descriptor` 新子命令（T0）

- `page-words --input <file> --page <n | latest>` → JSON `{"page": <n>, "words": {"<word>": "<u32>"…}}`，整页逐字输出；`latest` 解析为描述子 `latest_ses_pgno`。供 parity diff 与抽查用。
- `session-tail-census --input <file 或目录>…` → 每个库一行 JSON：`{path, sesno, session_page, comment_head, words_17_24: [u32;8], tail: {runum, memext, mempps, basesn, reason, linkps}}`。目录输入中非库文件按 `spamap-census` 惯例列为「非库文件」跳过；输出按路径排序、两次运行逐字节相同（需求 3.8 同款确定性）。
- `session-diff --input-a <file> --input-b <file> [--session-a n] [--session-b m] [--page0] --exempt-file <tsv>` → JSON `{"diffs":[{word,a,b}…],"unexempted":[…]}`；所有 diff 都被豁免表覆盖时退出码 0，否则 1。会话缺省各取最新；`--page0` 附加页 0 逐字比较（页 0 豁免字另列）。

### 写侧改动点（T2/T3）

- `src/meta/descriptor.rs` `at`：加 `CLCCNT`、`HCCNT` 常量及字表行（现表 94/96 行标「not read」，补常量不改语义）。
- `src/write/mod.rs` 页 0 提交块（现 `put_be_word(LSPGNO)` / `EXT_NO` / TMPLVN 取负之后）：

  ```rust
  let element_ops = elements.iter().filter(|e| !matches!(e, ElementWrite::Update(_))).count() as u32;
  pages::put_be_word(&mut page0, page0::CLCCNT, element_ops);
  pages::put_be_word(&mut page0, page0::HCCNT, 0);
  // EXPNG 保留：expunge 计数器，普通 SAVEWORK 不动。
  ```

- `src/session/mod.rs` `at`：加 `POST_DATE = 0x44`（字 17，`DATE` 四字之后）、`TRANSA = 0x50`（字 20，沿用字表口径）。
- `src/write/session_page.rs` `build_session_page`（现 `BASESN`/`REASON` 两行处）加：

  ```rust
  for off in (at::POST_DATE..at::UDATE_LEN).step_by(4) {
      put_be_word(&mut page, off, 0);
  }
  put_be_word(&mut page, at::RUNUM, 0);
  put_be_word(&mut page, at::MEMEXT, 0);
  put_be_word(&mut page, at::MEMPPS, 0);
  put_be_word(&mut page, at::LINKPS, 0);
  ```

  `POST_DATE..UDATE_LEN` = 0x44..0x64 恰覆盖字 17–24。OWNSES、BASESN、REASON 维持现路径。

### 门（T5，`tools/e3d/`）

`parity_gate.ps1` 一次跑通：备两份 scratch → A 跑 `parity_e3d.mac`（E3D TTY）→ B 跑 `parity_write.ops`（e3d-write apply）→ `session-diff --exempt-file parity_exempt.tsv` 输出 PASS/FAIL。`parity_checks.ps1`/`parity_selfcheck.ps1` 沿用现有 checks/selfcheck 分工。parity 断言可做成门问 Q16 挂进既有 `write_gate` 组（需求 5.3）；39 问原集不改动、不回归（需求 5.1）。

## Data Models

无新数据结构；只加常量（`CLCCNT`/`HCCNT`/`POST_DATE`/`TRANSA`）与 `parity_exempt.tsv` 豁免表。`SessionTail` 读侧结构已含全部尾部字段，无需扩展。

## Correctness Properties

| # | 性质 | 验证 |
|---|---|---|
| P1 | 空会话提交后页 0 word 94 == 0、96 == 0 且 95 保留；1-Insert 会话后 94 == 1；update-only 会话后 94 == 0 | 集成测试：DbCopy 上先把页 0 94/95/96 写非零 → Transaction 提交 → 读侧断言；另经 `write_element_session_with` 的 insert/update 用例 |
| P2 | 提交后新会话页字 17–24 与 505/506/507/510 == 0；合成前会话页非零时同样清零 | 集成测试：DbCopy 上把最新会话页这些字写非零 → 提交 → `SessionPage`/`SessionTail` 解码断言（507 无读侧字段，经 `page-words` 或原页断言） |
| P3 | e3d-io 会话页 vs E3D 同场景会话页：unexempted diff 为空 | parity 门 `session-diff` 退出码（已 PASS：E3D `NEW EQUI`+SAVEWORK 1156 vs e3d-io 同 op 1156） |
| P4 | 页 0 parity：94 == E3D SAVEWORK 时值（1）、95 保留、96 == 0；其余 diff（LSPGNO、退出 meta 会话污染的 94/96）均在豁免表 | 同上 `--page0`（已 PASS） |
| P5 | 字节中性回归：对语料中相关字本为 0 的库，本期改动产生 0 字节差；变化只许落在普查确认非零的样本上，逐库列清单 | golden 重录前的逐库 diff 清单（需求 5.2） |
| P6 | `Moved` 重 stage 后写出的会话页同样满足 P2（重写规则走同一条 `build_session_page`） | 现有 `Moved` 测试追加断言或新增用例 |
| P7 | e3d-io 会话落在 `Saving Meta Data` 会话之后时字段行为不变 | parity 门第二轮 / 交替写门不回归 |

### 不作为性质的条款

- E3D claim UI 对 owner=0 的展示语义：仅记录，不构成可测试性质（需求 4.3 允许标「未坐实」）。
- 页 0 14/15：可达性结论未出前不设性质；可达时按 core 条件补写并补性质。

## Error Handling

- 三个新子命令的错误沿用 `e3d-descriptor` 惯例（`Result<_, String>`、非零退出、逐文件列错继续普查）。
- `session-diff` 的「diff 未豁免」用退出码 1 表达，错误输出列出全部未豁免字。
- 写侧改动不产生新错误路径：`put_be_word` 写已知偏移，失败情形与现有写字相同。

## Testing Strategy

- **单元/集成**：`tests/write_commit_parity.rs`（新）或并入现有 `tests/write_stage*` 批次——P1、P2 两条合成非零前页用例 + P6 `Moved` 断言。夹具沿用 `tests/common/write_fixture.rs::DbCopy` 与 golden 基础设施。
- **取证**：T0 子命令 + `parity_gate.ps1` 的 E3D 段在 scratch 上产出 Evidence_Doc 数据；`session-tail-census` 对语料一次性跑，输出入库到 Evidence_Doc 附录。
- **门**：parity 门（P3/P4/P7）+ 39 问回归（需求 5.1）；golden 变化按需求 5.2 逐库列清单、用户确认后 `tools/golden/record.ps1` 重录。
- **Build_Checks**：`cargo test --no-fail-fast`、clippy、`cargo doc` 基线沿用。

## D# 对照表

| 决策 | 落点 |
|---|---|
| D1 会话尾全 0 | T3 `session_page.rs` 四行 `put_be_word` |
| D2 写 0 不取桶号 | T4：无代码改动；Evidence_Doc 论证 + 505 进豁免表 |
| D3 17–24 显式清零 | T3 `POST_DATE..UDATE_LEN` 清零循环 |
| D4 取证先行 | T0 → T1 → 门槛：T2/T3/T4 写侧提交的父提交须含 Evidence_Doc |
