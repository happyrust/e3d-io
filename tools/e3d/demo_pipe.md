# 从 ZONE 写入整条管道并用 E3DTTY 复核

`e3d-write project-apply` 接受 `kind=create_pipe`。一个请求创建 PIPE、一个或多个 BRAN 和管件。支持名称或 RefNo 指定已有 ZONE。既有 `create_branch` 和 `batch` 输入继续有效。示例使用 E3D 3.1、AMS 和 /ALL。运行目录与原工程分离。

## 直接写入

将程序包解压到非 C 盘目录。以下命令在解压根目录执行，假定 D 盘的独立工程副本已准备好。每次新建不同的工作目录和报告名。避免将原始工程或已有设计会话正在使用的数据库作为测试目标。

```powershell
$run = Join-Path 'D:\CodexTests\e3d-io' ([guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $run
$env:TEMP = $env:TMP = $env:TMPDIR = $run
if ([IO.Path]::GetTempPath().TrimEnd('\') -ne $run) { throw '临时目录与预期不符' }
$root = 'D:\PrivateAMS'
$schema = (Resolve-Path .\schema\e3d31).Path
$cmd = @('project-apply','--root',$root,'--project','AMS','--mdb','/ALL',
         '--schema',$schema,'--target','/1RX03-MSUP','--ops','tools/e3d/pipe_tee.json')
& .\bin\e3d-write.exe @cmd --dry-run --report "$run\preview.json"
if ($LASTEXITCODE) { throw '检查预演报告' }
& .\bin\e3d-write.exe @cmd --report "$run\commit.json"
if ($LASTEXITCODE) { throw '检查实际会话和恢复报告，禁止直接重放' }
& .\bin\e3d-descriptor.exe verify-recovery --root $root --schema $schema --report "$run\commit.json"
if ($LASTEXITCODE) { throw '请先核对已发布的主库和对端会话' }
```

- `--root` 指向包含 AvevaMarineSample 的目录。使用与工程相符的 MDB、目录和 schema。范例路径都应由操作者预先核实实际卷、联接目标、权限和可用空间。
- `pipe_dn50.json`、`pipe_dn80.json`、`pipe_elbow80.json`、`pipe_reducer.json` 和 `pipe_tee.json` 可直接作为整管请求。程序包的 `examples` 还含四个完整 DN65 请求。
- 顶层 `name` 和 `pspe` 分别给出管名和规格。单分支用 `branch`，多分支用非空 `branches`。每条分支指定 `head`、`tail` 和按流向排列的 `members`。显式端点的 `pos` 和 `bore` 使用毫米，`dir` 为朝管段的方向。连接端点用 `mode=connect_to`、`target`、`ppoint`。同次新建的 TEE 在较早分支命名，后续分支通过名称连接空闲 P3，需开启 `write_peer_cref`。
- 管件填 `noun`、`pos`、`ori`、`arrive`、`leave`，通过 `spec_query` 选型或给出同规格同类型的 `spre`。方向与位置由调用者给定，写入器按目录 P 点验证连续性，根据出口孔径选择 LSTU。法兰和垫片贴合时不产生隐式直管。贴合与轴线误差上限为 0.01 mm，实际直管至少 1 mm。此入口不执行自动布管或碰撞检查。
- 预演和提交均会暂存。已提交的分支在 PIPE 下按 E3D 的插首规则排列。报告 `branches` 按输入顺序列出，顶层 `branch`、`members` 等兼容字段对应首条输入。历史合并时使用提交报告里的最终编号。
- 每次提交先发布主库，再按库号升序发布对端。单库 page 1 同步先于 page 0 发布。跨库缺少原子提交保证。遇到 `partial_commit` 或 `primary_commit_uncertain` 时，保留报告和工程现场，立即执行只读核对。核对不重放写入，不自动修复对端。下一次保存可能使本轮报告无法按最新会话核实。

## 两台设备之间的 DN65 管道

另用一份原始 AMS 副本运行跨设备示例。它与同设备回路共用首个管嘴，不能在已经连接该管嘴的九管工程里直接追加。使用 tools/e3d/pipe_equipment.json 创建 /IO-EQUIP-065，首端接 =24381/57710，尾端接 =24381/57801。四个 90° 弯头连接五段直管，主管提高到 Z = −2200 mm 后跨越两台设备。此路线验证几何与管口连接，未做全工程碰撞检查。

