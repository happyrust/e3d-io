# 写路径 vs core.dll 逐项对比（ida-bridge 实证）

日期：2026-11-16
任务：盘点 `src/write/` 当前进度，通过 ida-bridge 实读 core.dll 写机制，逐项对比对齐情况与剩余空洞。
承继：`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md`（A1–A12，下称「算法清单」）、
`docs/evidence/2026-10-05-s6b-bucket-evidence.md`（页 1 桶表）、`docs/evidence/2026-10-07-core-layout-ida-bridge.md`（记录布局）。

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| IDA 版本 | `9.2` |
| 实例 | `idalib-64292`（本轮由 `ib.ps1 supervisor start-idalib` 拉起） |
| HEAD | `e0fc6f7e423082a7b4bc5ccf5e43f565f08cc96c` |

所有行号（n…）指 `pseudocode WHERE func_ea = …` 的行号。e3d-io 侧引用为 `src/write/*.rs` 当前 HEAD 代码。

## 1. 当前 e3d-io 写侧进度盘点

`src/write/` 13 个文件约 13.5k 行；`.kiro/specs/write-path-phase-3/tasks.md` 第 1–14 组全部打勾，未完成的只有
10.5 人工图形门（正/反例备库已就绪，`D:\e3dio-gui-gate`）与依赖它的 10.6 / 14.7 检查点（需一次完整真机回归）。

已实现：

- 追加式会话写：`stage_*` + `StagedSession::commit` 两段式，新页接 `previous.end + 1` 起顺序排，页 0 `LSPGNO` 单点提交；
  `LockFileEx` 哨兵字节锁（A9 同地址 `0x7FFFFFF6FFFFFFFF`）、commit 前 `LSPGNO` 复读（`Moved`）、`rollback` 截回。
- 元素 Insert / Update / Delete：记录整条重写、bump-packed 数据页、INDEX CoW、页 1 桶计数器原地抬（S6b）。
- 侧表：`TYPEX` 与类型 16/17 反查表（`reverse.rs`）、NAME 唯一名表（`named_cow.rs`）、CLAIM 树（`claim.rs`/`claim_cow.rs`）。
- 三方合并：冲突扫描 561/562/590（`merge.rs::scan_conflicts`）、A3b 属性级 `three_way_with_standing`
  （PlainSaveWork / ExtractFlush 两种模式）、成员表锚点合并与 `kind==2` 整段覆盖、`MemberStanding` 门、
  `detach_from_committed_owner`（`sub_5B211C0`）、INDEX 去重（`merge.rs:418` `content_eq`，对应 `sub_5B07080`）。
- SPAMAP 维护（`spamap/`，Core3D 侧机制）、Transaction 门面 + `e3d-write apply` CLI。

门：TTY 39 问、交替写五轮 + Q15、FORMAT 0、离线回归 tests 855 / 0 / 35、Q13/Q14/Q15 离线 PASS。

## 2. 本轮新取证（此前「未展开/推断」的钉子）

### 2.1 会话页逐字写 `sub_5AE38B0`

赋值行全表（页缓冲 `v86`，下标 = 字号）：

```
v86[3]=a2(sesno|attr1)  v86[4]=a11(OWNSES)  v86[5]=sub_5AF0C10()(末页)  v86[6]=attr0(ext)
v86[7..8]=attr3(INDEX根)  v86[9..10]=attr5(CLAIM根)  v86[11]=a12(普通存盘=1→PRISES)
v86[12..16]=时间戳A[4,年+1900,月,日×24+时,分×60+秒]  v86[25..29]=时间戳B[4,年+1900,月,日×24+时,(分×60+秒)×1000+毫秒]
v86[30]=用户名长,31..名  v86[40]=注释长,41..文  v86[24]=v84(SessionPackage blob长，仅包路)
v86[199]=表数(attr9),200..三元组(hash,pgno,ext)  v86[503..504]=8字节引擎tag
v86[505]=*dword_6453DF0(写者用户/桶号)  v86[506]=a15  v86[507]=a18  v86[508]=a14(base sesno)
v86[509]=a13  v86[510]=a17或0  v86[1..2]=页0旧LSPGNO
```

普通 SAVEWORK（A3a.8 调用）实参：a12=1，a13=a15=a17=a18=0，a14=base_sesno →
**506(MEMEXT)=0、507(MEMPPS)=0、509(REASON)=0、510(LINKPS)=0、505(RUNUM)=写者桶号**。

