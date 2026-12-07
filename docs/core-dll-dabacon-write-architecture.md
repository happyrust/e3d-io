# E3D 3.1 `core.dll` (DABACON) 数据库写入架构文档

> 分析对象：`D:\ida_scratch\plant3\core.dll.i64`（E3D 3.1，32 位 x86，`core.dll` 基址 `0x5170000`）。  
> 取证工具：`ida-bridge`（IDA 9.2 + Hex-Rays）。本文档中所有函数名、全局变量名、局部变量名与注释均已回写并持久化保存至 `D:\ida_scratch\plant3\core.dll.i64`。

---

## 1. 架构总览与核心不变量

`core.dll` 的 DABACON 数据库写入引擎采用 **追加式影子分页（Append-Only Shadow Paging）+ 多视图三方合并（3-Way Merge）+ 页 0 单点提交（Single-Point Commit）** 架构。

### 1.1 五大核心设计不变量

1. **会话期间磁盘旧页零改写**：在 `SAVEWORK` 提交之前，所有属性修改、元素创建与 B+ 树索引变更均落在 `ext = 0` 的临时内存页（或溢出临时文件 `g_db1_temp_file_token`）中。盘上已提交会话的历史页始终保持不可变（Immutable）。
2. **文件尾部连续追加、无空洞**：刷盘时通过全局单例刷盘上下文（`g_db1_flush_ctx_active`）从 `old_end + 1` 起顺序分配连续页号（`g_db1_flush_next_pageno++`）。`db1_write_page_frame`（`1WP`）在写页前强制补齐 `g_db1_flush_disk_end_pageno .. pageno - 1` 的全部中间页，确保逻辑块号连续。
3. **两阶段落盘与页 0 原子提交点**：`db5_build_and_commit_session_page` 必须先调用 `db1_flush_dirty_pages` 将全部数据页、B+ 树页与新会话页（Type 3）刷入磁盘（或提交至中央存储服务），最后才更新并写出页 0（Type 0）第 10/11 字 `LSPGNO`（最新会话页指针）。若崩溃发生在写页 0 之前，从页 0 出发的视图仍完整指向上一会话。
4. **并发隔离与三方合并**：E3D 3.1 普通写模式（`DOPENW`，`openmode = 1`）在打开期间不独占文件，允许其他用户先行提交新会话。存盘时通过 `SessionPackage`（Native `QXMO` 独占锁或 Central 分布式事务锁）串行化提交，并在内存执行「`base` → `working`」对「`latest` 克隆（`new`）」的三方合并；任一冲突（错误码 `576`）都会中止存盘且一页不写。
5. **1-based 大端块寻址**：DB1 缓存层使用 0-based `pageno`，进入 DB2/FH 层统一转换为 1-based 块号 `blk = pageno + 1`，按 `(blk - 1) × recl × 4` 字节定位文件，并在 `fh_write_blocks_impl` 中经 SSE2 `fh_bswap32_buffer_sse2` 转换为大端（Big-Endian）写入 Win32 `WriteFile`。

---

## 2. 分层架构与端到端调用流

`core.dll` 内部按错误前缀与职责严格划分为 **C++ 门面 → 例程分派表 → DB5 → DB4 → DB3 → DB2 → DB1 → SessionPackage / FH 文件层**：

```mermaid
flowchart TD
    CPP["C++ Facade (DB_MDB::saveWork / DB_DB::dosaveWork)"]
    DISP["C/FORTRAN Routine Dispatch (off_6003900, 663 entries)"]
    DB5["DB5 会话与合并层 (5SW / 5C / 5WCEP / 5WCTP)"]
    DB4["DB4 元素、记录与属性层 (4CEIL / 4GTE / 4SCEA / 4RCEDA / Hunk)"]
    DB3["DB3 B+ 树索引层 (3CTE / 3SN / 3STC)"]
    DB2["DB2 文件元信息、Page 1 桶表与 DB Block 视图层 (2GNE / 2UP1UOR / 2CSP)"]
    DB1["DB1 页缓存、Clock 替换与刷盘上下文 (1GP / 1UP / 1WP / 1WDBP / 1SM)"]
    PKG["SessionPackage & ClaimsManager (Native vs Central)"]
    FH["FH 文件I/O层 (FHDBWN / FHDBRN / FHSWIT / LockFileEx / WriteFile)"]

    CPP --> DISP
    DISP --> DB5
    DB5 --> DB4
    DB5 --> DB3
    DB5 --> DB2
    DB5 --> PKG
    DB4 --> DB3
    DB4 --> DB2
    DB4 --> DB1
    DB3 --> DB1
    DB2 --> DB1
    DB1 --> PKG
    DB1 --> FH
    PKG --> FH
```

### 2.1 `SAVEWORK` 端到端时序（3.1 `DOPENW` 主路径）

