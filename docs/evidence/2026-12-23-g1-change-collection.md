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

## 收录与核验

    python.exe -B tools/mission/check_write_g1.py collect-change --folder $candidate --source $capture --scenario disconnect-head --mode copy --expected-id $candidateId

`--scenario` 取 `disconnect-head`、`disconnect-tail`、`delete-branch`、`delete-pipe` 或 `move-multi`。`--mode` 取 `copy` 或 `isolated-in-place`。采集目录和候选目录不能重叠。离线核验只读预定义文件，不执行采集包内的程序或脚本。不会按回执里记录的外部路径打开数据库。

导入成功返回两个结果的关联信息。将 `rows` 中对应场景的所有字段放入待登记记录，保留真实的操作编号、会话、模块和候选身份，使用 `write_candidate.py record` 逐条登记。导入不自动登记通过。登记和异目录复核会重新验证完整原件。失败不会占用新的登记位置。内容变化时应创建新候选，禁止覆盖旧原件。

## 仍需现场验证的内容

工具核对发布日志顺序、计划内容、数据库摘要、恢复状态、运行记录及两侧输出。它无法仅凭日志证明宏执行了全部预期动作或现场设备使用了指定版本。应独立核实来源，保留目标对象的前后属性、名称和成员、空间索引及旧会话记录，并完成原厂重开、再次修改与保存后的验收。模拟清单、单机回执和测试通过数不得计入原厂业务比较。
