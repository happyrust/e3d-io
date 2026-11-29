# 回归基线恢复（2026-11-29）

日期：2026-11-29
任务：`docs/plans/2026-11-29-write-path-audit-and-next-plan.md` P1.1、P1.2、P1.4
HEAD：`8c3cf6c01792cc5125c47fa37de8f90bc9ba7bc8`（第三次运行时），工作区干净

## 结论

1. 离线回归 `tools/e3d/regression.ps1 -OfflineOnly` 在 `8c3cf6c` 上通过，存档 `D:\e3dio-regression\20261129-192007-b95895a7`：

   | 阶段 | 结果 | 数字 | 上限 |
   |---|---|---|---|
   | tests | 通过 | 916 过 / 0 败 / 35 忽略，跳过提示 9 条，147 个测试程序 | 0 败，忽略 ≤ 35，跳过 ≤ 9 |
   | clippy | 通过 | 62 条警告 | ≤ 63 |
   | doc | 通过 | 24 条警告 | ≤ 26 |
   | q13 / q14 / q15 离线自检 | 通过 | | |
   | write / alternate / format0 | 没跑 | 离线模式不跑 TTY 阶段 | |

   AMS、TES 两个源项目目录和 `tests/golden` 在运行前后不变。没有重录金样。
2. 通过之前补了四样：固定样本目录、`plant-io\test-file` 夹具、一条按注释找会话的测试、五条文档链接警告。每样的原因见下文。
3. 两件环境上的事没有解决，记在「环境问题」：`D:\Rust\.cargo\bin\cargo.exe` 跑 `cargo doc` 会卡住；TTY 阶段要用的 `l3_suite.exe` 不在。

## 恢复的夹具

### `D:\e3dio-fixtures\phase3`

整个目录此前已不存在。`ams8000_0001` 拷自 `D:\e3dio-parity\project\ams000\ams8000_0001`，它的 SHA-256 与 `tests/golden/*.json` 80 条记录的 `source_sha256` 相同；安装目录那份已经是 `6BC6E7D5…`，不能用。其余三个由 `tools/golden/snapshot.ps1`（不带 `-Refresh`）从安装目录钉入，哈希与 2026-11-06 台账记的一致。脚本重写的 `MANIFEST.tsv`：

| name | length | sha256 | installed_last_write |
|---|---|---|---|
| `ams8000_0001` | 53764096 | `53C66B32185743937ACF0F03CA9B723B260A58907D638B146C41614598182182` | 2026-11-11 12:50:07 |
| `ams5100_0001` | 169984 | `E333695C557F2DA4BD22B2545B38D116C1A5D7F27FC3BBC4EDB193F38078C508` | 2022-07-01 21:25:34 |
| `ams251142_0001` | 305152 | `57F5076B9AB35E539C849504935867D3BB3F6D860428E9959259D907E15840E8` | 2016-01-08 20:24:58 |
| `TES023` | 288768 | `CDB87F444680019E4054BC03A0AB514D5BCDA2805B719EB42D00A98B51CE3D6B` | 2021-10-04 11:26:19 |

`MANIFEST.tsv` 的 installed 列写的是安装路径，这是脚本的固定写法；`ams8000_0001` 的字节实际来自上面那份 parity 副本。压缩副本在 `D:\work\plant-code\e3d-io-backup-20261129\fixtures-phase3.zip`。

### `D:\work\plant-code\plant-io\test-file`

`tests/common/mod.rs` 把 `TEST_FILE_DB`、`TEST_FILE_ATTLIB` 写死在这个目录下。原来的 `plant-io` 检出已经不在，34 处测试因此跳过。两个文件取自 `D:\work\plant-code\pdms-io-fork.bundle` 的 `dev-3.1` 分支（`960c8749`，2026-04-16），与该提交里的 blob 逐字节相同：

| 文件 | 长度 | SHA-256 前 16 位 |
|---|---|---|
| `ams1112_0001` | 103786496 | `FC08BF8568C31440` |
| `attlib.dat` | 4616192 | `55D7141715853E06` |

目录里只有这两个文件和一份说明，不是 `plant-io` 的完整检出。

### 没有恢复的