提交段（n404–424）：`sub_5AF2520` 刷脏 → 页 0 `v85[10..11]`=新会话页 → `v85[9]`>0 取负（TMPLVN）→
attr10==1 且 attr12≠1 时 `v85[14..15]`=attr7 → **`v85[94]=0; v85[96]=0`（无条件）** → `sub_5AF1A00` 写页 0。

### 2.2 `*dword_6453DF0` = 写者的用户/桶号

xrefs：写者 `sub_5AF7480`（2GNE，3 处——领桶时登记页 1 条目第三字）、`sub_5AF54B0`（释放）、`sub_5AE4A90`（清）；
读者 `sub_5AE38B0`（会话页 505）、`sub_5B0C760`/`sub_5B113E0`（claim 值第 1 字）、`sub_5AF4FC0`/`sub_5AF71C0`（页 1 条目）。
即页 1 claim、会话页 RUNUM、CLAIM 表值 owner 是同一只桶号——与 S6b 取证一致。

### 2.3 CLAIM 维护的门控（`sub_5B113E0` n243–300）

`sub_5B0C760`（A3a.6 新建/删除/触碰主元素的 claim 修正）**无条件执行**（n256）；
「CLAIM 表搬运」（working 的 CLAIM 值盖 `(桶号,newSesno)` 搬进 new，A3a.7）由 **属性 17 ≠ 0** 门控（n243 读入 v29，n272 判）。
e3d-io `claim::plan_claim_edits` 对应的是前者——Set/Refresh/Remove 与 534 容忍完全一致；后者无对应物也不需要
（e3d-io 没有独立于批次的 working 会话视图，批次本身就是差异来源）。

### 2.4 类型 18 集合合并 `sub_5B0F1E0`（528 行，本轮解出流程）

`sub_5B0BF60` 分别拉 base / working / latest 三份条目表 → `sub_5B06590` 两组差分（base→working 我的增删，
working→latest 别人的）→ `sub_5B0A920` 调和 → 逐条 `sub_5AB4BB0`/`sub_5AB4C60` 定位 →
`sub_5AB91B0` 加 / `sub_5AB71B0`（4RCETA）删；独立 B+ 树里的键经 `sub_5B01340` 查；
写失败 23 → `sub_5AE5E00` 记冲突 → 整次 576。**按条目合并，不是整字段覆盖。**

### 2.5 `sub_5AF3710`（此前未展开，42 行全读）

`sub_5AF8CA0` 沿会话链找给定 sesno 的会话页 → `sub_5AFC950` 把它的 INDEX 根（页内字 7）与表目录
（字 199 条数、字 200 起三元组，遇 523 经 `sub_5AFCB40` 补建）注册进当前 db block →
`dword_6453EC0/EC4` 记为预置 base（A3a 读它替代「工作副本所基会话」）。
即 **core 的「以任意旧会话为 base 存盘」**——e3d-io `Transaction::open_at(SessionSelector)` +
`stage_merge_session_with(base_sesno)` 的对应物。代码调用者：`sub_5AFC420`、`sub_5AFC530`（会话视图 API）。

## 3. 逐项对比

### 3.1 已对齐

| core.dll | e3d-io | 备注 |
|---|---|---|
| 追加 + 页 0 `LSPGNO` 单点提交（A4–A7） | `StagedSession` 两段式 | 页序一致；e3d-io 额外有 `Moved` 复读（core 靠 QXMO 锁 + 合并，不复读） |
| 记录整条重写 + bump 分配输出页 + INDEX CoW（A2） | `RecordDraft` + bump-packed 数据页 + `index_cow` | 同策略 |
| INDEX 叶值 `ext\|word_offset<<13`（`sub_5AE9DF0`/`sub_5AE9960`） | `packed` | 已按 4 字节字修正注释 |
| 会话页字表（§2.1） | `session_page.rs::build_session_page` | 逐字对应，见 3.2 残留项 |
| 冲突扫描 561/562/590（`sub_5B10410`/`sub_5B07750`/`sub_5B1F890`） | `merge.rs::scan_conflicts` | RefNo 撞号归入 590 |
| 属性级三方合并 writer-wins / extract-flush（`sub_5B0D950`） | `three_way_with_standing` + `MergeMode` | |
| 成员表锚点合并 / `kind==2` 整段覆盖（`sub_5B1FF60`/`sub_5B20CA0`/`sub_5B1F660`） | `merge_members` + `MemberMerge::WholeList` | kind 取自 noun 模板字 3（`MemberListKind`） |
| 成员门 `MemberStanding`、owner 摘除 `sub_5B211C0` | `member_standing`、`detach_from_committed_owner` | |
| INDEX 去重（`sub_5B07080`） | `merge.rs:418` `content_eq` | |
| CLAIM 修正（`sub_5B0C760`，无条件） | `claim::plan_claim_edits` | Set/Refresh/Remove + 534 容忍一致 |
| 页 1 桶表原地更新、claim 第三字保留（`2UP1UOR`，S6b） | `bucket::raised_page1` | 写序一致：页 1 先于页 0 单独 sync |
| 类型 16/17 反查表、`sub_5AB91B0`/`sub_5AB3620` 摘键 | `reverse::table_keys` 等 | |
| `QXMO` 哨兵锁 + 离开写模式 flush（A9） | `PageFile::lock_for_write` + `File::sync_all` | |
| 页 0 `TMPLVN`>0 取负（n408–410） | `mod.rs:1284` | |
| 数据/树页先于页 0 落盘（`sub_5AF2520` 两遍） | `mod.rs` append→sync→页0 | |
| 记录头 format 计数饱和 `0x3FFF`、链长量法 | `FORMAT_COUNT_MAX` + `SaturatedBlockEndsInZero` | |
| `4CEIL` 新元素记录（chunk1 默认 + explicit 种子） | `RecordDraft::from_template`/`seed_explicit_defaults` | 见 2026-09-22 取证 |
| 预置 base 存盘（`sub_5AF3710`，本轮解出） | `open_at` + `stage_merge_session_with` | |

