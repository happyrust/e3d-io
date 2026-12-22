# N03 与 N12 外部输入复核 · 2026-12-22

本轮复核使用 [集成验证](2026-12-22-write-integration.md) 对应的本机 Rust 发布库和读取器。结果与原始冻结集分列。没有更换冻结清单、黄金值、比较规则或原厂程序，没有启动 E3D。

## 429 库的独立对照

五项测试都按名称匹配小写 ams 加编号、下划线和四位数字，只取大于 20 KiB 且小于 25 MiB 的普通文件。冻结 AMS 的 443 个匹配名称中有 4 个文件不超过下限，11 个达到或超过上限，实际参与 428 个。追溯 88fec27、6a61cfe、e8eec67、5ef6cf5、88b07bc 五版冻结清单及 10 月 7 日的 ams-before.json，筛选后的 428 个文件名一致。

独立目录 E:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000 筛出 429 个文件，共 326,418,432 字节。多出的 ams8000_0001 为 11,083,776 字节、会话 34，冻结库为 55,764,992 字节、会话 1214。其余同名文件中还有 18 个 SHA-256 不同。该批次没有拼入其他目录的文件。独立样本和冻结样本在测试前后逐文件摘要一致。

| 保持原断言的诊断 | 独立目录结果 |
|---|---|
| index_cursor_real | 通过。429 库，789,770 键，树高最大 3 |
| index_diff_real | 通过。428 对会话，171,560 个变动 |
| index_page_decode | 通过。16,519 张索引页，918,832 个叶条目 |
| record_l3_contract | 通过。789,770 键，36,102 个跨页记录 |
| scan_elements_contract | 通过。789,770 键，132,472 个有名称元素 |

这五项使用本机已有发布库和重新编译的测试入口，各自只运行对应忽略项。原始裁决提交 a9ade97 记载 789,831 键，独立样本少 61 个。冻结集的五个失败和历史原件缺失仍保留。D 盘 2.1 目录也有 429 个文件，没有将其用作 3.1 复测。两个 D 盘安装根下同名 ams000.7z 内容完全相同，筛选后多出 ams8000_0001 且缺少 ams1112_0001，仍为 428 个。

复算前按工作区要求核实非系统盘临时、构建、缓存和日志目录。在单独的构建目录编译时把 E3DIO_SAMPLES_AMS000 指向独立目录，设置 E3DIO_REQUIRE_FIXTURES=1，运行以下命令。算完切回原冻结配置。清单摘要采用按文件名排序的 JSON 对象，键为文件名，值为小写 SHA-256，缩进 2 个空格，UTF-8、LF、无尾换行。独立目录清单摘要为 e481f67557913503382b15a9bd3c2d13ade9ec32dac0b7536eeffc4fb3eaea40，冻结目录为 5659cfc2e65349f2c58c69f8b96e00e823c45feadc172241b1440a136115bf07。

    cargo test --locked --offline --release --test index_cursor_real --test index_diff_real --test index_page_decode --test record_l3_contract --test scan_elements_contract -- --ignored across_the_whole_corpus --nocapture --test-threads=1

## COMM 与缺失输入

对三个目录调用 project_version_evidence，均没有选择 schema，升级号均为 12010104。原测试固定的 D:\AVEVA\Projects\E3D2.1\AvevaMarineSample\ams000 中 amscom 仍含 3.1.9.0，返回 CommunicationVersion。冻结 3.1 副本返回 1.3.13.0 和 3.1.9.0。另一个 D:\AVEVA\E3D2.1\AvevaMarineSample\ams000 中的 amscom 长 614,400 字节，SHA-256 为 33dfea6126b6aef107b0eab024ef0b9bcd7fbb4aa0e767b9f32b7a677c16407b。将它独立复制后再次读取，raw_text 为空，返回 DatabaseUpgradeNumber，符合空闲状态断言。这个目录缺少 ams8000_0001，无法作为旧测试完整项目。原固定路径的失败保留。

编译时可通过 E3DIO_DRAFT31_ROOT 指向独立参考导出。目录内应有 lists 下的两份 Marine 页面、Plant 大图和小图页面及小图 raw 清单，gw 下的 draft_colours.tsv 和 gw\thumbs 下的 thumbs.tsv 及对应 PNG。缩略图按文件名从清单旁读取。相同目录导出中发生同名冲突会失败。SPAMAP 仍经 E3DIO_WRITE_FIXTURES 指定，要求原 648 会话的 BOX 样本且摘要为 F2BB27BD…33B2。不能用当前长链上另一次保存得到的同号会话替代。

运行时设置 E3DIO_REQUIRE_FIXTURES=1 后，共用 missing 检查会将缺失输入明确判为失败。已核实上述六个默认 DRAFT 用例、一个默认 SPAMAP 用例和一个忽略的大图用例全部按预期拒绝。默认设置仍报告缺样本后提前返回。运行目录和编译目录不一致时，sample_roots 测试会失败。此次未找回八项原始输入。

## S03 与 S04 历史回读

原黄金值来自 e3d-model 的 619d4b4。冻结 AMS 8000 从 1 至 1214 所有会话均保留。1198 的时间为 2026-11-22 18:33:15，下一次保存已到 11 月 30 日。未找到以 1198 作为最新会话的原始独立库。没有回滚页头、伪造物理原件或重录黄金值。

[只读检查器](../../tools/mission/check_write_inputs.py) 固定冻结库和两个原黄金值的摘要，使用独立指定摘要的本地读取器，检查前后复核程序、数据库、黄金值与 schema。指定会话 1198 时，S03 的 24384/24873 为 EQUI /1-CAM-043-BC，旧位置为 [-1588, 20698, 1200]。S04 的 1,198 个会话号、1197→1198 汇总及 1193→1198 五步计数全部逐字段一致，每步均只修改一个元素。原始最新会话下的 S03 写入、SDK 和绑定场景仍缺同源复测。输出明确标为 NOT_RUN。

在已核验的非系统盘环境中，令 $reader 为发布读取器路径，$db 为冻结 AMS 8000 路径。该次读回使用如下命令。换用重新构建的读取器时从该次独立构建记录取摘要。

    python -B tools/mission/check_write_inputs.py --reader $reader --reader-sha256 012ca36d7ff7ec3948010e3d85280cde65b2d88e79f2e1adde60096890ee47d4 --db $db
    python -B -m unittest discover -s tools/mission -p test_check_write_inputs.py

五项工具测试均通过。错误读取器摘要、误传 phase3 同名库均返回 2。历史回读结果只用于定位差异，不能作为当前 G1 或两套原厂环境的通过项。