```mermaid
sequenceDiagram
    participant Facade as DB_MDB / DB_DB
    participant DB5 as db5_save_work & Merge
    participant Pkg as SessionPackage (Native/Central)
    participant DB34 as DB4 / DB3 (Views & Trees)
    participant DB1 as DB1 Cache & FlushCtx
    participant FH as FH / Win32 I/O

    Facade->>DB5: db5_save_work(dbno, comment, ...)
    DB5->>Pkg: pkg->begin() (QXMO Lock / Spectrum Lock)
    DB5->>DB34: db2_update_page1_user_or_bucket (2UP1UOR)
    DB5->>DB5: db5_merge_and_commit_session (working/base/latest/new)
    DB5->>DB34: db5_scan_merge_conflicts (5C via 3STC)
    alt 存在冲突 (561/562/590/582/648/649)
        DB5-->>Pkg: dtor/abort (释放锁, 一页不写)
        DB5-->>Facade: err = 576
    else 无冲突
        DB5->>DB34: db5_merge_elements / Attrs / UserTables / Dedup / Claims
        DB5->>DB1: db1_begin_flush_context(old_end + 1)
        DB5->>DB34: 5WCEP (搬运 ext==0 记录与 hunk)
        DB5->>DB34: 5WCTP (B+ 树自底向上重编号 + 回写根)
        DB5->>DB1: db5_build_and_commit_session_page (写 Type 3 会话页)
        DB1->>FH: Pass 1 (新增页) + Pass 2 (既有页) -> FHDBWN (bswap32 + WriteFile)
        DB5->>DB1: db1_write_db_page_direct(Page 0: LSPGNO -> 新会话页)
        DB1->>FH: 写入 Block 1 (提交点)
        DB5->>Pkg: pkg->commit() -> FHSWIT "READ" (FlushFileBuffers + 解锁)
    end
```

---

## 3. 盘上数据结构（写路径视角）

- **页大小**：由 Page 0 第 13 字 `PGSIZE` 指定，默认 `g_db_page_words = 512`（2048 字节）。
- **页类型（Page Word 0）**：
  - `0`：Page 0 描述符页（文件第 1 块）。
  - `1`：Page 1 文件信息与用户/扩展桶表（`2GNE`、`2FUB`、`2COUBE`、`2UP1UOR` 原地读写）。
  - `3`：会话页（Session Page），构成历史会话单向链表。
  - `5`：B+ 树表页（第 1 字为表名 `ENHAS2` hash，第 2 字为节点 level `0=叶 / >0=内结点`，第 3 字为键宽 `0=变长`，第 4 字为值宽，第 6 字为空闲字数，第 7 字起为条目）。
  - `7`：元素记录与变长块数据页（Type 7 Data Page）。

### 3.1 Page 0 写路径修改字段

| 字偏移 | 语义 | 写路径行为 |
|---|---|---|
| `0` | 页类型 (`0`) | `1WDBP` (`0x5AF1A00`) 写块 1 时校验 `page_type == pageno` |
| `2` | `DBNO` | `2UP1UOR` 与 `DWRTPG` 校验一致 |
| `9` | `TMPLVN` | `0x5AE38B0` 提交前若 `> 0` 则取负 |
| `10..11` | `LSPGNO (pageno, ext)` | **唯一提交指针**：指向最新 Type 3 会话页 |
| `12` | `NXTBKT` | `2GNE` (`0x5AF7480`) 分配新桶时递增 |
| `14..15` | 属性 7（主 extent 引用） | `attr10 == 1 && attr12 != 1` 时回写 |
| `94` | `CLCCNT` | 提交点 `0x5AE38B0` 先清零，后续按 claims/事件重计 |
| `95` | `EXPNG` | `db5_expunge_user_claims` (`0x5B0B6E0`) 递增 |
| `96` | `HCCNT` | `2GNE` 递增；`0x5AE38B0` 提交时清零 |

### 3.2 Page 1 桶表（Type 1）

布局：`[0]=1`, `[1]=0xFFFFFFFF`, `[2]=2 + 3*n`，随后每 3 字为一个桶条目 `[extent_packed][next_word1][writer_bucket_no]`：
- 第 3 字 `writer_bucket_no` 在 `2GNE` 领桶时写入 `*g_db_writer_bucket_no` 并立即写回 Page 1（先于 `SAVEWORK` 提交）；退出或 `EXPUNGE` 时由 `2UP1UOR(op_mode=0)` 清零释放。
- `2UP1UOR(op_mode=1)` 在 `SAVEWORK` 时抬高桶计数器 `next_word1`。

### 3.3 Type 3 会话页完整字表（`db5_build_and_commit_session_page`, `0x5AE38B0`）

| 字偏移 | 内容 | 来源 |
|---|---|---|
| `0` | `3` | 页类型 |
| `1..2` | 上一会话页 `(pageno, ext)` | 提交前读取旧 Page 0 `[10..11]` 形成历史链 |
| `3` | `sesno` | 显式 `explicit_sesno`，否则 DB attr 1 |
| `4` | `OWNSES` 值 | `sub_5AF8BF0(..., 276202698)` |
| `5..6` | 末页 `(end_pageno, ext)` | `db1_get_last_allocated_pageno()`（会话页自身为末页） |
| `7..8` | `INDEX` B+ 树根 (`13387743`) | DB attr 3 |
| `9..10` | `CLAIM` B+ 树根 (`7618377`) | DB attr 5 |
| `11` | `ses_type_flag` (`PRISES`) | 普通 `SAVEWORK` 为 `1` |
| `12..16` | 时间戳 A | `[4, year+1900, month, day*24+hour, min*60+sec]` |
| `20..24` | SessionPackage 附加 blob + 长度 | 仅 `pkg->hasBlob()` 为真时写入 |
| `25..29` | 时间戳 B | `[4, year+1900, month, day*24+hour, (min*60+sec)*1000+ms]` |
| `30, 31..` | 用户名长度 + 打包字符 | `aImdatsinotar`；`attr 18 != 1` 时先经字符集转换 |
| `40, 41..` | 注释长度 + 打包字符 | 调用方注释 |
| `199, 200..` | 表目录条数 + `(hash, pageno, ext)` 三元组 | `db2_enum_table_roots` 枚举（用户表、CLAIM、INDEX） |
| `503..504` | 8 字节模块/引擎标识 | `byte_6453B8F` |
| `505` | `RUNUM` | `*g_db_writer_bucket_no`（写者桶号） |
| `506..510` | `MEMEXT`, `MEMPPS`, `BASESN`, `REASON`, `LINKPS` | 普通 `SAVEWORK`：`508=base_sesno`，其余为 `0` |

