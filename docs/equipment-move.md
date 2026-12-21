# E3D 3.1 整台设备平移与支管联动

在专用的本地工程父目录中，指定一个 EQUI 和世界坐标增量。先预演，核对受影响的设备、管嘴、支管、弯头、管段和参与库，再选择提交或导出。常规 project-move-commit 仅允许设备和全部相关支管在同一个 DESI 库。跨库时优先发布独立副本。显式的 project-move-commit-multi 用于隔离工程的跨库原地验收，必须保留各库备份和日志。

## 使用前

- 预演和执行均使用最新会话，启用字典、必需的空间检查及双向连接校验。指定项目代码或项目文件夹、MDB 和 E3D 3.1 schema。schema 目录需包含配套的本地二进制描述文件，交付包不分发厂商安装文件。
- 项目根应只包含所选 MDB 实际绑定的工程文件夹。AMS 示例需要 AvevaMarineSample、AvevaCatalogue、SCB。把状态目录、导出目标及 schema 放在源工程之外。禁止网络路径、重解析点、硬链接库、多分卷、残留待处理标记及夹带无关目录。整个工程树都会参与快照校验，预演后即使无关文件改变也需重新预演。
- 示例使用隔离测试目录，所有生成文件及临时目录均放在非系统盘。正式单库操作前让其他写入程序退出，读者使用独立快照，并为完整备份和新增页留足空间。跨库需再预留整份工程的空间。预演结果列出 backup_bytes、copy_bytes 和各库 append_pages。
- 只在已授权的目标上执行。生产读写权限、原厂登录和在线多人 CLAIM 管理仍由现场负责。预演文件与日志的摘要用于发现修改，不提供签名认证。

## PowerShell 示例

下例假定已有经过隔离核验的测试目录，且 TEMP、TMP、TMPDIR 及工具缓存已在当前进程指向可写的非系统盘。先核对 [IO.Path]::GetTempPath() 和实际目录，避免映射回系统盘。输入是已经建立 /IO-EQUIP-065/B1 的完整 AMS 工程父目录。

~~~powershell
$bin = 'E:\E3DTools\bin'
$source = 'D:\CodexTests\e3d-io\move-demo\source'
$state = 'E:\CodexTests\e3d-io\move-demo\state'
$dest = 'D:\CodexTests\e3d-io\move-demo\moved'
$schema = 'D:\work\plant-code\old\vendor\e3d-io\schema\e3d31'
$writer = Join-Path $bin 'e3d-write.exe'
$reader = Join-Path $bin 'e3d-descriptor.exe'

$argsMove = @('project-move-preview','--root',$source,'--project','AMS',
    '--mdb','/ALL','--target','24381/57737','--delta-mm','0 0 50',
    '--schema',$schema,'--state-dir',$state)
$p = & $writer @argsMove | ConvertFrom-Json
if ($LASTEXITCODE -or $p.status -ne 'previewed') { throw $p.reason }
$p.databases | Select-Object dbno, previous, written, append_pages, spatial_pages
$p.databases.branches | Select-Object branch, nozzle, end, elbows, spans_after_mm
~~~

复核 $p.equipment、$p.delta_mm、$p.in_place 和分支清单。可在预演时附加 --user 与 --comment 指定业务会话署名和说明。默认署名为 e3dio，默认说明为 equipment translation。提交时不可覆盖它们。

~~~powershell
if ($p.in_place) {
    $c = & $writer project-move-commit --root $source --plan $p.plan | ConvertFrom-Json
    $checkRoot = $source
} else {
    $c = & $writer project-move-copy --root $source --plan $p.plan --output $dest | ConvertFrom-Json
    $checkRoot = $dest
}
if ($LASTEXITCODE -or $c.status -ne 'verified') {
    $c | ConvertTo-Json -Depth 8
    throw '停止写入，保留计划、日志、备份及可能的临时工程'
}
& $reader verify-recovery --root $checkRoot --journal $c.journal --schema $schema
if ($LASTEXITCODE) { throw '核验未通过，请保留现场' }
~~~

单库也可指定 project-move-copy 输出独立工程。导出只接受不存在的新目录，父目录须已存在。正式数据不应放入示例测试目录。缺少其他项目的原始挂载时，先准备对应完整输入，避免把预演不完整的目录用作写入目标。

## 计算和拒绝条件

