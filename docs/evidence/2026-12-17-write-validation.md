# 工程写入验收记录 · 2026-12-17

**Windows 上的 `e3d-write` 已在冻结 AMS 工程的独立副本完成八例正式写入和读回。** 工程门禁还验证了连续提交、旧基线合并、锁冲突和空间索引。E3D 3.1 启动未完成，当前没有实机七域对拍或 GUI 验收结论。

分支为 `wp/project-write-next`。生产代码截至 `a4ec7db`，离线验收脚本截至 `551cb69`，含 X5 与 SPAMAP 回归的测试版本为 `9099f42`。见[校审基线](2026-12-17-write-review.md)、[开发计划](../plans/2026-12-17-write-recovery-plan.md)和[故障恢复指南](2026-12-15-partial-commit-not-atomic.md)。

## 复跑工程副本

在写入工作树根目录用 PowerShell 7 执行。示例路径指向冻结样本。把 `$work` 设在样本和工作树之外、空间充足的本地盘上。两套脚本各创建一份副本，每份约 2.7 GiB，另需编译和测试空间。脚本保留输出，重跑请使用新目录。只需复验八例时可单独执行第二个脚本。

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_NET_OFFLINE = 'true'
$env:E3DIO_SAMPLES_AMS000 = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000'
$project = Split-Path -Parent $env:E3DIO_SAMPLES_AMS000
$work = Join-Path ([IO.Path]::GetTempPath()) ('write-' + [guid]::NewGuid().ToString('N'))
$gate = Join-Path $work 'gate'
$eight = Join-Path $work 'eight'
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw 'Frozen input check failed' }
pwsh -NoProfile -File tools/e3d/project_write_gate.ps1 -OriginalProject $project -Offline -WorkRoot $gate
if ($LASTEXITCODE) { throw 'Inspect the gate artifacts before another write' }
pwsh -NoProfile -File tools/e3d/test_project_write_offline.ps1 -Project $project -Scratch $eight
if ($LASTEXITCODE) { throw 'Inspect the case directory before another write' }
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw 'Frozen input changed' }
Get-Content -LiteralPath (Join-Path $eight 'summary.json') -Raw | ConvertFrom-Json |
    Format-Table caseName, before, after, branch, verify
