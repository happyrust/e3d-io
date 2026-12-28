# AMS DN65 写后读回与 PML 核对

**本地磁盘读回通过；本轮原厂 PML 未运行。** 本轮针对 AMS /ALL 下的 /IO-EQUIP-065/B1（24384/26732），不代表所有管线、全工程一致性或 G1 验收。没有执行原厂 SAVEWORK，也没有调整冻结输入或七域差异规则。

## 数据来自哪里

- 写入器以 [建管请求](../../tools/e3d/pipe_equipment.json) 和两端各两组改接请求为输入。改回时交换 expected_old 和 new，不回滚会话。
- [核对工具](../../tools/e3d/check_pml_readback.py) 调用 e3d-descriptor 的 verify-recovery、change-facts、指定会话的 extract。另用 [P 点读取器](../../examples/pml_points.rs) 在新进程打开 MDB，读取四个弯头的 P1、P2 和两只已连接管嘴的 P1。两者与写入器共用 Rust 库，不能替代独立的原厂解释。
- [预期与日志解析](../../tools/e3d/pml_route.py) 以请求及 [已记录的参考点](../../tools/e3d/compare_equipment.py) 为基准。每个向量或有序列表算一项。位置向量绝对误差不超过 0.000003 mm，方向和本工况角度向量不超过 10⁻⁸，其余字段精确匹配。每次核对实际对象、属主、成员顺序、规格、连接、位置、朝向、到达口、离开口及 P 点。另查名字索引、父区域成员、支管和弯头的 9 个空间键、管嘴空间条目及局部位置朝向未变。
- 分支 HREF 和 TREF 必须指向两端管嘴；两只 CREF 均须指回支管，断开的管嘴须为 Nulref。一次改接读三只管嘴，含未动端。改回逐项检查建管时的八个对象，不能只看支管位置。

## 实测

起点为 8000/1214、7997/531，后者不是旧冻结的 523。下表的首尾与清空列均省略管嘴前缀 24381/。字段来自写后重开，不是写入器自报。原厂 PML 各行均为 NOT_RUN。

| 用例 | 会话 8000 / 7997 | 首 | 尾 | 已清空 CREF | 通过 / 核对 |
|---|---|---|---|---|---|
| create | 1215 / 532 | 57710 | 57801 | — | 107 / 107 |
| tail | 1216 / 533 | 57710 | 57803 | 57801 | 110 / 110 |
| tail-return | 1217 / 534 | 57710 | 57801 | 57803 | 110 / 110 |
| head | 1218 / 535 | 57712 | 57801 | 57710 | 110 / 110 |
| head-return | 1219 / 536 | 57710 | 57801 | 57712 | 110 / 110 |
| tail-offset | 1220 / 537 | 57710 | 57802 | 57801 | 110 / 110 |
| tail-offset-return | 1221 / 538 | 57710 | 57801 | 57802 | 110 / 110 |
| head-offset | 1222 / 539 | 57711 | 57801 | 57710 | 110 / 110 |
| head-offset-return | 1223 / 540 | 57710 | 57801 | 57711 | 110 / 110 |

9 次保存共 987 项。管尾竖向改接后 Z 从 −3966.8 变成 −5246.8 mm，首端保持 −4004.8 mm。管头偏移改接后 HPOS 为 (9409.692832, 9101.396552, −5246.8) mm，尾端未动。4 次改回后原 8 个对象本轮提取的字段与建管后相等。并非整库回到原字节，两个数据库各有 9 个新会话。

[差异页工具](../../tools/e3d/pml_snapshot.py) 只从原始样本读取清单中的 16 个文件。初次准备隔离工程后，9 次保存共用这一份，14 个非参与文件未变。9 份双库差异页压缩包共 171,417 字节，不含原始工程。前两组在改接后根据已记录的会话末页及页头状态从保留页重建，其余七组在各次保存后提取。所有 18 份重建库均与写后当时记录的整文件 SHA-256 一致。解包复查时先校验原件，在独立临时目录只复制一次依赖，再按阶段重建两个参与库，复核完整摘要、物理会话、原始记录和端口。绝不将差异页写回源工程。

单独的 BOX 对照使用另一份 8000，按仓库保存的 [历史操作](assets/2026-10-05-s6b/regression/tty-ops/10_box.json) 新建、改中文名称并写区域描述。新对象 24384/26731 与 [历史 TTY 对象](assets/2026-10-05-s6b/regression/tty-logs/10_box.log) 24384/26507 编号不同。按各自操作对应对象，类型、属主、中文名称、位置、三向尺寸和区域描述 8 项相同。这是历史参考，不计入 987 项或本次原厂采集。

## 现场复核