实机脚本使用已配置的本地 E3D 3.1 环境。Project 指向原始 AvevaMarineSample，Root 为新建工程对所在的空闲路径。先按上面的说明准备非 C 盘工作目录和临时目录。脚本需要两个工程副本的空间。离线包已带原生和写入器两侧的导出、会话和恢复证据。

~~~powershell
pwsh -NoProfile -File tools/e3d/verify_equipment.ps1 -Project $sample -Root $newRoot -Bin $bin -Runner $runner -InstallDir $install
python -B tools/e3d/compare_equipment.py $newRoot
python -B tools/e3d/test_equipment.py $newRoot
~~~

在离线包根目录运行时，把后两条命令中的 $newRoot 换成 equipment。

## 既有跨设备管道改接

用 `project-apply` 的 `reconnect_nozzle` 更换既有 BRAN 的一个管嘴。Rust 接口为 `ProjectContext::reconnect_nozzle`。通过 `--target` 指定分支名称或 RefNo。JSON 中 `end` 为 `head` 或 `tail`，`expected_old` 必须指向当前已连接的管嘴，`new` 必须指向一个空闲管嘴。两者均支持名称或 RefNo。下面的例子用于刚完成跨设备创建的独立工程。

~~~json
{
  "kind": "reconnect_nozzle",
  "end": "tail",
  "expected_old": "24381/57801",
  "new": "24381/57803"
}
~~~

按上文设置独立工程副本 `$root`、非 C 盘临时目录 `$run` 和 `$schema`，在程序包解压目录执行。每次使用新报告路径。

~~~powershell
$argsReconnect = @('project-apply','--root',$root,'--project','AMS','--mdb','/ALL',
    '--schema',$schema,'--target','/IO-EQUIP-065/B1','--ops','tools/e3d/reconnect_equipment.json')
& .\bin\e3d-write.exe @argsReconnect --dry-run --report "$run\change-preview.json"
if ($LASTEXITCODE) { throw '预演拒写，请检查分支和管嘴' }
& .\bin\e3d-write.exe @argsReconnect --report "$run\change.json"
$writeExit = $LASTEXITCODE
& .\bin\e3d-descriptor.exe verify-recovery --root $root --schema $schema --report "$run\change.json"
if ($writeExit -or $LASTEXITCODE) { throw '保留两库和报告，核对各库实际会话，勿直接重放' }
~~~

新旧管嘴使用 P1。旧管嘴的 CREF 须指回目标分支，原有两端不可共用此次改动的管嘴。校验管口位置、方向、孔径、连接形式和分支的所有管段。优先保留已有管件位置。需要调整时，按管嘴方向与相邻管段轴线分解位移，最多平移改接端连续的两个未外接 ELBO，并重新验证全部管段及直管选型。无法由这种方式保持连续的路线拒写。新管嘴方向改变时，允许端部弯头绕内侧管口轴线转动，下一只弯头仅平移。不会改变弯头夹角、管径或管件顺序，也不搜索其他路线。

改接要求当前会话、双向回写和完整空间检查。两侧都暂存后先发布主库，再按对端库号升序提交。发布过程中出现故障可能部分成功。只读核对命令检查每个库的会话号、追加内容摘要和新旧引用，核对前一会话的旧管嘴归属、当前的清空结果、新管嘴的反向引用，以及分支与移动弯头的位置。发生 page 0 写入错误时，可能留下未发布的尾页。不能按文件长度判断发布状态，也不要截断尾部。

首端改接可用 `tools/e3d/reconnect_head.json`，把首端从 `24381/57710` 改到 `24381/57712`。它与尾端示例各自使用一份新副本。完整实机复验先运行上一节的 `verify_equipment.ps1`。下列脚本从原生与写入器的创建结果分别复制新的 AMS 工程并交换编辑来源。该回归夹具要求 1215/524 起点，普通改接接口从实际工程读取会话号。

~~~powershell
$reconnectRoot = Join-Path $run 'reconnect'
pwsh -NoProfile -File tools/e3d/verify_reconnect.ps1 -Equipment $newRoot -Root $reconnectRoot -Bin $bin -Runner $runner -InstallDir $install
if ($LASTEXITCODE) { throw '先核对各库会话和报告' }
python -B tools/e3d/compare_reconnect.py $reconnectRoot
python -B tools/e3d/test_reconnect.py $reconnectRoot
$headRoot = Join-Path $run 'reconnect-head'
pwsh -NoProfile -File tools/e3d/verify_reconnect.ps1 -End head -Equipment $newRoot -Root $headRoot -Bin $bin -Runner $runner -InstallDir $install
if ($LASTEXITCODE) { throw '先核对各库会话和报告' }
python -B tools/e3d/compare_reconnect.py $headRoot --end head
python -B tools/e3d/test_reconnect.py $headRoot --end head
~~~