```

### 八次实际提交

[八例脚本](../../tools/e3d/test_project_write_offline.ps1)在每次运行前调用[项目对拍脚本](../../tools/e3d/project_parity.ps1)的 `-PrepareOnly -PassThru`。每例把清单中的库还原到冻结起点，级联用例先写一笔创建父 PIPE 的前置会话。预演前后比对数据库哈希，然后对解析后的输入正式提交一次。表中起点是前置工作完成后的会话。

| 场景 | 库号 | 会话变化 | 新 BRAN | 读回 |
|---|---|---|---|---|
| a-wide-pipe-1-member | 8000 | 1214 → 1215 | 24384/26731 | 父 PIPE 24384/2499 |
| a-wide-pipe-20-members | 8000 | 1214 → 1215 | 24384/26731 | 父 PIPE 24384/2528 |
| a-pipe-cascade-observe | 8000 | 1215 → 1216 | 24384/26732 | 前置 PIPE 24384/26731 下的新分支 |
| a-pipe-cascade-e3d-set | 8000 | 1215 → 1216 | 24384/26732 | 一批中先 set 再 insert，父管 TPRESS 为 6.5，PLANU 为 N1-PLANU |
| b-empty-bran-spamap | 7999 | 242 → 243 | 24383/101743 | SPAMAP 1 项 |
| b-fitted-bran-spamap | 7999 | 242 → 243 | 24383/101743 | SPAMAP 2 项，ELBO 名称匹配 |
| d-conn-ph-nozz | 7999 / 7997 | 242 / 523 → 243 / 524 | 24383/101743 | HREF 指向 NOZZ 24381/57710，CREF 指回新分支 |
| d-conn-pt-tee | 7999 / 7997 | 242 / 523 → 243 / 524 | 24383/101743 | TREF 指向 TEE 24381/179315，CREF 指回新分支 |

每个目录有 `project.ops.json`、`project.dry-run.json`、`project.report.json`、`BRAN.json` 和 `result.json`。七个 `create_branch` 用例各生成两份相同的只读核对结果，批次另查 `PIPE.json` 和操作顺序。独立复查八份结果与汇总、三份最终库的 SHA-256 和文件身份均通过。对同一非空目录重跑被拒绝，原汇总哈希未变。

### 连续写入及恢复

[离线工程门禁](../../tools/e3d/project_write_gate.ps1)使用另一份副本。库 8000 写入会话 1215，库 7999 与 7997 分别写入 243 和 524，再以 7999 的 242 为基线合并到 243，提交 244。三个分支均在下一次写入前通过 `verify-recovery`。按空分支、带连接分支、合并分支顺序，最新 SPAMAP 条目数为 1、3、1。持有 Windows 哨兵锁时写入被拒，库哈希不变。

以下命令只读核对八例中最后保留的 TEE 结果。前面的用例可能已被下一例还原，复核旧结果请用当时保存的 JSON 或同一会话的独立副本。

```powershell
$target = (cargo metadata --format-version 1 --no-deps --offline | ConvertFrom-Json).target_directory
$descriptor = Join-Path $target 'debug/e3d-descriptor.exe'
$copyRoot = Join-Path $eight 'io/AvevaMarineSample'
$report = Join-Path $eight 'd-conn-pt-tee/project.report.json'
& $descriptor verify-recovery --root $copyRoot --report $report --schema schema/e3d31
if ($LASTEXITCODE) { throw 'Preserve the evidence and inspect the result before any further write' }
```

独立复跑[恢复指南](2026-12-15-partial-commit-not-atomic.md)的核对命令。空分支、合并和 TEE 报告均退出 0。用连接报告核对已前进至 244 的库，得到 `advanced`。用 NOZZ 报告核对同一会话号的 TEE 副本，得到 `content_mismatch`。两种错配都退出 2。每份报告各运行两次，输出逐字节一致，三个库的哈希未变。

## 校审问题复验

| 项目 | 复现与结果 |
|---|---|
| 尾部回滚与多库顺序 | [会话回归](../../tests/write_stage1_empty_session.rs)覆盖已提交末页后的整页、短尾和多页残留。[多库故障注入](../../src/write/project/staged/tests.rs)覆盖首个和后续对端、回滚失败后继续清理，以及保留已发布会话。保留主库先提交、对端按库号升序和有计数器更新时 page 1 先于 page 0 同步。 |
| R1 报告路径 | 独占创建新报告，已有报告、数据库别名、硬链接、ops、设备、NTFS 流和既有分卷族均受保护。[单库探针](2026-12-17-write-review.md)中正常预演退出 0，冲突退出 1，20,480 字节的库保持会话 2，库与 ops 哈希不变。 |
| R2 报告输出 | 先写完并同步报告，再打印摘要。写入或刷新失败从标准错误保留操作结论。关闭标准输出的测试仍能取得有效报告。恢复指南提取出的五份 JSON 与原记录逐字节相同，缺失、重复和截断输入均拒绝。 |
| R3 只读核对 | [恢复测试](../../tests/write_recovery.rs)覆盖 18 项。对真实 TEE 报告修改前后会话、页边界、合并基线、追加页清单、目标名词、摘要和意图等，19 个变体均退出 2。错误副本或旧记录即使编号吻合也无法确认。 |
| 批内操作 | 同批支持 `attrs.NAME`、改名、删除后复用、撤销子树和二级组引用。保留排序锚点移动或撤销后的兄弟顺序。事务中失败的操作保留序号。独立顺序模型用 192 组、10,560 条插入、移动、调序和删除指令核对归属、顺序与可达性。 |
| MDB 选库 | `/MDS/HANGERS` 在样本中匹配 `23710/1`、`23711/1`、`23717/2`。即使有路由提示也拒绝盲选。明确编号预演通过，歧义拒写后库哈希不变。 |
| 分支连接 | `extra_attrs` 不能覆盖连接、选型或已指定的结构化字段。首尾共用目标只回写一次。对已占用的 NOZZ、TEE 再建连接均拒写，两库字节不变。同库旧基线、`writer-wins` 和 `allow-one-way` 也不能覆盖已占用的 CREF。 |
| 几何 | 显式端点拒绝非有限坐标、零长度或非有限方向和非法孔径。直属管件拒绝非有限位姿。关闭空间检查仍拒绝非法输入。合法的非单位方向按原值读回。 |
| G2 与 SPAMAP | [门禁测试](../../tools/e3d/test_project_write_gate.ps1)拒绝 47 个异常日志和 34 个异常 SPAMAP 报告。检查分支与 NOZZ 各自的诊断，保留正确的未接尾端提示和允许为零的统计。运行时文件预检的后续调整见下文。 |
| 对拍隔离 | [夹具测试](../../tools/e3d/test_project_parity_fixtures.ps1)拒绝 12 个异常七域统计和 27 个异常会话历史。旧逻辑会跳过多出的一次提交，现对 242 后的 243、244 两笔写入拒绝判定。正常退出的元数据会话与业务写入分开识别。副本标记不符、复制未完成、工作目录联接和还原目标硬链接均拒绝。 |
| X5 | [五组空分支对照](2026-12-14-x5-empty-bran-cachid-design.md)均无显式 CACHID。保留 ELBO 时为 1，下一会话删除后为 2。原生 `create_branch` 会自动选择 HSTU，V2h 的独立控制用批次完成。 |

### 执行错误与恢复结论

以下为库 7999 / 7997 上的独立副本实验。前五个场景在报告目标上注入输出故障，使用标准错误中的结果核对。会话号是本次观测值，不能据此预测其他故障下 page 0 是否已发布。

| 场景 | 最新会话 | 只读核对 |
|---|---|---|
| 主库 page 0 写入受阻 | 242 / 523 | `primary_commit_uncertain`，本次未找到 BRAN，未确认 |
| 对端 page 0 写入受阻 | 243 / 523 | `partial_commit`，主库匹配，对端缺少回写 |
| 两库已提交，只有报告保存失败 | 243 / 524 | `verified`，不得重放 |
| 预演 | 242 / 523 | `indeterminate`，无提交凭据 |
| 回滚失败 | 242 / 523 | `indeterminate`，保留失败库和原因 |
| 主动设置 `write_peer_cref=false` | 243 / 523 | `verified`，目标标为 `not_requested` |

旧基线提交时，`24383/101743` 已占用，重新发号为 `24383/101744`。正常提交与部分提交两条路径均按最终 RefNo 核对。只读结果只说明可读副本的当前状态，不保证断电持久性。出现错误时先保存副本与日志，禁止自动重放。

## 回归与下游

本轮在 Windows、PowerShell 7.7.0 和 Rust 1.102.0-nightly 下运行。最终回归使用独立临时目录，项目集成测试设置 `E3DIO_SAMPLES_AMS000`，限制工程查找到测试副本。全量测试前后分别调用样本校验。

```powershell
$env:E3DIO_SAMPLES_AMS000 = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample\ams000'
$env:RUST_TEST_THREADS = '1'
$env:CARGO_NET_OFFLINE = 'true'
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw 'Frozen input check failed' }
cargo test --locked --offline --no-fail-fast
$tests = $LASTEXITCODE
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE -or $tests) { throw 'Check tests and sample digests' }
cargo clippy --locked --offline --lib --bin e3d-write --bin e3d-descriptor --test write_recovery --test project_write --test project_write_cli --test write_structure --test write_stage6_cli --test write_stage1_empty_session --test write_stage7_lock --test spamap_codec_props -- -D warnings
if ($LASTEXITCODE) { throw 'Clippy failed' }
foreach ($script in 'e3d/test_project_write_gate', 'e3d/test_project_parity_fixtures', 'mission/status-matrix', 'mission/compare-doc-xrefs') {
    pwsh -NoProfile -File "tools/$script.ps1"
    if ($LASTEXITCODE) { throw "Failed $script" }
}
git diff 6140393..HEAD --check
```

- `9099f42` 的最终全量回归耗时约 25 分 38 秒，起止提交一致。180 组中 1,437 项通过，0 项失败，35 项按默认配置忽略。Cargo 退出 0。前后各检查 575 份冻结样本，文件清单与 SHA-256 全部一致。
- 上一轮从 `a4ec7db` 开始，180 组中 1,436 项通过，0 项失败，35 项忽略，前后样本检查均通过。该轮期间补充了脚本与测试，因此以 `9099f42` 的结果为最终依据。以上 Clippy 命令在指定的库、两个 CLI 和八个测试目标上通过。
- 默认忽略的 [AMS 缓存刷新测试](../../tests/dbset_generations.rs)另行执行通过。只重新打开了一次设计库，保留目录库和原分支的读取结果，没有触发全库扫描。该结果不计入默认测试总数。
- 较早的 `5797f14` 运行中有 61 项因临时目录消失报 Windows 错误 3，另有一项未抽中边界。种子 39 在原测试连续复现三次。`d46c8f4` 只固定生成器覆盖检查的 256 次抽样，四个边界断言与随机编解码测试均保留。原种子和默认随机模式各通过 4 项。
- 状态矩阵检查了 68 行、93 个有结果的案例。四份证据文档的地址交叉检查均为 `missing=0`。另用 `pwsh -NoProfile -File tools/e3d/parity_matrix_selfcheck.ps1 -Scratch <新目录>` 完成 342 条替身断言。替身结果不能证明 E3D 兼容。
- 下游先用 `cargo tree -i e3d-io --depth 1` 核实路径，再用 `cargo check --locked --offline`。检查了 `e3d-model --lib`、`e3d-sdk --lib`、`e3d-studio` 和 `gen-model -p aios-database --lib`。四项均通过。SDK 与 Studio 使用源码哈希一致的临时副本及单独解析的锁文件，原工程锁文件均未改变。检查范围不含 GUI 启动、完整 gen-model 工作区或下游业务测试。

### Windows x64 优化版

在 `9099f42` 用 `cargo build --release --locked --offline --bin e3d-write --bin e3d-descriptor` 构建。优化版在另一组独立副本上通过八例提交与读回、NOZZ 和 TEE 已占用时两种策略的拒写、六组故障与对照、旧基线重新发号、五种空分支和跨会话删除。冻结样本复核通过。

| 本机验收文件 | 字节数 | SHA-256 |
|---|---:|---|
| `e3d-write.exe` | 3,123,712 | `9A5C69ED04E84D31F8A71DE7BC86701ED820A3CE568246318E760E3A30575464` |
| `e3d-descriptor.exe` | 3,006,976 | `B488498A3E7F128666A01FEA453034869B7BB869E2BE11C5FABCB88D73DC9588` |
| `e3d-write-9099f42-win64.zip` | 2,909,380 | `811AAD55A8F75084BFEDBC8909ACC5C0D097402E6A0019DA17395358E57C8AA0` |

本地验证包包含两个程序、`Test-Write.ps1`、说明和哈希清单。按 [schema 清单](../../schema/e3d31/manifest.json)的分发限制，包内不含 AVEVA 模板、运行时或工程数据。需要本机有权使用、含 `manifest.json` 和配套二进制模板的完整 `schema/e3d31`。解压后在包目录运行以下命令，必要时调整路径。

```powershell
pwsh -NoProfile -File .\Test-Write.ps1 -Schema 'D:\work\plant-code\old\vendor\e3d-io-write\schema\e3d31'
```

核对压缩包与解压后的五个文件，内容一致。实测脚本在新建 DESI 临时库中预演，库哈希不变。随后正式提交一个 SITE，读回会话从 2 前进至 3，编号为 `17618/1`，名称为 `/VERIFY-WRITE`。此检查只使用临时空库。

### 调用方注意事项

- 每次运行都要使用新的 `--report` 文件名。即使预演成功，复用旧路径也会在写库前失败。报告保存失败时保留标准错误中的 `e3d-write result JSON: ` 行。恢复核对需要可信报告和稳定副本，不会自动修复数据库。
- Rust 端若穷举匹配 `ProjectWriteError` 或 `WriteError`，或直接构造报告结构，请按[变更日志](../../CHANGELOG.md)处理新增错误、恢复数据和 SHA-256 字段。`TransactionError` 是非穷举枚举。
- 工程批次为单设计库操作。跨库 `create_branch` 可能部分成功。Windows 依靠写模式哨兵锁，其他平台由调用方串行化写入。

## 实机状态与未决项

**当前规则**　自 `a075920` 起，工程门禁与对拍共用的[实机预检](../../tools/e3d/project_runtime.ps1)只确认 `des.exe`、`core.dll` 两个文件存在。两个入口都不再查询运行时签名或发布者。工程变量、设计会话、样本与数据库哈希检查保持不变。

**规则复验**　默认和隔离目录均通过文件检查。对两个脚本分别测试两套安装和缺少 `core.dll` 的目录。前两种输入都进入了后续的设计会话检查，第三种报告缺失文件。六次检查均未启动 E3D，无法判断此前的初始化超时是否仍会发生。

**变更前记录**　对拍脚本默认目录的 `des.exe` 签名有效，`core.dll` 为 `HashMismatch`。另一个隔离安装通过了当时对入口和核心文件的预检。对 A 的单成员用例尝试启动一次，初始化 165 秒后超时，启动器退出 124，对拍脚本退出 2。没有执行入口宏，没有新增业务会话。后续核查发现该安装下还有两个未签名的启动模块。旧预检曾拒绝这种组合。下表保留当时的观测结果，不作为启动条件。

| 本轮核对对象 | 版本或签名 | SHA-256 |
|---|---|---|
| 对拍默认目录 core.dll | 1.3.13.0，HashMismatch | `A6CF7129EACE0D277ED877804109CD60322BDD7D0C62BB39EC94A05E97953C4F` |
| 隔离目录 des.exe | 3.1.9.0，Valid | `0B94792B6958E6557BC51BA066C31180AE874C42FB218FDB804A5C09CB109AD0` |
| 隔离目录 core.dll | 1.3.13.0，Valid | `2BDD22EC3222B382E760F50FF927238F65BB9BA70C298A4A9855693F5FEF5271` |
| 隔离目录 Startup.dll | NotSigned | `030D5643B6F83132A6784ECAD8D1D8D9C8AFBB900FD75534D98F4324DE7F9F5B` |
| 隔离目录 E3DNativeFixup.dll | NotSigned | `C11B5B9EC95A2C65F99AF358A42B6C07A7A123D22954FB5EAEAFA50CB3FEC9AA` |

[12 月 9 日的历史回放](2026-12-09-x3-project-apply-parity.md)记录 A 的四例中三例匹配，一例在前置 PIPE 已有 `explicit:order` 差异。当前找到的同名输出为替身结果，哈希与固定归档不匹配，未用它更新历史结论。保留原 X3-R1 差异和豁免表。

下一步使用能正常初始化的 E3D 3.1 环境，按[开发计划](../plans/2026-12-17-write-recovery-plan.md)串行执行实机读回、八例七域对拍和 X5 触发条件实验。现有证据不能确认 E3D 打开、CHECK CE、SAVEWORK 或各个字节域一致。
