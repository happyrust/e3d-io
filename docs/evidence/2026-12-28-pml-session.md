# AMS DN65：用实际会话记录核对 Q SESSION

**结论：上轮归档的两个库共 18 个写后会话页均已验证。本轮没有启动 Design，原厂 PML 仍为 NOT_RUN。** 没有重放写入、恢复整库或备份整个工程。时间、保存人和备注是日志来源的检查条件，不重复计入 987 个业务字段。

## 为什么不能只看会话号

仓库保存的 [原厂 Q SESSION 输出](assets/2026-10-05-s6b/regression/tty-logs/70_sessions.log) 中，8000 的 656 是 2026-10-05 21:49，由 e3dio 保存，备注为中文写入测试。另一份 AMS 数据库同号会话是 2026-10-23 13:06 的设备移动。它们不是同一次写入。修改前只改日志里的时分、保存人或备注，三种输入都会返回 MATCH。

[会话读取](../../tools/e3d/pml_session.py)从提交日志中取得每个库的原末页、新末页和会话页地址。直接读库时读取本次追加区；离线时从 post-write.zip 中提取同一段。先验证追加页连续且与 journal 记录的 SHA-256 一致，再按[会话页布局](../../src/session/mod.rs)核对页类型、前驱、会话号和末页，解码 DATE、USER 和 DESC。绝不使用回传日志或写入器报告中的描述填充预期值。

- 对 8000、7997 分别核对 PML 的本地年月日、时分、保存人和完整备注。按数据库本地时间比较，不做本机时区转换。原厂输出不含秒，秒数仅保留在磁盘记录中。
- 两个库的会话号、目标对象、查询顺序、运行标记、实际加载的模块和读前读后文件检查仍保留。时间到分钟相同也不能独立证明是同一次写入。
- 本工具针对当前 AMS DN65 样本的 UTF-8 会话文本及英文月份格式。遇到未知格式应保留原始日志，停止核对，不把格式错误记为通过。

## 只读复查

使用 PowerShell 7 和 Python 3.12。先按[环境说明](2026-12-28-pml-probe.md)把临时目录、用户目录及缓存设到已核实的非系统盘独立位置。以下命令在本仓库根目录执行。$bundle 是已校验、已解压的九步数据目录。必须使用本仓库更新后的脚本，不要直接使用旧包里的脚本。

~~~powershell
python -I -S -B -X utf8 tools/e3d/check_pml_readback.py sessions --bundle $bundle
python -I -S -B -X utf8 tools/e3d/check_pml_readback.py sessions --bundle $bundle --case tail
python -I -S -B -X utf8 -m unittest discover -s tools/e3d -p 'test_write_pml*.py'
~~~

sessions 输出 JSON 到标准输出；无需可执行读取器或工程。完整输入要求 9 步按提交顺序连续且有 18 条会话，单步只返回 2 条。退出 0 只表示归档检查通过。缺失、跨批或损坏的证据退出 2。该命令不证明整库未改变；重建后的整文件摘要与读取器会话另由 recheck 或 capture 复核。

## 实际归档结果

输入包 SHA-256：8f07636a7b0a69bf63138b3868ebd3a92eeed3ad625f333588d89db33724cc16。以下时间均为 2026-12-27 数据库本地时间。两库在每步分别实读到相同的时间和保存人 e3dio。

| 操作 | 8000 | 7997 | 保存时间 | 备注 |
|---|---:|---:|---|---|
| create | 1215 | 532 | 22:43:28 | pipe_equipment.json |
| tail | 1216 | 533 | 22:57:55 | reconnect_equipment.json |
| tail-return | 1217 | 534 | 23:21:50 | tail-return-ops.json |
| head | 1218 | 535 | 23:23:17 | reconnect_head.json |
| head-return | 1219 | 536 | 23:23:36 | head-return-ops.json |
| tail-offset | 1220 | 537 | 23:23:55 | reconnect_equipment_offset.json |
| tail-offset-return | 1221 | 538 | 23:24:14 | tail-offset-return-ops.json |
| head-offset | 1222 | 539 | 23:24:33 | reconnect_head_offset.json |
| head-offset-return | 1223 | 540 | 23:24:51 | head-offset-return-ops.json |

## 验证边界

- 48 项 PML 专项回归通过，包括同号不同操作、中文描述、错误日期、前驱错位、缺失追加页，以及同时更改原始日志、回执和摘要的用例。
- 用 9 步真实归档加合成 TTY 文本演练：分别改变每个库的时间、用户、备注，54 个不一致均被拒绝。两库各修改一个追加字节、另篡改一次摘要之外的声明值，三个归档负例均退出 2。
- 合成完整回传核对 987 项；第二步口径差异的模拟回传只核对 217 项，余下 7 步未运行。它们只测试比较器，不是本轮的原厂实测。
- 旧版磁盘证据只有在带完整差异页时才能从中补读会话信息。新 PML 比较记录为 equipment-pml/2，不能给旧的原厂回执补写字段后当成新证据。现场须用一致版本重新采集，详见[现场回传](2026-12-27-pml-return.md)。