### 3.4 Type 7 元素记录与块链

- **INDEX 叶值打包**：`RecordLoc = (pageno, packed)`，其中 `ext = packed & 0x1FFF`（13 位），`word_offset = (packed >> 13) & 0xFFF`（12 位，以 **4 字节字**为单位）。
- **记录 11 字头**：`[0]=implicit_words`, `[1..2]=refno`, `[3]=noun_hash`, `[4..5]=owner_refno`, `[6..7]=explicit_head`, `[8..9]=member_head`, `[10]=format_word`。
- **格式字 `record[10]`**：`0x20000000 (wide) | min(member_words, 0x3FFF) | (min(explicit_words, 0x3FFF) << 14)`。`db4_write_block_chain` 对超过 `0x3FFF` 的计数做饱和截断，读侧 `db4_read_block_chain` 在饱和时沿段链累加真实字数并剔除末段尾随零字。
- **块链段头**：
  - `kind=1`（explicit 属性块）与 `kind=2`（成员表）：5 字头 `[kind<<16 | seg_words][refno0][refno1][next_pg][next_packed]`，最小段长 `7` 字（2 个载荷字）。
  - `kind=3`（外联 Hunk）：7 字头附加 `[attr_hash][hunk_type]`，最小段长 `9` 字。当 `words >= 0x2000`（或无上限数组/显式标志 `>= 1024`）时，`4SCEA` 将类型 `6/7/10/19` 升级为外联 Hunk `21/20/22/23`，在属性块中写入 7 字目录项 `[hash][type<<26 | 5][1][pg][packed][count][words]`。

---

## 4. 核心子系统机制详解

### 4.1 DB1 页缓存与刷盘上下文

1. **页帧表（`g_db1_frame_table`）**：每帧 28 字节（7 个 `DWORD`）：`buf_ptr`、`hash_next`、`hash_prev`、`pageno`、`extno`、`dbno`、`flags`（低 14 位 = 锁计数、`0x4000` = 脏位、`0x8000` = Clock 二次机会位、`0x10000` = 已触碰）。
2. **哈希与 Clock 替换**：`db1_hash_find_page` 按 `(97 * dbno + |pageno|) % g_db1_hash_bucket_count` 定位；未命中时 `db1_alloc_page_frame` 沿 `g_db1_clock_hand` 扫描，**仅当帧为 `ext == 0` 临时页或当前处于刷盘上下文时才允许驱逐脏帧**（先调用 `db1_write_page_frame` 写回临时文件或目标文件），扫两圈无可用帧报 `400`（页帧耗尽）。
3. **CoW 页迁移（`db1_update_page_cow` / `1UP`）**：
   - 会话中首次修改清洁盘页：摘除原哈希链，重绑定为 `(g_db1_next_temp_pageno++, ext=0, dbno=0)` 并置脏；父节点随之更新指针形成路径 CoW。
   - 若帧已是脏临时页且需保留旧版本（如回退点），另分配一帧拷贝内容并交换两者 ID。
4. **两遍刷盘（`db1_flush_dirty_pages`）**：
   - Pass 1：写出所有 `pageno >= g_db1_flush_disk_end_pageno` 的本次新增页；若开启 `DB_MULTIPAGE_WRITE`（`g_db1_multipage_write_enabled`），记录最高页号后单次触发 `db1_write_page_frame`，以每批最多 32 页拼入 `g_db1_multipage_io_buf` 顺序写出。
   - Pass 2：写出 `pageno < g_db1_flush_disk_end_pageno` 的既有页原地更新。

### 4.2 DB4 内存草稿、记录重写与属性写路径

1. **60 字节元素块条目（`g_db4_cur_elem_block_table`）**：由 `db4_go_to_element`（`4GTE`）装入，持有模板指针、记录所在页指针、堆上成员表指针（`[0]=dirty, [1]=refcnt, [2]=used, [3]=cap`）、堆上属性块指针、RefNo、INDEX 叶值、`(ext, sesno)`、页内偏移与 `implicit_len`。
2. **原地/重写判定（`db4_prepare_record_for_write`）**：写入前调用 `db1_is_page_writable_inplace`；若不可原地写，则在当前输出 Type 7 页经 `db4_alloc_record_space`（bump 分配）整条重写记录（若为 compact 记录则按模板将类型 2/6 展宽为 `double`），清空块地址与格式计数，并调用 `db3_change_table_entry`（`3CTE`）更新 INDEX 树。
3. **新元素创建（`db4_create_element_in_list` / `4CEIL`, routine 597）**：读取 noun 模板与默认记录 `chunk 1/2`；通过 `db4_alloc_new_refno`（进 `QXMO` 调 `2GNE`）或指定 RefNo 查重发号；写 11 字头与 `chunk 1`，按 `desc[6] & 2 == 0` 过滤并播种 `chunk 2` 默认 explicit 项；插 INDEX、记 CLAIM、挂入 owner 成员表。
4. **属性写入规则（`db4_set_current_elem_attr` / `4SCEA`）**：
   - Implicit 槽：校验偏移 `< implicit_len`，类型 5 按位读改写，数组带计数字头。
   - Explicit 项：若新值为零且 `(desc[6] & 2) == 0`，新增时跳过、已存在时调 `4RCEDA` 物理删除；新值长度大于旧值或为类型 19/hunk 时删旧并追加到流末；成员表与属性块在 `db4_release_element_block` 共享计数归零时才经 `db4_write_block_chain` 落入输出页。

