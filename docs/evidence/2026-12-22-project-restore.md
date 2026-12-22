# 完整工程恢复与 COMM 诊断 · 2026-12-22

**本地软件复验通过，原厂 G1 仍受阻。** 运行使用重建的独立 AMS、ACP、SCB 工程，起始设备库会话 531。与原历史工程有 30 个文件摘要不同。本轮没有启动或操作原厂设计进程。

## 如何恢复

先保存原工程、完整日志、预演计划和参与库备份。使用[恢复命令](../write-integrity.md#参与库与完整工程恢复)，选择工程及证据目录之外的全新输出位置。默认导出参与库，增加 `--full-project` 可恢复包含非参与库和其他依赖文件的完整工程。该选项目前由 Rust 核心和命令行提供，绑定测试验证既有接口兼容性。

恢复只读取实际目录结构。除经过本次操作和日志身份校验的标记外，目录和文件集合均须符合预演清单，参与库用备份替代。先核对文件长度、SHA-256 和旧会话，再重新打开暂存工程。发布后复核完整清单及设计库文件身份。损坏或缺失的备份、非参与文件被改动、未知标记、输出重叠、目标已存在和状态不确定均不得触发覆盖或自动重放。

## 复验结果

| 项目 | 结果 |
|---|---|
| 断连部分提交 | 主库已发布、对端未发布，恢复 2,499 个文件，完整清单、旧会话与预演一致，原库、日志和标记不变 |
| 设备平移部分提交 | 同一中断位置恢复 2,499 个文件，未把待恢复标记带入目标，原现场不变 |
| 已发布副本 | 从断连后的已确认副本恢复，重新解析支管并读回原管嘴 CREF。重复输出、缺失依赖及额外文件均被拒绝 |
| 进程退出 | 40/40。16 未提交、6 部分提交、16 不确定、2 完整核验。16 组旧版参与库恢复通过。两次完整恢复包含在对应中断场景内 |
| 证据检查 | 阶段工具 32 项、写出证据 53 项通过。严格模式拒绝旧版无完整恢复记录、计数错误、缺行、重复、现场变动、允许重放、伪报状态 7 组输入 |
| 平移与工程 | 跨库 52/52、同库 49/49。另 5 项工程专项通过。两轮均核对同一套 2,499 个工程文件 |
| 全仓回归 | 195 组报告 1,582 通过、0 失败、44 默认忽略。7 项缺样本提前返回，实际完成 1,575 项。严格全目标 Clippy 和库文档通过，黄金值、回归种子和豁免表未变 |
| 安装兼容性 | Rust SDK 5/5、C ABI 2/2、独立安装 Python 6/6、NuGet 消费项目 3/3。231 个既有 C 接口、P/Invoke 及运行库一致。相邻库 original_id 未使用和 NuGet 缺 README 的警告保留 |

另以独立测试进程在设备平移首次发布后退出，发布版 CLI 在新目录恢复全部文件。恢复结果逐文件匹配原清单，两个旧会话分别为 532 和 1215。默认参与库导出与完整副本对应库一致，在恢复工程重新预演平移成功。原现场两个标记及日志未变，已存在目标和三类路径重叠均被拒绝。

## COMM 诊断

先复现了 2.1 固定目录返回 `CommunicationVersion`，导致预期 `DatabaseUpgradeNumber` 的断言失败。实际 2.1 安装目录保留客户端版本文本。系统库与设计库升级号仍使用原工程检查，空闲 COMM 用独立副本验证。新环境变量 `E3DIO_IDLE_COMM_DIR` 仅影响诊断测试。未指定时保留原安装目录行为。两个目录都不得自动选择 schema。

指定空闲原件后 2/2 通过，升级号 12010104，版本文本为空。将活动副本或缺失目录传入时两次均按预期失败。没有修改生产读取逻辑或清空现有 COMM。原始安装目录并未变为空闲库。

## 复算

先核验独立非系统盘临时、构建、缓存、日志和输出目录。指定 E3DIO_EQUIPMENT_MOVE_ROOT、同版 E3DIO_TEST_RECOVERY_CLI、E3DIO_SAMPLES_AMS000、E3DIO_SAMPLES_TES000、E3DIO_WRITE_FIXTURES 和 E3DIO_IDLE_COMM_DIR。中断测试的标准输出及错误必须合并为同一份 UTF-8 日志。

    cargo test --locked --offline --release --lib -- --ignored schema::tests::live_comm_ --test-threads=1
    cargo test --locked --offline --release --test project_change -- --ignored --test-threads=1
    cargo test --locked --offline --release --lib -- --exact write::project::equipment_move::interruption::interrupted_project_publication --ignored --test-threads=1 --nocapture
    python -B tools/mission/check_write_recovery.py checks/interrupt17.log --project-files 2499

最后一条命令可在交付包解压目录执行。旧日志可以不带 `--project-files` 复核参与库，但不能作为完整工程恢复证据。

## 尚未验收

两套环境均存在空闲预检阻断，检测到 5 个现存设计进程，旧受控启动器缺失。预检未通过，每套 74 项原厂比较均未运行。真实断电、介质故障、原厂重开再编辑、31 个未匹配原件、8 个缺样本入口和 1198 原始独立库仍待验证。历史 PREVSP 与 CACHID 结果见[前驱页与缓存记录](2026-12-22-write-parity-followup.md)。发布后无法确认的分支设有退出码 2，本次未在发布瞬间人为替换输出。

## 当前候选

| 对象 | 摘要或编号 |
|---|---|
| 提交基线 | `6c54f6ffcc235ad691d9caafcc16758233702e07` |
| 含采集工具源码 | `00de229d9d3810f758dea924bb2a9cb6032ad3a09f8ccbda41fc313e558f5f57` |
| 写入器 | `fe25c2e9f0bdeda9acc1b097d8074d347b0fa90b8ae459625636ed4484991e43` |
| 读取器 | `baf3d8dbfc908c6ee806c26e67b8e3224119272c560676955f922792991659a0` |
| 工程清单 | `011df339089172e6f3d8bf06729178364f6d46260c609630e1a431cc34100084` |
| 空闲 COMM | `33dfea6126b6aef107b0eab024ef0b9bcd7fbb4aa0e767b9f32b7a677c16407b` |
| 活动 COMM | `5dd0d5162cffe51a2e95b7e2994881d57d33932519dbc00d5077d778bf9461eb` |
| 主环境受阻候选 | `5297620b8d2f8ffd6632d2da13926a7fb43e115a7cedc33a662570fbaace8bc0` |
| 第二环境受阻候选 | `ee298dfc35640dd29a832bb5dd29c0792b419f2310e1790de1ffda12dabc7512` |
| 完整回归日志 | `e30f47674dc2b4df7269987c54d92c813fd203931c8ac93c36ef6670d3858e6a` |
| 中断日志 | `c929bbe197c060ac606497b63f940443978ee0ce6cb859a5d6de2b570e63235c` |
| E3d.Sdk.0.1.0.nupkg | `f9552462889cc5913950e34dc39d1449d8511ecae8329c8c937f1ccb5c7cc22a` |
| e3d_sdk-0.1.0-cp310-abi3-win_amd64.whl | `51b08680b0c622260df3168b4b625a52cd7148e44328799b84bad23af0c93839` |
| e3d_sdk_ffi.dll | `446d9fc9e33e64c52dd3e1268313c901ddf5975e6d5017a83a05de203fdd3c40` |
