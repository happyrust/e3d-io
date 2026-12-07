# 取证：E3D 建库写出的每一个字（B1）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` §4 B1
规则：无（本文不改 `src/core_rules.rs`；结论供 B3 `write::create` 用）

> 交稿前跑过 `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-12-06-core-dll-db-create.md`
> 与 `powershell -NoProfile -File tools/mission/compare-doc-xrefs.ps1 docs/evidence/2026-12-06-core-dll-db-create.md`。

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64`（E3D 3.1 的 `core.dll`） |
| Core_IDB SHA-256（首条调用前） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| IDA 版本 | `9.2` |
| HEAD | `d5cd72b183303fda65e15eb4a259428d53a7f364` |
| Core_IDB SHA-256（末条调用后） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| AVEVA Administration | `E:\reverse\e3d\admin180_runtime\Administration1.8\adm.exe`，Admin Mk1.8.0.0[A1800-020]，Core Platform 1.4.0 |

本轮引用的 `core.dll` 地址（`compare-doc-xrefs.ps1` 按这一行对账）：
0x5A852A0、0x5A8539D、0x542AF28、0x542B0A9、0x5D716D4、0x5D75830、0x58FA7C0、0x58FA860、0x58FB8D0、0x59112D0、0x5912A30、0x53ABAD8、0x5583AC4、0x5AAAE00、0x5ABDA50、0x5AF46F0、0x5AAF370、0x5AD9FB0、0x5AF9970、0x5AAF750、0x5ADDB70、0x5AFAEF0、0x5AF7C30、0x55C44E0、0x5197276、sub_546EC60、sub_5B8F5E0、sub_5B8F560、sub_5B8F4F0、sub_54719F0、sub_5AB1CC0、sub_5AB0B70。

## 标本

| 项 | 值 |
|---|---|
| 标本 1 | `D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001`，20 480 B，SHA-256 `6EF43CDE9E5FE2362DD564E9B2E2C87BBA5BEB4F10FEA82C323976C6255FEB60`（冻结样本，AMS，DBNO 1，2026-08-28 02:16:34 由 Administration 1.8 建出） |
| 标本 2 | gen-model 仓 `tests/fixtures/e3d-blank-project/PortableBlank.zip`（SHA-256 `437849877e79665155963206793bfb6c775777fdb3e48bb4f424276165f2753b`）里的 `aps000\aps0101_0001`，20 480 B，SHA-256 `5C3D236CDB7DB317209C99E517EA8050BDDB3578349246051F53AC454C1214F2`（APS 空白工程，DBNO 101，2026-12-04 22:12:51 由同一 Administration 1.8 建出） |

## 结论

### 一句话

一本新建的 DESI 库是两次写出的叠加：`db_create_master_db` 一次写好页 0 至页 4（库头、桶表、两棵空树、会话 1），随后 `DB_DB::createWorld` 建 WORL 与 MNUM，`DB_DB::saveWork("Create Initial elements")` 按普通 SAVEWORK 写出页 5 至页 9（会话 2）。标本的 211 个非零字全部有了含义与来源：155 个是常量，11 个随 DBNO，4 个随其它建库参数（类型 2、ACCESS 1、FORMAT 1），1 个随项目（`SUBTYP`），28 个随时钟，11 个随运行环境（操作系统用户、主机名、系统版本、`CRINFO` 字数），1 个随 ADMIN 会话（`RUNUM`）。

### ADMIN 探针：跑不通，按退路做静态对账

- 状态：**永久未坐实**（变体维度）。用户 2026-12-06 定：不再追 ADMIN，QB3 改为顶替项目里一本已在 MDB 里的现成 DESI 库（B3 的 `tools/e3d/create_gate.ps1`），依赖 ADMIN 的变体不再补。
- 做了什么：`tools/e3d/create_probe.ps1` 在冻结样本 `AvevaMarineSample` 的项目副本上起 AVEVA Administration 1.8（`adm.exe -batch -tty`，经 gen-model 的 `scripts/e3d/run_admin_entrymacro.bat`，与 gen-model 2026-12-04/05 跑通 `CREATE DB` 的是同一个启动脚本和同一份安装），执行 `tools/e3d/create_probes/run-a.mac`（V1 DESI DBNO 6901、V2 DESI DBNO 6902、V3 CATA DBNO 6903、V4 DESI DBNO 6904 ACCESS Update）与 `run-b.mac`（V1 原样再建一次，在重置过的副本上）。
- 看到的：会话能登录，`/*` 能导航到 SYST 的 WORLD（`=24575/3`），`DBS` 能取到，但 `CREATE TEAM`、`CREATE DB`、`ADD` 每条都报 `(47,15) CP: Syntax error`，一个库也没建出来。2026-12-06 21:24 至 22:08 共 12 轮 ADMIN 会话（探针 4 轮，诊断 8 轮），结果相同；每轮前后冻结样本哈希不变（`check-samples.ps1` 退出码 0）。
- 排除过的原因：宏由入口宏直接跑还是 `$M` 调用（两种都错）；宏文本（gen-model 自己的 `init_dedicated_admin.mac` 原样渲染后同样报错）；项目（AMS 冻结副本、补上 `AvevaCatalogue` 与 `custom_evars.bat`、gen-model 的 `PortableBlank` 空白工程，三种都错）；驱动（直接调启动脚本与经 `l3_suite --check-driver` 都错）；进程环境（只留系统变量的净环境也错）；文件只读属性（无）。
- 追加诊断（TASK-9，同日 22:30 后）：在 gen-model 12-05 成功建库用的那份项目的完整拷贝上（路径改指拷贝）也报同样的错；同一会话里 `CHECK SYSTEM`、`CHECK DB`、`EXPUNGE`、`SET MDB`、`Q USER`（`SYSTEM`）正常，`REVERT`、`DELETE TEAM`、`COPY DB` 也是 `(47,15)`（gen-model 12-03 至 12-05 用过 634 次 `REVERT`）；`NEW TEAM` 能解析（报 `(41,8)` 层级不对）。安装目录 8-26 之后没有变，没有相关服务，机器 11-21 之后没有重启，系统库没有 `EXPIRY`。即修改项目的命令整组不在命令表里，查询与检查类命令都在。
- 没排除的：Administration 1.8 的许可状态。启动横幅每次都打 `License check-out error: (AVEVA231) ... no license server list configured`，gen-model 12-05 的成功记录里也有这行，但此后没有任何一次成功的 ADMIN 建库记录可比。推测是许可（或其宽限期）变了，没有验证。
- 结果：变体维度（第二种 DBNO 之外的建库参数、非 DESI 类型、同参数建两次）没有坐实。下文的分类，「随参数」「随时钟」「随环境」「随运行」靠 `core.dll` 的代码与两份标本，不是靠探针的四个变体。
- 探针脚本本身可用：`-Compare` 模式就是本文的逐字对账；ADMIN 恢复后直接跑 `create_probe.ps1` 即可补上变体，输出的 `words.tsv` 会多出 `repeat` 一类。

### B3 门禁的前提：ADMIN 建同号空库并加进 MDB

> 已不用（用户 2026-12-06 定 QB3 改法）：B3 的门禁改为顶替现成库，不经 ADMIN。下面保留，供将来 ADMIN 可用时参考。

- 状态：命令序列已由 gen-model 在本机真机跑通过（2026-12-04 至 12-05，`init_dedicated_admin.mac` / `teardown_dedicated_admin.mac`，DBNO 6991、6992，`CHECK SYSTEM` 无结构错误）；2026-12-06 本机被 `(47,15)` 挡住（上一节），本轮没能重现。
- 能自动化，无人值守，不需要界面。启动用 gen-model 的 `scripts/e3d/run_admin_entrymacro.bat`：`adm.exe -proj=<代码> -user=SYSTEM -pass=XXXXXX -batch -tty`，`AVEVA_PRODUCT=ADMIN`，清空 `AVEVA_LICENSE_SERVER_LIST` 等四个许可变量，宏以 `FINISH` 结束（ADMIN 里 `QUIT` 不返回）；宏要由入口宏 `$M` 调用。`tools/e3d/create_probe.ps1` 就是这样起会话、重置副本、收文件的，B3 的 `create_gate.ps1` 可以照抄。
- 宏（`tools/e3d/create_probes/run-b.mac` 是一份现成的）：
  1. `CREATE TEAM <team>`（已存在时报 `(1,29)`，可忽略）；
  2. `CREATE DB <team>/<name> DESI ACCESS Multiwrite CLAIM IMPLICIT DBNO <n>`，`<n>` 必须在 1..7000（否则 `(1,252)`），文件落在 `<代码>000\<代码小写><n 四位>_0001`，例如 `ams6901_0001`；
  3. `CREATE MDB /<mdb> DESCRIPTION |...|`（或 `SET MDB` 已有的），`SET MDB /<mdb>`；
  4. `ADD <team>/<name>`，再 `CURRENT <team>/<name> <位置>`（只 `ADD` 时库在 MDB 的延迟列表里，Design 看不到）；
  5. `FINISH`。
- 顶替：ADMIN 退出后、Design 打开之前，用 e3d-io 写出的同 DBNO 文件覆盖第 2 步的文件。ADMIN 在系统库里只记库名、DBNO、类型、所属 MDB，不记文件内容的哈希（推断，依据与计划 §8 相同：真 E3D 接受 e3d-io 追加了会话的库；本轮没有验证「整个文件换掉」）。B3 的 live 要验证的正是这一步。
- 收尾：`REMOVE <team>/<name>`、`DELETE MDB /<mdb>`、`DELETE DB <team>/<name>`（报 `(1,267)` 时先 `EXPUNGE` 再删）、`CHECK SYSTEM`。全部在项目副本上做，副本的系统库（`amssys`、`amscom`）会被改写，跑完整个副本丢掉即可。
- 副作用：ADMIN 会话会改写副本里每本业务库的页 0（本轮每轮都见到 28 本业务库与 `amscom`、`amssys` 的写时间变了；gen-model 记为页 0 偏移 380..383 的计数，即字 95 `EXPNG`），所以门禁比较业务库时只能比副本之间，不能比冻结样本本身。

### 建库例程

- 状态：坐实（E3D 3.1 的 `core.dll`；标本是 Administration 1.8 的 `core.dll` 写的，两者都含两处 `Create Initial elements` 串，Administration 1.8 的 `core.dll` 没有 IDB，没有逐函数核对）。
- `Create Initial elements` 两处出处：
  1. `ADM_DBModification::internalCreateDbFileFromElement` @ `0x5A852A0`，引用点 `0x5A8539D`，串 `aCreateInitialE_0` @ `0x5D75830`。顺序：`DB_StandaloneDB` 以 `CLOSED` 打开 → `DB_DB::create(a2)` → ACCESS 为 1 时先 `changeAccess(0)` → `openWrite` → `DB_DB::createWorld` → `DB_DB::saveWork("Create Initial elements")` → 改回 `changeAccess(1)`。这是 ADMIN `CREATE DB` 的 C++ 路径。
  2. `sub_542AF28` @ `0x542AF28`（Fortran 时代的 `admutil/DBVCRE`），引用点 `0x542B0A9`，串 @ `0x5D716D4`：`sub_55C44E0` @ `0x55C44E0` 建文件，两次 `MDCREA` @ `0x5197276` 各建一个元素并经 `sub_5AB0B70` 命名 `/*`、`/**`，再经 `sub_5AB1CC0` 存盘并以 `Create Initial elements` 为备注。同一套内容的旧路径。
- `DB_DB::create` @ `0x58FA7C0` = `DB_DB::createBasic` @ `0x58FA860` + `DB_DB::setHeaderInfo` @ `0x5912A30`（项 `SUBTYP`，值取自项目，Marine 项目为 1）。
- `DB_DB::createBasic`：`FIONEW` @ `0x5583AC4` 建文件；`UINFO` @ `0x53ABAD8` 拼 `CRINFO` 串（上限 43 字）；`db_create_master_db` @ `0x5AAAE00` → `sub_5ABDA50` @ `0x5ABDA50`（例程号 34）→ **`sub_5AF46F0` @ `0x5AF46F0`，页 0 至页 4 的全部字都在这里写**；然后 `sub_5AAF370` @ `0x5AAF370` → `sub_5AD9FB0` @ `0x5AD9FB0` → `sub_5AF9970` @ `0x5AF9970` 把 `FORMAT` 设成建库参数（换 `FORMAT` 时连 `CRINFO` 与会话 `USER` 一起转码）。
- `sub_5AF9970` 认三个项：`ACCMOD`（写字 4）、`FORMAT`（字 85）、`NACCNT`（字 98）。`setHeaderInfo` 经 `sub_5AAF750` @ `0x5AAF750` → `sub_5ADDB70` @ `0x5ADDB70` → `sub_5AFAEF0` @ `0x5AFAEF0` 写其它头字；字号与名字的对照是 `sub_5AF7C30` @ `0x5AF7C30` 的读表（`SUBTYP` = 字 93，与 `src/meta/descriptor.rs` 的表一致）。
- `DB_DB::createWorld` @ `0x58FB8D0`：`dabCreateNull(WORL)`，设 `TYPEX` = WORL 的 hash、`NAME` = `/*`、`UPGDNO` = `DB_UpgradeCtrl::highVersion(1)`（标本里是 12010104）；`dabCreateNull(MNUM)`，设 `TYPEX`、`NAME` = `/**`。`TYPEX` 与名词缺省值相同，没有进显式流（页 5 只存 `UPGDNO`、`NAME`）。
- `DB_DB::saveWork` @ `0x59112D0`：普通 SAVEWORK 路径，写会话 2 的数据页、索引叶、`NAME` 表、CLAIM 树与会话页。会话 2 的格式是现有写侧已经会写的（`docs/evidence/2026-09-20-core-dll-dabacon-write-path-algorithms.md`）。

### `sub_5AF46F0` 写的五页（码证）

`v48` 是页 0，`v44` 页 1，`v49` 依次是页 2、页 3、页 4。参数：`ArgList` = DBNO，`a3` = 文件号（主文件 1），`a6` = 模板号（类型 hash，须在 `dword_6A54198` 表里），`a7` = ACCESS，`a8`/`a9` = `CRINFO` 文本与字数（字数 > 53 报 525），`a5` > 0 是 extract 分支（建主库时不走）。

- 页 0：`[0]=0`、`[1]=dword_6453B88`、`[2]=DBNO`、`[3]=a3`、`[4]=a7`、`[5]=0`、`[6]=-1`、`[7]=0`、`[8]=a6`、`[9]=−模板版本`、`[10]=4`、`[11]=a3`、`[12]=a3+1`、`[13]=g_db_page_words`、`[14]=DBNO & 0x1FFF | ((DBNO & 0x3E000 | 1) << 13)`、`[15]=0`、`[16]=a9`、`[17..]=CRINFO`、`[85]=1`、`[94]=[96]=[97]=[101]=[103]=0`、`[99]=[100]=-1`。
- 页 1：`[1, -1, 2]`，空桶表。
- 页 2：`[5, 13387743 (INDEX), 0, 2, 2, 0, g_db_page_words - 7]`；页 3 同形，名字 `7618377 (CLAIM)`。
- 页 4（会话 1）：`[3, -1, -1, 1, -1, 末页号, a3, 2, a3, 3, a3, 1]`；`[12..16]` 本地时间（`sub_5B8F5E0`，第四字 = 分×60+秒），`[25..29]` UTC（`sub_5B8F560`，第四字为毫秒），时刻来自 `sub_5B8F4F0`；`[30..]` 会话用户（`dword_6453DEC` 字数、`dword_6453D48` 文本）；`[199]=0`；`[503..504]` 引擎标记，从 `byte_6453B8F` 经 `sub_54719F0` 抄 8 字节。

### 页 0 在会话 2 之后变了的字

`[10]` 由 4 变 8（`LSPGNO` 指会话 2 的页）；`[94]` 由 0 变 1（`CLCCNT`，会话 2 为唯一的主元素 WORL 派了一个 claims 操作，与 `src/meta/descriptor.rs` 对 `CLCCNT` 的说明一致）；`[15]` 由 0 变 2；`[93]` 由 0 变 1（`setHeaderInfo(SUBTYP)`）。

`[15]` 在 `sub_5AF7C30` 的读表里没有名字。读法「主 extent 下一个可发的 word1」是推断：两份标本建了 word1 0、1 两个元素后都是 2；`ams8000_0001`、`ams7999_0001`、`ams251423_0001` 为 2，`ams1112_0001` 为 3，元素全在主 extent 的字典库 `ams5100_0001` 为 239。写它的代码点本轮没找到。

### 两份标本对出来的事实

- 标本 1 的 211 个非零字，在标本 2 里除 `SUBTYP`（APS 不是 Marine 项目，为 0）外都非零、位置相同；标本 2 共 210 个非零字。两份标本 33 个字值不同，都落在下表「随…」的几类里；178 个字值相同，其中 23 个是「随…」类恰好相同（同为 2026 年、同为星期五、同一用户与主机、同一组参数）。
- 会话用户与 `CRINFO` 开头的名字是操作系统用户 `dpc`，不是登录 ADMIN 用的 `SYSTEM`。
- 引擎标记是 `2_35_16o`（Administration 1.8 的 `core.dll`）。E3D 3.1 写的是 `2_35_23o`（`src/write/session_page.rs`）。B3 若要与 ADMIN 建的文件逐字相同，要写 `2_35_16o`。
- `RUNUM`（会话 2 的字 505）：标本 1 为 16，标本 2 为 71。会话 1 为 0。它是 ADMIN 会话的写者号，不由建库参数决定。
- CLAIM 树（页 9）只有 WORL 一条，值 `(0, 1)`。第二个值是 1 而不是 2（会话 2 建的）。读侧把它读作「最后改动该元素的会话」，这里与那个读法不合；可能是建元素时库的最新会话号，没有验证。
- WORL 的隐式区是 `UPDT`（`[4, 年, 月, 日×24+时, 分×60+秒]`，与会话 2 的 `DATE` 相同）；MNUM 的隐式区是 `MARK` 的名词模板缺省值 `[4, 116, 6, 4, 4]`，两份标本相同。

### 211 个非零字

分类的意思：常量 = 任何一次 ADMIN 1.8 建 DESI 库都一样；随参数 = 由 `CREATE DB` 的参数决定；随项目 = 由项目决定；随时钟 = 建库时刻；随环境 = 操作系统用户、主机名、系统版本；随运行 = ADMIN 会话的写者号。「依据」一列：码证 = 本轮在 `core.dll` 里看到写这个值的语句；样本证 = 两份标本与读侧解码（`e3d-descriptor extract` / `sessions`）。`CRINFO` 是一个串，用户名或主机名变长，其后各字会整体错位，下表按标本的内容分。

| 页 | 字 | `ams0001_0001` | `aps0101_0001` | 含义 | 来源 | 分类 | 依据 |
|---|---|---|---|---|---|---|---|
| 0 | 1 | `0x00000002` | `0x00000002` | 页 0 noun | `v48[1] = dword_6453B88` | 常量 | 码证 |
| 0 | 2 | `0x00000001` | `0x00000065` | `DBNO` | `v48[2]` = 参数 dbno | 随参数 DBNO | 码证 |
| 0 | 3 | `0x00000001` | `0x00000001` | `EXTID` | `v48[3]` = 文件号 a3（主文件 1） | 常量 | 码证 |
| 0 | 4 | `0x00000001` | `0x00000001` | `ACCMOD` | `v48[4]` = 建库参数 a7；`internalCreateDbFileFromElement` 写会话 2 前改 0、写完改回 1 | 随参数 ACCESS | 码证；其它 ACCESS 未坐实 |
| 0 | 6 | `0xFFFFFFFF` | `0xFFFFFFFF` | `OWNEXT`（-1 = 无） | `v48[6] = -1` | 常量 | 码证 |
| 0 | 8 | `0x000B0692` | `0x000B0692` | `TMPLNO`（`DESI` 的 db1 hash） | `v48[8]` = a6，须在模板表 `dword_6A54198` 里 | 随参数 类型 | 码证；非 DESI 未坐实 |
| 0 | 9 | `0xFFFFFFFF` | `0xFFFFFFFF` | `TMPLVN`（-1） | `v48[9]` = −模板表版本 | 随参数 类型 | 码证；非 DESI 未坐实 |
| 0 | 10 | `0x00000008` | `0x00000008` | `LSPGNO`（最新会话页 8） | `v48[10] = 4`，会话 2 提交改成 8 | 常量 | 码证 |
| 0 | 11 | `0x00000001` | `0x00000001` | ext_no | `v48[11]` = a3 | 常量 | 码证 |
| 0 | 12 | `0x00000002` | `0x00000002` | `NXTBKT`（2） | `v48[12]` = a3 + 1 | 常量 | 码证 |
| 0 | 13 | `0x00000200` | `0x00000200` | `PGSIZE`（512 字） | `v48[13] = g_db_page_words` | 常量 | 码证 |
| 0 | 14 | `0x00002001` | `0x00002065` | primary_extent_ref | `v48[14] = dbno & 0x1FFF \| ((dbno & 0x3E000 \| 1) << 13)` | 随参数 DBNO | 码证 |
| 0 | 15 | `0x00000002` | `0x00000002` | 主 extent 下一个 word1（2） | `v48[15] = 0`，会话 2 建两个元素后为 2 | 常量 | 推断（5 本库对得上，码里没找到写点） |
| 0 | 16 | `0x0000002B` | `0x0000002B` | `CRINFO` 字数（43） | `v48[16]` = `UINFO` 返回的字数，上限 53 | 随环境 | 码证；字数随串长 |
| 0 | 17 | `0x64706320` | `0x64706320` | `CRINFO` 文本：用户名 `dpc` + 空格 | `UINFO` 拼串：`ENUSER`（操作系统用户，不是登录名 SYSTEM） | 随环境 | 码证 |
| 0 | 18 | `0x61742030` | `0x61742032` | `CRINFO` 文本：` at ` + 时 | `UINFO` 拼串：`SYTIME` | 随时钟 | 码证 |
| 0 | 19 | `0x323A3136` | `0x323A3132` | `CRINFO` 文本：时:分 | `UINFO` 拼串：`SYTIME` | 随时钟 | 码证 |
| 0 | 20 | `0x3A333420` | `0x3A353120` | `CRINFO` 文本：分:秒 | `UINFO` 拼串：`SYTIME` | 随时钟 | 码证 |
| 0 | 21 | `0x6F6E2046` | `0x6F6E2046` | `CRINFO` 文本：` on ` + 星期 | `UINFO` 拼串：`SYDATE` | 随时钟 | 码证 |
| 0 | 22 | `0x72692C20` | `0x72692C20` | `CRINFO` 文本：星期 | `UINFO` 拼串：`SYDATE` | 随时钟 | 码证 |
| 0 | 23 | `0x32382041` | `0x34202044` | `CRINFO` 文本：日 + 月 | `UINFO` 拼串：`SYDATE` | 随时钟 | 码证 |
| 0 | 24 | `0x75672032` | `0x65632032` | `CRINFO` 文本：月 + 年 | `UINFO` 拼串：`SYDATE` | 随时钟 | 码证 |
| 0 | 25 | `0x30323620` | `0x30323620` | `CRINFO` 文本：年 | `UINFO` 拼串：`SYDATE` | 随时钟 | 码证 |
| 0 | 26 | `0x7573696E` | `0x7573696E` | `CRINFO` 文本：` using ` | `UINFO` 拼串：字面量 | 常量 | 码证 |
| 0 | 27 | `0x67205749` | `0x67205749` | `CRINFO` 文本：操作系统名 | `UINFO` 拼串：`sub_546EC60` | 常量 | 码证 |
| 0 | 28 | `0x4E444F57` | `0x4E444F57` | `CRINFO` 文本：操作系统名 | `UINFO` 拼串：`sub_546EC60` | 常量 | 码证 |
| 0 | 29 | `0x532D4E54` | `0x532D4E54` | `CRINFO` 文本：操作系统名 | `UINFO` 拼串：`sub_546EC60` | 常量 | 码证 |
| 0 | 30 | `0x20302E30` | `0x20302E30` | `CRINFO` 文本：` ` + 系统版本 `0.0` | `UINFO` 拼串：`SYINFO("VERSION")` | 随环境 | 码证 |
| 0 | 31 | `0x206F6E20` | `0x206F6E20` | `CRINFO` 文本：` on ` | `UINFO` 拼串：字面量 | 常量 | 码证 |
| 0 | 32 | `0x4445534B` | `0x4445534B` | `CRINFO` 文本：主机名 | `UINFO` 拼串：`SYINFO("NODENAME")` | 随环境 | 码证 |
| 0 | 33 | `0x544F502D` | `0x544F502D` | `CRINFO` 文本：主机名 | `UINFO` 拼串：`SYINFO("NODENAME")` | 随环境 | 码证 |
| 0 | 34 | `0x4E474A32` | `0x4E474A32` | `CRINFO` 文本：主机名 | `UINFO` 拼串：`SYINFO("NODENAME")` | 随环境 | 码证 |
| 0 | 35 | `0x55554420` | `0x55554420` | `CRINFO` 文本：主机名 + 空格 | `UINFO` 拼串：`SYINFO("NODENAME")` | 随环境 | 码证 |
| 0 | 36 | `0x77697468` | `0x77697468` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 37 | `0x20415645` | `0x20415645` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 38 | `0x56412041` | `0x56412041` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 39 | `0x646D696E` | `0x646D696E` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 40 | `0x69737472` | `0x69737472` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 41 | `0x6174696F` | `0x6174696F` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 42 | `0x6E204164` | `0x6E204164` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 43 | `0x6D696E20` | `0x6D696E20` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 44 | `0x4D6B312E` | `0x4D6B312E` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 45 | `0x382E302E` | `0x382E302E` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 46 | `0x305B4131` | `0x305B4131` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 47 | `0x3830302D` | `0x3830302D` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 48 | `0x3032305D` | `0x3032305D` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 49 | `0x20202857` | `0x20202857` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 50 | `0x494E444F` | `0x494E444F` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 51 | `0x57532D4E` | `0x57532D4E` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 52 | `0x5420362E` | `0x5420362E` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 53 | `0x33292020` | `0x33292020` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 54 | `0x28323720` | `0x28323720` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 55 | `0x4D617220` | `0x4D617220` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 56 | `0x32303230` | `0x32303230` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 57 | `0x203A2030` | `0x203A2030` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 58 | `0x353A3237` | `0x353A3237` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 59 | `0x29000000` | `0x29000000` | `CRINFO` 文本：` with ` + 程序标识 | `UINFO` 拼串：`GETBAN`（Administration 1.8 的版本串） | 常量 | 码证 |
| 0 | 85 | `0x00000001` | `0x00000001` | `FORMAT`（1 = UTF-8） | `v48[85] = 1`，`createBasic` 再经 `sub_5AAF370` → `sub_5AF9970`（项 `FORMAT`）设成建库参数 | 随参数 FORMAT | 码证；FORMAT 0 未坐实 |
| 0 | 93 | `0x00000001` | `0x00000000` | `SUBTYP`（1 = Marine） | `DB_DB::create` → `setHeaderInfo`（`SUBTYP`）→ `sub_5AAF750` → `sub_5ADDB70` → `sub_5AFAEF0` | 随项目 | 码证 + 样本证（AMS 1，APS 0） |
| 0 | 94 | `0x00000001` | `0x00000001` | `CLCCNT`（1） | `v48[94] = 0`；会话 2 提交时为唯一的主元素 WORL 派一个 claims 操作 | 常量 | 码证（建页）+ 既有取证（提交） |
| 0 | 99 | `0xFFFFFFFF` | `0xFFFFFFFF` | 未命名（-1） | `v48[99] = -1` | 常量 | 码证 |
| 0 | 100 | `0xFFFFFFFF` | `0xFFFFFFFF` | 未命名（-1） | `v48[100] = -1` | 常量 | 码证 |
| 1 | 0 | `0x00000001` | `0x00000001` | 页类型 1（桶表） | `v44[0] = 1` | 常量 | 码证 |
| 1 | 1 | `0xFFFFFFFF` | `0xFFFFFFFF` | 标记 -1 | `v44[1] = -1` | 常量 | 码证 |
| 1 | 2 | `0x00000002` | `0x00000002` | 2 + 3·n，n = 0 | `v44[2] = 2` | 常量 | 码证 |
| 2 | 0 | `0x00000005` | `0x00000005` | 页类型 5 | `sub_5AF46F0` `v49[0] = 5` | 常量 | 码证 |
| 2 | 1 | `0x00CC47DF` | `0x00CC47DF` | 树名 hash `INDEX` | `sub_5AF46F0` `v49[1]` | 常量 | 码证 |
| 2 | 3 | `0x00000002` | `0x00000002` | key 字数 2 | `sub_5AF46F0` `v49[3] = 2` | 常量 | 码证 |
| 2 | 4 | `0x00000002` | `0x00000002` | value 字数 2 | `sub_5AF46F0` `v49[4] = 2` | 常量 | 码证 |
| 2 | 6 | `0x000001F9` | `0x000001F9` | free_dwords 505（空树） | `sub_5AF46F0` `v49[6] = g_db_page_words - 7` | 常量 | 码证 |
| 3 | 0 | `0x00000005` | `0x00000005` | 页类型 5 | `sub_5AF46F0` `v49[0] = 5` | 常量 | 码证 |
| 3 | 1 | `0x00743F49` | `0x00743F49` | 树名 hash `CLAIM` | `sub_5AF46F0` `v49[1]` | 常量 | 码证 |
| 3 | 3 | `0x00000002` | `0x00000002` | key 字数 2 | `sub_5AF46F0` `v49[3] = 2` | 常量 | 码证 |
| 3 | 4 | `0x00000002` | `0x00000002` | value 字数 2 | `sub_5AF46F0` `v49[4] = 2` | 常量 | 码证 |
| 3 | 6 | `0x000001F9` | `0x000001F9` | free_dwords 505（空树） | `sub_5AF46F0` `v49[6] = g_db_page_words - 7` | 常量 | 码证 |
| 4 | 0 | `0x00000003` | `0x00000003` | 页类型 3 | `sub_5AF46F0` `v49[0] = 3` | 常量 | 码证 |
| 4 | 1 | `0xFFFFFFFF` | `0xFFFFFFFF` | `PREVSP` 页（-1 = 链头） | `sub_5AF46F0` `v49[1] = -1` | 常量 | 码证 |
| 4 | 2 | `0xFFFFFFFF` | `0xFFFFFFFF` | `PREVSP` extent | `sub_5AF46F0` `v49[2] = -1` | 常量 | 码证 |
| 4 | 3 | `0x00000001` | `0x00000001` | `SESNO` 1 | `sub_5AF46F0` `v49[3] = 1` | 常量 | 码证 |
| 4 | 4 | `0xFFFFFFFF` | `0xFFFFFFFF` | `OWNSES` -1 | `sub_5AF46F0` `v49[4] = -1` | 常量 | 码证 |
| 4 | 5 | `0x00000004` | `0x00000004` | `LASTSP` 4 | `sub_5AF46F0` `v49[5] = db1_get_last_allocated_pageno()` | 常量 | 码证 |
| 4 | 6 | `0x00000001` | `0x00000001` | `LASTSP` extent | `sub_5AF46F0` `v49[6]` = a3 | 常量 | 码证 |
| 4 | 7 | `0x00000002` | `0x00000002` | `INDEX` 根页 2 | `sub_5AF46F0` `v49[7] = 2` | 常量 | 码证 |
| 4 | 8 | `0x00000001` | `0x00000001` | `INDEX` 根 extent | `sub_5AF46F0` `v49[8]` = a3 | 常量 | 码证 |
| 4 | 9 | `0x00000003` | `0x00000003` | `CLAIM` 根页 3 | `sub_5AF46F0` `v49[9] = 3` | 常量 | 码证 |
| 4 | 10 | `0x00000001` | `0x00000001` | `CLAIM` 根 extent | `sub_5AF46F0` `v49[10]` = a3 | 常量 | 码证 |
| 4 | 11 | `0x00000001` | `0x00000001` | `PRISES` 1 | `sub_5AF46F0` `v49[11] = 1` | 常量 | 码证 |
| 4 | 12 | `0x00000004` | `0x00000004` | `DATE` 字数 4 | `sub_5AF46F0` `v49[12] = 4` | 常量 | 码证 |
| 4 | 13 | `0x000007EA` | `0x000007EA` | `DATE` 年 | `sub_5AF46F0` `sub_5B8F5E0`（本地时间） | 随时钟 | 码证 |
| 4 | 14 | `0x00000008` | `0x0000000C` | `DATE` 月 | `sub_5AF46F0` `sub_5B8F5E0` | 随时钟 | 码证 |
| 4 | 15 | `0x000002A2` | `0x00000076` | `DATE` 日×24+时 | `sub_5AF46F0` `sub_5B8F5E0` | 随时钟 | 码证 |
| 4 | 16 | `0x000003E2` | `0x00000303` | `DATE` 分×60+秒 | `sub_5AF46F0` `sub_5B8F5E0` | 随时钟 | 码证 |
| 4 | 25 | `0x00000004` | `0x00000004` | `UDATE` 字数 4 | `sub_5AF46F0` `v49[25] = 4` | 常量 | 码证 |
| 4 | 26 | `0x000007EA` | `0x000007EA` | `UDATE` 年 | `sub_5AF46F0` `sub_5B8F560`（UTC） | 随时钟 | 码证 |
| 4 | 27 | `0x00000008` | `0x0000000C` | `UDATE` 月 | `sub_5AF46F0` `sub_5B8F560` | 随时钟 | 码证 |
| 4 | 28 | `0x0000029A` | `0x0000006E` | `UDATE` 日×24+时 | `sub_5AF46F0` `sub_5B8F560` | 随时钟 | 码证 |
| 4 | 29 | `0x000F2BB2` | `0x000BC74C` | `UDATE` 毫秒 | `sub_5AF46F0` `sub_5B8F560` | 随时钟 | 码证 |
| 4 | 30 | `0x00000001` | `0x00000001` | `USER` 字数 | `sub_5AF46F0` `v49[30] = dword_6453DEC` | 随环境 | 码证 |
| 4 | 31 | `0x64706300` | `0x64706300` | `USER` 文本 `dpc` | `sub_5AF46F0` `dword_6453D48`（操作系统用户） | 随环境 | 码证 |
| 4 | 503 | `0x325F3335` | `0x325F3335` | `DBVRSN` 引擎标记 `2_35` | `sub_5AF46F0` `sub_54719F0(&byte_6453B8F, 8)` | 常量 | 码证 |
| 4 | 504 | `0x5F31366F` | `0x5F31366F` | `DBVRSN` 引擎标记 `_16o` | `sub_5AF46F0` `sub_54719F0(&byte_6453B8F, 8)` | 常量 | 码证 |
| 5 | 0 | `0x00000007` | `0x00000007` | 页类型 7（数据页） | 会话 2 提交（saveWork）：记录页 | 常量 | 样本证 + 读侧解码 |
| 5 | 1 | `0x00000010` | `0x00000010` | WORL 隐式区长 16 | 会话 2 提交（saveWork）：记录头 word 0 | 常量 | 样本证 + 读侧解码 |
| 5 | 2 | `0x00002001` | `0x00002065` | WORL refno word0 | 会话 2 提交（saveWork）：记录头 | 随参数 DBNO | 样本证 + 读侧解码 |
| 5 | 4 | `0x000BEB83` | `0x000BEB83` | WORL noun hash | 会话 2 提交（saveWork）：记录头 | 常量 | 样本证 + 读侧解码 |
| 5 | 7 | `0x00000005` | `0x00000005` | WORL 显式流页 5 | 会话 2 提交（saveWork）：记录头 word 6 | 常量 | 样本证 + 读侧解码 |
| 5 | 8 | `0x00022001` | `0x00022001` | WORL 显式流 packed（ext 1，字 17） | 会话 2 提交（saveWork）：记录头 word 7 | 常量 | 样本证 + 读侧解码 |
| 5 | 11 | `0x2001C000` | `0x2001C000` | WORL 存储格式字 | 会话 2 提交（saveWork）：记录头 word 10 | 常量 | 样本证 + 读侧解码 |
| 5 | 12 | `0x00000004` | `0x00000004` | WORL `UPDT` 字数 4 | 会话 2 提交（saveWork）：隐式区 word 11 | 常量 | 样本证 + 读侧解码 |
| 5 | 13 | `0x000007EA` | `0x000007EA` | WORL `UPDT` 年 | 会话 2 提交（saveWork）：提交时本地时间 | 随时钟 | 样本证 + 读侧解码 |
| 5 | 14 | `0x00000008` | `0x0000000C` | WORL `UPDT` 月 | 会话 2 提交（saveWork）：提交时本地时间 | 随时钟 | 样本证 + 读侧解码 |
| 5 | 15 | `0x000002A2` | `0x00000076` | WORL `UPDT` 日×24+时 | 会话 2 提交（saveWork）：提交时本地时间 | 随时钟 | 样本证 + 读侧解码 |
| 5 | 16 | `0x000003E2` | `0x00000303` | WORL `UPDT` 分×60+秒 | 会话 2 提交（saveWork）：提交时本地时间 | 随时钟 | 样本证 + 读侧解码 |
| 5 | 17 | `0x0001000C` | `0x0001000C` | WORL 显式块头（kind 1，12 字） | 会话 2 提交（saveWork）：块头 | 常量 | 样本证 + 读侧解码 |
| 5 | 18 | `0x00002001` | `0x00002065` | WORL 块属主 word0 | 会话 2 提交（saveWork）：块头 | 随参数 DBNO | 样本证 + 读侧解码 |
| 5 | 22 | `0x0D4F20A4` | `0x0D4F20A4` | `UPGDNO` hash | 会话 2 提交（saveWork）：`DB_DB::createWorld` `dabPutAtt(ATT_UPGDNO)` | 常量 | 样本证 + 读侧解码 |
| 5 | 23 | `0x0C000001` | `0x0C000001` | `UPGDNO` 项描述字 | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 24 | `0x00B74278` | `0x00B74278` | `UPGDNO` = 12010104 | 会话 2 提交（saveWork）：`DB_DB::createWorld` `DB_UpgradeCtrl::highVersion(1)` | 常量 | 样本证 + 读侧解码 |
| 5 | 25 | `0x0009C18E` | `0x0009C18E` | `NAME` hash | 会话 2 提交（saveWork）：`DB_DB::createWorld` `dabPutAtt(ATT_NAME)` | 常量 | 样本证 + 读侧解码 |
| 5 | 26 | `0x3C000002` | `0x3C000002` | `NAME` 项描述字 | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 27 | `0x00000002` | `0x00000002` | `NAME` 长度 2 | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 28 | `0x2F2A0000` | `0x2F2A0000` | `NAME` 文本 `/*` | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 29 | `0x00000010` | `0x00000010` | MNUM 隐式区长 16 | 会话 2 提交（saveWork）：记录头 word 0 | 常量 | 样本证 + 读侧解码 |
| 5 | 30 | `0x00002001` | `0x00002065` | MNUM refno word0 | 会话 2 提交（saveWork）：记录头 | 随参数 DBNO | 样本证 + 读侧解码 |
| 5 | 31 | `0x00000001` | `0x00000001` | MNUM refno word1 = 1 | 会话 2 提交（saveWork）：记录头 | 常量 | 样本证 + 读侧解码 |
| 5 | 32 | `0x000C40CC` | `0x000C40CC` | MNUM noun hash | 会话 2 提交（saveWork）：记录头 | 常量 | 样本证 + 读侧解码 |
| 5 | 35 | `0x00000005` | `0x00000005` | MNUM 显式流页 5 | 会话 2 提交（saveWork）：记录头 word 6 | 常量 | 样本证 + 读侧解码 |
| 5 | 36 | `0x0005A001` | `0x0005A001` | MNUM 显式流 packed（字 45） | 会话 2 提交（saveWork）：记录头 word 7 | 常量 | 样本证 + 读侧解码 |
| 5 | 39 | `0x20010000` | `0x20010000` | MNUM 存储格式字 | 会话 2 提交（saveWork）：记录头 word 10 | 常量 | 样本证 + 读侧解码 |
| 5 | 40 | `0x00000004` | `0x00000004` | MNUM `MARK` 字数 4 | 会话 2 提交（saveWork）：隐式区 word 11，名词模板缺省值 | 常量 | 样本证 + 读侧解码 |
| 5 | 41 | `0x00000074` | `0x00000074` | MNUM `MARK` 缺省值 | 会话 2 提交（saveWork）：名词模板缺省值 | 常量 | 样本证 + 读侧解码 |
| 5 | 42 | `0x00000006` | `0x00000006` | MNUM `MARK` 缺省值 | 会话 2 提交（saveWork）：名词模板缺省值 | 常量 | 样本证 + 读侧解码 |
| 5 | 43 | `0x00000004` | `0x00000004` | MNUM `MARK` 缺省值 | 会话 2 提交（saveWork）：名词模板缺省值 | 常量 | 样本证 + 读侧解码 |
| 5 | 44 | `0x00000004` | `0x00000004` | MNUM `MARK` 缺省值 | 会话 2 提交（saveWork）：名词模板缺省值 | 常量 | 样本证 + 读侧解码 |
| 5 | 45 | `0x00010009` | `0x00010009` | MNUM 显式块头（kind 1，9 字） | 会话 2 提交（saveWork）：块头 | 常量 | 样本证 + 读侧解码 |
| 5 | 46 | `0x00002001` | `0x00002065` | MNUM 块属主 word0 | 会话 2 提交（saveWork）：块头 | 随参数 DBNO | 样本证 + 读侧解码 |
| 5 | 47 | `0x00000001` | `0x00000001` | MNUM 块属主 word1 | 会话 2 提交（saveWork）：块头 | 常量 | 样本证 + 读侧解码 |
| 5 | 50 | `0x0009C18E` | `0x0009C18E` | `NAME` hash | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 51 | `0x3C000002` | `0x3C000002` | `NAME` 项描述字 | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 52 | `0x00000003` | `0x00000003` | `NAME` 长度 3 | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 5 | 53 | `0x2F2A2A00` | `0x2F2A2A00` | `NAME` 文本 `/**` | 会话 2 提交（saveWork）：`DB_DB::createWorld` | 常量 | 样本证 + 读侧解码 |
| 6 | 0 | `0x00000005` | `0x00000005` | 页类型 5 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 1 | `0x00CC47DF` | `0x00CC47DF` | `INDEX` hash | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 3 | `0x00000002` | `0x00000002` | key 字数 2 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 4 | `0x00000002` | `0x00000002` | value 字数 2 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 6 | `0x000001F1` | `0x000001F1` | free_dwords 497（2 条） | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 7 | `0x00002001` | `0x00002065` | 条目 1 key word0（WORL） | 会话 2 提交：refno 索引叶 | 随参数 DBNO | 样本证 + 读侧解码 |
| 6 | 9 | `0x00000005` | `0x00000005` | 条目 1 页 5 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 10 | `0x00002001` | `0x00002001` | 条目 1 packed（ext 1，字 1） | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 11 | `0x00002001` | `0x00002065` | 条目 2 key word0（MNUM） | 会话 2 提交：refno 索引叶 | 随参数 DBNO | 样本证 + 读侧解码 |
| 6 | 12 | `0x00000001` | `0x00000001` | 条目 2 key word1 = 1 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 13 | `0x00000005` | `0x00000005` | 条目 2 页 5 | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 6 | 14 | `0x0003A001` | `0x0003A001` | 条目 2 packed（ext 1，字 29） | 会话 2 提交：refno 索引叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 0 | `0x00000005` | `0x00000005` | 页类型 5 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 1 | `0x0009C18E` | `0x0009C18E` | `NAME` hash | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 3 | `0xFFFFFFFF` | `0xFFFFFFFF` | key 字数 -1（变长） | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 4 | `0x00000002` | `0x00000002` | value 字数 2 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 6 | `0x000001F1` | `0x000001F1` | free_dwords 497 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 7 | `0x00000001` | `0x00000001` | 条目 1 key 字数 1 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 8 | `0x2F2A0000` | `0x2F2A0000` | 条目 1 key `/*` | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 9 | `0x00002001` | `0x00002065` | 条目 1 refno word0 | 会话 2 提交：`NAME` 表叶 | 随参数 DBNO | 样本证 + 读侧解码 |
| 7 | 11 | `0x00000001` | `0x00000001` | 条目 2 key 字数 1 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 12 | `0x2F2A2A00` | `0x2F2A2A00` | 条目 2 key `/**` | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 7 | 13 | `0x00002001` | `0x00002065` | 条目 2 refno word0 | 会话 2 提交：`NAME` 表叶 | 随参数 DBNO | 样本证 + 读侧解码 |
| 7 | 14 | `0x00000001` | `0x00000001` | 条目 2 refno word1 = 1 | 会话 2 提交：`NAME` 表叶 | 常量 | 样本证 + 读侧解码 |
| 8 | 0 | `0x00000003` | `0x00000003` | 页类型 3 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 1 | `0x00000004` | `0x00000004` | `PREVSP` 页 4 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 2 | `0x00000001` | `0x00000001` | `PREVSP` extent | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 3 | `0x00000002` | `0x00000002` | `SESNO` 2 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 4 | `0xFFFFFFFF` | `0xFFFFFFFF` | `OWNSES` -1 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 5 | `0x00000009` | `0x00000009` | `LASTSP` 9 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 6 | `0x00000001` | `0x00000001` | `LASTSP` extent | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 7 | `0x00000006` | `0x00000006` | `INDEX` 根页 6 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 8 | `0x00000001` | `0x00000001` | `INDEX` 根 extent | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 9 | `0x00000009` | `0x00000009` | `CLAIM` 根页 9 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 10 | `0x00000001` | `0x00000001` | `CLAIM` 根 extent | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 11 | `0x00000001` | `0x00000001` | `PRISES` 1 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 12 | `0x00000004` | `0x00000004` | `DATE` 字数 4 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 13 | `0x000007EA` | `0x000007EA` | `DATE` 年 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 14 | `0x00000008` | `0x0000000C` | `DATE` 月 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 15 | `0x000002A2` | `0x00000076` | `DATE` 日×24+时 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 16 | `0x000003E2` | `0x00000303` | `DATE` 分×60+秒 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 25 | `0x00000004` | `0x00000004` | `UDATE` 字数 4 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 26 | `0x000007EA` | `0x000007EA` | `UDATE` 年 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 27 | `0x00000008` | `0x0000000C` | `UDATE` 月 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 28 | `0x0000029A` | `0x0000006E` | `UDATE` 日×24+时 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 29 | `0x000F2BB5` | `0x000BC74F` | `UDATE` 毫秒 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随时钟 | 样本证 + 读侧解码 |
| 8 | 30 | `0x00000001` | `0x00000001` | `USER` 字数 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随环境 | 样本证 + 读侧解码 |
| 8 | 31 | `0x64706300` | `0x64706300` | `USER` 文本 `dpc` | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随环境 | 样本证 + 读侧解码 |
| 8 | 40 | `0x00000006` | `0x00000006` | `DESC` 字数 6 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 码证 |
| 8 | 41 | `0x43726561` | `0x43726561` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 码证 |
| 8 | 42 | `0x74652049` | `0x74652049` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 43 | `0x6E697469` | `0x6E697469` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 44 | `0x616C2065` | `0x616C2065` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 45 | `0x6C656D65` | `0x6C656D65` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 46 | `0x6E747300` | `0x6E747300` | `DESC` 文本 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 199 | `0x00000001` | `0x00000001` | 表目录条数 1 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 200 | `0x0009C18E` | `0x0009C18E` | `NAME` hash | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 201 | `0x00000007` | `0x00000007` | `NAME` 根页 7 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 202 | `0x00000001` | `0x00000001` | `NAME` 根 extent | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 503 | `0x325F3335` | `0x325F3335` | `DBVRSN` 引擎标记 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 504 | `0x5F31366F` | `0x5F31366F` | `DBVRSN` 引擎标记 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 8 | 505 | `0x00000010` | `0x00000047` | `RUNUM`（ADMIN 会话的写者号） | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 随运行 | 样本证 + 读侧解码 |
| 8 | 508 | `0x00000001` | `0x00000001` | `BASESN` 1 | 会话 2 提交（`DB_DB::saveWork`，备注由 `internalCreateDbFileFromElement` 给） | 常量 | 样本证 + 读侧解码 |
| 9 | 0 | `0x00000005` | `0x00000005` | 页类型 5 | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |
| 9 | 1 | `0x00743F49` | `0x00743F49` | `CLAIM` hash | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |
| 9 | 3 | `0x00000002` | `0x00000002` | key 字数 2 | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |
| 9 | 4 | `0x00000002` | `0x00000002` | value 字数 2 | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |
| 9 | 6 | `0x000001F5` | `0x000001F5` | free_dwords 501（1 条） | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |
| 9 | 7 | `0x00002001` | `0x00002065` | WORL refno word0 | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 随参数 DBNO | 样本证 + 读侧解码 |
| 9 | 10 | `0x00000001` | `0x00000001` | value[1] = 1 | 会话 2 提交：CLAIM 树叶，只有主元素 WORL | 常量 | 样本证 + 读侧解码 |

### 对 B3 的含义

- 能逐字复现的：常量 155 字，随 DBNO、类型、ACCESS、FORMAT、项目的 16 字。
- 由调用方给、写不出同一个值的：随时钟 28 字（`CRINFO` 的时刻、两个会话的 `DATE` 与 `UDATE`、WORL 的 `UPDT`），随环境 11 字（用户、主机、系统版本及其决定的 `CRINFO` 字数），`RUNUM` 1 字。B3 的单元测试可以把这些作为请求参数传入（用户、主机、时钟、写者号），与标本逐字比较，0 处不同。
- 只有标本覆盖的参数：DESI、ACCESS Multiwrite（`ACCMOD` 1）、`FORMAT` 1、页大小 512 字。其它类型的模板号与模板版本、其它 ACCESS、`FORMAT` 0 都未坐实，B3 应拒写。

### 没有证明的事

以下凡依赖 ADMIN 建库的，按用户决定记为永久未坐实。

- 同一组参数建两次，除时钟外是否还有不同的字（计划 §8 的「每库唯一、无法复现的字」）。代码里没看到随机数，`RUNUM` 两份标本不同，但它们不是同参数。
- 非 DESI 类型（CATA 等）页 0 的 `TMPLNO`、`TMPLVN` 与会话 2 的元素。`createWorld` 对所有类型都只建 WORL 与 MNUM，`sub_542AF28` 对类型 1、7 另有初始化，C++ 路径里没看到对应分支，未核对。
- `ACCESS Update` 时 `ACCMOD` 是否为 0。
- 标本是 Administration 1.8 的 `core.dll` 写的，本轮读的是 E3D 3.1 的 `core.dll`；两者的引擎标记不同（`2_35_16o` / `2_35_23o`），逐字的写法相同是推断。
- ADMIN `CREATE DB` 为什么在本机报 `(47,15)`。

## 复现命令

在仓库根执行。第 1、2、9 条只读 IDB；`pseudo.ps1` 依次取上文各例程。

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --timeout-s 300 exec --json -f tools/ida/b1_create_strings.py -c "_result_ = b1_strings(['Create Initial elements'])"
powershell -NoProfile -File tools/ida/ib.ps1 exec --json --sql "SELECT name, printf('0x%X', start_ea) AS ea FROM funcs WHERE name LIKE '%DB_DB@@%' AND (name LIKE '%create%' OR name LIKE '%World%' OR name LIKE '%saveWork%')"
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5A852A0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x542AF28
powershell -NoProfile -File tools/ida/pseudo.ps1 0x58FA860
powershell -NoProfile -File tools/ida/pseudo.ps1 0x58FB8D0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AF46F0
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AF9970
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5AF7C30
powershell -NoProfile -File tools/ida/pseudo.ps1 0x53ABAD8
pwsh -NoProfile -File tools/e3d/create_probe.ps1 -Compare D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001,D:\e3dio-b1\blank-src\PortableBlank\aps000\aps0101_0001 -Scratch D:\e3dio-b1\static
cargo run --bin e3d-descriptor -- sessions --db D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001
cargo run --bin e3d-descriptor -- extract --schema schema/e3d31 --db D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001 --refno 8193/0
cargo run --bin e3d-descriptor -- extract --schema schema/e3d31 --db D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000\ams0001_0001 --refno 8193/1
pwsh -NoProfile -File tools/e3d/create_probe.ps1
powershell -NoProfile -File tools/ida/ib.ps1 env
```

标本 2 的取法：gen-model 仓里 `pwsh -File scripts/e3d/increment_suite/tools/New-PortableBlankProject.ps1 -UnpackTo D:\e3dio-b1\blank-src`，脚本先核对 zip 的 SHA-256。倒数第二条是 ADMIN 探针本身，要先拿真机锁；本轮它报 `(47,15)`，见上文。

## 反例

无。两份标本的 211 个字没有一个与上表的含义或分类矛盾。
