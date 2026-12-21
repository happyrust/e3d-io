# 写出安全回归与证据核对

开发基线为 74fd1b4。受管批次入口与专用连接操作分别验收。原始导入不用于绕过业务规则。

## 复验顺序

在非 C 盘独立工作树设置本次专用的 TEMP、TMP、TMPDIR、Cargo 构建目录和冻结样本环境变量，核对有效临时目录、目录联接和空间。先运行 tools/mission/check-samples.ps1 核对原始样本，必要时使用 RootMap 指定冻结副本。使用 cargo test --locked --offline --test write_integrity，并再跑工程、设备、锁、恢复、重编号及合并专项。拒写时对比 7997、7999、8000 的完整摘要。成功时重新打开库检查实际连接和业务会话。

- 已建立连接时，BRAN 的 HREF、TREF 及 NOZZ、TEE 的 CREF 不得由普通批次隐式断开。已连接子树的删除或改挂应拒绝。保留描述编辑。普通工程批次只路由到一个设计库。
- MDSYSF 首个已确认的合法目标为 SYSGRP。以名称或数字方式指向 ZONE、未绑定的设计库、不存在的对象或同批删除的目标均应拒绝。其他类型 17 属性按各自证据处理。
- 工程批次在受影响的连接对象上检查本库和已绑定的其他 DESI 库。即使 NOZZ 的 CREF 为空，仍指向它的 HREF 或 TREF 也会阻止破坏性修改。删除 SYSGRP 时也检查对端 MDSYSF。外库读锁保留到提交或回滚。单文件入口无法发现未挂载库里的入向引用。处理跨库关系时使用完整 MDB。
- 低层 Transaction 的直接记录操作留给受控导入和隔离的故障测试。业务调用使用受检批次或专用工程变更。普通命令不会自动替用户处理对端。
- 数据库旁存在待恢复标记时先停止写入，保存原像、日志和备份，执行只读核验。写入器不主动清除其他操作的标记。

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

Rust 的 WorkingSession 基于一个本地 DESI 库和配套 schema 打开工作集。append 追加一组批次指令，每批拥有独立的 @id 范围，跨批引用使用已存名称。mark、restore、undo、redo 和 discard 只变更内存状态。撤销后添加批次使已放弃分支的标记失效。

preview 通过相同的 Transaction 暂存并恢复文件，save 只发布当前保留的前缀并清除工作集。失败后先读回，禁止自动重放。该入口保留普通单库事务的语义，尚不提供受管工程变更的持久备份、在线 CLAIM、任意元素选择性保存或与原厂工作栈等价的保证。

## compact 布局和显式字段

仅限受控 3.1 单分卷验证。单库 apply --widen-compact 或 Rust Transaction::with_compact_widening 显式选择首次修改时按匹配的物理描述符展宽。默认设备编辑及工程批次的 compact 限制保留。展宽保留未修改对象和原会话。已验证的路径拒绝过期会话上的混合布局合并。

运行 cargo run --release --locked --offline --example align_compact_census -- <冻结的 TES000 目录> --check-widen 可只读重算每个 compact 对象。检查隐式属性的值和状态、显式字段顺序、字段头及载荷、成员和属主。只有显式区的 ATTRRL、VVALUE、LOOP 允许无隐式默认区，条件是所有物理描述符都在显式区且记录头长度一致。未知布局、重叠槽位和无法解释的非零隐式字拒绝转换。

## 独立工作集

按批次 ID 调用 save_batches、save_all_but 或 discard_batches。当前部分保存限定为按数字 RefNo 指定、对象集合不重叠的独立 DESC、PURP、FUNC、NUMB、BUIL 编辑。依赖名称、成员或几何的操作不能拆分提交。整批保存继续走普通事务检查。编辑工作集绑定原文件身份、基线会话页和 schema 摘要，拒绝替换后的文件或版本漂移。

单库命令行启用展宽时要求 E3D 3.1 schema 包、字典和必需的空间检查。默认应用保留拒绝保护。完整原厂对拍之前，仅对已隔离的副本启用。
