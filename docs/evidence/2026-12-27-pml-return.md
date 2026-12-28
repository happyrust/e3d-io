# AMS DN65 原厂回传与离线复核

**目标：确认原厂读出的内容，是否同时符合写入请求和磁盘读回。** 使用同一份[九步写后数据](2026-12-27-pml-readback.md)。本次没有重放写入、备份全工程或修改原始样本。两套环境的 WER 归档仍指向系统盘，缺少经独立审核的启动器、摘要和本次只读预检。原厂业务读回为 NOT_RUN。

## 现场采集

使用本次更新包的 [check_pml_readback.py](../../tools/e3d/check_pml_readback.py)，旧包不含回传清单和原始预检，不能直接升级旧结果。以下变量均须使用已核实的绝对路径，使用 PowerShell 7、Python 3.12。在已获授权的隔离机执行，先把临时目录、用户目录、设计工作区、日志、系统 WER 和转储位置核实为非系统盘。不得通过改注册表、重定向系统目录或伪造预检来放行。包内 README.md 给出环境和输入要求。

1. 核对独立渠道提供的现场包 SHA-256，解包为 $kit。提供原始 AMS 样本 $ams、匹配的仓库 schema/e3d31、审核通过的 $runner 和 $reviewedHash。不要直接在原工程或正在工作的 Design 中执行宏。
2. 每套安装各自做一次受控只读预检。已有同版本有效预检可复用，不逐步复制工程。$preflightProject 必须为独立工程副本，不能有链接或待恢复标记。8000、7997 的业务写后状态由工具按差异页还原，无需手工复制。摘要取自审核记录，不是在待验机器上临时自签。
3. 使用新的输出目录执行采集。可先在独立目录单测 --case create。九步验收不带 --case，不拼接此前单步的结果。

~~~powershell
$cli = "$kit\tools\e3d\check_pml_readback.py"
$env:E3DIO_G1_RUNNER_SHA256 = $reviewedHash
# 如果尚未完成有效预检，仅针对当前安装运行一次：
pwsh -NoProfile -NonInteractive -File "$kit\tools\e3d\test_x5_runtime.ps1" -Project $preflightProject -Scratch $preflight -InstallDir $install -Runner $runner -Bin "$kit\bin" -IsolatedCrashReporting
if ($LASTEXITCODE) { throw '停止：只读预检未通过' }
python -I -B -X utf8 $cli capture --bundle $kit --source $ams --bin "$kit\bin" --schema $schema --install $install --runner $runner --preflight $preflight --preflight-project $preflightProject --out "$work\native"
~~~

4. 回传 native/return.zip 并通过可信的独立渠道传送命令打印的 **return.json SHA256**、环境名和选择范围。此摘要对应压缩包中的清单，不是 ZIP 摘要，不应从收到的压缩包里重新计算后充当外部证据。请勿回传数据库或整个工程。若启动受阻，保留 blocked.json 或 capture.log 及原始日志，不重放写入。遇到第一处可解析字段差异，工具停止后续步骤，并打包已核对的前缀。日志缺失、格式不符或中断不形成通过证据。

## 本地复核

用自己的已验证现场包作为 --bundle，回传 ZIP 放在该目录之外。不要运行回传方提供的程序或宏。离线复核无需 AMS、外部数据库、原厂程序或启动器文件。--environment 取 primary 或 secondary。单步采集时复核必须传同一个 --case；全程有差异提前停止时仍按九步复核。

~~~powershell
python -I -B -X utf8 "$kit\tools\e3d\check_pml_readback.py" audit --bundle $kit --capture $returnedZip --environment primary --runner-sha256 $reviewedHash --receipt-sha256 $receiptHash --out "$work\audit"
~~~

打开 audit/index.html 查看请求或参考值、磁盘值与回传 PML 值。audit.json 包含范围、摘要、逐步差异和未运行清单；各步骤 JSON 保留所有比较。退出码 0 表示所选范围一致，1 表示可定位的业务差异，2 表示输入或证据受阻。完整九步还要求 complete_sequence 为 true，fields 为 987，not_run 为空。observed_pml 是回传记录的复算结果；本地进程的 pml 始终为 NOT_RUN、native_started 为 false。摘要只能证明文件与给定信息一致，不能凭空证明现场来源、授权或真实启动。此流程不替代 G1、七域一致性、接手续写或生产准入。

## 复核范围与测试

[回传检查](../../tools/e3d/pml_return.py)只读取固定文件名。完整回传共 79 项：5 个原始预检文件、每步 8 项证据、汇总和清单。逐项核对审核启动器、安装和两模块摘要、预检工程输入、PID、退出状态、一次性标记、只读宏全文及读前读后数据库状态。使用原始 attributes.log 重算，不以 result.json、summary.json 自报为准。不读取回传中声明的绝对路径。比较器和生成器共用固定的对象顺序、会话、管嘴和端口规则。

本轮用真实 9 组磁盘记录配合**合成日志**演练完整序列、单步、第二步失败和单步失败。将第二步 HBOR 从 65 改为 60 mm 后，前两步 217 项中仅此一项不同，剩余 7 步列为未运行。另测错误摘要、替换宏、跨环境日志、旧会话、重复标记、缺失和伪造结果、越界文件名、非预期程序及 HTML 文本转义。合成演练不计入原厂实测。

~~~powershell
python -I -B -X utf8 tools/ci/write_tests.py evidence
~~~
