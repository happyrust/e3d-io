# AMS DN65：真实 E3D TTY 写后读回

**2026-12-28 已完成两批普通 TTY 验证。** 一批重开归档写后状态，一批从新副本执行建管、改接与改回后再独立重开。每批 9 步、987 项请求与参考值 / 磁盘 / 原厂 PML 核对均一致，35 次 CHECK CE 均无数据不一致。两批没有合并计数。这里验证的是指定管线，不是全工程、G1 或生产验收。

下表是首次完成验收的本地记录。版本候选使用新编译程序另作验证，见[发布说明](../../CHANGELOG.md)。工程、会话快照及带本机路径的日志不随 Git 分发。

## 写入和查询结果

AMS /ALL 中，PIPE /IO-EQUIP-065 是 24384/26731，支管 /IO-EQUIP-065/B1 是 24384/26732。表中管嘴省略前缀 24381/。两只在用管嘴的 CREF 都反指支管，断开的旧管嘴为 Nulref。4 次改回后，初始 8 个对象的所有被测字段均与建管后相同。

| 本轮操作 | 8000 / 7997 | 首 HREF | 尾 TREF | 已清空 CREF | TTY PID | 一致项 | CHECK CE |
|---|---|---|---|---|---:|---:|---:|
| create | 1215 / 532 | 57710 | 57801 | 无 | 17380 | 107 | 3 |
| tail | 1216 / 533 | 57710 | 57803 | 57801 | 51828 | 110 | 4 |
| tail-return | 1217 / 534 | 57710 | 57801 | 57803 | 32176 | 110 | 4 |
| head | 1218 / 535 | 57712 | 57801 | 57710 | 27724 | 110 | 4 |
| head-return | 1219 / 536 | 57710 | 57801 | 57712 | 59684 | 110 | 4 |
| tail-offset | 1220 / 537 | 57710 | 57802 | 57801 | 68052 | 110 | 4 |
| tail-offset-return | 1221 / 538 | 57710 | 57801 | 57802 | 52420 | 110 | 4 |
| head-offset | 1222 / 539 | 57711 | 57801 | 57710 | 29500 | 110 | 4 |
| head-offset-return | 1223 / 540 | 57710 | 57801 | 57711 | 27992 | 110 | 4 |

- 新副本从 8000/1214 和 7997/531 开始。用配套 e3d-write.exe 执行 9 次 project-apply。每次预演前后两个库的文件摘要相同，正式保存后按回执和 journal 分别执行 verify-recovery。读取器立即检查写后记录、位置、方向、成员顺序、规格和端口。保留九份差异页合计 171,314 字节，未备份整个项目。正式计数不含一次因校验程序误判 journal 路径而中止的独立准备尝试。
- 本轮写入时间为数据库本地时间 12:27:36 至 12:28:46。归档批次为前一天，尽管会话号一样，两批操作 ID、会话时间和查询标记不同。恢复后先核对写后整库摘要，再按[会话页](2026-12-28-pml-session.md)确认保存时间、保存人和备注。数据库对应 8000 MASTER/DESIN、7997 MASTER/HVAC。
- 每步新开 Design，使用项目设置、宏路径和成对的 PID 启动与退出记录确认 TTY 执行完成。只读查询包括 Q PROJ、Q MDB、两库 Q SESSION、Q REFNO、Q OWNER、Q ATT、Q MEM、10 个 P 点及支管和涉及管嘴的 CHECK CE。专用进程宏以 FINISH 结束，不执行 SAVEWORK。
- 每批原厂 Q ATT 返回 4,432 行，即建管 472 行、八次编辑各 495 行。这是完整性检查，不重复计为业务字段。每个向量或有序列表算一项。144 个位置向量的磁盘值与原厂显示值最大距离约 5.96×10⁻⁷ mm，原容差为 0.000003 mm。方向和角度向量容差仍是 10⁻⁸，其余字段精确匹配。
- 从原始日志重新解析后，逐项核对了保存的结果。每批另在内存中修改原始日志，36 处字段变更均定位到具体对象和字段，58 份错误或串用日志均被拒绝。未改动原件。

## 为什么是 17 个输入

[磁盘重建](../../tools/e3d/pml_snapshot.py)用原清单中的 16 个文件。原厂 TTY 另加一份独立的 ams5100_0001 字典（169,984 字节）。缺字典时 PIPE / BRAN / ELBO 的 Q ATT 行数为 59 / 85 / 56，加入该字典后恢复为 79 / 107 / 60。没有缩减原解析器的完整性要求。源文件可为只读安装输入，绝不把硬链接接入临时工程。

在可写副本上，单纯登录也可令 amssys 保存 Saving Meta Data. 并更新其他依赖的 EXPNG。把所有文件设成只读并不可行：两个将 amscom 一并设只读的诊断进程异常退出，另一次将两个业务库设只读虽退出 0，却没有业务日志。这些尝试都不计入结果。最终配置只在隔离工程中允许：