### 3.2 分歧（已实现但字节/语义与 core 不同）

| 项 | core.dll | e3d-io | 影响评估 |
|---|---|---|---|
| 页 0 word 94（`CLCCNT`）/ 96（`HCCNT`） | 提交点清零后经 claims-manager / 高水位事件**重计**（n419–420 清零非终值；真机实测见 §7） | **已对齐**：CLCCNT=本会话 Insert+Delete 数、HCCNT=0（e3d-io 一次性规划 append 无事件） | 已闭环。CLCCNT 模型经三次真机存盘验证（1EQUI→1、2EQUI→2、1BOX→1） |
| 页 0 word 14/15（attr7） | attr10==1 且 attr12≠1 时写（n413–417） | 不写 | 低。语料各库 14/15 已有文件固定值（主 extent 引用），core 的重填与「不写、保留」字节等价；attr10/12 实为打开库登记表槽位（`sub_5AF5820`），非 db block 属性 |
| 会话页 505 `RUNUM` | 写者桶号 `*dword_6453DF0` | **已改显式写 0** | 已闭环。e3d-io 无桶，0 与无桶写者身份一致（parity 差异进豁免表） |
| 会话页 506/507/510（`MEMEXT`/`MEMPPS`/`LINKPS`） | 普通存盘写 0 | **已改显式写 0** | 已闭环。MEMEXT=1 来源坐实为 E3D 退出 meta 会话（reason=15 ⟺ memext=1，452 库普查一一对应） |
| 会话页 20–24（SessionPackage blob） | 仅 Central 包路写；Native `hasBlob` 为常量（不写） | **已改显式清零** | 已闭环。452 库普查字 17–24 恒 0，清零字节中性 |
| 会话页 17–19 | 新页分配即 0 | **已改显式清零** | 已闭环。同上 |
| CLAIM 值第 1 字（owner） | 写者桶号 `*dword_6453DF0` | 新主元素写 0 | 中。e3d-io 无桶号，0 自洽；Refresh 保留原 owner 与 core 一致 |
| 桶表未登记 extent | core 按所领桶抬计数 | 页 1 未列的 extent 不动（`raised_page1`） | 与 S6b 取证一致，属既定边界 |

### 3.3 未覆盖（core 有、e3d-io 没有）

