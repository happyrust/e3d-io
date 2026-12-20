# 既有 DESI 库的设备编辑与故障恢复

## 入口与范围

Rust 入口为 `e3d_io::write::equipment` 中的 `preview`、`commit`、`open_snapshot`、`verify`、`restore_copy`。CLI 解析同一套有序批次指令。返回 JSON，命令行用 PowerShell 时读路径请用 `-LiteralPath`，以兼容 Windows 长路径前缀。

支持已有 ZONE 下的 EQUI，设备下的 SUBE，以及 BOX、CYLI、CONE、DISH、SNOU、PYRA、CTOR、RTOR。可新建、用标准属性编辑尺寸与位置、旋转、改名、换属主、重排和删除。使用 `@id` 引用同批新建的元素。限定为主分卷的本地 DESI 宽记录。强制加载字典、使用内置几何和 `SpatialPolicy::Require`。拒绝外部包围盒、管嘴与管道操作、未列入范围的子树和会改动本库引用组的删除。

单库不能发现所有外部项目中的入引用。仅在已知无需其他库协同的设备上使用。涉及连接时使用工程写入和下文的跨库核对。预演取消时丢弃计划，不提交即可。旧的 `apply`、`project-apply` 和底层事务仍按原语义工作，不会自动获得设备入口的备份保护。

## 从预演到读回

以下为示例。先准备可写的独立工作目录、同一基线的数据库副本、受信任的 schema 和仅操作者可写的持久状态目录。示例使用 AMS 测试库中的 ZONE，换工程时先核对引用号和对象类型。正式操作应保留状态目录至完成业务复核。不要将备份放入会被项目扫描的库目录。

```json
{"ops":[
  {"op":"insert","owner":"24384/47","noun":"EQUI","at":"first","name":"/EQ-ROUNDTRIP","id":"eq"},
  {"op":"insert","owner":"@eq","noun":"BOX","name":"/BOX-ROUNDTRIP",
   "attrs":{"XLEN":"300","YLEN":"400","ZLEN":"500","POS":"1000 2000 3000"}}
]}
```

```powershell
# $db、$ops、$schema、$state、$snapshot、$restored 使用非系统盘的绝对路径。
$plan = & e3d-write equipment-preview --db $db --ops $ops --schema $schema --state-dir $state | ConvertFrom-Json
if ($LASTEXITCODE -or $plan.status -ne 'previewed') { throw '预演未通过' }
$plan.changes
# 审阅受影响对象、发号、空间变化和备份字节数后，仅提交一次。
$result = & e3d-write equipment-commit --db $db --plan $plan.plan | ConvertFrom-Json
if ($LASTEXITCODE -or $result.status -ne 'verified') { throw '停止写入，按操作目录核对日志' }
& e3d-descriptor verify-recovery --db $db --journal $result.journal
if ($LASTEXITCODE) { throw '核对未通过' }
& e3d-write equipment-snapshot --db $db --output $snapshot
if ($LASTEXITCODE) { throw '快照未完成' }
& e3d-write equipment-restore-copy --journal $result.journal --output $restored
if ($LASTEXITCODE) { throw '恢复副本未通过验证' }
```

每次预演创建独立目录，包含 `plan-<sha256>.json`。计划内嵌预演时的指令，修改原 ops 文件不会改变已生成的计划。提交前会校验文件标识、DBNO、分卷、会话、长度、页 0、页 1、整库和模式文件摘要。需改变任一输入时重新预演。摘要用于检测不一致，不提供签名或身份认证。

正式提交从备份前持有写锁至读回结束。在 Windows 上要求本地文件的共享模式允许独占写者并取得 E3D 哨兵锁。已生成的独立只读快照可与提交并行使用，在写入中申请新快照可能被拒绝，待写入核对通过后再申请。旧快照保留旧页 1。外部原生进程持续直读正式文件的隔离性不在承诺范围内。其他平台的文件锁要求所有写者遵守相同协议，未作生产认证。

## 结果不确定时

1. 立即停止后续写入。保存 `journal.jsonl`、`backup.db`、预演计划、操作目录和原始错误。未收到 CLI 输出也不可重放。数据库同目录的 `.<库文件名>.e3dio-pending` 标记会阻止设备入口继续操作。
2. 运行只读 `verify-recovery --db <库> --journal <操作目录>/journal.jsonl`。`verified` 说明当前文件与预期发布结果一致。`not_committed` 表示核对时仍为原始版本。`indeterminate` 包括损坏、外部推进或无法确认的中间状态。只有 `verified` 返回 0。
3. 页 1 先同步再发布页 0。仅页 1 前进可能产生跳号。提交错误后禁止回退计数、截断、自动补写或重发操作。使用 `equipment-restore-copy` 将已核实备份恢复到全新路径，对比摘要、会话和引用。该命令不覆盖原文件。
4. 待有权限的维护人员完成取证、备份和恢复决策后，才可解除遗留标记。只读核对不会自动清除标记或修改数据库。若文件已由 E3D 后续保存，旧日志不能代替新版本的核验。