使用已核准的 Windows 隔离机、PowerShell 7、Python 3.12。盘符、临时目录、缓存、用户目录、设计日志和转储必须是可写、无映射或链接的非系统盘目录。不得把待测二进制自己的摘要当成审核记录。完整启动前条件见 [G1 复验](2026-12-27-g1-local-recheck.md)。本机 WER 归档仍在 C 盘，未取得独立审核的启动器、摘要和预检回执，两套环境均在启动前阻断。没有修改系统设置。

交付包有 index.html、summary.json、每步请求、原始提交回执、日志链、物理读回和差异页，以及核对脚本和本次读取器。绝对路径仅为当时的溯源记录。解包后指定自己的输入和新输出目录，不能使用归档路径作为写入目标。使用包内相同的程序，schema 指向相同版本仓库的 schema/e3d31。以同一原始 AMS 样本为输入：

~~~powershell
# 先在当前进程隔离环境。$kit 是已核对摘要的解包目录。
$cli = "$kit\tools\e3d\check_pml_readback.py"
$common = @('--bundle',$kit,'--source',$ams,'--bin',"$kit\bin",'--schema',$schema)
python -I -B -X utf8 $cli recheck @common --out "$work\offline"
# 在符合准入条件的授权环境完成独立只读预检后，按环境分开执行：
$env:E3DIO_G1_RUNNER_SHA256 = $reviewedHash
python -I -B -X utf8 $cli capture @common --out "$work\native" --install $install --runner $runner --preflight $preflight --preflight-project $preflightProject
~~~

可加 --case tail-offset 只读一个阶段。capture 通过 [受控入口](../../tools/e3d/invoke_pml_readback.ps1) 在新进程重开每个写后状态。复核安装文件、预检、PID、实际加载的模块、运行退出码、唯一标记和执行的宏；不执行包中任意宏文本。PML 发出 Q PROJ、Q MDB、两库 Q SESSION、Q REFNO、Q OWNER、Q ATT、Q MEM、端口查询及支管和所有涉及管嘴的 CHECK CE。除两个参与库页 0 的 EXPNG 允许不减外，其他字节须相同。若现场最小输入不足以打开 MDB，保留失败日志和缺失路径，只补充核实的依赖后重新采集，不放宽判据。

每阶段的 result.json 列出预期、磁盘值、PML 实读和是否匹配，summary.json 汇总。0 表示所选模式通过；1 表示存在逐项差异；2 表示输入错误、受阻或人工日志来源未核实。人工日志仅作诊断，使用本阶段 readback.mac.in，替换 @DIR@ 为全新的非系统盘日志目录，保留首尾标记，在授权隔离环境核对同一写后状态。不可用同名管线或别的会话代替。

~~~powershell
python -I -B -X utf8 $cli compare --evidence "$kit\tail" --log "$work\tty\attributes.log" --report "$work\tail-reviewed.json"
~~~

人工比对即使 MATCH 仍为 UNVERIFIED。合成日志仅用于 [解析反例](../../tools/e3d/test_write_pml_readback.py)。遇到差异或缺失证据立即停止，禁止重放写入；不据此批准生产或替代原厂独立建模、RVM、七域及接手续写。

开发时在写后、下一次写入之前，用 disk 命令指定实际操作和 journal。若传 --source，输出目录名应与 --case 相同；同一序列各输出目录共用父目录中的 source.json。工具只处理本页列出的固定工况，不能当作通用任意工程验证。

~~~powershell
cargo build --offline --release --locked --bins --example pml_points
# 将两个 CLI 和 examples/pml_points.exe 放到独立 $bin 目录。
python -I -B -X utf8 $cli disk --case tail --project $isolatedAms --bin $bin --schema $schema --journal $journal --ops $actualOps --source $ams --out "$bundle\tail"
python -I -B -X utf8 tools/ci/write_tests.py evidence
~~~

## 回归边界

Python 阶段检查 172 项，写出工具 132 项（含本工具 15 项），另有 7 组 PowerShell 离线检查。Rust 创建和改接专项合计 33 个不同用例通过。首次删除测试缺完整 MDB 目录；按实际声明补充设计库及关联项目系统文件，ACP 7027 使用原名 acp7027。29 个设计库全部绑定后单独复测删除和受管跨库改接，均通过。未取得独立原厂偏移工程，旋转的原件专项 1 项仍未运行，没有把本轮差异页改名代替它。

只保留本地核对证据和命令，不提交数据库、增量页、运行程序或项目资料。交付包中的源路径只用于核对，不要求在原路径重建。最小工程在 Rust 中有效；原厂是否能够打开这份最小工程，以及两库 Q SESSION 的原厂实际输出，仍待授权环境验证。