### 4.3 DB3 B+ 树维护与双栈比较器

- **`db3_change_table_entry`（`3CTE`）**：支持 `op_mode = 1`（插入，可容忍 529 已存在）、`2`（改值）、`0`（删除，可容忍 534 不存在）。沿路径对每个节点执行 `1UP` CoW，节点满时调用 `db3_split_btree_node`（`3SN`）分裂并向上提升分隔键。
- **`db3_start_table_compare`（`3STC`）+ `db3_get_next_table_compare`**：为两棵 B+ 树维护双遍历栈，按键序归并产出 `st = 1`（两边共有）、`2`（仅在 B）、`3`（仅在 A）、`4`（结束），支撑冲突扫描、内容去重与用户表合并。

### 4.4 DB5 三方合并引擎（`db5_merge_and_commit_session`）

3.1 普通存盘维护最多 5 个并存的 `DB block` 视图（由 `db2_create_db_block` / `db2_switch_db_block` 切换）：
- **`working`**：当前内存修改会话（`attr 0, attr 1`）。
- **`base`**：工作副本所基的盘上会话（`-attr 1`，或由 `db2_set_preset_base_session` 预设的历史会话）。
- **`latest`**：当前文件 Page 0 `LSPGNO` 指向的最新会话。
- **`new`**：基于 `latest` 克隆的新会话（`sesno = latest + 1`），所有合并结果写入此视图。

合并七阶段流水线：
1. **冲突扫描（`db5_scan_merge_conflicts` / `5C`）**：
   - 变长键用户表（如 `NAME`）新增/改名冲突 → `561`；
   - `latest` 已删而 `working` 改过（`db5_element_modified_vs_base`）→ `562`；
   - `working` 已删而 `latest` 改过 → `590`；
   - 元素类型为 `UNKNOW` → `648`；部分存盘主从元素未成对 → `582`。发现任一冲突即通过 `db5_record_merge_conflict` 记录并整次返回 `576`。
2. **元素合并（`db5_merge_elements`）**：
   - `working` 删除 → 在 `new` 删除；
   - `working` 新建 → `db5_merge_new_element` 整条复制并修正引用与成员；
   - 两边共有：`SOFTYP` 不变走 `db5_merge_modified_element`（`LOCK` → `db5_merge_element_attributes` → `db5_merge_owner_change` → 成员表）；`SOFTYP` 改变或撞号走 `db5_replace_element_record`。
   - **属性级粒度（`db5_merge_single_attribute`）**：`base == working` 保留 `latest`；`working == latest` 跳过；普通模式双方同改取 `working`（LWW），`ExtractFlush`（`g_db5_merge_slot4_flag = 1`）优先 `latest`；类型 15 唯一键碰撞 `529` 时抢占原持有者；类型 18（`UDASTB`）走 `db5_merge_type18_set_attribute` 按记录增删集合调和。
   - **成员表粒度**：`MemberListKind == 2` 走 `db5_overwrite_member_list` 整段覆盖；否则经 `db5_diff_member_list_next` 生成增/删/移序列，由 `db5_apply_member_list_diff` 校验 `MemberStanding` 并以「前一个共有兄弟」为锚点插入或重排，保留 `latest` 中他人的成员增删。
3. **用户表合并（`db5_merge_user_tables`）**：合并除 `INDEX`/`CLAIM` 外的变长/索引表。
4. **INDEX 去重（`db5_dedup_index_vs_latest`）**：比较 `latest` 与 `new`，内容完全一致者直接将 `new` 的 INDEX 叶指针指回 `latest` 的盘上地址，避免重复写盘。
5. **CLAIM 维护（`db5_update_claims_for_merge`）**：按新建/删除/修改主元素更新 `CLAIM` 树，并在 `attr 17 != 0` 时搬运 `working` 的 claim 到 `new`。
6. **重编号（`5WCEP` + `5WCTP`）**：`db5_write_claimed_element_pages` 搬运所有 `ext == 0` 记录与临时 hunk 到真实输出页；`db5_write_claimed_table_pages` 自底向上重编号所有脏 B+ 树页并把新根写回控制块。
7. **提交与收尾**：`db5_build_and_commit_session_page` 建 Type 3 会话页、刷脏页、原子写 Page 0；最后把 `new` 的表根同步回 `working` 并更新 `attr 1 = -newSesno`。

### 4.5 SessionPackage、ClaimsManager 与 FH 文件层

