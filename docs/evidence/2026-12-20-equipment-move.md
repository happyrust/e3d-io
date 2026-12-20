# 整台设备平移的联动写入验收

2026-12-20，Windows x64，E3D 3.1 主环境，AMS /ALL 受控工程。基线为 write-develop 的 f50839ae，加本地未提交改动。交付程序已通过本轮原生验收流程，以下分别列出严格差异和可互操作范围。

## 结果

| 检查 | 实测 |
|---|---|
| 两库首次保存 | 7997 的 524 → 525、8000 的 1215 → 1216 均严格通过 |
| 两份工程由原生 E3D 继续编辑、保存、重开 | 三轮累计位移 100、25、0 mm，最终会话 528 和 1219 |
| 七域严格对拍 | 5/8。管道库 4/4，设备库 1/4。设备库三轮续写的 PREVSP 有差异 |
| 原生独立运行 | 共 15 次，逐次检查实际加载的 core.dll、Core3D.dll 和退出码。另有独立启动预检 |
| 连接和几何 | 24 次 CHECK CE 均无数据不一致。逐轮两侧 472 个查询属性及归一化 RVM 一致，最大接缝误差 0.000751946 mm |
| 空间和历史 | 每次读回核对 5 个对象的 9 项支管空间记录及两端管嘴映射。最终版本分别读取前三轮设备、管嘴、支管和末端弯头，共 24 次 |
| 同库矩阵 | 49 项检查通过，2、4、8 支管及回位各只增加一个会话，最终设备 POS 与初始值相符 |
| 跨库矩阵 | 52 项检查通过。2499 个输入文件逐个核对，初始输出仅 7997 和 8000 改变 |
| 离线证据反例 | 25 组缺失、调换及损坏证据全部拒绝，复核未损坏对照 |
| 原有工程八例 | 8/8。包含一例普通批次和七例支管及连接写入 |

项目由冻结的 AMS 工程、ACP 与 SCB 的相关本地输入组成。先在隔离源内按 tools/e3d/pipe_equipment.json 建立 /IO-EQUIP-065/B1，再从同一基线独立执行 E3D 宏与 Rust 工程导出。样本 MDB 另有两个未挂载的非本次选型目录，未把这些目录或其他工程视为已验收。原始冻结清单 575/575、补充来源 49/49 及独立源 2499/2499 均在运行后复核一致。

首次操作把设备 24381/57737 上移 50 mm。设备树有 91 个对象，含 3 个 SUBE 和 8 个 NOZZ。24381/57801 的 P1 与支管 24384/26732 尾端一起上移，E4 同步平移。第 4 个直段从 1576.8 mm 变为 1526.8 mm，全部 5 段均保留 13245/838807。记录的空间重算对象数为 60 和 5。首次原生保存的三只 SUBE 缓存为 1、2、1，随后依次为 2、3、2，3、4、3，4、5、4。未更改豁免表。

## 三次严格差异

| 设备库业务会话 | 原生侧上一页 | 写入侧上一页 |
|---|---:|---:|
| 526 | 38638 | 38635 |
| 527 | 38686 | 38683 |
| 528 | 38733 | 38730 |

各指针均等于本侧前一轮的会话页，历史提取独立通过。逐页检查首次操作可见原生侧在业务数据页之前有一条三页 CLAIM 路径，保存后还有释放占用所需的 CLAIM 页。离线写入侧未模拟原生登录占用。两边首次数据、索引和空间树的页数均为 4、5 和 32，首个业务会话的页号差 3。session 第 1 个字不在豁免范围，三轮严格结果仍为失败。本次判定为该样本可继续编辑和回位，不能据此断言全库逐字一致。

## 拒绝与恢复