1. 从 ZONE 的世界坐标系把增量转换到设备局部坐标，只修改整台设备的 POS。遍历实际成员，检查属主、类型、循环、重复和存储布局。保留 SUBE、基本体、管嘴的局部坐标、姿态和成员顺序。对受影响 SUBE 的 CACHID 去重，每个仅升一次。SPAMAP 的派生槽改动不单独刷新其 CLAIM。
2. 扫描 MDB 声明的每个 DESI 库的 BRAN，独立核对 HREF、TREF、管嘴 CREF 和可用的反向表。验证移动端和有连接的固定端的实际 P1、方向、口径和连接类型。缺少设计库、单向引用、多个连接争用管嘴、同支管两端都在移动设备上、外接弯头或方向不兼容时拒绝不安全的平移。
3. 先尝试仅改变直段。必要时沿端部自由 ELBO 的实际 P 点轴求解，最多平移相邻两只。不得增删、旋转或自动改选管件。验证完整管路的实际 P 点、管段、到达和离开端口以及保留的 HSTU、LSTU。位置容差 0.01 mm，方向容差 1e-6，口径容差 0.001 mm。
4. 发生变化的直管只接受实测过的 /UAC1/CPP00124:P,65 且口径为 65 mm。长度必须大于 100 mm，边界内再保留 1e-6 mm 浮点余量。此规则不推广到其他目录规格。未变直段不套用这个新长度门槛。
5. 通用 apply 和 project-apply 批次遇到已连接管嘴，拒绝直接改其设备、SUBE 或管嘴的位置、姿态、改挂或删除。正常描述修改仍可使用。低层 Transaction API 用于实现和受控操作，不提供工程级联动保证。

## 提交和恢复

预演只写独立的小型库副本并删除它们。提交锁定数据库，重新检查文件身份、全工程清单、schema、会话与连接集，先发布经核对的完整备份，再重新暂存并比对计划。按 [ADR-0003](adr/0003-page-1-in-place-bucket-write.md) 在页 1 需要变化时先写入并同步，再写页 0 并同步。跨库操作按 DBNO 升序加锁，按设备库优先、其余 DBNO 升序提交。新副本流程在独立暂存工程中执行，显式跨库原地流程直接发布各库。副本流程在所有参与库核验后，以禁止覆盖的方式改名并复核最终工程，记录 copy_published。此流程不提供多库原地原子提交。

状态目录中每次操作各占一个目录。保留 move-摘要.json、journal.jsonl、backup-库号.db 和全部未完成标记。预演计划一旦开始写入日志，不能再次执行。提交命令成功退出 0，输入拒绝退出 1，结果未确定或计划已尝试退出 2。后一种情形根据返回的 journal 和 operation_id 先只读检查。verify-recovery 仅在 verified 时退出 0，其他结果退出 2，均禁止自动重放。

| 核验结果 | 处理 |
|---|---|
| verified | 已核实指定根下的文件、前像、发布记录、业务关系及最终确认。先保存核验结果，再用 E3D 打开工程。 |
| not_committed | 参与库仍与前像相符。保留证据，人工核对失败原因和标记。 |
| partial | 仅部分库已发布。保留隔离目录，禁止将其作为完整工程或自动补写其他库。 |
| indeterminate | 日志、文件、目标目录、依赖或最终确认无法互相印证。保留现场，人工评估。 |

恢复核验以调用者给定的工程根为边界。禁止跟随日志中的绝对数据库路径。复制发布中断时，核验指向日志中实际暂存根或已放置的最终目录。核验发现备份损坏、历史会话不符或缺失最终确认时不会擅自修复。原厂重开可能改变 EXPNG、CLAIM 或新增会话，历史回执对应发布瞬间的文件，不作为当前版本的证明。

## Rust 接口

~~~rust
use e3d_io::mdb::DesignTarget;
use e3d_io::write::{ProjectContext, ProjectOpenConfig, ProjectWriteError};
use e3d_io::write::project::verify_equipment_move;
use std::path::Path;

fn move_copy(root: &Path, schema: &Path, state: &Path, out: &Path)
    -> Result<(), ProjectWriteError>
{
    let cfg = ProjectOpenConfig::new(vec![root.into()], "AMS", "/ALL", schema);
    let target = DesignTarget::parse("24381/57737")
        .map_err(ProjectWriteError::InvalidMove)?;
    let plan = ProjectContext::preview_equipment_move(
        &cfg, &target, [0.0, 0.0, 50.0], state,
    )?;
    let result = ProjectContext::export_equipment_move_copy(root, &plan.path, out)?;
    let journal = result["journal"].as_str().ok_or_else(||
        ProjectWriteError::InvalidMove("missing journal".into()))?;
    let verified = verify_equipment_move(out, Path::new(journal), Some(schema))?;
    if verified["status"] != "verified" {
        return Err(ProjectWriteError::InvalidMove("inspect recovery".into()));
    }
    Ok(())
}
~~~

同库原地提交使用 ProjectContext::commit_equipment_move(root, &plan.path)。自定义署名使用 preview_equipment_move_with_session。详见[真实工程验证与未通过项](evidence/2026-12-20-equipment-move.md)。本期未覆盖整台旋转、自动布管、全厂碰撞检查、GUI、正式跨库原地写入及 E3D 2.1 写入。

[本轮原生续写、首存复核和中断补读说明](evidence/2026-12-21-equipment-move-readback.md)。
