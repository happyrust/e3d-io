# G1 工程变更证据的采集和复验

每套环境包含首端断连、尾端断连、删除支管、删除整管和跨库平移五种操作。每种操作分别执行副本发布和隔离工程原地提交。每次核对 7997 和 8000 两个库，共 20 条业务结果。生产工程不得作为实测目标。

## 准备独立原件

沿用 [G1 冻结和登记流程](2026-12-22-g1-recording.md)。对每个动作先固定两库起始会话 `change_bases`。在受控的非系统盘环境中保存独立预检。每次使用新的采集目录，保留以下文件。路径均相对于该采集目录。

| 文件 | 取证要求 |
| --- | --- |
| `preview.json`、`commit.json`、`recovery.json` | 原始命令输出。预演后按原计划执行，发布后立即在实际输出工程执行 `verify-recovery` 并保存回执。 |
| `state/<operation_id>/` | 仅收录计划原件和 `journal.jsonl`。计划文件名为 `change-<sha256>.json` 或 `move-<sha256>.json`。保留原字节，不重新排版。 |
| `preflight-sha256.json` | 与当前候选一致的五份只读预检文件摘要，可使用 `demo_runtime.ps1` 的 `Save-DemoPreflightHashes` 在运行前保存。 |
| `native/change/`、`native/reopen/`、`writer/reopen/` | 三次独立受控启动，各自包含 `run.mac`、`tty.pid`、`runtime.jsonl` 和 `attributes.log`。原厂和写入器各自使用独立的隔离工程。 |
| 两个 `reopen` 目录下的 `check.log` | 实际执行 `CHECK CE`，包含无错误结论和最后一行 `CHECK-DONE`。两侧检查和重开属性内容一致，带有工程错误码时拒绝。 |
| `peer.json`、`design.json` | 7997 与 8000 的完整七域比较。左侧为独立原厂工程，右侧为实际写出目标。基准会话与冻结输入相同，结果会话为各自基准加一。 |

原厂变更宏执行实际动作并完成 `SAVEWORK`。重开宏查询目标属性和连接并运行 `CHECK CE`。每次在属性日志末尾用 `$P G1-CHANGE <动作> <操作编号> <目录>` 输出一次本次标记。目录只能是表中的三个启动目录名。以 `disconnect-head` 为例，原厂变更目录标记的最后一段为 `native/change`。标记用于关联记录，必须保留完整原件。

## 从实际会话采集对象证据

在写入前运行 selection，按返回的库号和 RefNo 列表采集。--base-session 使用各自的冻结起始会话。读取器拒绝不匹配的库、重复引用和非相邻会话。先创建 before、writer/reopen 和 native/reopen 子目录。Windows 运行前确认测试、临时、缓存与输出路径全部在独立非系统盘。

    $read = 'tools/e3d/write_change_facts.py'
    $refs = python.exe -B $read selection --preview "$capture/preview.json" | ConvertFrom-Json
    if ($LASTEXITCODE) { throw '读取预演失败' }
    & $reader change-facts --db "$source/AvevaMarineSample/ams000/ams8000_0001" --schema $schema --base-session $base8000 --refnos $refs.'8000' > "$capture/initial-design.json"
    if ($LASTEXITCODE) { throw '主库快照失败' }
    $refs = python.exe -B $read selection --preview "$capture/preview.json" --initial-design "$capture/initial-design.json" | ConvertFrom-Json
    if ($LASTEXITCODE) { throw '连接范围不完整' }