- `D:\e3dio-fixtures\phase3\spamap-4-20\ams8000_0001`（`F2BB27BD…`）：没找到副本，重做要真 E3D 会话。跳过 1 条。
- `D:\ida_scratch\draft31\` 下的 DRAFT 对照文件：目录不在。跳过 6 条。
- `E3D_CORPUS_ROOTS` 没有设。跳过 2 条。
- 这 9 条正好是 `regression.ps1` 的跳过上限。
- 第四期在 `write-path` 上钉的 `ams7999_0001`（`F5EFB619…`）不属于 `main` 的回归，没有找到副本，留给计划 P3.5。

## 三次运行

| 次 | HEAD | cargo | tests | clippy | doc | 结果 | 存档 |
|---|---|---|---|---|---|---|---|
| 1 | `b5579a9` | `D:\Rust\.cargo\bin\cargo.exe` | 915 过 / 1 败 / 35 忽略，跳过 43 | 没跑 | 没跑 | failed | `20261129-183734-cbeb5e09` |
| 2 | `4cd6dd0` | 同上 | 916 / 0 / 35，跳过 9 | 62 | 卡住，按进程号结束；已出的警告 29 | failed | `20261129-185203-5c39729b` |
| 3 | `8c3cf6c` | 工具链自带的 `nightly-x86_64-pc-windows-msvc\bin\cargo.exe` | 916 / 0 / 35，跳过 9 | 62 | 24 | offline_passed | `20261129-192007-b95895a7` |

## 失败与跳过的原因

### 第 1 次：`a_moved_ftub_reads_as_a_500mm_change_in_pos` 失败

测试按注释找会话，条件只有「含 up 500mm」，取链上最新的一个。安装目录的 `ams8000_0001` 从会话 704（2026-10-24 22:08）起又有会话用同样的字样移 EQUI 和 PIPE，现在注释含 500mm 的会话有 57 个。链上最新的「up 500mm」是 713，移的是两个 EQUI，测试拿它和 712 作差，找不到 FTUB。这是样本变长之后选择条件不再唯一，被测代码没有问题。`4cd6dd0` 把条件改为注释同时含 FTUBE 与 up 500mm，取到的是 684，改后 `session_diff_real` 13 过 / 0 败 / 1 忽略。

### 第 1 次：跳过提示 43 条

43 条里 34 条是 `plant-io\test-file` 的两个夹具不在。恢复后剩 9 条，就是上面「没有恢复的」那 9 条。

### 第 2 次：doc 阶段

两个问题叠在一起。

- 警告 29 条，超过上限 26。11 月的提交新增了 5 条：`f456aed` 的 `src/write/group.rs` 3 条，链接解析不到 `RecordDraft` 的方法；`f4da465` 的 `src/db_param_env.rs` 2 条，公开文档链接到私有常量。`8c3cf6c` 只改注释，降到 24 条。
- `cargo doc` 卡住，见下一节。

## 环境问题

### `D:\Rust\.cargo\bin\cargo.exe` 的 `cargo doc` 在可执行目标上卡住

- 这个 cargo 报的版本是 `cargo 1.102.0 (d69fa5ba0 2026-11-16) (huacnlee/cargo 0.103.0-1)`，文件日期 2026-11-16 08:39。上一次完整回归是 2026-10-17，在它装上之前。
- 现象：库的文档正常生成，打印 `Documenting e3d-io` 进入可执行目标后不再前进。进程没有 rustdoc 子进程，CPU 时间停在 1 秒，没有网络连接，等了 14 分钟仍不退出。
- 逐个目标限时 40 秒试：`--lib` 结束；`--bin e3d-group-gate` 结束；`--bin e3d-descriptor`、`--bin e3d-picture`、`--bin e3d-write` 卡住。打开 `CARGO_LOG=trace`，最后一行是该目标的 `job_queue: start`，之后没有输出。
- 对照：工具链自带的 `D:\Rust\.rustup\toolchains\nightly-x86_64-pc-windows-msvc\bin\cargo.exe`（`cargo 1.102.0-nightly (f93c676e3 2026-11-15)`）跑同一个 `doc --bin e3d-write`，11.67 秒结束。
- 所以第 3 次运行把工具链的 `bin` 目录放在 PATH 最前面。`results.json` 的 tools 里记着用的是哪个 cargo。仓库的脚本没有改。
- 没有查到卡在哪个调用上。

### TTY 阶段的依赖

`D:\Rust\target\debug\l3_suite.exe`、`D:\Rust\target-l3\debug\l3_suite.exe`、`D:\Rust\target\release\l3_suite.exe` 都不存在。计划 P1.3 的全量回归在它编出来之前跑不了。`E:\reverse\e3d\shadow_e3d31_gen_model_test\des.exe` 和 `run_ams_c_entrymacro.bat` 都在。

## 复现命令

在仓库根执行。

```powershell
New-Item -ItemType Directory -Force D:\e3dio-fixtures\phase3
Copy-Item D:\e3dio-parity\project\ams000\ams8000_0001 D:\e3dio-fixtures\phase3\ams8000_0001
powershell -NoProfile -ExecutionPolicy Bypass -File tools/golden/snapshot.ps1
cmd /c "set PATH=D:\Rust\.rustup\toolchains\nightly-x86_64-pc-windows-msvc\bin;%PATH% && pwsh -NoProfile -File tools\e3d\regression.ps1 -OfflineOnly"
```