- 首端、尾端、沿轴零弯头、平面外两弯头、无可用弯头、反向跨度和短管均经过预演检查。实测 99.99 mm、100 mm、100.0000005 mm 被拒绝，100.01 mm 允许。仅适用本次 DN65 的 /UAC1/CPP00124:P,65。
- 在可丢弃副本中分别改坏 HREF、TREF、TDIR、TBOR、TCON、LSTU、TPOS，并单独移走 DESI 6003。各项均被拒绝。普通 apply 与 project-apply 的已连接位置、姿态、改挂、删除与描述编辑分开验证。
- 检查预演与发布版本不一致、并发写者、目标重名、重复提交、损坏备份、依赖改变、截断日志、重新计算校验链的矛盾内容、只发布主库和缺最后确认。未发布为 not_committed，仅主库为 partial，缺交付确认或无法判定为 indeterminate。未执行自动重放。页 1 与页 0 的同步错误通过故障注入检查。
- 同库多支管、首端与双弯头为软件验证，原生四轮覆盖一根跨库支管的尾端单弯头。没有对正式工程、并行外部直读、任意目录或其他 E3D 构建作通过声明。

## 构建和复核

构建期间工作区有并行修改。压缩包中的两个程序均来自同一次固定构建，与原生预检及对照的摘要相同。 此后重新构建的版本通过了独立工程和发布模式回归。另一个设计会话占用原生环境，未把较新构建计为本次原生通过，也未替换交付程序。

- e3d-write.exe SHA-256 为 57d99f803be636bd703ee1e82e27435ed6797810cb486c17e4f98bbbed4fd410
- e3d-descriptor.exe SHA-256 为 7a35893115b8c09cd3dd121139b323fa0a514dce2889ef670f0211b46d57154d
- 正常构建全量测试为 1496 通过、0 失败、39 忽略。发布模式全量测试为 1501 通过、0 失败、39 忽略。两轮分别统计。受控 AMS 专项和集合专项另跑，集合覆盖 12 库、527 个集合、2352 个键。
- 测试框架中另有 7 个因外部输入缺失而提前返回的测试，涉及 6 份 Draft 输入和 SPAMAP 4-20。RefNo 与 WORLD 全库检查均覆盖 1867 个库和 35618249 个元素。
- e3d-model 通过，SDK 和 Studio 在校对过源码的独立目录及锁文件下通过。gen-model 的 aios-database 在本地 plant-mbd 492f58a 上因缺少 preview_equipment 编译失败。仅对该次检查使用独立的 b277150 依赖后通过，未改写下游仓库或锁文件。

## 复跑

解压交付包后，执行 Python 3.12 的 python -B verify.py 即可复算清单、原生对照与关键恢复结论。完整证据且全部严格通过退出 0，完整但有严格差异退出 1，缺失或损坏退出 2。当前样本预期为 1。离线复算不会按文件中保存的路径打开原工程。单独执行 python -B tools/e3d/test_equipment_move_evidence.py evidence/native 可验证 25 个反例。

具备工程输入时，在已核验的非系统盘临时环境内从仓库根目录运行以下命令。$source 指向已建立样本支管的独立工程父目录，$sample 为冻结 AvevaMarineSample 文件夹，$work 为新建的独立工作目录。每次使用新目录。原生复验必须使用独立受控启动器和与两程序对应的预检，不在包内提供登录凭据或启动器。

~~~powershell
python -B tools/e3d/test_equipment_move.py --bin $bin --source $source --out "$work\cross" --clean
python -B tools/e3d/test_equipment_move.py --bin $bin --source $source --out "$work\same" --multi-from-frozen $sample --clean
$env:E3DIO_EQUIPMENT_MOVE_ROOT = $source
cargo test --release --locked --offline --test project_equipment_move -- --ignored --test-threads=1
$nativeParams = @{Source=$source;Project=$sample;Root="$work\native-pair";Bin=$bin;Runner=$guardedRunner;InstallDir=$install;Preflight=$preflight;IsolatedCrashReporting=$true}
& .\tools\e3d\verify_equipment_move.ps1 @nativeParams
python -B tools/e3d/verify_equipment_move_evidence.py "$work\native-pair"
~~~

[操作与恢复说明](../equipment-move.md)给出实际的预演、提交、导出及只读核对命令。