- **`SessionPackageNative`（`0x5B1BFE0` 体系）**：`begin` 切 `QXMO` 独占锁，页通过 `db1_write_blocks_with_recovery(NULL)` 走 `FHDBWN` 本地写盘，`commit` 关闭上下文并切回 `READ`。
- **`SessionPackageCentral`（`0x5B1C2F0` 体系）**：`begin` 通过 `dab_sync_central_begin` 重试 `Spectrum_TransactionLockDatabase`（最多 20 次指数退避）并等待本地视图追上服务端 `sesno`，再调 `StartSaveSession`；`addPage` 传 0-based 块号给服务端 `AddPage`；`commit` 调 `EndSaveSession` + `Spectrum_AddToTransaction` 并解锁（失败走析构只解锁不提交）。
- **FH 层锁定与写盘**：
  - `fh_switch_file_mode_impl`（`FHSWIT`）：离开写模式（access `4/7`）时先冲出每 token 4 KB 写合并缓冲并执行 `FlushFileBuffers`；通过 `LockFileEx` 锁住哨兵字节偏移 `0x7FFFFFF0FFFFFFFF` / `0x7FFFFFF2FFFFFFFF` / `0x7FFFFFF4FFFFFFFF` 实现 `QXMO`/`QSRE`/读写互斥。
  - `fh_write_blocks_impl`（`FHDBWN`）：校验 token 与写模式，顺序写合并至 4 KB 缓冲，经 SSE2 `fh_bswap32_buffer_sse2` 大端化后调 `fh_write_file_loop`（`WriteFile`）；遇到错误码 11（MCD）或 36/37（DIF）时在 `db1_write_blocks_with_recovery` 中触发重开或用户清空间回调。

---

## 5. IDA Pro 数据库符号与注释维护索引

在 `D:\ida_scratch\plant3\core.dll.i64` 中共计完成并持久化了 **140 个未命名函数重命名**、**145 条函数头部注释**（含 5 个已有 PDB/FORTRAN 符号）、**45 个全局变量重命名与注释**，以及 **34 个核心函数的 346 个 Hex-Rays 局部变量/参数重命名** 和关键提交/锁/字节序切换点的内联反汇编注释。

### 5.1 核心函数重命名总表（按层次）