### 横向偏移与高差同时存在

使用相同的 `reconnect_nozzle` 请求。程序先尝试保留原有管件。端点不在原直管轴线上时，按目录管口的方向计算相邻弯头的平移量。若一只弯头即可接通，第二只保持原位。需要两只弯头时，报告中的 `adjacent_move` 给出第二只弯头的引用号和最终位置。用 `verify-recovery` 读回两只弯头。退化轴线、缺少必要弯头、管口错位、直段过短或会改变管材选型时拒写。

例子使用 /IO-EQUIP-065/B1。首端由 57710 改到 57711，尾端由 57801 改到 57802。分别使用独立工程。单独调用写入器时，把前例中的操作文件改成 `tools/e3d/reconnect_head_offset.json` 或 `tools/e3d/reconnect_equipment_offset.json`。成对复验命令如下。

~~~powershell
foreach ($case in 'head-offset','tail-offset') {
    $dest = Join-Path $run $case
    pwsh -NoProfile -File tools/e3d/verify_reconnect.ps1 -Equipment $newRoot -Root $dest -Bin $bin -Runner $runner -InstallDir $install -End $case
    if ($LASTEXITCODE) { throw '保留副本并检查实际提交会话' }
    python -B tools/e3d/test_reconnect.py $dest --end $case
    if ($LASTEXITCODE) { throw '检查验收反例' }
}
~~~

在 NTFS 上可以加 `-CompressCatalogues`，脚本逐个复制目录库并对照源摘要。在离线验收包中分别运行 `python -B tools/e3d/compare_reconnect.py reconnect-head-offset --end head-offset` 和 `python -B tools/e3d/compare_reconnect.py reconnect-tail-offset --end tail-offset`。只校验管口、模型和连接，未检查与周边设备的碰撞。

### 新旧管嘴方向不同

在上述两组偏移工程中，尾端偏移组的分支已接到 =24381/57802。对该组的独立副本使用同一个 project-apply 命令，将 --ops 换为 tools/e3d/reconnect_rotate.json，可把尾端接到 =24381/57717。程序从目录 P1 读取目标方向，在 PIPE 坐标系中计算端部弯头的转角和位置，必要时平移紧邻的第二只弯头。首端使用相同的接口，end 填 head，按实际的首端引用填写 expected_old。

换向时报告增加 rotation。old_direction 和 new_direction 是分支端点的方向向量，old_orientation_deg 和 orientation_deg 是端部弯头的三个存储角度，单位为度。verify-recovery 对照提交前后的两个会话核验这四个值。若是同向改接，报告沿用已有字段。

无法保持弯头夹角、交点在管嘴后方、管件已有外接或轴线无法稳定求交时拒写。AMS 的 /UAC1/CPP00124:P,65 在换向后管口位置发生变化的直段须长于 100 mm，边界比较容差为 0.000001 mm。此实测规则仅适用于上述管材。其他管材的最小管长及整厂碰撞仍需另行检查。

实机复验要求 $offsetRoot 下已有 head-offset 和 tail-offset 两组完整对照工程。脚本创建三个独立副本，用原生宏和写入器交叉改接，另在短管副本中检查 D400。NTFS 卷可加 -CompressCopies 为新工程启用压缩。

~~~powershell
$offsetRoot = $run
$rotationRoot = Join-Path (Split-Path -Parent $run) ('rotate-' + [guid]::NewGuid().ToString('N'))
pwsh -NoProfile -File tools/e3d/verify_rotate.ps1 -OffsetRoot $offsetRoot -Root $rotationRoot -Bin $bin -Runner $runner -InstallDir $install
if ($LASTEXITCODE) { throw '保留现场并检查两库会话，勿重复提交' }
python -B tools/e3d/compare_rotate.py $rotationRoot
python -B tools/e3d/test_rotate.py $rotationRoot
~~~

离线证据包内将后两条命令的 $rotationRoot 换为 rotate。项目打包脚本支持 --rotate 指向本次实测目录。需要复用已有工况时，--prior-evidence 指向已解压的完整历史证据包。打包会核对清单与原始摘要，重新执行离线检查，manifest.json 的 historical_evidence.offline_only 列出仅复算的工况。

### 首尾换向后改回