第二次选择把断连时未动的对端和支管成员加入范围。对两库分别执行下列命令，8000 对应 design.json，7997 对应 peer.json。第一次将 $dbRoot 指向预演源根，$out 指向 before。写入后对实际写出目标和独立原厂工程分别重读，将结果放入 writer/reopen 和 native/reopen。每次都使用相同的 $refs 和起始会话。写入器侧要在原厂打开工程之前采集，以便核对提交时的整库摘要。

    & $reader change-facts --db "$dbRoot/AvevaMarineSample/ams000/ams8000_0001" --schema $schema --base-session $base8000 --refnos $refs.'8000' > "$out/design.json"
    if ($LASTEXITCODE) { throw '8000 采集失败' }
    & $reader change-facts --db "$dbRoot/AvevaMarineSample/ams000/ams7997_0001" --schema $schema --base-session $base7997 --refnos $refs.'7997' > "$out/peer.json"
    if ($LASTEXITCODE) { throw '7997 采集失败' }

每份 change-facts/1 保留文件摘要、实际库号、选中会话、记录、成员顺序、存储名称、名称查找和空间表原始条目。删除后仍按原名查找，确保没有残留。断连须保留固定端、原坐标和成员。平移须核对设备子树、管嘴、移动端、固定端、弯头与关联管段。空间表按有符号 0.1 毫米坐标、短轴、分桶和键值检查。两侧即使给出同样错误的结果也应拒绝。两个库之外的第三库固定端尚无本场景证据时，不能登记。

原厂变更宏在 SAVEWORK 前用独立的两行 =RefNo 和 Q REFNO 查询目标。每个重开宏对所有待核对象依次使用 =RefNo、Q REFNO、Q ATT 三行，保留对应 Ref、Attributes、Type、Name 和连接属性，再执行 CHECK CE。断连要查支管、解除端和固定端。删除要查保留的父对象和各对端。平移要查设备、支管、移动和固定管嘴。重开查询阶段禁止 SAVEWORK。终止标记仍须单独记录。

仅有本地写入证据时，可复算以下命令。它只读取固定清单内的文件，不执行采集包里的宏，不打开回执中的外部路径。结果中 native_preflight 固定为 NOT_RUN，不能用于登记原厂通过。

    python.exe -B tools/e3d/write_change_facts.py check-writer --source $capture --scenario disconnect-head --mode copy

## 跨库平移的空间证据

平移时，before、native/reopen 和 writer/reopen 各增加每条支管的 move-space-高字-低字.json。例如 24384/26732 对应 move-space-24384-26732.json。用同一份只读数据库和同一会话依次生成 design.json 与对应的空间文件。--session 在 before 使用起始会话，在两个 reopen 目录使用结果会话。--catalogue 可重复，按该工程的顺序提供实际挂载的目录库，须与预演固定的依赖摘要一致。

    $options = @('move-space', '--schema', $schema, '--db', $designDb,
                 '--session', $session, '--refno', '24384/26732')
    foreach ($catalogue in $catalogues) { $options += @('--catalogue', $catalogue) }
    & $reader @options > "$out/move-space-24384-26732.json"
    if ($LASTEXITCODE) { throw '几何重算失败，保留现场' }

move-space/1 独立重算父管坐标系、成员、管段端点、长度及空间条目。现场采集仍需保存 change-facts/1 的实际物理条目。两份证据按物理库、文件摘要、会话、对象和目录匹配。缺失目录、无法确认的管段、缺少前后任一份空间证据都会阻断新版验收。原有 change-facts/1 格式不变，旧批次用对应版本只读复算。

## 平移时的端口复核

首端核对 HBOR、HCON、HDIR，尾端核对 TBOR、TCON、TDIR。在操作前和重开后的设计记录中逐项对照冻结预演。口径必须为正有限值，允许 0.001 毫米的接口匹配误差。连接码必须非空且一致。方向必须是单位向量。用父管旋转矩阵变换到世界坐标后，方向向量距离不得超过 1e-6。世界位置另计平移，沿用 0.01 毫米容差。前后未改属性仍须一致。

若只提供旧版证据，仍按原范围判断。缺少必要属性不能登记。详见[独立复验](2026-12-23-write-port-integrity.md)。

## 目录与管段证据