| 层 | 地址 | IDA 新函数名 | 核心职责与关键已命名局部变量 |
|---|---|---|---|
| Dispatch | `0x5AD9880` | `db_save_work_dispatch` | `DSVWRK` (197/198) 派发入口 |
| Dispatch | `0x5AD0ED0` | `db_partial_save_work_dispatch` | `DPSWRK` (459/460) 派发入口 |
| Dispatch | `0x5AD11D0` | `db_partial_save_work_all_but_dispatch` | `DPSWAB` (465/466) 派发入口 |
| Dispatch | `0x5AD0CE0` | `db_partial_quit_dispatch` | `DPQUIT` (467/468) 派发入口 |
| Dispatch | `0x5ADCDD0` | `db_write_page_dispatch` | `DWRTPG` (289/290) 派发入口 |
| Dispatch | `0x5AD5EE0` | `db_read_page_dispatch` | `DRDPG` (287/288) 派发入口 |
| Dispatch | `0x5ABB660` | `db_check_and_update_session_impl` | `DUPSES` (291/292) 刷新会话 |
| Dispatch | `0x5ABDC40` | `db_db_modified_impl` | `DQMOD` (169/170) 修改检查 |
| Dispatch | `0x5ABD470` | `db_create_element_dispatch` | `DCRTNB` (597) 建元素派发 |
| DB5 | `0x5AE68D0` | `db5_save_work` | `5SW` 主体（`dbno_arg`, `explicit_sesno`, `session_pkg`, `page0_buf`, `ses_page_buf` 等 18 个变量） |
| DB5 | `0x5AE5770` | `db5_partial_save_work` | 部分存盘 `QXMO` 主入口 |
| DB5 | `0x5B113E0` | `db5_merge_and_commit_session` | 3.1 三方合并与提交引擎（`dbno`, `session_pkg`, `claims_mgr`, `latest_ses_buf` 等 18 个变量） |
| DB5 | `0x5B15E10` | `db5_partial_merge_and_commit` | 部分存盘合并驱动 |
| DB5 | `0x5AE38B0` | `db5_build_and_commit_session_page` | Type 3 会话页构造与 Page 0 原子提交（`ses_page_buf`, `page0_buf`, `base_sesno`, `memext`, `mempps` 等 20 个变量） |
| DB5 | `0x5AE7C30` | `db5_write_claimed_element_pages` | `5WCEP` 搬运 `ext==0` 记录与 hunk（`dest_dbno`, `index_root_ptr`, `rec_pageno`, `rec_packed` 等 13 个变量） |
| DB5 | `0x5AE8040` | `db5_write_claimed_table_pages` | `5WCTP` B+ 树自底向上重编号（`root_id_ptr`, `new_root_out`, `cur_pfno` 等 12 个变量） |
| DB5 | `0x5B10410` | `db5_scan_merge_conflicts` | `5C` 冲突扫描（`cmp_status`, `working_idx_root`, `new_idx_root`, `base_idx_root` 等 10 个变量） |
| DB5 | `0x5B07750` | `db5_check_name_table_conflicts` | 名字类表 `561` 冲突检查 |
| DB5 | `0x5B1F890` | `db5_element_modified_vs_base` | `562` 删改冲突判定 |
| DB5 | `0x5AE5E00` | `db5_record_merge_conflict` | 冲突条目追加 |
| DB5 | `0x5B0C090` | `db5_merge_elements` | `INDEX` 差异归并（`working_softyp`, `base_softyp`, `cmp_status` 等 9 个变量） |
| DB5 | `0x5B0EA00` | `db5_merge_new_element` | 新增元素合并与挂载 |
| DB5 | `0x5B0FDC0` | `db5_merge_modified_element` | 同类型修改元素合并（`members_changed`, `member_list_kind`, `working_lock` 等 7 个变量） |
| DB5 | `0x5B214D0` | `db5_replace_element_record` | `SOFTYP` 变更整条替换 |
| DB5 | `0x5B0ED40` | `db5_merge_element_attributes` | 收集属性描述并分派三方合并 |
| DB5 | `0x5B0D950` | `db5_merge_single_attribute` | 单属性三读一写（`attr_idx`, `elem_width`, `buf_base`, `buf_working` 等 12 个变量） |
| DB5 | `0x5B0F1E0` | `db5_merge_type18_set_attribute` | 类型 18 集合属性合并 |
| DB5 | `0x5B0BF60` | `db5_fetch_type18_set_view` | 拉取单视图类型 18 记录 |
| DB5 | `0x5B06590` | `db5_diff_type18_set_records` | 类型 18 记录级差分 |
| DB5 | `0x5B0A920` | `db5_replay_type18_set_merge` | 类型 18 集合调和回放 |
| DB5 | `0x5B0D080` | `db5_merge_user_tables` | 非 INDEX/CLAIM 用户表合并 |
| DB5 | `0x5B07080` | `db5_dedup_index_vs_latest` | INDEX 相对 `latest` 去重回指 |
| DB5 | `0x5B06C40` | `db5_compare_element_content` | 双视图元素内容全比对 |
| DB5 | `0x5B0C760` | `db5_update_claims_for_merge` | 合并后 CLAIM 树修正 |
| DB5 | `0x5B059C0` | `db5_find_primary_element` | 向上查找主元素 |
| DB5 | `0x5B1CD90` | `db5_collect_element_attr_descriptors` | 合并模板与属性块描述 |
| DB5 | `0x5B211C0` | `db5_merge_owner_change` | `OWNREF` 变更迁移 |
| DB5 | `0x5B224B0` | `db5_compare_member_lists` | 成员表比对与 `MemberListKind` |
| DB5 | `0x5B1F660` | `db5_overwrite_member_list` | `kind==2` 整段成员覆盖 |
| DB5 | `0x5B1FF60` | `db5_diff_member_list_next` | 有序成员差分迭代器 |
| DB5 | `0x5B20CA0` | `db5_apply_member_list_diff` | 成员增删移应用（14 个参数/变量已命名） |
| DB5 | `0x5B219B0` | `db5_insert_member_at_anchor` | 锚点后插成员 |
| DB5 | `0x5B21C10` | `db5_move_member_to_anchor` | 锚点重排成员 |
| DB5 | `0x5B21F80` | `db5_remove_member_from_list` | 摘除已删成员 |
| DB5 | `0x5B1CC10` | `db5_attach_member_to_owner` | 挂入新 owner 成员表 |
| DB5 | `0x5B1FB20` | `db5_restore_member_compare_ce` | 恢复成员比较前 CE |
| DB5 | `0x5B0B6E0` | `db5_expunge_user_claims` | `EXPUNGE` 清理残留桶 claim |
| DB4 | `0x5AEB6B0` | `db4_go_to_element` | `4GTE` 定位并装入 60B 元素块条目 |
| DB4 | `0x5AE8E40` | `db4_check_element_update_ok` | `4CEUOK` 写权限与 claim 校验 |
| DB4 | `0x5AECBE0` | `db4_prepare_record_for_write` | 记录可写检查、CoW 搬迁与 compact→wide 展宽（7 个变量已命名） |
| DB4 | `0x5AE9DF0` | `db4_alloc_record_space` | Type 7 输出页 bump 分配器（10 个变量已命名） |
| DB4 | `0x5AEC110` | `db4_write_block_chain` | 成员/属性/hunk 切段写链与 `0x3FFF` 饱和（11 个变量已命名） |
| DB4 | `0x5AE9960` | `db4_relocate_record_to_output_page` | 存盘整条记录搬迁（14 个变量已命名） |
| DB4 | `0x5AE9460` | `db4_release_element_block` | 释放元素块并在 refcnt 归零时落页 |
| DB4 | `0x5AEA360` | `db4_load_explicit_attr_block` | 装入 explicit 属性块到堆 |
| DB4 | `0x5AEA430` | `db4_load_member_list` | 装入成员表到堆 |
| DB4 | `0x5AEA500` | `db4_read_block_chain` | 沿链读回块数据 |
| DB4 | `0x5B21E00` | `db4_ensure_member_list_capacity` | 堆成员表扩容并同步视图 |
| DB4 | `0x5AB2D40` | `db4_create_element_in_list` | `4CEIL` 新建元素并播种 chunk 1/2（12 个变量已命名） |
| DB4 | `0x5AEA9C0` | `db4_alloc_new_refno` | 新元素 RefNo 发号 |
| DB4 | `0x5AB7B90` | `db4_set_current_elem_attr` | `4SCEA` 属性设值与 hunk 升级（9 个变量已命名） |
| DB4 | `0x5AB5BC0` | `db4_get_current_elem_attr` | `4GCEA` 读取属性 |
| DB4 | `0x5AB6E90` | `db4_remove_current_elem_attr` | `4RCEDA` 删除 explicit 项 |
| DB4 | `0x5AB62C0` | `db4_get_current_elem_table_attr` | `4GCETA` 读取表型属性 |
| DB4 | `0x5AB71B0` | `db4_remove_current_elem_table_attr` | `4RCETA` 删除表型属性条目 |
| DB4 | `0x5AB91B0` | `db4_set_indexed_table_attr` | 更新反查/唯一表并设值（8 个参数已命名） |
| DB4 | `0x5AB5920` | `db4_get_attr_descriptor` | `4GAD` 取模板属性描述子 |
| DB4 | `0x5AB3620` | `db4_delete_current_element` | 删除当前元素 |
| DB4 | `0x5AD5060` | `db4_put_str_vector_type19` | `DPUTSVEC` 类型 19 序列化 |
| DB4 | `0x5AB4BB0` | `db4_locate_type18_record` | 类型 18 条目定位 |
| DB3 | `0x5AFDF10` | `db3_change_table_entry` | `3CTE` 增删改 B+ 树条目（12 个变量已命名） |
| DB3 | `0x5B01BF0` | `db3_split_btree_node` | `3SN` B+ 树节点分裂（9 个参数已命名） |
| DB3 | `0x5B017F0` | `db3_insert_leaf_entry` | B+ 树叶插（撞键 529） |
| DB3 | `0x5B01340` | `db3_search_table_entry` | B+ 树按键查询 |
| DB3 | `0x5B029A0` | `db3_start_table_compare` | `3STC` 启动双栈比对（8 个变量已命名） |
| DB3 | `0x5AFFCB0` | `db3_get_next_table_compare` | 归并取下一对比键 |
| DB3 | `0x5AFFA60` | `db3_end_table_compare` | 结束比对并解锁页面 |
| DB3 | `0x5B02F00` | `db3_clear_table_compare_stacks` | 释放比对栈 |
| DB3 | `0x5AFF6D0` | `db3_create_user_table` | 创建用户/索引 B+ 树根页 |
| DB3 | `0x5AFFC20` | `db3_find_unique_key_owner` | 查找唯一键占用者 RefNo |
| DB2 | `0x5AFD5A0` | `db2_write_page_external` | `DWRTPG` 外部整页写（5 个变量已命名） |
| DB2 | `0x5AF3000` | `db2_check_session_pages` | `2CSP` 校验外部复制会话页链 |
| DB2 | `0x5AF7480` | `db2_get_new_page1_entry` | `2GNE` 领桶并立即写 Page 1/Page 0（11 个变量已命名） |
| DB2 | `0x5AF59E0` | `db2_find_unused_bucket` | `2FUB` 扫描空闲桶 |
| DB2 | `0x5AF4FC0` | `db2_check_or_update_bucket_entry` | `2COUBE` 核对/更新桶条目 |
| DB2 | `0x5AFD040` | `db2_update_page1_user_or_bucket` | `2UP1UOR` 抬桶计数或释放 claim（12 个变量已命名） |
| DB2 | `0x5AF3940` | `db2_create_db_block` | 打开会话视图 DB block（13 个变量已命名） |
| DB2 | `0x5AF2A70` | `db2_switch_db_block` | 切换当前 DB block |
| DB2 | `0x5AF54B0` | `db2_delete_db_block` | 释放 DB block |
| DB2 | `0x5AF8CA0` | `db2_find_session_page_by_sesno` | 沿会话链查找指定 sesno |
| DB2 | `0x5AF3710` | `db2_set_preset_base_session` | 设置任意历史会话为合并 base |
| DB2 | `0x5AFC950` | `db2_set_table_root_in_cb` | 更新控制块表根 |
| DB2 | `0x5AFCB40` | `db2_add_table_root_to_cb` | 注册新表根到控制块 |
| DB2 | `0x5AF7870` | `db2_enum_table_roots` | 枚举控制块全部表根 |
| DB2 | `0x5AF6AB0` | `db2_get_noun_template` | 获取 noun 模板与 chunk 1/2 |
| DB1 | `0x5AEE4E0` | `db1_get_page` | `1GP` 取页（10 个变量已命名） |
| DB1 | `0x5AEF150` | `db1_alloc_page_frame` | Clock 替换分配帧 |
| DB1 | `0x5AEE230` | `db1_alloc_new_page` | 分配新脏页（4 个变量已命名） |
| DB1 | `0x5AF1600` | `db1_update_page_cow` | `1UP` 页级 CoW（8 个变量已命名） |
| DB1 | `0x5AF0860` | `db1_renumber_page_frame` | 重编号帧到连续真实页号 |
| DB1 | `0x5AF0F30` | `db1_mark_page_dirty` | 置脏位 `0x4000` |
| DB1 | `0x5AF11D0` | `db1_unlock_page` | `1ULP` 解锁帧 |
| DB1 | `0x5AF0360` | `db1_is_page_writable_inplace` | 判定页是否可就地写 |
| DB1 | `0x5AF04A0` | `db1_hash_find_page` | 帧哈希查找 |
| DB1 | `0x5AF03F0` | `db1_hash_insert_page` | 插入帧哈希链 |
| DB1 | `0x5AF0520` | `db1_hash_remove_page` | 摘除帧哈希链 |
| DB1 | `0x5AF0E70` | `db1_begin_flush_context` | 开启刷盘上下文（5 个变量已命名） |
| DB1 | `0x5AF1590` | `db1_end_flush_context` | 结束刷盘上下文 |
| DB1 | `0x5AF0C10` | `db1_get_last_allocated_pageno` | 取末页号 `next_pageno - 1` |
| DB1 | `0x5AF2520` | `db1_flush_dirty_pages` | 两遍刷脏页（7 个变量已命名） |
| DB1 | `0x5AF1C30` | `db1_write_page_frame` | `1WP` 补齐空洞并写页（10 个变量已命名） |
| DB1 | `0x5AF1A00` | `db1_write_db_page_direct` | `1WDBP` 直写 Page 0/1（5 个变量已命名） |
| DB1 | `0x5AF2260` | `db1_write_blocks_with_recovery` | 汇合至 Package 或 `FHDBWN`（6 个变量已命名） |
| DB1 | `0x5AF0FB0` | `db1_switch_file_mode` | `1SM` 切换 `QXMO`/`MODIFY`/`READ` |
| DB1 | `0x5AF0640` | `db1_read_blocks_with_retry` | `FHDBRN` 带重试读盘 |
| Pkg/Claim | `0x5B1BFE0..0x5B1C040` | `dab_pkg_native_{ctor,begin,add_page,commit,dtor}` | Native `SessionPackage` 5 个虚表方法 |
| Pkg/Claim | `0x5B1C2F0..0x5B1C3C0` | `dab_pkg_central_{ctor,begin,add_page,commit,finish,dtor}` | Central `SessionPackage` 6 个方法 |
| Pkg/Claim | `0x5B29930 / 0x5B29BA0` | `dab_sync_central_{begin,end}` | Spectrum 分布式事务锁同步 |
| Pkg/Claim | `0x5B14A80` | `dab_create_claims_manager` | ClaimsManager 工厂 |
| Pkg/Claim | `0x5B242C0..0x5B25160` | `dab_claims_native_{add,next,remove,get,update}` | Native ClaimsManager 5 个虚表方法 |
| FH | `0x5B9B9D0` | `fh_write_blocks_impl` | 1-based 大端块写实现（10 个变量已命名） |
| FH | `0x5B9B400` | `fh_read_blocks_impl` | 1-based 大端块读实现 |
| FH | `0x5B9C270` | `fh_bswap32_buffer_sse2` | SSE2 32 位大小端翻转 |
| FH | `0x5B92E50` | `fh_write_file_loop` | `WriteFile` 循环写出 |
| FH | `0x5B90720` | `fh_switch_file_mode_impl` | `FHSWIT` 刷缓冲与哨兵字节锁（7 个变量已命名） |
| FH | `0x5B8F880` | `fh_lock_brief_fence` | `FHLOCK (BRIEF)` 短暂独占栅栏 |

