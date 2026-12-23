# 多支管联动、改接和跨库恢复验收

本地分支 write-develop，开发起点 9525c8591f68，代码提交 2a3e61f44c48。本轮只操作非系统盘的独立工程。正式工程尚未获准写入。

## 改动与复现

原工程日志只能确认引用，改接几何和空间表没有持久记录。新版将改接前的支管、成员和选型写入日志，用前后会话复核。重新计算日志链后替换口径、连接码、管材、弯头位置或空间明细，仍会被拒绝。没有可靠证据的第三库固定端不能确认完整恢复。

目录保护覆盖本次 MDB 挂载的 24 份目录。将 5053 库替换为内容完全相同的另一文件，旧计划在发布前被拒绝，工作副本清单未改变，也未生成发布日志。新预演可正常提交。

同步更改历史记录、重算结果和空间表时，旧版会接受错误外径或错误端点。现在先对照预演的管材、外径和实际端面，再算六个边界。换成已挂载目录的错误 SPRE、引用设计库或改变目录次序都会被拒绝。

## 本地验收结果

| 范围 | 结果 |
| --- | --- |
| Rust Release | 197 组，实际通过 1,611 项，零失败。运行器另报 7 项因缺输入而跳过。默认忽略 54 项，其中单独执行的 16 项通过 |
| Python 与 PowerShell | 阶段工具 139 项，写入工具 116 项。另有 76 个离线运行控制及状态矩阵检查 |
| 工程实写 | 两种发布方式覆盖首尾断连、删除整管、删除支管和设备平移。10 例共 264 份对象记录。追加双弯头、首端和轴向 3 例，合计 13 例、561 份对象记录 |
| 设备联动 | 同库原矩阵 53 项，跨库原矩阵 52 项。2、4、8 条首尾混合支管在同库与跨库各执行 21 项，复杂几何 30 项，合计 261 个检查点 |
| 证据反例 | 两种模式分别对历史和新会话的五个管段、六个边界做正反向修改，240 次全部拒绝。同步改变外径、端面和对应空间记录的另 6 个反例全部拒绝 |
| 连接与恢复 | 9 个并发测试含 57 个连接故障场景。40 个中断切点，12 个存储故障场景，另在两种操作的恢复目录刚发布时中止子进程 |
| SDK 与 C ABI | SDK 48 项默认通过、补测 2 项通过。S03、S04 原始对照失败的 15 处差异与上轮一致。1214 本地补充对照 13 项通过。C ABI 10 项通过，头文件无变化 |

以上口径有交叉，不能相加为独立案例数。六份 DRAFT 输入及 SPAMAP BOX 对照缺失。所需独立旋转样本未取得。原始黄金文件及七域比较规则保持不变。

## 工程与恢复边界

累计移动 50、100、25、0 毫米。按每条支管检查 HREF、TREF、CREF、成员顺序、管段及空间表。每次保存各参与库只增加一个会话。第一条可求解、第二条缺少末端弯头时整批拒绝。双弯头、首端及轴向移动分别往返。15°、30°、45°、90° 与另一层旋转的组合仅做求解器测试。当前 DN65 案例的改变管段须大于 100 毫米，此值不能推广至其他目录。

40 个中断点按预期得到 16 次未提交、6 次部分提交、16 次无法确认、2 次完整核实。12 个存储故障中未提交、部分提交、无法确认各 4 次。断连和平移的完整恢复各匹配 503 个文件。恢复再次中断时，重复使用已占目录被拒绝，另选新目录后两个库均匹配备份。

主库加三个对端的检查使用本地临时库和逐条日志前缀。第二个对端同步失败时，主库和首个对端保留已提交结果，第三个对端回滚。跨库仍非原子。未做物理断电、真实介质故障或四库原厂并发实验。

## 复验入口

在非系统盘准备唯一临时目录，把 TEMP、TMP、TMPDIR、用户目录、缓存、构建和输出全指向已核实的非系统盘位置。准备好独立的 AMS、ACP、SCB 和样本，使用锁定依赖的 Release 二进制。每条矩阵命令须使用新输出目录。

    cargo test --release --locked --offline --no-fail-fast -- --nocapture --test-threads=1
    python.exe -I -B tools/ci/write_tests.py evidence
    python.exe -I -B tools/ci/write_tests.py connections
    python.exe -B tools/e3d/test_linked_move_matrix.py --source $prepared --bin $bin --out $new --geometry --clean
    python.exe -B tools/e3d/test_linked_move_matrix.py --source $prepared --frozen $rawAMS --bin $bin --out $newCross --count 8 --clean
    python.exe -B tools/e3d/test_linked_move_matrix.py --source $prepared --frozen $rawAMS --bin $bin --out $newSame --count 8 --same-db --clean
    python.exe -I -B tools/mission/check_write_recovery.py $interruptLog --storage-log $storageLog --project-manifest $beforeManifest

将 --count 分别设为 2、4、8。$rawAMS 指向含 ams000 的独立 AvevaMarineSample 目录。$prepared 为包含 /IO-EQUIP-065/B1 的独立三工程根。运行中断测试前设置 E3DIO_EQUIPMENT_MOVE_ROOT、E3DIO_TEST_RECOVERY_CLI，分别单独执行库测试 interrupted_project_publication 与 publication_storage_faults。保留日志原字节，逐文件核实后清理副本。

## 外部验收状态

本地 X5 两组会话 243 至 248 的 CACHID 均为 1、1、1、2、3、3。原始路线在 246 断连，对照路线的轴向距离为 2,105 毫米。真实原厂差异仍未消除。PREVSP 平移历史为 5/8，CACHID 空支管新建为 15/20，续写为 3/10。

7997 库当前为 531，缺历史起点 523。8000 库为 1214，缺 1198 原件。还缺受控启动器和独立摘要、非系统盘 Windows 错误归档、X5 普通组及非 1 变体的独立准备工程和证明。两套原厂各 74 项均未启动。新增八支管交替编辑及双弯头实测需单独登记。详见[现场准备](2026-12-23-write-readiness.md)和[采集步骤](2026-12-23-g1-change-collection.md)。

## 本地代码提交

- 17cc8bbefb46 按原会话核对改接日志中的接口、选型、弯头与空间变化
- 38da66200b4c 锁定设备移动的目录身份、管材外径和管段端点
- fd95c803211a 对照预演复核目录顺序、弯头规格和管段端面
- 587ead4caef2 验证同库和跨库混合支管连续移动、双弯头回位与整批拒写
- 2a3e61f44c48 覆盖多对端部分提交和恢复发布后再次中断
