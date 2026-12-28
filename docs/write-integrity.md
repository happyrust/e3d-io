# 写出安全回归与证据核对

[RC3 对拍与独立读回](evidence/2026-12-28-rc3-layout.md)新增 ams-diagnostic/2。采集端仅在独立工程执行固定 SAVEWORK。复核端只从指定原件及差异页重建，重跑读取器，不执行归档命令，也不启动 Design。核对页面、字段与工程状态时分别计分；原始 246 断连不是正例。日志、差异页和数据库路径仅供本机核验，不随二进制包分发。

[RC2 受管九步、故障恢复与原厂核对](evidence/2026-12-28-rc2-managed.md)使用普通 TTY，允许系统自己保留 WER 日志。以下受控条件仅用于正式 G1。

## 原厂采集前先检查启动条件

[本地复验和现场步骤](evidence/2026-12-27-g1-local-recheck.md)说明如何区分原冻结、本地输入和原厂证据。受管原厂启动须在当前进程提供独立审核的 E3DIO_G1_RUNNER_SHA256，并检查真实 WER 归档位置。旧预检回执不补填新字段。

开发基线为 74fd1b4。受管批次入口与专用连接操作分别验收。原始导入不用于绕过业务规则。

## 受管连接：预演、发布与恢复（project/5）

适用于 Windows 上独占的 E3D 3.1 **隔离工程副本**。先备份原工程，不要把安装目录、在线工程或生产库传给这些命令。命令会检查挂载范围、文件身份、待恢复标记和读写保护，不能替代人工确认隔离、授权或原厂 CLAIM。多库不是原子提交。

| 操作文件的 kind | --target | 核对重点 |
| --- | --- | --- |
| `create_branch` | 已有 PIPE | 新 BRAN、成员顺序、两端、对端 CREF |
| `create_pipe` | 已有 ZONE | 新 PIPE 和一条或多条 BRAN，含同次创建的三通 P3 |
| `reconnect_nozzle` | 已有 BRAN | `end`、`expected_old`、`new`，原端、改接端、固定端与管路 |

操作文件沿用 `project-apply` 的单操作写法，目标仅从命令行指定。新建要求两端均为 explicit 或双向 connect_to。示例：[多支管三通](../tools/e3d/pipe_tee.json)。不接受普通批次、单向引用、旧基线、跳过空间检查或绕过字典。旧的 `project-apply`、`project/3`、`project/4` 和设备移动入口不自动升级；旧版读取器不能核验 project/5。

### 操作示例

在已配置非系统盘临时目录的 PowerShell 中执行。假设 D 盘工作目录已存在，输入根仅含目标工程及其引用工程，状态、输出和 schema 与输入相互独立。下例的名称和编号仅对应本次准备的 AMS 工程，不能照搬到其他工程。