新版平移预演按 MDB 挂载顺序保留 catalogue_inputs。每项含 DBNO、会话、相对路径、文件身份和 SHA-256。提交时在保护范围内重新读取源目录，核对所有字段。相同字节的新文件仍须重新预演。发布到新工程时，副本有独立的文件身份，其他字段必须和预演一致。

按预演中的相对路径和挂载顺序向 move-space 传入实际需要的目录。允许有序子集。核对每项的库号、会话、摘要以及 SPRE、HSTU 和 LSTU 指向的库和选型。不要按库号重新排序。预演中每条支管的 tube_geometry 按 span 和 refno 保留实际外径、类型、标志及移动前后两个世界坐标端面。重开后先对照预演，再复算空间条目。该过程仍依赖预演原件可信。

旧预演须重新生成。没有冻结目录声明的历史本地包仅能作为 legacy_limited 读回，不能取得新版 G1 登记。已经完成的旧日志仍可按原范围只读复核。

## 直管空间边界的独立核验

校验器用每段直管的两个世界坐标端点和目录外径重新计算六个边界。对每根坐标轴，端面投影半径等于管半径乘以该轴方向余弦平方的补数的平方根。轴向直管沿自身方向不再增加半径。坐标按 0.1 毫米存储，恰好半格时向远离零的方向取整。

例如直管一端向上移动 50 毫米，另一端固定。若设计记录和重算文件都只移动了 25 毫米，两份记录虽然一致，仍会因与实际端点计算出的边界不符而拒绝。平移前、平移后、原厂侧和写入器侧使用相同规则。错误报告会指出对应的对象引用号。保留原件，核对端点、目录、会话和空间索引，再重新采集。不能直接修改已登记候选。

此检查验证离线证据内部的几何一致性。两份文件的端点、外径和空间数据若被一起替换成另一组自洽数据，仍需靠独立冻结的输入和实际受控运行记录确认来源。

## 原厂动作核对

当前校验器只接受可逐行核对的命令子集。变更阶段先用 =RefNo 和 Q REFNO 明确目标。按计划分别核对 DISCONNECT HEAD、DISCONNECT TAIL、DELETE BRAN、DELETE PIPE 或设备 POS、管端 HPOS/TPOS 以及所需弯头 POS。平移位置按东西、南北、上下三轴顺序给出数值。所有动作完成后只能有一次 SAVEWORK。重开时逐个对象查询并执行 CHECK CE，日志须逐项保留无错误结果。结束标记后只接受关闭日志和退出。这里只声明检查器能审核的命令形式，原厂语法和行为仍须在授权环境验证。不得以生成标记的空操作代替实测。

## 收录与核验

    python.exe -B tools/mission/check_write_g1.py collect-change --folder $candidate --source $capture --scenario disconnect-head --mode copy --expected-id $candidateId

`--scenario` 取 `disconnect-head`、`disconnect-tail`、`delete-branch`、`delete-pipe` 或 `move-multi`。`--mode` 取 `copy` 或 `isolated-in-place`。采集目录和候选目录不能重叠。离线核验只读预定义文件，不执行采集包内的程序或脚本。不会按回执里记录的外部路径打开数据库。

导入成功返回两个结果的关联信息。将 `rows` 中对应场景的所有字段放入待登记记录，保留真实的操作编号、会话、模块和候选身份，使用 `write_candidate.py record` 逐条登记。导入不自动登记通过。登记和异目录复核会重新验证完整原件。失败不会占用新的登记位置。内容变化时应创建新候选，禁止覆盖旧原件。

## 仍需现场验证的内容

工程证据与本次校验程序摘要绑定。旧候选保留原件，可用对应冻结版本只读复算，不能直接补写为新版通过。当前工具能检查采集物之间的一致性，仍需在受控环境独立确认原厂进程、宏执行和原件来源，执行原厂重开、再次修改和保存。模拟夹具、单机回执和测试数不得计入原厂业务比较。
