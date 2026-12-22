# 运行证据的采集、登记与复核

本轮从 992c1bc 开始，软件实现见 a165590bd747。PowerShell 采集与 Python 离线复核使用同一组原始日志样本。G1、X5 历史轨迹和设备平移共用 Python 的运行记录判定。任何一项离线通过都不增加 E3D 门的通过数。

## 一次启动能证明什么

运行证据由受控启动器的 runtime.jsonl 和对应进程号文件组成。检查器还需要本次操作约定的宏名，以及独立冻结的 core.dll 和 Core3D.dll 摘要。它只读指定文件，不打开日志里提及的路径。

| 场景 | 宏名 | 进程号与附加检查 |
|---|---|---|
| 只读预检 | read.mac | runner.pid，预检令牌、宏输出和输入摘要 |
| X5 准备批次与正式批量新建 | e3d.mac | `runner-<本轮令牌>.pid`，每轮独立，准备批次不计入正式统计 |
| X5 历史轨迹 | run.mac | runner.pid，逐轮日志与 PID 文件摘要、轮次身份 |
| X5 续写 | run.mac | tty.pid，两侧的业务会话和导出记录 |
| 设备平移 | run.mac | tty.pid，按进程号和宏内容识别重复采集 |
| 其他 G1 业务及独立单次新建 | run.mac | 清单固定的 PID 文件，核对业务会话、双库与证据来源 |

同一业务进程可对应同一操作的两份数据库结果。Windows 可以回收 PID，平移专项还核对宏文件内容。另一次新建不能借用上一次的启动记录。未带批次摘要的独立新建不能冒充批量采集，也不能与批次轮次混用。

## 文件规则

- 日志和 PID 文件使用 UTF-8，可带文件头 BOM。日志包含四行 JSON 对象，允许最后一行以换行符结束。空行、缺行和额外记录均拒绝。
- 首行 pid 必须是与 PID 文件一致的正整数。macro 必须和本场景的文件名逐字匹配。RUN.MAC、路径、布尔值、浮点数和前导零不能代替规范值。
- 中间两行各记录一个模块。module 和 sha256 为字符串。两个 DLL 可交换顺序，模块名及十六进制摘要忽略大小写。每个模块只出现一次，摘要为 64 个十六进制字符，且匹配对应冻结值。
- 末行只含 exit，值为整数字面量 0。false、0.0、-0 和附加字段均拒绝。
- 五个保留字段名必须全小写且出现在对应记录中。解码后重名或仅大小写不同的重复字段均拒绝，前三行保留不冲突的附加元数据。

## 对旧候选的处理

1. 原目录及原清单只读保留。旧版 PASS 只能作为历史参考。新版将 Python 共用判定文件及 PowerShell 采集检查脚本纳入校验器摘要。旧摘要不一致时，核验返回 BLOCKED，退出码为 2。
2. 在全新的非系统盘目录，按[逐项登记步骤](2026-12-22-g1-recording.md)重新冻结当前来源、程序、环境、输入和预检。缺少本轮合法来源时保持受阻。不要改写旧摘要、替换旧清单或把旧结果重标为本轮采集。
3. 只为满足来源与身份要求的证据重新执行导入、登记、单套复核和双环境汇总。遇到缺项或矛盾时保留原始文件，补齐或重新采集后再登记。一次拒绝不会占用场景位置。
4. 登记命令返回 0 只确认登记成功。检查候选整体状态时，PASS、FAIL、BLOCKED 的退出码分别为 0、1、2。G1 仍要求两个独立环境各 74 项，预检单独计算。

## 离线验证记录

| 检查 | 结果 |
|---|---|
| 共享输入 | 76 组，17 组接受、59 组拒绝，4 个入口各自符合预期 |
| 原始反例 | 原有 11 组反例纳入共享样本，4 个入口的判定分歧由 3 组降至 0 组 |
| 重新计算外层摘要 | 大小写冲突、宏名错误及跨场景替换被拒绝，登记失败后原清单和记录目录不变，合法记录可补交 |
| 命令行复验 | 10 次模拟调用中 9 次异常均退出 2，无 Python 异常栈。合法单项登记退出 0，候选整体仍受阻 |
| 校验器变化 | 用 992c1bc 生成模拟旧候选，新版拒绝过期校验器。新目录重新冻结的模拟单项通过，两个候选的所有文件摘要复核前后均不变 |
| Python | 写出工具 90 项、阶段工具 115 项全部通过 |
| PowerShell | 运行记录、只读预检、项目夹具、项目报告、写出门及 V2 证据共 6 组离线检查通过 |
| 状态矩阵 | 68 行、93 个已有结果的案例核对通过，未重写矩阵或豁免 |

在非系统盘隔离环境中，从仓库根目录运行下列离线回归。执行前分别设置 TEMP、TMP、TMPDIR、用户目录、缓存和日志目录，核对实际路径及可用空间。PowerShell 使用 7，Python 使用 3.12。

    python -s -B -m unittest discover -s tools/e3d -p "test_write_*.py"
    python -s -B -m unittest discover -s tools/mission -p "test_check_write_*.py"
    pwsh -NoProfile -File tools/e3d/test_write_runtime_evidence.ps1
    pwsh -NoProfile -File tools/e3d/test_x5_preflight.ps1
    pwsh -NoProfile -File tools/e3d/test_project_parity_fixtures.ps1
    pwsh -NoProfile -File tools/e3d/test_project_parity_reports.ps1
    pwsh -NoProfile -File tools/e3d/test_project_write_gate.ps1
    pwsh -NoProfile -File tools/e3d/test_v2_evidence.ps1
    pwsh -NoProfile -File tools/mission/status-matrix.ps1

本轮未运行原厂程序，也未重跑 Rust 全仓。原厂准备条件见[检查说明](2026-12-23-write-readiness.md)。历史严格对拍仍保留 PREVSP 平移 5/8、CACHID 空支管新建 15/20 和续写 3/10。后续独立推进 X5 几何解释和固定端恢复证据。