```powershell
$root   = 'D:\WriteLab\prepared'
$schema = 'D:\WriteLab\schema\e3d31'
$ops    = 'D:\WriteLab\reconnect.json'
$state  = 'D:\WriteLab\review'
$out    = 'D:\WriteLab\published'  # 必须不存在
# reconnect.json（UTF-8）：
# {"kind":"reconnect_nozzle","end":"tail","expected_old":"24381/57801","new":"24381/57803"}
$raw = & e3d-write project-connection-preview --root $root --schema $schema --project AMS --mdb /ALL --target /IO-EQUIP-065/B1 --ops $ops --state-dir $state
if ($LASTEXITCODE -ne 0) { throw ($raw -join "`n") }
$preview = $raw | ConvertFrom-Json
$preview | ConvertTo-Json -Depth 50
```

人工核对 `target`、`action`、`impact`、`databases`、`readback` 和所需空间。`backup_bytes` 是所有参与库的原像总大小，`copy_bytes` 是完整输入文件总大小，另预留追加页、临时预演和日志空间。使用 `plan` 返回的原始文件路径，不能把标准输出另存成计划。**二选一**：

```powershell
# 推荐：发布新副本。核验的是 $out，不是 $root。
$raw = & e3d-write project-connection-copy --root $root --plan $preview.plan --output $out
# 或者，确认 $root 本身就是可弃用的隔离副本后，改用下行；此时核验根也改成 $root。
# $raw = & e3d-write project-connection-commit --root $root --plan $preview.plan --in-place
$code = $LASTEXITCODE
$receipt = $raw | ConvertFrom-Json
if ($code -ne 0) { throw ($raw -join "`n") }
& e3d-descriptor verify-recovery --root $out --schema $schema --journal $receipt.journal
```

预演只在状态目录内的参与库临时副本暂存、发布并读回。正式操作按 DBNO 升序持锁，对照全部文件、schema、各设计库身份与有序目录输入，再在临时副本重算预演。在所有参与库完成备份、标记和暂存后，先发主库，再发按 DBNO 升序排列的外部库；同库改接只推进一个会话。单库遵守 [ADR-0003](adr/0003-page-1-in-place-bucket-write.md)，先同步页 1、后发布页 0。读回确认后才清理本次拥有的标记。新副本先在目标同级的私有目录准备，改名后再核对完整文件集与已发布参与库，禁止覆盖已有输出。

### 失败处理

- 发布命令退出 0 才能按回执继续。退出 1 表示拒绝，检查原因后再预演；退出 2、断电、进程中断、回执缺失或写入失败时，先停止编辑，保留原始输出、stderr、操作目录、备份、现场文件和所有标记。查找计划同目录的 `journal.jsonl`。副本改名前用实际中间目录作核验根，改名后用最终目录。不要根据日志中未经核实的路径自动开库。
- `verify-recovery` 在 `verified` 时返回 0；`partial`（部分发布）、`not_committed`（未见新会话）或 `indeterminate`（证据不足）返回 2。核对每库的 `state`、`old_head_visible`、`page1_changed`、`append_verified`、`publication_attempted`、`publication_confirmed`、`pending_marker`。看到旧会话不等于文件未变。缺少最后一次确认，不能仅凭新会话可读判成功。
- 恢复必须有完整、已确认且逐库匹配的备份，且核验为 verified、partial 或 not_committed。**状态不明仅诊断**。恢复只输出新目录，不回写现场、不清标记、不重放。下例按需单独运行。完整工程还要求其余文件和目录与原清单一致。

```powershell
& e3d-write project-restore-copy --root $out --schema $schema --journal $receipt.journal --output D:\WriteLab\original-dbs
& e3d-write project-restore-copy --root $out --schema $schema --journal $receipt.journal --output D:\WriteLab\original-project --full-project
```

Rust 从 `e3d_io::write` 引入 `ProjectConnection`、`ProjectContext`。依次调用 `preview_project_connection` 和 `export_project_connection_copy` 或 `commit_project_connection`。只读核验与恢复函数在 `e3d_io::write::project`：`verify_project_connection`、`restore_project_backups`、`restore_project_copy`。计划校验和用于发现改动，不是防伪签名；状态目录必须由调用方保护。没有为旧语言绑定增加新入口。

## 首次保存与逐会话证据

按[双库首存及 X5 复验说明](evidence/2026-12-22-write-first-save-x5.md)在首次导出前固定两库原像，独立保留清单摘要。采集结束后可用 `--archive` 指定独立存放的双库目录，并提供 `--first-save-sha256`。首次导出前核对工作库，续写后只核对保存的原件。按会话定位目标 BRAN 的显式 CACHID，再检查连接和 SPAMAP。历史报告、模拟日志、本地回读和双环境原厂运行分别记账。

## 复验顺序

在非 C 盘独立工作树设置本次专用的 TEMP、TMP、TMPDIR、Cargo 构建目录和冻结样本环境变量，核对有效临时目录、目录联接和空间。先运行 tools/mission/check-samples.ps1 核对原始样本，必要时使用 RootMap 指定冻结副本。使用 cargo test --locked --offline --test write_integrity，并再跑工程、设备、锁、恢复、重编号及合并专项。拒写时对比 7997、7999、8000 的完整摘要。成功时重新打开库检查实际连接和业务会话。

- 已建立连接时，BRAN 的 HREF、TREF 及 NOZZ、TEE 的 CREF 不得由普通批次隐式断开。已连接子树的删除或改挂应拒绝。保留描述编辑。普通工程批次只路由到一个设计库。
- MDSYSF 首个已确认的合法目标为 SYSGRP。以名称或数字方式指向 ZONE、未绑定的设计库、不存在的对象或同批删除的目标均应拒绝。其他类型 17 属性按各自证据处理。
- 工程批次在受影响的连接对象上检查本库和已绑定的其他 DESI 库。即使 NOZZ 的 CREF 为空，仍指向它的 HREF 或 TREF 也会阻止破坏性修改。删除 SYSGRP 时也检查对端 MDSYSF。外库读锁保留到提交或回滚。单文件入口无法发现未挂载库里的入向引用。处理跨库关系时使用完整 MDB。
- 低层 Transaction 的直接记录操作留给受控导入和隔离的故障测试。业务调用使用受检批次或专用工程变更。普通命令不会自动替用户处理对端。
- 数据库旁存在待恢复标记时先停止写入，保存原像、日志和备份，执行只读核验。写入器不主动清除其他操作的标记。

## 操作失败后如何继续

### 普通批次与工作会话

`apply_batch_into` 对每条指令建立内存保存点。发生错误时，已成功的前缀保留在事务和返回清单中，失败指令的草稿、名称、成员、发号、空间数据和引用检查状态一并撤回。调用方可以修正指令后继续，也可以丢弃整个事务。普通 CLI 仍按一次命令的成功与否决定是否提交。低层直接记录回调面向受控导入，调用方应自行处理错误。

工作会话将已保存的引用按 RefNo 识别，将临时引用按当前会话中的批次和新建操作序号识别。目标、属主、成员、排序锚点与引用属性都参与重放检查。假设先创建 A 和 B，再按数字编号给 A 写描述。丢弃 A 后如果 B 会取得 A 的原编号，整次丢弃失败，原来的批次、游标和书签仍然有效。先移除依赖 A 的修改，再处理 A。选择性保存仍允许同一对象上互不依赖的标量字段分开提交。

删除已保存的 SYSGRP、BRAN、TEE、NOZZ 或含有这些节点的父级，及改变连接对象属主时，需要能够检查完整的 MDB 设计库集合。单文件入口或手工列出的几个外库不能证明不存在其他入边。独立描述编辑不要求补齐无关库。对外部 MDSYSF 目标单独检查数据库类型、分卷、文件身份、待恢复标记和目标类型。锁内以合并和重发号后的实际记录为准。完整工程先解除引用，再删除目标。不得通过关闭字典检查或空间计算绕过连接检查。

## 连接写入的并发边界

新建支管、整管和改接会在打开工程时记录已绑定设计库的文件身份。需要检查接口占用时，先按 DBNO 升序取得写入哨兵锁，再逐库读取 BRAN 的 HREF、TREF 和相关对端，检查其他支管是否占用同一接口。其余已绑定设计库的读保护一直保持到本次发布或回滚结束。替换成相同字节和会话号的文件也会导致拒绝。

新建时，取锁后重新计算父级坐标系和现有接口的方向、位置、口径和连接类型。只推进了无关会话时，仍可按已有规则合并和重编号。改接要核对固定端，任一端变化均需重新打开项目。使用完整工程的设备移动和删除还要求所有声明的设计库都已挂载。独立新建与改接的并发检查仅覆盖已绑定的设计库。未挂载库里的引用不在此保证内。

独立 create_branch 显式指定 write_peer_cref=false 时仍允许单向引用。AllowOneWay 在未取得对端写锁时只保证最后一次可读快照，调用方须检查 one_way_notices。普通写入一旦发现待恢复标记即拒绝。设备移动发布后的内部复验仅接受本次创建的原标记、对应数据库的写入句柄和同一文件身份。标记内容、路径或身份变化都会阻止确认。

Windows 本地并发回归在完成非系统盘隔离、设置 E3DIO_EQUIPMENT_MOVE_ROOT 并准备含 /IO-EQUIP-065/B1 的 AMS 工程后运行。专项入口会对测试所需的文件另建副本，缺少环境或零用例都返回失败。托管 CI 另跑无工程样本的锁释放和标记归属测试。

    python.exe -I -B tools/ci/write_tests.py connections

受保护的写入仍按主库优先逐库发布。断电或 I/O 错误可能造成部分提交，须保留证据并用 verify-recovery 核对，禁止自动重放。

## 改接和发布状态

改接时从已绑定的设计库逐项核对现有支管的反向连接。只允许原管嘴和已确认的固定端指回这条支管。多出的管嘴或三通反向引用、未能核实的固定端和其他支管占用都会拒绝写入。

旧入口在数据库已提交而日志同步失败时，返回 PublicationJournal。请保存 operation_id、journal、journal_phase 和 journal_dbno。未尝试的对端仍列为 unattempted_peers，不假设该库发生了写入错误。最后一个库已经返回成功、末条日志未确认时，回执为 journal_confirmation_uncertain。报告写入失败时，从 stderr 的 e3d-write result JSON 行保留完整证据，不要再次执行操作。

project/3 日志核验在各库行中区分 publication_attempted 和 publication_confirmed。前者表示已记录发布尝试，后者表示对应确认已持久化且与读盘结果一致。只读核验会区分未发布、部分提交、状态不明和已确认。各库新会话都能打开，但最后一条确认缺失时，仍须保留现场并停止重放。原子性、页 1 同步先于页 0 发布的顺序和显式单向兼容规则未变。

Windows 的 connections 专项使用 CARGO_TARGET_DIR 下本次构建的恢复读取器。在准备工程外设置可写的非系统盘路径。测试只写临时工程，覆盖真实子进程中断、日志断尾、追加失败、页 0 短写和同步错误。所有故障注入点只在测试构建中可用。

## 提交前检查

旧事务合并时，在写锁内核对文件身份和原会话在最新会话链中的内容。数据库路径被替换、原会话已移除或同号会话被改写时，应重新打开数据库并复查编辑意图。Windows 写入前按实际增长量检查可用空间，后续 I/O 仍可能失败。当前仅支持单物理分卷。按编号命名的数据库即使只有第一卷和第三卷也会拒写。

未完成的跨库操作可能留有暂存页。核验器检查追加区摘要、会话前驱、备份、未改写区和参与库的标记。若主库已经发布而对端只有可核验的暂存页，整体状态为 partial。即使所有库均可读，缺少最终确认也不能作为成功证据。原始文件、标记、日志和备份应一并保留。

普通事务在写锁内和发布前核对待恢复标记。若页 1 已更新，完成同步后再次核对，发现其他操作的标记时不发布页 0。此时保留原有标记和现场，页 1 可能已经升号，文件尾部也可能有尚未发布的暂存页。

设备编辑、专用断连与跨库移动在 Windows 上通过创建时的句柄保护标记。操作失败或进程中断后保留标记。单库 verify-recovery 核实标记中的操作号及日志路径。即使日志对应的写入已核实，报告中 pending 为 true 也表示该库仍有标记，后续写入继续受阻。核验不会删除标记。

## 证据汇总

python -B tools/e3d/write_evidence.py --historical docs/evidence/2026-12-07-stage-ab-integration 只重算已有 93 个场景，输出 origin 为 historical，不把历史结果认作新一轮原厂验收。python -B tools/e3d/test_write_evidence.py 运行汇总工具负例。两者不启动原厂程序。

按本次验收范围准备 e3d-write-evidence/1 清单，提供 commit、expected 场景名列表、pins 和 results。pins 以 writer、reader、schema、inputs、core、core3d、exemptions 为键，值及每个 results 元素均含 file 相对路径和 sha256。schema 与 inputs 可引用本次冻结清单文件。每项场景记录包含 case、commit、同名 pins 摘要、origin、status。声明 PASS 时还须给出 session、comparison 文件及其摘要，并由各专项核验后提供 rust、native_read、native_resume、engineering 四项布尔值。NOT_APPLICABLE 必须提供 basis。参见测试中的样例结构。

运行 python -B tools/e3d/write_evidence.py --manifest <清单> --output <新目录>。结果分为 0 通过、1 严格失败、2 证据不足或矛盾。汇总器核验输入一致性和比较结论，不能独立证明上游的原厂身份或替代专项复算。现有豁免表保持不变。只有各项独立验收都通过，才能把里程碑标为完成。

## 显式工程变更与跨库发布

仅适用于本地 E3D 3.1、单物理分卷、完整的独立工程目录。工程写入需要最新会话、字典、双向连接和完整空间核验。传入一个只包含所需项目的独立根，schema 和持久状态目录位于根之外。先对副本操作。

| --action | --target | 额外参数 |
|---|---|---|
| disconnect_branch_end | BRAN 名称或 RefNo | --end head 或 tail，--expected-old 指定对端 RefNo |
| delete_branch | BRAN 名称或 RefNo | 无 |
| delete_pipe | PIPE 名称或 RefNo | 无 |

~~~powershell
$plan = & $writer project-change-preview --root $root --project AMS --mdb /ALL --target /IO-EQUIP-065/B1 --action disconnect_branch_end --end head --expected-old 24381/57710 --schema $schema --state-dir $state | ConvertFrom-Json
if ($LASTEXITCODE -or $plan.status -ne 'previewed') { throw '预演拒绝' }
$plan.impact
$plan.databases
# 复核预演后，只选一个目标发布。此处选择新副本。
$result = & $writer project-change-copy --root $root --plan $plan.plan --output $newRoot | ConvertFrom-Json
if ($LASTEXITCODE -or $result.status -ne 'verified') { throw '停止写入，保留证据并核对日志' }
& $reader verify-recovery --root $newRoot --schema $schema --journal $result.journal
~~~

原地发布入口为 project-change-commit --root <工程根> --plan <计划文件>。使用新计划，每个计划只允许尝试发布一次。写锁按 DBNO 升序取得，备份完整核验后暂存所有参与库。主库先发布，随后按 DBNO 升序发布对端。逐库提交可能部分成功，出现错误时禁止自动重放。

核验器从显式指定的工程根和 schema 核对 project/4 日志、计划、备份、参与库身份、追加页和业务关系。核验 verified 退出 0。not_committed、partial、indeterminate 均退出 2。不要删除待恢复标记或依据退出码盲目重试。原地写入尚未完成真实原厂对拍和故障演练，不用于生产工程。设备移动继续使用独立的 move-equipment/1 计划。project-move-commit 保留单库限制，project-move-copy 用于独立副本。跨库原地的显式入口为 project-move-commit-multi，日志须包含 cross_database_in_place 标志。仅限隔离测试环境验收。

汇总时请使用配套的原始 parity_exempt.tsv。工具将其 SHA-256 与冻结版本核对，拒绝临时放宽豁免。对比文件必须声明两侧不同的 input_a 和 input_b。文件改名、JSON 重新排版或调换两侧路径不能让同一会话对计作两个场景。只规范化报告内的路径文本，不按这些路径打开文件。原厂身份、实际采集轮次和原件摘要仍需由专项工具核验。

## 首次保存归档

使用 tools/e3d/recheck_equipment_move.py 对比归档前，先验证独立原厂采集记录。采集模式将归档两库的最新会话号、前驱页、会话页、末页、用户和注释与原厂首存事件逐一对照，并核对工程文件清单。计划和依赖也要与采集时相符。缺失或不匹配返回 2，不能用先前写入器导出的库代替原厂样本。该离线操作不会启动 E3D。

## 例程索引

使用 python -B tools/e3d/core_write_inventory.py <core.dll> 只读核对已固定版本的 70 对派发名称，输出关联代码和测试。映射仅供审查，不能把相关测试视为原厂验收通过。DLL 摘要不匹配时拒绝沿用旧偏移。

## 单库工作历史

Rust 的 WorkingSession 基于一个本地 DESI 库和配套 schema 打开工作集。append 追加一组批次指令，每批拥有独立的 @id 范围。跨批可用名称或数字 RefNo，引用新建对象时校验其创建来源。mark、restore、undo、redo 和 discard 只变更内存状态。撤销后添加批次使已放弃分支的标记失效。

preview 通过相同的 Transaction 暂存并恢复文件，save 只发布当前保留的前缀并清除工作集。失败后先读回，禁止自动重放。该入口保留普通单库事务的语义，尚不提供受管工程变更的持久备份、在线 CLAIM、任意元素选择性保存或与原厂工作栈等价的保证。

## compact 布局和显式字段

仅限受控 3.1 单分卷验证。单库 apply --widen-compact 或 Rust Transaction::with_compact_widening 显式选择首次修改时按匹配的物理描述符展宽。默认设备编辑及工程批次的 compact 限制保留。展宽保留未修改对象和原会话。已验证的路径拒绝过期会话上的混合布局合并。

运行 cargo run --release --locked --offline --example align_compact_census -- <冻结的 TES000 目录> --check-widen 可只读重算每个 compact 对象。检查隐式属性的值和状态、显式字段顺序、字段头及载荷、成员和属主。只有显式区的 ATTRRL、VVALUE、LOOP 允许无隐式默认区，条件是所有物理描述符都在显式区且记录头长度一致。未知布局、重叠槽位和无法解释的非零隐式字拒绝转换。

## 独立工作集

按批次 ID 调用 save_batches、save_all_but 或 discard_batches。按数字 RefNo 选择相互独立的 DESC、PURP、FUNC、NUMB、BUIL、本库 MDSYSF、组引用、成员重排或 BOX、CYLI 局部尺寸及姿态编辑。同一对象的不同描述属性可以单独保存。涉及新建、删除、改名或改属主的操作保留整批保存。整批保存继续走普通事务检查。编辑工作集绑定原文件身份、基线会话页和 schema 摘要，拒绝替换后的文件或版本漂移。

单库命令行启用展宽时要求 E3D 3.1 schema 包、字典和必需的空间检查。默认应用保留拒绝保护。完整原厂对拍之前，仅对已隔离的副本启用。

## 工作会话和语言绑定

`e3d-write work --db <独立库副本> --schema <schema/e3d31>` 从标准输入逐行读取 JSON。每行只能给一个命令，返回一行带有 `line`、`dbno`、`base`、`pending` 和 `result` 的 JSON。遇到错误停止处理，关闭时丢弃尚未保存的批次。每次成功的保存独立生效。若后续行失败，之前的保存仍然有效。输出中断时先重新读库，不得重放整个输入。

以下示例适用于含有 WORL 的独立空白 DESI 测试库。默认仅预演。需要实际提交时，在启动参数中增加 `--allow-save`，确认预演结果后另发一行 `{"save":true}`。

```jsonl
{"status":true}
{"mark":"start"}
{"ops":[{"op":"insert","owner":"/*","noun":"SITE","name":"/SDK-SITE"}]}
{"find":"/SDK-SITE"}
{"undo":true}
{"redo":true}
{"preview":true}
```

- `{"latest":true}` 查询同一文件的最新会话，不推进当前基线。`find` 解析包含未保存编辑的名称。预演会短暂暂存数据并回滚，要求独立可写副本。
- `{"restore":"start"}` 恢复本会话的有效标记。`{"discard":true}` 放弃全部编辑。`{"discard":[2]}` 放弃活动批次 2。放弃、发布或切换历史分支后，已失效的标记不能再次使用。
- `{"save":[1,3]}` 仅保存给定批次，`{"save_all_but":[2]}` 保留批次 2。使用回执中的活动 ID。选择为空、重复、失效、涉及同一属性或共享不可拆分的依赖时拒绝。成功后以新会话为基线保留其余批次。
- 默认拒绝属性冲突。仅显式指定 `--writer-wins` 时允许整批属性冲突采用写方值。部分保存仍要求基线未被推进。连接检查、文件身份和待恢复标记始终有效。
- `--widen-compact` 在首次修改时展宽受支持的紧凑记录。SDK 通过 `enable_compact_widening` 在追加首批编辑前启用。暂不允许过期基线展宽合并。

| 入口 | 打开工作集 | 释放方式 |
|---|---|---|
| Rust 核心 | `WorkingSession::open` | 离开作用域 |
| Rust SDK | `Workspace::begin_work` 或 `WorkingSession::open` | 离开作用域 |
| C ABI v2 | `e3d_workspace_begin_work` 或 `e3d_work_open` | `e3d_work_free`，回执字符串使用 `e3d_string_free` |
| C# | `Workspace.BeginWork` 或 `WorkingSession.Open` | `using` 或 `Dispose` |
| Python | `Workspace.begin_work` 或 `WorkingSession(db, schema)` | `with` 或 `close()` |

查询未保存的名称时，Rust SDK 和 Python 使用 `find_by_name`，C# 使用 `FindByName`，C ABI 使用 `e3d_work_find_by_name`。未找到时分别返回 `None`、`null` 或 `found=false`。C 调用必须提供引用号和命中标志两个输出指针。并发保存可能重新分配未提交对象的引用号，保存后应再次按名称查询。

工作集有活动批次时，可以执行 `{"preview_name":"/SDK-SITE"}`。Rust 和 Python 使用 `preview_name`，C# 使用 `PreviewName`，C ABI v2 使用 `e3d_work_preview_name`，字符串由 `e3d_string_free` 释放。Rust 核心返回 `WorkNamePreview`，其他调用层返回同构 JSON。此操作与普通预演一样需要可写的隔离副本，临时暂存后回滚。

| 字段 | 含义 |
|---|---|
| base | 工作集的原始会话中的引用号 |
| working | 应用所有活动批次后的临时引用号 |
| latest | 预演取得写锁时最新已提交会话中的引用号 |
| new | 读自合并后暂存名称表的预计引用号 |
| reminted | 预演期间整批的旧号和新号对 |

未命中返回 null。三项会话号分别见 `base_session`、`latest_session`、`new_session`。预演不会保证后续保存时其他进程没有继续写入。实际保存后按名称重新查询对象，并复核提交回执。若并发写者改变了基线，部分保存仍拒绝执行。工作会话的按批保存和排除式保存均返回会话冲突，C ABI 错误码为 21。调用者可检查当前批次与已提交会话，再决定如何处理未保存编辑。

### 按引用号预演属性与成员

在可写的隔离副本中打开 `e3d-write work`，每行发送一条 JSON 命令。下例使用冻结的 AMS 8000，结束输入后放弃编辑。

```json
{"ops":[{"op":"set","refno":"24384/24776","attrs":{"DESC":"preview only"}}]}
{"preview_element":"24384/24776"}
```

核心接口 `WorkingSession::preview_element` 返回 `WorkElementPreview`。Rust SDK 和 Python 调用 `preview_element(refno, user, comment)`，C# 调用 `PreviewElement`。C ABI v2 新增 `e3d_work_preview_element`，调用方通过 `e3d_string_free` 释放返回的 JSON。须更新对应 DLL 和语言包。

`base`、`working`、`latest` 以请求中的本库数字引用号查询，`new` 在写锁内读取预计发布的索引，并跟随本地新建对象的重发号结果。两个写入者可能使用同一个临时号，此时 `latest` 中的对象可能属于另一个写入者。对比 `reminted` 及各视图的 `refno` 后再解释差异。未命中或删除返回 null，成员为空返回空数组。

每个对象均返回属主、有序成员、名词及按描述符顺序排列的属性。属性带有存储类型、解码状态和类型化值，显式未设置与无解码值分别保留。工作区附带的有序项目字典用于四次解码，独立路径入口只使用 schema。Rust 核心可以通过 `preview_element_with_uda` 指定同一份只读项目字典。查询不扩大写入资格。

空工作集、非法或外库引用、身份冲突和无法解码的记录会返回错误。读出暂存数据后先回滚再返回，回滚失败时工作集进入未确认状态。禁用自动重放，先核对数据库。

工作区入口执行只读检查，与普通事务共用同库互斥登记。快照过期时先刷新。按路径打开独立工作集不继承任何已有工作区的权限和其他库绑定。跨库编辑使用完整工程。工作集句柄仅由一个调用者独占操作。

### 项目属性和建库

使用有序字典快照将 `:属性名` 传给 SDK 的类型化 `Transaction.set`。C 接口通过 `e3d_workspace_open_with_dictionaries` 挂载字典，C# 使用 `WorkspaceOptions.UdaDictionaries`，Python 使用 `Workspace.open(..., uda_dictionaries=[...])`。在 Rust 核心可用 `Transaction::set_dictionary_uda`。按声明顺序解析适用名词、当前键与旧键。首次赋值也检查目标键，若另一条已挂载的定义用同一键读取当前值或旧值，写入会被拒绝。清除时移除存储值，读回字典默认值。当前覆盖内联 TEXT、REAL、INT 和 LOG。伪属性、歧义键、类型不符和需要外部存储的字段拒绝写入。字典快照由调用方选择，正式使用前仍须验证项目授权和原厂赋值行为。

`Workspace::create_database` 创建独立 DESI 文件，目标必须不存在。只支持已验证的 512 字页面、格式 1、Multiwrite。建库后会话为 2。通过 `Workspace::load_stream` 一次导入或在事务里调用 `load_stream` 后显式提交。解析或应用失败时放弃该事务。此入口不修改 ADMIN 或 MDB 注册信息。

### 本地设备平移回归

历史同库测试保留起始会话 523 的约束。使用其他已核实的隔离工程时，传入 `--multi-from-frozen` 和 `--local-baseline`。本地清单 `e3d-local-move/1` 的 `initial_session` 是正整数，`prepared` 和 `raw` 分别记录已建管工程与原始 AMS 目录相对路径到 SHA-256 的映射。运行前独立固定清单，保留实际读取到的会话与清单摘要。原厂验收不接受本地回归代替。详见[本地复算步骤](evidence/2026-12-22-write-rerun.md#复算)。

### 参与库与完整工程恢复

在 Windows 本地独立工程上运行 `e3d-descriptor verify-recovery --root <工程根> --journal <journal.jsonl> --schema <schema/e3d31>`。检查每个参与库的会话、发布尝试及确认、追加区、标记和摘要。仅对已核实的 `project/4`、`move-equipment/1` 日志运行下列命令。

```powershell
e3d-write project-restore-copy --root $copy --journal $journal --schema $schema --output $newDirectory
```

输出必须为工程、schema 和证据目录之外的全新目录，父目录须已存在。默认导出参与库，核对 `restore.json` 与 `db-<DBNO>.db` 的原像摘要及旧会话。Rust 入口为 `restore_project_backups`。

要恢复预演时的整个工程目录，使用 `--full-project`。对应的 Rust 入口为 `restore_project_copy`。两种方式都要求日志已确认备份阶段，且状态为 `not_committed`、`partial` 或 `verified`。

```powershell
e3d-write project-restore-copy --full-project --root $copy --journal $journal --schema $schema --output $newDirectory
```

完整工程模式从已核实备份读取参与库，按预演清单逐项检查其余目录、文件长度、摘要和 schema。只排除本次操作已验证的待恢复标记，不修改现场。缺文件、额外文件、未知标记、重定向路径、硬链接、备份损坏或输出重叠均拒绝。先在同卷独立目录恢复，按原项目和 MDB 重新打开核验，再以不覆盖方式发布并复核。成功回执 `restored_project` 从标准输出返回，工程内不增加回执文件。请将回执保存在工程外。

日志、预演文件和恢复报告中，同一 JSON 对象的字段名必须唯一。写盘失败时可见会话可能已经变化。先检查两库，保留待恢复标记和原像，禁止根据错误码直接重放。参阅[写盘故障验证](evidence/2026-12-22-write-io-failures.md)。

完整模式逐项比对创建时记录的相对路径及文件身份，参与库导出也检查回执文件的身份。两种模式在发布前拒绝均返回 1。已发布但复核无法确认时均返回 2 和 `indeterminate`。详见[发布异常复验](evidence/2026-12-22-write-acceptance.md)。保留现场及输出，禁止自动回放、覆盖或清理标记。即使返回 0，也应先复核旧会话和连接，再在隔离环境进行原厂重开验收。

| 逐库状态 | 可核实的事实 |
|---|---|
| `original`、`not_published` | 文件仍与原像一致，两种旧日志保留各自的状态名称 |
| `staged` | 旧会话仍为当前会话，追加区、前驱和标记已经核对 |
| `bucket_synced` | 已进入该库的发布阶段，页 1 匹配日志预测值，页 0 和旧会话未改变。保留跳号 |
| `published` | 实际内容、前驱、会话和发布预测一致，整体仍需检查其他库和终态 |
| `indeterminate` | 无法确认，例如追加后尚无完整暂存记录。保留现场 |

逐库查看 `old_head_visible`、`page1_changed`、`append_verified`、`pending_marker`、`publication_attempted`、`publication_confirmed`。整体 `partial` 表示只有一部分参与库已发布。即使全部库已发布，只要缺少最终确认或仍有待恢复标记，整体也保持 `indeterminate`。日志尾部损坏或标记归属不符时核验失败，CLI 返回 2。任何状态都不允许自动重放。恢复工具只在备份齐全且状态可核验时导出到新目录，原库、日志和标记保持不变。

### 候选版本复算

在私有非系统盘目录中使用 `tools/e3d/write_candidate.py freeze`，传入 `--repo`、`--writer`、`--reader`、`--schema`、`--inputs`、`--core`、`--core3d`、`--cases`、`--bundle`。模式和输入参数使用文件摘要清单。冻结目录含程序和原厂组件，禁止作为公共分发包。场景清单可预先声明 `required_tables` 和 `not_applicable`。不得按结果补豁免。

用 `record --bundle <目录> --result <单项记录>` 逐项登记。通过项须自带候选标识、提交、各文件摘要、实际加载模块摘要、业务会话、原厂重开及续写、工程核验和七域比较记录。用 `verify --bundle <目录> --output <新目录>` 复算。退出码 0 表示通过，1 表示已确认差异，2 表示阻断。缺轮不补算，旧对照不计作本次采集。

`write_candidate.py freeze` 接受场景列表，或带 `expected`、`required_tables`、`not_applicable` 的对象。每项必测表必须有扫描明细。设备平移必须包含 CLAIM 和 SPAMAP。比较器核对双侧条目数、只在一侧的记录、值变化数量和表级汇总。缺输入用 BLOCKED 或 NOT_RUN。NOT_APPLICABLE 的依据须在冻结时登记，并和当前记录完全一致。

`write_candidate.py verify` 和 `write_evidence.py --manifest` 共用候选身份校验。候选记录声称 PASS 时还要提供候选、提交、全部输入和构建摘要以及实际加载的 core、core3d 摘要。磁盘上的程序哈希只能固定预期版本。原厂进程实际加载证据由专项核验。历史报告和未固定候选的兼容清单不能替代本次 G1。

## 管嘴改接的空间记录复核

完整改接回执执行 `verify-recovery --root $copy --report $report --schema $schema` 时，工具分别读取支管和成员在前后会话中的 SPAMAP。它按对象、增删方向、四字键与七字值核对 `branch_entries` 和 `spatial.elements`。两份明细同时改错也无法通过。键 0 可以表示本体，键 1 可以表示管段。

`reconnect_checks.spatial` 为 `matched` 时，`primary.spatial_changes` 表示从该支管及成员实际读回的增删条数。缺失或矛盾的完整回执返回 `indeterminate`，退出码为 2。部分提交回执没有完整空间变更明细，仍标记为 `not_recorded`。工程日志的证据范围见下文。任何结果都不授权自动重放。该检查不证明目录库文件内容或原厂几何验收已经通过。

## 改接日志与平移预演

新版 project/3 的 project_prepared 声明 reconnect_evidence 为 reconnect/2。project_staged 的 reconnect 保存变更、历史支管和有序成员属性、空间表增删及 ports。完整改接报告中相应字段为 reconnect_evidence 和 reconnect_ports。端口数据使用 reconnect-ports/1。日志坐标采用可往返的十进制字符串。

在明确提供的工程副本下运行 verify-recovery。恢复工具根据工程与 MDB 标识重开本地目录和设计库，核对端口编号、世界坐标、方向、口径和连接码，以及目录顺序、会话和摘要。第三库固定端必须有只读身份及内容证据。遇到缺失、关联错误或证据与实际工程不一致时保留原件，禁止重放。

reconnect_checks 分别报告 publication、history、references、geometry、spatial、catalogue、port_geometry 和 fixed_end。issues 记录故障，spatial_changes 为实际增删数。旧 reconnect/1 仍能复核原有历史和空间明细，缺少独立端口证据时相关项为 not_recorded。显式自由端的固定 P 点为 not_applicable。旧记录的 verified 不能证明新版增加的核验项目。

设备移动必须使用与当前目录一致的预演。恢复到全新目录，保留原日志、备份和现场。禁止覆盖中断后已出现的恢复目录。跨库提交可能部分成功。见[写出验收与改接复验](evidence/2026-12-23-write-port-integrity.md)。

新版还会分别打开支管与旧管嘴所在库的改接前会话，使用当时的父级坐标系核对原连接的 P1。仅沿管轴移动旧端点，再同步更改报告或日志中的位置，也会被拒绝。若实际目录摘要一致而端口不匹配，目录核验结果保持 matched。详见[历史端口实验](evidence/2026-12-24-reconnect-previous-port.md)。

## 改接前的未动端

改接一端时，写入器也会核对未动端的管嘴。如果 HREF 或 TREF 指向管嘴，则 CREF 必须指回当前支管。支管端点与管嘴的 P1 还要满足位置、方向、口径和连接码检查。仅沿轴移动端点可能保留直管共线性，仍会造成管嘴脱离。

如果未动端指向管件，管件必须属于另一条支管，CREF 必须指回当前支管。HREF 和 TREF 只记录对象编号。写入器从该管件的实际连接点中排除主管占用的 ARRI 和 LEAV，再按位置、方向、口径和连接码确定唯一匹配的支口。例如，主管使用三通的 P1 和 P2 时，只能连接剩余的 P3。新建管线或支管连接已有管件时，也会排除已占用的主管端口。

整管新建时，即使关闭 `write_peer_cref`，写入器仍会核对已有 CREF，不同支管也不能重复认领同一连接对象。整管新建、要求回写的单支管创建和管嘴改接还会核对已绑定设计库的 HREF 和 TREF。这样可以识别没有回写 CREF 的旧连接。未挂载的库不在检查范围内。没有锁定对端时，检查只证明最后读取到的状态。

独立的 `create_branch` 保留已有的显式单向引用约定。指定 `write_peer_cref=false` 时，可以引用已有 CREF 的对象，原对端不会改写。恢复核验会把这类引用标为 `not_requested`。这类单向引用不能作为双向连接验收依据。

管嘴改接要求双向连接。改接前会同时检查旧管嘴、新管嘴和有引用的未动端。当前支管的原有引用允许保留，其他支管指向这些对象的 HREF 或 TREF 会阻止改接，即使它们没有写回 CREF。先核对报错指明的支管和端点，确认连接归属后再改接。

发现错误时，预演与保存均拒绝，两个库的会话号和内容不变。拒绝报告可能包含预先分配的日志路径，不能据此认定已发布。没有 HREF 或 TREF 的显式端点继续按原路线规则处理。