| 机制 | core.dll | 现状与评估 |
|---|---|---|
| 类型 18 属性（含 `UDASTB`）读写与按条目集合合并 | `sub_5B0F1E0`（§2.4）；模板里仅 `UDASTB(1000)` | ~~真空洞~~ 2026-11-18 已闭环：按条目集合调和实现于 `three_way_with_standing`（`merge_set_field`），证据见 `docs/evidence/2026-11-18-uda-set-merge.md`；字段值**设值写入**（apply 语法）仍不做（需求 4） |
| 类型 19 串列表 / 23 外联形态 | `4SCEA` v114==19 分支、`DPUTSVEC` | 未支持；本机语料无设值样本，休眠（描述子注释已记） |
| shared 模式（attr12==2）就地刷会话页 | `sub_5AE68D0` 模式 2 分支 | 未实现；e3d-io 总建新会话（普通写模式等价物） |
| 部分存盘 `DPSWRK`/`DPSWAB`/`DPQUIT` | `sub_5AE5770`→`sub_5B15E10`；冲突码 565/573/582/649、`UNKNOW` 648 | 未实现；merge 天然只写改动元素，功能等价、冲突面窄 |
| SessionPackage Central（中央 Store 服务落盘） | `sub_5B1C2F0` 体系、Spectrum_* 导入 | 未实现；本地文件等价于 Native 路 |
| extract flush 端到端（A12，第 4 槽） | `db_flush_*` 族 | `MergeMode::ExtractFlush` 已有记录级语义；无真实 extract 库可验证，半覆盖 |
| `DWRTPG` 外部整页写 + `2CSP` 延迟提交表（A10） | `sub_5AFD5A0`/`sub_5AF3000` | 未实现；非会话写路径，工具向 |
| `DWRTP0`/`DADSP0`/`DCHKSP` 页 0/会话链表外 API | 未展开 | 未实现；同上 |
| 多 extent 文件 | 支持 | 显式 `WriteError::MultiExtent` 拒绝；既定范围外 |
| FH 层写失败恢复（MCD 11 重试 / DIF 36/37 清空间回调） | `sub_5AF2260` | io 错误直传；无用户回调层 |
| `UNKNOW` 类型存盘拒绝（648） | `sub_5B10410` 主循环 | 未查；e3d-io 无从产生 UNKNOW 记录，边缘 |

## 4. 结论与建议

1. 本地写路径（Native SessionPackage + `DOPENW` 普通存盘）的**全部主体机制已对齐**：追加/提交模型、
   记录与索引 CoW、侧表、claim、页 1 桶表、三方合并到属性级与成员级粒度、SPAMAP。
2. 本文档列出的分歧已于 2026-11-17 经 `write-path-commit-parity` 规格闭环（实现见
   `src/write/mod.rs` 提交块、`src/write/session_page.rs`、`tests/write_commit_parity.rs`）：
   - **页 0 94/95/96** 按真机实测语义写：CLCCNT=元素增删数、EXPNG 保留、HCCNT=0（§7）；
   - **会话尾** 505/506/507/510 与 17–24 区全部显式写值（RUNUM/MEMEXT/MEMPPS/LINKPS=0，
     17–24 清零），不再沿用前页；
   - **CLAIM owner = 0** 维持，论证见 §7 末条；
   - parity 门（`tools/e3d/parity_gate.ps1`）已在真 E3D 3.1 上 PASS。
   剩余值得跟进的：
   - ~~**类型 18（UDA 表 `UDASTB`）** 是最大的真空洞~~ → 2026-11-18 经
     `write-path-uda-set-merge` 规格闭环：双方同改按条目调和（`merge_set_field`），
     证据 `docs/evidence/2026-11-18-uda-set-merge.md`；未坐实项（B+ 树索引、replay 精确
     位置序、真实 fixture）记录于该文档 §7；
   - 会话页字 5/9 的绝对页号与 E3D 分配序不同（e3d-io claim 页在前、core 殿后）——
     两边各自自洽，属结构性豁免而非缺陷；如需字节级一致须调换 claim/会话页分配顺序。
3. 明确不做的：SessionPackage Central、shared 模式就地刷新、部分存盘 API、`DWRTPG`、多 extent——
   均为服务端/工具向或既定范围外，与「写出的文件被 E3D 3.1 原样读回」的目标无关。

## 5. 复现命令

```powershell
# 环境与实例（先 env 后 env 收尾核对 SHA-256）
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 env
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 supervisor start-idalib --idb "D:\ida_scratch\plant3\core.dll.i64"

# §2.1 会话页逐字写 + 提交段
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5AE38B0 AND (line LIKE '%] = %' OR line LIKE '%sub_%' OR line LIKE '%dword_6453%') ORDER BY n"
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5AE38B0 AND n BETWEEN 396 AND 426 ORDER BY n"

# §2.2 桶号变量
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT name_at(from_func) AS f, hex(from_ea) AS ea FROM xrefs WHERE to_ea = 0x6453DF0 GROUP BY from_ea ORDER BY from_func"

# §2.3 CLAIM 门控
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B113E0 AND n BETWEEN 243 AND 300 ORDER BY n"

# §2.4 类型 18 合并
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5B0F1E0 AND (line LIKE '%sub_%' OR line LIKE '%dword_6453B98%') ORDER BY n"

# §2.5 预置 base
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT n, line FROM pseudocode WHERE func_ea = 0x5AF3710 ORDER BY n"
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --json --sql "SELECT name_at(from_func) AS caller, COUNT(*) AS n FROM xrefs WHERE to_ea = 0x5AF3710 AND is_code = 1 GROUP BY from_func"
```