### 5.2 全局状态变量重命名总表（45 项）

- **全局引擎/错误**：`0x6003900` `g_db_routine_names`、`0x6453B98` `g_db_last_error`、`0x6453DC4` `g_db_page_words`、`0x6453DF0` `g_db_writer_bucket_no`、`0x6453DF8` `g_db_storage_type_elems_per_word`
- **DB1 缓存与刷盘**：`0x6A540EC` `g_db1_frame_table`、`0x6A540FC` `g_db1_frame_pool_size`、`0x6A540E0` `g_db1_clock_hand`、`0x6A540E4` `g_db1_hash_bucket_count`、`0x6A540E8` `g_db1_temp_file_token`、`0x6A54108` `g_db1_flush_first_new_page`、`0x6A54110` `g_db1_flush_dbno`、`0x6A54114` `g_db1_flush_next_pageno`、`0x6A54118` `g_db1_flush_extno`、`0x6A5411C` `g_db1_flush_ctx_active`、`0x6A54120` `g_db1_flush_disk_end_pageno`、`0x6A54140` `g_db1_next_temp_pageno`、`0x6A54144` `g_db1_temp_file_pages`、`0x6A54154` `g_db1_pages_written_count`、`0x6A54158` `g_db1_multipage_io_buf`、`0x6A5415C` `g_db1_readahead_pages`、`0x6A54160` `g_db1_multipage_write_enabled`
- **DB2 延迟提交**：`0x6A5419C` `g_db2_deferred_commit_table`
- **DB4 块与输出页**：`0x6A5401C` `g_db4_elem_block_list_head`、`0x6A54024` `g_db4_cur_elem_block_table`、`0x6A540B4` `g_db4_out_page_used_words`、`0x6A540B8` `g_db4_out_page_no`、`0x6A540BC` `g_db4_out_page_ext`、`0x6A540C0` `g_db4_out_page_pfno`
- **DB5 合并会话槽与冲突**：`0x6453DB4` `g_db5_conflict_count`、`0x6453DBC` `g_db5_conflict_list`、`0x6453EC0` `g_db5_preset_base_ext`、`0x6453EC4` `g_db5_preset_base_sesno`、`0x6A54234` `g_db5_merge_working_sesno`、`0x6A54238` `g_db5_merge_base_sesno`、`0x6A5423C` `g_db5_merge_new_sesno`、`0x6A54240` `g_db5_merge_new_ext`、`0x6A54244` `g_db5_merge_dbno`、`0x6A54248` `g_db5_merge_working_ext`、`0x6A5424C` `g_db5_merge_base_ext`、`0x6A54250` `g_db5_merge_latest_sesno`、`0x6A54254` `g_db5_merge_mode`、`0x6A54258` `g_db5_merge_latest_ext`、`0x6A5425C` `g_db5_merge_copy_and_dedup`、`0x6A54260` `g_db5_merge_slot4_flag`

### 5.3 复现与校验命令

```powershell
ida-bridge exec-idb --idb "D:\ida_scratch\plant3\core.dll.i64" -c "
import ida_name, ida_funcs, ida_hexrays
ida_hexrays.init_hexrays_plugin()
for ea in [0x5AE68D0, 0x5B113E0, 0x5AE38B0, 0x5AF1600, 0x5B9B9D0]:
    f = ida_funcs.get_func(ea)
    print(hex(ea), ida_name.get_name(ea), '|', ida_funcs.get_func_cmt(f, False))
"
```