在干净的 AMS 工程上分别运行如下命令，$sample 指向 AvevaMarineSample，$run 是已核对的非系统盘输出目录。

~~~powershell
foreach ($direction in 'head','tail') {
    $folder = Join-Path $run ("turn-" + $direction)
    pwsh -NoProfile -File tools/e3d/verify_turn.ps1 -Project $sample -Root $folder -Bin $bin -Runner $runner -InstallDir $install -End $direction
    if ($LASTEXITCODE) { throw '保留现场，检查已提交的会话' }
    python -B tools/e3d/test_turn.py $folder --end $direction
}
~~~

每组新建四弯头管道，将 24381/57801 改接至 24381/57717，再反向改回。首端工况反转原管件顺序及进出口。原生侧独立指定位置和朝向，改回时先设置基准方向再给定方位角，避免 E3D 自身连续转换产生角度末位偏差。写入器只在上一会话已有相同管嘴、分支成员及匹配的解时复用历史位姿，并重新检查整条路线。结果目录含 create、turn、return 三个会话及两侧重新打开后的导出。离线复验在证据包中运行 python -B tools/e3d/compare_turn.py turn-head --end head 或相应的 tail 命令。

## 删除后同名重建

在 Demos 指向的目录下准备已完成单次整管创建的 Elbow/native 和 Elbow/writer。使用新目录复验两个方向的删除与重建。NTFS 上可选加 -CompressCatalogues，脚本在每份新副本复制完毕后压缩目录库文件，逐份核对原始内容摘要。

~~~powershell
$deleteRoot = Join-Path $run 'delete'
pwsh -NoProfile -File tools/e3d/verify_pipe_delete.ps1 -Demos $demos -Root $deleteRoot -Bin $bin -Runner $runner -InstallDir $install
if ($LASTEXITCODE) { throw '先检查删除和重建会话及各阶段日志' }
python -B tools/e3d/compare_pipe_delete.py $deleteRoot
python -B tools/e3d/test_pipe_delete.py $deleteRoot
~~~

此例为两端开放的 /IO-L-065。写入器在一笔 batch 中依次删除 ELBO、BRAN、PIPE。原生侧执行 DELETE PIPE。两侧再起独立 TTY 查询父 ZONE，随后使用相同名称重建并重开。检查旧编号在两个会话均无空间条目、新编号及其恢复报告正确、重建模型与原生一致。此流程没有对外部连接的管线执行自动解连接。

离线复验包中，尾端改接用 reconnect 作为输入，首端用 reconnect-head 并加 --end head，删除与重建用 deletion。实机脚本依赖独立 AMS 工程和已配置的 E3D 3.1，离线复算只需 Python 3.10 以上。

## 九种模型的实机和离线复验

`verify_demo_pipe.ps1` 分别运行 Straight、Elbow、Valve、Nozzle。各场景在新目录使用独立原生和写入器副本。另用 `verify_extended.ps1` 在新的一对副本连续创建异径、三通双分支、DN50 北向直管、DN80 立管和 DN80 弯头。两个脚本接收 `-Root -Project -Bin -Runner -InstallDir -WaitForIdleSeconds`，设计会话串行运行。

```powershell
python -B tools/e3d/verify_pipe_evidence.py $demos $extended
python -B tools/e3d/test_extended.py $extended
python -B tools/e3d/test_pipe_evidence.py $demos $extended
```

离线包解压根目录即 `$demos`，其下的 `extended` 子目录即 `$extended`。命令重新读取两侧属性、RVM、预演、提交、恢复和 SPAMAP 记录。仅排除 HEAD 的时间字符串。功能通过时仍需查看 `strict_database_pass` 和每轮 `sessions`。缺文件、重复标记、反向引用不一致和汇总冲突均会失败。开放端和空分支检查接受各夹具预期的 A10、B10、C540。双管嘴闭合回路要求分支及两个管嘴均无数据不一致。

## 重跑

需要 Windows、PowerShell 7.2 以上、Python 3.10 以上、已配置的 E3D 3.1 TTY 环境、与样本匹配的 schema/e3d31 和同目录的 e3d-write.exe、e3d-descriptor.exe。使用现有的 run_ams_c_entrymacro.bat 和本机登录设置。数据库源路径应指向包含 ams000 的样本工程目录。Root 使用新的独立目录，预留两个样本副本的空间。

```powershell
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw '检查冻结样本' }
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner
if ($LASTEXITCODE) { throw '检查本轮日志，勿重放写入' }
pwsh -NoProfile -File tools/mission/check-samples.ps1
```

