# G1 首尾偏移与换向的专项原件

每套环境有 4 项偏移和 12 项换向比较。首端和尾端分别运行。偏移要核对 7997 和 8000 两个库。换向保留创建、转向、改回三个步骤，每步各有两份库比较。原厂执行前按 [G1 登记说明](2026-12-22-g1-recording.md) 在非系统盘完成隔离预检并冻结新候选。旧候选不可手改版本或摘要后沿用。

## 现场采集

先验证受控启动器、授权、工作目录与错误归档。使用独立工程副本。两个采集脚本都要提供 `-Preflight` 和 `-PreflightProject`。它们会保存预检的五个文件摘要，运行日志必须记录实际进程、两个已加载模块和退出状态。未指定预检的旧采集可以单独检查，不能登记为 G1 通过。

| 场景 | 采集脚本 | 导入参数 | 独立启动次数 | 两库结果数 |
| --- | --- | --- | ---: | ---: |
| 首端或尾端偏移 | `verify_reconnect.ps1` | `--kind reconnect --end head-offset` 或 `tail-offset` | 3 | 2 |
| 首端或尾端换向与还原 | `verify_turn.ps1` | `--kind reorient --end head` 或 `tail` | 9 | 6 |

## 离线导入与登记

从仓库根目录执行。`$folder` 为冻结的单环境候选，`$source` 为该场景的原始输出根目录。`$expectedId` 使用冻结时在候选之外保存的摘要。导入器仅复制预定义的专项文件，不运行原件中的命令，也不跟随记录中写出的外部路径。

    python.exe -B tools/mission/check_write_g1.py collect-route --folder $folder --source $source --kind reorient --end head --expected-id $expectedId

导入器校验预检摘要、每次启动和执行宏、步骤、两库输入及会话，调用对应的 `compare_reconnect.py` 或 `compare_turn.py` 重新检查原件。导出、空间索引、CHECK CE、管嘴状态、几何和回执必须满足专项程序的原有判据。缺少文件、混用启动记录、比较文件或工程目录不符时会拒绝导入。采集程序输出的说明性 `comparison.json` 不能替代原件。

导入成功后，返回的 `rows` 以完整场景名为键。逐条复制对应的 `route_sha256`、`dbno`、`session`、`comparison`、`runtime_log` 和 `pid_file` 到结果记录，按原流程附上真实候选及工程验收信息，使用 `write_candidate.py record` 登记。导入本身不登记通过。复验时重新读取整个批次，缓存仅在一次检查中有效。拒绝后清单和结果位置保持原状。已经发布的候选原件不得覆盖，变更原件应重新采集到独立目录。

## 验收边界

`tools/mission/test_check_write_g1.py` 使用合成清单检查登记行为，使用未替换的专项校验器拒绝损坏的模拟原件。测试不会运行原厂程序，也不提供现场通过数。两套原厂各 74 项仍需独立采集验收。