## 工程多库

创建 BRAN、创建整管和管嘴改接时，`project-apply` 可传 `--journal <新文件>`。未指定时 CLI 在报告名旁生成唯一日志，未指定报告时按操作文件所在位置生成。直接 Rust 调用通过 `ProjectContext::with_journal` 指定路径。每次真实操作使用新路径，预演不创建工程恢复日志。普通项目批次不接受该参数。

首次暂存前写入参与库信息。全部暂存后记录分支、管道、端口、前后会话和期望摘要。按主库、对端 DBNO 升序记录发布前后状态。数据库未原子地跨文件提交。以 `e3d-descriptor verify-recovery --root <独立工程根> --journal <日志> --schema <模式>` 逐库核对。路径在指定根下按唯一文件名解析。`partial` 代表只有前序库已发布，`indeterminate` 代表证据矛盾或不足。二者均禁止自动补写。原先的 `--report` 入口仍可单独核对完整业务报告。

实测范围和未通过项见[本轮验收记录](evidence/2026-12-20-equipment-edit.md)。

## 核对新版工程日志

新建工程日志使用 `project/3`。先升级核验工具，再升级写入工具。准备阶段绑定操作种类、原库全文件摘要、参与库和连接策略。暂存完成后在写锁下复核原像，检查会话之外的物理尾部。核验时对照完整文件、页 0、页 1、追加数据和连接关系。日志中的数据库路径只用于提取文件名，在显式指定的独立目录内唯一解析。

```powershell
& e3d-descriptor verify-recovery --root $copy --journal $journal --schema $schema
if ($LASTEXITCODE) { throw '保留原库、日志和副本，不要重放' }
```

未发布且原始内容可证明时返回 not_committed，仅前序库发布为 partial，缺乏充分证据为 indeterminate。只有 verified 返回 0。旧版 project/1 没有原始文件摘要，仅凭会话号相同无法确认未提交。已完整发布且证据齐备的旧版日志仍可复核。核对报告中的 not_requested 表示主动省略反向写入，allowed_one_way 表示允许单向写入且记录了原因。

快照与恢复只发布核实过的新文件，不覆盖已有目标。完整操作和未通过的项目见[保护机制复验](evidence/2026-12-20-equipment-hardening.md)。

### 整管层级与旧日志

整管暂存记录在 pipe 中保留 zone、refno、按请求顺序排列的 branches 和每支的 members。每个成员含最终 RefNo 与 noun。重发号后使用实际写出的 RefNo。回读时按 E3D 头插规则反向核对 BRAN，按记录顺序正向核对支内成员。报告和日志共用层级核验，检查双向属主、成员身份、端点和新增会话。

核对新版日志时，hierarchy.status 为 matched 表示已核实主库整管层级。主库未发布时为 unpublished，非整管操作为 not_applicable。只有顶层 status 为 verified 才表示全部参与库按日志证据核验通过。project/1 和 project/2 不包含完整层级，旧整管日志返回 legacy_limited，不能据此推断 ZONE、管件顺序或 noun 已核实。不要手工修改日志版本。设备移动继续使用独立的 move-equipment/1。

### 设备写出计时

对当前进程设置 E3DIO_WRITE_METRICS=1 后，equipment-preview 和 equipment-commit 成功结果包含 metrics。phase_ms 为毫秒，locked 从获得写锁算到释放，copy_and_verify 包含复制和两次并行回读，stage 包含 spatial 和部分 sync，各项有重叠。full_scan_bytes 计算数据库与备份的完整扫描，排除 schema、小范围索引读取和操作系统缓存影响。统计不进入预演计划或恢复日志。

复制时同时计算源文件摘要，独立重读临时副本和源文件。提交以预演中的完整源身份为准，确认一致后记录 prepared 并发布备份。随后在持锁状态下核对备份和暂存预测，保持页 1、页 0 的同步顺序。只有副本、源库、预演和会话证据一致才可报告成功。

## 八类基本体扩展验收

在已经完成三轮 BOX 编辑的独立工程对上，用 verify_equipment_primitives.ps1 的 -Extended 参数执行创建、改尺寸、旋转、移动和删除。需要 Python 3.12、有效的受控启动器和匹配的只读预检。执行前确认剩余空间、项目目录和所有输出路径。脚本会核验两个最终文件的历史会话，保存续写读回并检查七域比较结果。已有采集目录可通过 verify_primitive_evidence.py 离线复算。

见[扩展原生验收记录](evidence/2026-12-20-equipment-native-extended.md)。