## 6. 反例与边界

- 「页 0 94/96 清零」只实读了 `sub_5AE38B0` 一条提交路径；§7 真机实测已证清零非终值（随后按事件重计）。
- RUNUM/claim owner 的桶号语义来自 xrefs 读写方与 S6b 取证的交叉印证，未在 E3D claim UI 里反证；
  e3d-io 写 0 是否被 E3D 的 claim 查询当作「无 claim」未验。
- 类型 18 合并的逐条调和细则（`sub_5B06590`/`sub_5B0A920` 内部）本轮只到流程级；实现它需再展开。
- `sub_5AF3710` 的两个调用者（`sub_5AFC420`/`sub_5AFC530`）未展开其上层入口（MERGE CHANGES / 工具向待查）。
- 会话页 505–510 的字位↔属性名映射沿用 `sub_5AF8740` 读侧口径（`SessionTail`），写侧实参与之对应
  （a14→508 BASESN、a13→509 REASON、a15/a18/a17→506/507/510）；
  MEMEXT=1 来源已坐实为退出 meta 会话（§7.3）。
- 本对比只覆盖 core.dll；Core3D（SPAMAP 计算）不在本轮范围。

## 7. 真机实测修订（2026-11-17，parity 门实跑 + 三次受控存盘实验）

静态分析漏了运行时语义：`sub_5AE38B0` n418-419 的清零发生在提交点，随后 claim flush 与
高水位事件把计数器**再写回页 0 映像**（inc 站点模式：`取页0映像 → ++image[N] → 标脏`，
各站点：94→`sub_5B09C30/9EA0/12DF0/131F0/244C0` = `DAB_NativeClaimsManager` vtable
+0x50..+0x68 槽位；95→`sub_5B0B6E0` 唯一（`db_expunge_user`→`sub_5ABEB60` 调用链）；
96→`sub_5AF2970/46F0/4FC0/AFD040` 等 11 处页写出层高水位事件）。真机三次存盘定值：

| 场景 | base | 写后 | 结论 |
|---|---|---|---|
| `NEW EQUI /E3DIO-PARITY` + SAVEWORK | 94=2, 95=2667, 96=0 | 94=**1**, 95=2667, 96=0 | CLCCNT=本会话增删元素数；EXPNG 不动 |
| `NEW EQUI`×2 + SAVEWORK | 同上 | 94=**2**, 95=**2668** | 94 随元素数递增；95 +1 实为退出 meta 会话所致（见下） |
| `NEW BOX`（非 primary，仅 claim Refresh）+ SAVEWORK | 94=2, 95=2667, 96=1 | 94=**1**, 95=**2667**, 96=0 | owner 成员表更新不计 CLCCNT；EXPNG 未动证明非「每提交 +1」 |

- **EXPNG（字 95）= expunge 计数器**：唯一 inc 站点经 `db_expunge_user` 路径到达；
  普通 SAVEWORK 保留原值。e3d-io 实现为「保留」。
- **退出 meta 会话**：E3D 退出时追加 `Saving Meta Data.`（reason=15、MEMEXT=1）会话，
  把 CLCCNT/EXPNG/HCCNT 各再 +1、LSPGNO 再推进——2-EQUI 实验里 95=2668、语料中
  26/452 个非零页 0 的来源均为此。parity 门比较的是 SAVEWORK 会话本身，
  meta 会话造成的页 0 差异属豁免项（`parity_exempt.tsv`）。
- **parity 门已 PASS**：E3D 与 e3d-io 各在字节相同副本上提交会话 1156（同 op、同 user、
  同注释）；`session-diff` 全部差异落入豁免表——时间戳、DBVRSN tag、RUNUM=14、
  页分配序不同的 LASTSP/CLAIM 指针、退出 meta 会话污染的页 0。
- **CLAIM owner = 0 论证（T4 落档）**：core 的 owner 字 = `*dword_6453DF0` = 2GNE 发给
  写者的用户/桶号，与页 1 桶表条目配套。e3d-io 不经 2GNE 领桶、页 1 桶表不留条目（S6b
  既定边界），写 0 是「无桶写者」的忠实表达，与 RUNUM=0 自洽；Refresh 保留原 owner
  与 core 一致。E3D claim UI 对 owner=0 的展示语义未在真机反证（标未坐实，不影响
  行为——取桶号需要一套 e3d-io 不参与的桶管理）。