单独运行 write_demo_pipe.ps1 只做写入和描述符提取。需要核对几何时，使用上面的 verify_demo_pipe.ps1，一次完成写入、原生建模和两侧重开。出现异常时保留现场，查看各自的 runner.txt、attributes.log 和 writer/commit.json。请勿在已有项目中手动执行任一建模宏。

已有完整输出时，从仓库根目录离线复核，不需要再打开 E3D。

```powershell
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer"
python -B tools/e3d/test_demo_pipe.py "$root"
```

| 输出 | 内容 |
|---|---|
| writer/AvevaMarineSample | 写入后的工程，AMS、/ALL、设计库 8000 |
| native/AvevaMarineSample | E3D 原生建模对照工程 |
| 两侧的 export/pipe.rvm | E3D 独立导出的实体模型，关闭保温和障碍物，开启隐式管段 |
| 两侧的 export/attributes.log | 元素名称、引用号、所属关系、关键属性和完整 Q ATT |
| 两侧的 PIPE.json、BRAN.json | e3d-descriptor 提取结果 |
| tty-comparison.json | E3D TTY 导出验收通过后生成。包含完整属性行数、属性日志哈希、几何、RVM 差异字节位置和归一化哈希 |
| comparison.json | 全部严格检查通过后生成。还包含逐字节相同的数据库描述符项数和适用的空间索引条数 |
| pipe-session-diff.json | 首次保存 PIPE 的会话对比，脚本核对父 ZONE 及成员顺序。用户名、备注与临时认领按原样保留 |
| database-check.json | 每一侧导出前后的 EXPNG 及排除该计数器的设计库哈希 |

### 单独核对 E3D TTY 属性与 RVM

只有两侧的 export 目录时，用 `--tty-only` 只读复核。用例名可选 Straight、Elbow、Valve 或 Nozzle。两侧都要有 attributes.log 和 pipe.rvm。除直管外还要有 check.log。以下示例选用双管嘴回路。

```powershell
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Nozzle --tty-only
if ($LASTEXITCODE) { throw 'E3D TTY 导出验收失败' }
```

输出中的 `scope` 为 `E3D TTY`。比较器检查 Q ATT 是否完整，逐字节比较属性日志，检查适用的 CHECK CE 结果，再解析 RVM 层级、图元、尺寸和世界坐标。仅忽略 HEAD 中的导出时间。此命令不读取工程数据库、描述符或空间索引，也不写入文件。

默认模式继续执行严格比较。加 `--tty-report "$root/tty-recheck.json"` 可在导出验收通过后将这部分结果保存到新文件。已有文件不会被覆盖。`verify_demo_pipe.ps1` 自动使用 `tty-comparison.json`。如果随后的描述符或空间索引比较失败，脚本仍会报错退出并保留 TTY 报告，不生成 `comparison.json`。导出本身未通过时不会生成 TTY 通过报告。

## 直管实测（2026-12-17）

E3D Design 3.1.9.0。两个工程均从会话 1214 到 1215。PIPE =24384/26731，BRAN =24384/26732。PSPE 为 /UAC1，HSTU 为 /UAC1/CPP00124:P,65。两端开放，未连接设备，无弯头、阀门等管件。这个用例验证单根隐式直管。