- 8000、7997 可供 Design 打开。每次重开前后对照整个文件，页零字 95（EXPNG）之外的字节必须完全相同，计数不可倒退。
- amscom 为单次登录的通信副本。只在该样本观测到的页 52、89、119 的指定字位置允许差异；记录前后摘要和字位置。下一步重新复制该文件，不把登录状态带过去。该规则不是任意项目的通用豁免。
- 其余 14 个输入，包括 amssys、字典、项目设置和其他依赖，均使用只读副本并检查摘要。批次共用隔离工程，逐步重建两个业务库。原始 17 个文件复查不变。

## 在普通 TTY 上复验

使用本仓库的 [check_pml_tty.py](../../tools/e3d/check_pml_tty.py)、[比较器](../../tools/e3d/pml_return.py)和 schema/e3d31。不要从旧包加载脚本。PowerShell 7、Python 3.12，新进程的临时、用户、日志和缓存目录先按[环境说明](2026-12-28-pml-probe.md)设置到已核实的非系统盘独立目录。$work 须为本轮独立可写目录，不得有链接或盘符映射，确认 GetTempPath 与设置相符，预留足够空间。勿将原工程传给 Design。

这里的 --allow-system-wer 仅允许 Windows 自己的标准错误报告目录在系统盘。它不更改系统设置、不读取登录参数的内容用于验证许可，也不改变 G1 的检查。可写工程、导出日志、缓存和 des.exe 转储仍在非系统盘。使用已核对的 gen-model 入口和匹配的 E3D 3.1 安装，不要求 G1 启动器。原数据包 SHA-256 为 8f07636a7b0a69bf63138b3868ebd3a92eeed3ad625f333588d89db33724cc16。

~~~powershell
# 工作目录为当前仓库。$work 及进程环境须先按上文准备。
$kit = $env:E3DIO_TRUSTED_KIT
$ams = $env:E3DIO_AMS_SOURCE
$schema = Join-Path $PWD 'schema\e3d31'
$tty = Join-Path $PWD 'tools\e3d\check_pml_tty.py'
$entry = $env:E3DIO_TTY_BAT
$install = $env:E3DIO_DESIGN_INSTALL
$batch = $env:E3DIO_CAPTURE_BUNDLE
# $kit 须含匹配的读取器 bin；$batch 须含同次保存的差异页和回执。二者均由测试方自行准备。
python -I -S -B -X utf8 $tty run --allow-system-wer --case all --bundle $batch --source $ams --bin "$kit\bin" --schema $schema --entry $entry --install $install --out "$work\observed"
~~~

--case 换成 create 或表中的某一步可单独验证。每步目录有实际执行的 run.mac、attributes.log、仅保留工程与退出行的 driver.json、host.json、states.json 和 result.json。看 comparison 和 mismatches，不能只看进程是否返回 0。run 成功退出 0，字段不一致退出 1，主机不满足条件、日志损坏或读后状态不符合预期退出 2。按首个不一致停止。工具只重开已有写后状态；新建写入批次时，每次 project-apply 后立即使用 [disk 命令](2026-12-27-pml-readback.md)保存操作、提交日志、实读值及差异页。

## 已有会话或人工回传

在独立会话已打开**同一写后副本**，且没有其他 ALPHA LOG 任务时，按下面命令生成一个新查询并执行打印的宏路径。它设置 6 位显示精度并切换当前对象，不含 FINISH、SAVEWORK 或 OVER。每个查询仅用一次，不在同一数据状态下连续跑九个宏。

~~~powershell
$case = 'create'
$query = Join-Path $work "query-$case"
python -I -S -B -X utf8 $tty prepare --case $case --bundle $batch --out $query
# 在对应写后副本执行 $M "打印的宏路径" 后比较
python -I -S -B -X utf8 $tty compare --case $case --bundle $batch --prepared $query --out "$work\review"
~~~

可用 --log 指定回传的原始 attributes.log。没有现成写后副本时，prepare 后改用下列命令。session 会提示临时工程和宏路径，不自动启动、附加或关闭 Design。关闭该独立会话后再回车。无法确认进程已退出时保留副本并报告路径。

~~~powershell
python -I -S -B -X utf8 $tty session --case $case --bundle $batch --source $ams --bin "$kit\bin" --schema $schema --prepared $query --out "$work\session-review"
~~~

人工回传的 MATCH 表示值一致，来源仍是 UNVERIFIED，按约定退出 2，不冒充自动运行。原厂实测以上述普通 TTY 批次为准。无需回传整个工程、账号或凭据。结束时仅保留必要的交付证据，按归属清理临时文件。