- 两份 RVM 各 1760 字节，实测仅偏移 170 的时间数字不同。只将 HEAD 的导出时间置零后，SHA-256 均为 `115b19fe905a6be7d8d8c1d9ebcb8c3bb5f78bf9642a7237967b57f37e5258d3`。
- RVM 中恰有一个圆柱，外径 73 mm，公称通径 DN65，长 4000 mm。把局部 Z 轴和中心变换到世界坐标后，端点为 (50000, 50000, 50000) 和 (54000, 50000, 50000) mm。
- 两侧完整属性日志逐字节相同，PIPE 79 行、BRAN 107 行。描述符各自逐字节相同，PIPE 66 项、BRAN 98 项。两种计数来自不同接口。
- 首次打开写入器副本时，设计库第 0 页偏移 380 的 EXPNG 从 2744 变为 2746。导出前后其余字节一致。原生副本 EXPNG 保持 2746。冻结样本 575 个文件在测试前后均通过检查。
- [#36](https://github.com/happyrust/e3d-io/issues/36) 的旧输入在第 55 行出现 Deldsg unset。新输入沿用两个名词的 FALSE 默认值，并移除 DUTY、INSC、DSCO、PTSP 的字面文本 unset。分支显式提供 PSPE、LHEA 和 LTAI，确保规格和空间条目均正确。

比较器仅适用于该 AMS 样本和相同的 E3D 导出环境，按所选用例检查层级、尺寸和世界端点，且仅忽略 RVM 导出时间。它没有放宽其他模型数据、属性、引用号或运行时身份字段的比较。

**双管嘴回归期间的两次独立直管复测**均通过 E3D TTY 验收。再次重开后，186 行属性和归一化 RVM 仍与上面的直管一致，设计库完整哈希未变。两次严格比较均失败，唯一差异为 `BRAN.CACHID`。原生分别为 16571641、21028153，写入器均为 1。详见 [#35](https://github.com/happyrust/e3d-io/issues/35#issuecomment-7805607555)。上面的描述符一致结果属于较早的直管控制样本。用 `test_demo_pipe.py` 做直管负例测试时需要该类严格通过的控制样本。

## L 型管道验收

用 `-Shape Elbow` 选择 /IO-L-065，用默认的 `Straight` 保留原直管。两者分别使用新的输出根目录。设计会话忙时默认立即退出，可用 `-WaitForIdleSeconds 120` 在每次启动前等待空闲。验证脚本不会关闭其他会话。

```powershell
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner -Shape Elbow -WaitForIdleSeconds 120
if ($LASTEXITCODE) { throw '先检查本轮报告，勿重放写入' }
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Elbow
python -B tools/e3d/test_demo_pipe.py "$root" --shape Elbow
```

单独写入可运行 `pwsh -NoProfile -File tools/e3d/write_demo_pipe.ps1 -Root $freshRoot -Bin $bin -Project $sample -Shape Elbow`。这个命令只创建 writer 侧工程。原生参考宏 demo_elbow_create.mac 仅由验证脚本在独立副本内运行。

1. 脚本把 demo_elbow.json 中的分支装入整管请求。UAC1、DN65 和 STYP ELA 选出 /UAC1/CPP00124:P,65 和 /UAC1/CPE00508:EL,65,65。
2. 在 /1RX03-MSUP 下预演并一次提交 PIPE、BRAN、ELBO。预演后核对库哈希，实际编号见 writer/commit.json。
3. native 用 E3D 的 NEW PIPE、NEW BRAN、NEW ELBO 和 SAVEWORK 独立建模。两侧各重开一个 TTY 会话，按名称查属性和管口，导出 RVM，执行 CHECK CE。只允许 A10 和 B10 两项开放端提示。spamap-check.json 记录 confirmed 规则检查，spamap.json 保存实际读取的三条空间索引。
4. 离线程序校验管道层级、两个圆柱和圆环弯头，按 RVM 变换换算世界坐标。管口与两段直管的接缝误差均须小于 0.01 mm。RVM 只排除 HEAD 内的导出时间，其余字节必须一致。完整属性日志、PIPE、BRAN 和 ELBO 的描述符文件分别逐字节比较。

### 2026-12-17 实测

E3D 3.1.9.0，AMS /ALL，设计库 8000。两侧从会话 1214 进入 1215。起点 (50000, 50000, 50000) mm，先向东再向北，转角交点 (54000, 50000, 50000) mm，终点 (54000, 52000, 50000) mm。弯头两端分别在 (53905, 50000, 50000) 和 (54000, 50095, 50000) mm。

| 项目 | 实测结果 |
|---|---|
| 直管净长 | 3905 mm 和 1905 mm，外径 73 mm |
| 弯头 | 90°，中心线半径 95 mm，全线中心线长 5959.226 mm |
| RVM 接缝误差 | 0.001407 mm 和 0.001382 mm |
| Q ATT | PIPE 79 行、BRAN 107 行、ELBO 60 行 |
| 数据库描述符 | PIPE 66 项、BRAN 98 项、ELBO 68 项 |
| 空间索引 | BRAN 头段、ELBO 本体、ELBO 后段共 3 条 |
| 离线错误样本 | L 型 18 组、直管 9 组均拒绝 |

RVM 各 1760 字节，归一化后 SHA-256 均为 `8a8d7d2d8068132ffc0074865298f8419b44efc0054763f3f4641f4fb95d888a`。设计库首次重开时 writer 侧 EXPNG 从 2744 变为 2746，native 侧保持 2746，两侧各自其余字节均未变。验收仅覆盖该 AMS 样本中的固定 DN65 线路，两个外端未接设备。

## 法兰、垫片与止回阀组合管道

用 `-Shape Valve` 创建 /IO-V-065，输出目录必须是新目录。已有验收结果可以直接运行下面两条 Python 命令。

```powershell
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner -Shape Valve -WaitForIdleSeconds 120
if ($LASTEXITCODE) { throw '先检查本轮报告，勿重放写入' }
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Valve
python -B tools/e3d/test_demo_pipe.py "$root" --shape Valve
```

只写入独立副本时，运行 `pwsh -NoProfile -File tools/e3d/write_demo_pipe.ps1 -Root $freshRoot -Bin $bin -Project $sample -Shape Valve`。以后需要原生对比时给 verify_demo_pipe.ps1 另一个新目录。

### 选型与布局

从 E 50000 沿东向走到 E 54000，N 和 U 均为 50000，单位 mm。管道和分支下依次挂接 7 个管件。阀门采用 UAC1 的对焊止回阀，两侧各通过一段直管连接到一组配对法兰。每组法兰之间有一片垫片。法兰的 FBH 面接垫片的 GBH 面，BWD 端接直管。

| 顺序 | 类型 | UAC1 选型 | 原点 E（mm） | 到达口 → 离开口 | 出口接管 |
|---|---|---|---:|---|---|
| F1 | FLAN | FWA | 51000 | 2 → 1 | 无 |
| G1 | GASK | 自动 | 51000 | 1 → 2 | 无 |
| F2 | FLAN | FWA | 51003.2 | 1 → 2 | 有 |
| V1 | VALV | SHOP=false、LCHKA | 52000 | 1 → 2 | 有 |
| F3 | FLAN | FWA | 53000 | 2 → 1 | 无 |
| G2 | GASK | 自动 | 53000 | 1 → 2 | 无 |
| F4 | FLAN | FWA | 53003.2 | 1 → 2 | 有 |

demo_valve.json 提供分支输入。整管写入器按目录和接合面计算 HSTU 与 LSTU，一次提交 PIPE、BRAN 和 7 个管件。对照工程用 demo_valve_create.mac 独立建模。

### 2026-12-17 实测

E3D Design 3.1.9.0，AMS /ALL，设计库 8000。两侧均从会话 1214 进入 1215。PIPE、BRAN 及各管件的引用号依次为 =24384/26731 至 =24384/26739。CHECK CE 只有 A10 和 B10 两个开放端提示。

| 检查 | 结果 |
|---|---|
| 完整 Q ATT | 578 行。PIPE 79，BRAN 107，FLAN 各 56，GASK 各 53，VALV 62。两侧日志逐字节相同 |
| 数据库描述符 | 626 项。PIPE 66，BRAN 98，FLAN 各 67，GASK 各 63，VALV 68。9 份文件逐字节相同 |
| SPAMAP | 分支头段 1 条、管件本体 7 条、出口管段 3 条。共 11 条，confirmed 规则通过 |
| RVM | 两侧各 5280 字节，11 个分支子容器，20 个图元。仅 HEAD 中的时间不同 |
| DN65 直管 | 外径 73 mm，4 段净长依次为 888.88、777.68、780.88、885.68 mm |
| 连接 | 10 处接缝最大误差 0.001742 mm，小于 0.01 mm |
| E3D 重开 | writer 的 EXPNG 从 2744 变为 2746，native 保持 2746。各自设计库其余字节未变 |

RVM 仅对 HEAD 导出时间置零后，两侧 SHA-256 均为 `5a1b03b6cebf7a6c47466723e95d112816cadfc687a569320f2bd37788bdac77`。E3D 管口给出的阀门面间距为 216 mm，垫片厚度各为 3.2 mm。RVM 采用单精度米制坐标，换算后测得阀门面间距 215.999 mm，两组法兰间距各 3.197 mm。阀体的 8 个图元中有两个位于焊口的零长锥台。垫片仅有空容器，结合管口、法兰间距、属性和点状空间索引验证。该样本未接外部设备，未做图形界面验收。

三种线路均已用全新工程副本回归。离线测试覆盖直管 9 组、弯头 18 组、阀门组合 35 组错误输入，包含两侧同时缺件或索引出错的情况。

## 双管嘴回路与 E3D TTY 验收

`-Shape Nozzle` 在 AMS /ALL 工程副本中新建 `/IO-N-065`，将分支 `/IO-N-065/B1` 的首尾接到同一台设备 `/-RX-CCV-001RF` 的 1 号和 4 号管嘴。两只管嘴相距 429 mm，方向都是 N 34 W。管道沿这个方向伸出 4000 mm，经两个 90° 弯头返回设备。布局使用这个样本的固定坐标，未进行设备以外的碰撞检查。

```powershell
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner -Shape Nozzle -WaitForIdleSeconds 120
if ($LASTEXITCODE) { throw '先检查两库的会话和提交报告，勿重放写入' }
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Nozzle
python -B tools/e3d/test_demo_pipe.py "$root" --shape Nozzle
```

只创建写入器副本时，运行 `pwsh -NoProfile -File tools/e3d/write_demo_pipe.ps1 -Root $freshRoot -Bin $bin -Project $sample -Shape Nozzle`。这两个入口均要求新的输出目录。已有成对产物时，只需运行上面的两条 Python 命令。

### 一次主库保存和双向引用

1. writer/pipe.ops.json 中的整管请求在已核对的 ZONE 下创建 PIPE、BRAN 和九个管件。预演前后核对管道库与设备库摘要。
2. 两端的 connect_to 均使用 P1，开启 write_peer_cref。管件包括四片法兰、两片垫片、一个对焊止回阀和两个弯头。
3. 管道库 8000 从会话 1214 进入 1215，设备库 7997 从 523 进入 524。保存后立即用 writer/commit.json 检查两侧的实际会话、追加数据及双向连接。旧版两次保存结果仅作历史参考。
4. 原生侧使用 NEW PIPE、NEW BRAN、CONN PH 和 CONN PT，在另一份副本中独立保存。两侧各自另起 E3D TTY 会话，按名称查询管道、分支和管件，按引用号查询管嘴。宏用 PREC 6 DP 查询管口，导出整条 PIPE 的 RVM，再对分支和两个 NOZZ 分别执行 CHECK CE。RVM 包含管道和管件，设备管嘴的位置及连接由 Q ATT、P1 和描述符核对。

| 引用 | E3D 读回结果 |
|---|---|
| BRAN 头端 HREF | 1 号管嘴 =24381/57710 |
| BRAN 尾端 TREF | 4 号管嘴 =24381/57713 |
| 两只 NOZZ 的 CREF | /IO-N-065/B1，=24384/26732 |

### 2026-12-17 实测

| 检查 | 两侧结果 |
|---|---|
| E3D TTY 属性 | 13 个元素的完整 Q ATT 共 744 行，含 2 只设备管嘴。日志逐字节一致 |
| 连接 | 共 20 个管口。分支和两只管嘴的 CHECK CE 均为 NO DATA INCONSISTENCIES |
| 描述符与空间索引 | 13 份描述符共 834 项，分支及 9 个管件共 15 条 SPAMAP，全部一致 |
| RVM | 各 5280 字节，15 个分支子容器、24 个图元。仅 HEAD 的导出时间不同 |
| 直管净长 | 888.88、777.68、780.88、790.68、239、3905 mm，外径 73 mm |
| 接缝误差 | 最大内部误差 0.001073 mm。首尾与管嘴误差分别为 0.000619 和 0.000599 mm，均小于 0.01 mm |
| 重开前后 | writer 两库 EXPNG 分别从 2744 变为 2746、2737 变为 2739。其余字节未变。native 两库各自未变 |

RVM 仅将导出时间置零后，SHA-256 均为 `18ec5383ba83a0d5d17fac4f45ae959551595eb1eaece10097d007bac393281a`。两个垫片保留空容器，沿用阀门用例的校验。离线负例覆盖错误 HREF、TREF、CREF、管口、弯头、管段、空间索引及两侧同时出错。

两侧各自再次启动 E3D TTY，重新读取属性并导出同一条 PIPE。两次属性日志逐字节一致，归一化 RVM 哈希相同。第二次导出前后，两侧的管道库和设备库完整哈希均未变化。对保存的二次导出目录，可用 `--tty-only` 将输入换成 `"$root/reopen/native" "$root/reopen/writer"` 复核。

阀门和弯头样本也分别完成了第二次重开。两侧的属性日志和归一化 RVM 与首次导出一致，第二次导出前后的设计库完整哈希未变。

本轮离线测试拒绝了 112 组错误输入，双管嘴 40 组、阀门 38 组、弯头 21 组、直管控制样本 13 组。其中包括两侧同时出现无效引用、Deldsg 错误和 PML 报错的情形。另行验证了仅凭两侧导出文件可以复核 TTY 结果，重复指定已有报告文件会被拒绝。
