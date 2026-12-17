# 工程写入验收记录 · 2026-12-17

**Windows 上的 `e3d-write` 已在独立 AMS 副本完成八例正式写入和读回。E3D 3.1 实机门禁通过。** 主批次 22 个对拍场景的 24 次逐库比较均无未豁免差异。随后另外四次 V2 复测有一次出现显式 CACHID 数值差异，保留失败。 实机覆盖 Studio 无界面写入、TTY 读回、CHECK CE 和 SAVEWORK。E3D 能重新打开并保存写入器生成的 V2 分支。

分支为 `wp/project-write-next`。写入实现截至 `40a85ff`，正式工程门禁、全量回归和优化版使用 `206ab82`。`7054258` 更新对拍副本恢复，`dd0e041` 更新 Studio 验收和两个直管分支的读回校验。此后的脚本、测试和文档变更均未改变 Rust 实现。见[校审基线](2026-12-17-write-review.md)、[开发计划](../plans/2026-12-17-write-recovery-plan.md)和[故障恢复指南](2026-12-15-partial-commit-not-atomic.md)。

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
| b-empty-bran-spamap | 7999 | 242 → 243 | 24383/101743 | SPAMAP 1 项，修复后显式 CACHID 为 1 |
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
| G2 与 SPAMAP | [门禁测试](../../tools/e3d/test_project_write_gate.ps1)拒绝 47 个异常日志和 34 个异常 SPAMAP 报告。检查分支与 NOZZ 各自的诊断，保留正确的未接尾端提示和允许为零的统计。另测 10 个 CLI 保存读回反例、Studio 报告与读回反例及忙碌会话。 |
| 对拍隔离 | [夹具测试](../../tools/e3d/test_project_parity_fixtures.ps1)拒绝 12 个异常七域统计和 27 个异常会话历史。旧逻辑会跳过多出的一次提交，现对 242 后的 243、244 两笔写入拒绝判定。正常退出的元数据会话与业务写入分开识别。副本标记不符、复制未完成、工作目录联接和还原目标硬链接均拒绝。 |
| X5 | [六例等价输入](2026-12-14-x5-empty-bran-cachid-design.md)中，V1 和 V2h 没有显式 CACHID，实算出直管头段的 V2、撤销成员的 V3a 和 V3b、保留成员的 FIT 均为 1。另开会话删除 FIT 弯头后为 2。 |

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
cargo clippy --locked --offline --lib --bin e3d-write --bin e3d-descriptor --test write_recovery --test project_write --test project_write_cli --test write_structure --test write_stage6_cli --test write_stage1_empty_session --test write_stage7_lock --test spamap_codec_props --test write_stage10_bucket -- -D warnings
if ($LASTEXITCODE) { throw 'Clippy failed' }
cargo test --locked --offline --test dbset_generations ams_fork_retains -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'AMS cache test failed' }
foreach ($script in 'e3d/test_project_write_gate', 'e3d/test_project_parity_fixtures', 'mission/status-matrix', 'mission/compare-doc-xrefs') {
    pwsh -NoProfile -File "tools/$script.ps1"
    if ($LASTEXITCODE) { throw "Failed $script" }
}
git diff 6140393..HEAD --check
```

- `206ab82` 的全量复验耗时约 46 分 18 秒，起止提交一致。180 组中 1,443 项通过，0 项失败，35 项按默认配置忽略。Cargo 退出 0。前后各检查 575 份冻结样本，文件清单和 SHA-256 一致。
- 同一提交首次全量运行通过 1,441 项，另有 `write_stage10_bucket` 和 `write_stage11_catalogue_api` 各一项在写入临时库时遇到 Windows 错误 112（磁盘空间不足）。保留失败日志，改用空间充足的独立临时目录后重跑全套测试，两项均通过。没有修改测试断言。
- 前一轮 `9099f42` 的全量回归为 1,437 项通过、0 项失败、35 项忽略。新增两项空分支与撤销测试、四项编号回归。指定的库、两个 CLI 和九个测试目标均通过严格 Clippy。
- 默认忽略的 [AMS 缓存刷新测试](../../tests/dbset_generations.rs)另行执行通过。只重新打开了一次设计库，保留目录库和原分支的读取结果，没有触发全库扫描。该结果不计入默认测试总数。
- 较早的 `5797f14` 运行中有 61 项因临时目录消失报 Windows 错误 3，另有一项未抽中边界。种子 39 在原测试连续复现三次。`d46c8f4` 只固定生成器覆盖检查的 256 次抽样，四个边界断言与随机编解码测试均保留。原种子和默认随机模式各通过 4 项。
- 状态矩阵检查了 68 行、93 个有结果的案例。四份证据文档的地址交叉检查均为 `missing=0`。另用 `pwsh -NoProfile -File tools/e3d/parity_matrix_selfcheck.ps1 -Scratch <新目录>` 完成 342 条替身断言。替身结果不能证明 E3D 兼容。
- 下游先用 `cargo tree -i e3d-io --depth 1` 核实路径，再用 `cargo check --locked --offline`。检查了 `e3d-model --lib`、`e3d-sdk --lib`、`e3d-studio` 和 `gen-model -p aios-database --lib`。四项均通过。SDK 与 Studio 使用源码哈希一致的临时副本及单独解析的锁文件，原工程锁文件均未改变。`e3d-model` 有一项未使用方法告警，`gen-model` 的 `wide 0.7.32` 存在 Rust 未来兼容性告警。这些编译检查未运行交互界面、完整 gen-model 工作区或下游业务测试。Studio 无界面实测另见后文。

### Windows x64 优化版

在 `206ab82` 用 `cargo build --release --locked --offline --bin e3d-write --bin e3d-descriptor` 构建。优化版在恢复并校验过的独立 IO 副本上通过八例提交与读回、NOZZ 和 TEE 已占用时两种策略的拒写、六组故障与对照、旧基线重新发号、五种空分支和跨会话删除。冻结样本复核通过。

| 本机验收文件 | 字节数 | SHA-256 |
|---|---:|---|
| `e3d-write.exe` | 3,133,440 | `297562CF5BC2965559C6C7E44F0DB79DDE4F242FB44A9361FA6D9BAD25BF9669` |
| `e3d-descriptor.exe` | 2,997,248 | `B3B9ABC2696E914ECCAFB5F9BD554F8868ED86D2F26C96A3E81E7337E4AF8738` |
| `e3d-write-206ab82-win64.zip` | 2,912,760 | `BD804D58FA3C8C8BAC0183F61DF9AF39F2EB3051E992D57B569D35F35018354E` |

本地验证包包含两个程序、`Test-Write.ps1`、说明和哈希清单。按 [schema 清单](../../schema/e3d31/manifest.json)的分发限制，包内不含 AVEVA 模板、运行时或工程数据。需要本机有权使用、含 `manifest.json` 和配套二进制模板的完整 `schema/e3d31`。解压后在包目录运行以下命令，必要时调整路径。

```powershell
pwsh -NoProfile -File .\Test-Write.ps1 -Schema 'D:\work\plant-code\old\vendor\e3d-io-write\schema\e3d31'
```

核对压缩包与解压后的五个文件，内容一致。实测脚本在新建 DESI 临时库中预演，库哈希不变。随后正式提交一个 SITE，读回会话从 2 前进至 3，编号为 `17618/1`，名称为 `/VERIFY-WRITE`。此检查只使用临时空库。

另用新解压的 `e3d-descriptor` 核对实机门禁副本。合并报告仍为 `verified`。连接报告的主库已由 243 前进到 244，空分支报告的主库已由 1215 前进到 1216。两份旧报告的 `session_status` 均为 `advanced`，`content_status` 为 `not_checked`，退出码为 2。三份数据库核对前后哈希不变。

### 调用方注意事项

- 每次运行都要使用新的 `--report` 文件名。即使预演成功，复用旧路径也会在写库前失败。报告保存失败时保留标准错误中的 `e3d-write result JSON: ` 行。恢复核对需要可信报告和稳定副本，不会自动修复数据库。
- Rust 端若穷举匹配 `ProjectWriteError` 或 `WriteError`，或直接构造报告结构，请按[变更日志](../../CHANGELOG.md)处理新增错误、恢复数据和 SHA-256 字段。`TransactionError` 是非穷举枚举。
- 工程批次为单设计库操作。跨库 `create_branch` 可能部分成功。Windows 依靠写模式哨兵锁，其他平台由调用方串行化写入。

## E3D 3.1 实机验收

在 `206ab82` 上以全新 AMS 副本运行 [工程门禁](../../tools/e3d/project_write_gate.ps1)，退出码 0。三笔 CLI 写入在下一笔操作前分别通过只读核对。持锁拒写、BRAN 和 NOZZ 的独立 CHECK CE、ELBO 导航、SAVEWORK 以及三个分支的 SPAMAP 检查均通过。连接分支保留预期的未接尾端提示。这次运行未启用 Studio。

| 检查 | 观测值 |
|---|---|
| 空分支 | 库 8000 在会话 1215 新增 `24384/26731`。E3D 修改描述并保存，会话 1216 的基线为 1215。描述器从文件重新提取 NAME 为 `/GATE-CLI-EMPTY`、DESC 为 `E3D-GATE-TOUCHED`。 |
| 跨库连接 | 库 7999 的 `24383/101743` 指向库 7997 的 NOZZ `24381/57710`。HREF 与反向 CREF 一致。两库这笔写入的会话分别为 243、524。 |
| 合并 | 库 7999 以 242 为基线合并到 243，提交 244。新 BRAN 为 `24383/101745`。空分支、连接分支和合并分支的 SPAMAP 条目依次为 1、3、1。 |

### Studio 无界面写入

另用两份全新的 AMS 副本分别运行 `-IncludeGui -StudioExe`。相邻 Studio 工程默认依赖另一个工作树，因此先在独立目录核对 Studio 的 `src` 与 `tests` 文件内容，调整独立副本的依赖路径，用 `cargo tree -i e3d-io --depth 1` 确认实际链接本工作树，再构建 `e3d-studio`。原工程源码与锁文件保持不变。该项覆盖 `--headless-commit`，未操作交互界面。

- 库 8000 依次经过 CLI 会话 1215、Studio 会话 1216 和 E3D 保存会话 1217。Studio 在 PIPE `24384/2516` 下新增 `24384/26732`。E3D 读到 `/GATE-GUI-BRAN`、`/UAC1` 和 `/UAC1/CPP00124:P,65`。两个端点未连接、没有管件，CHECK CE 的 A10、B10 和 C540 与此输入相符。空分支、连接分支、合并分支和 Studio 分支的 SPAMAP 条目依次为 1、3、1、1。
- 用解压包中的描述器重新读取保存后的三库。Studio 分支的显式 CACHID 为 1，HSTU 为 `13245/838807`。头尾坐标分别为 (60000, 50000, 50000) 与 (64000, 50000, 50000) mm，两个方向分别为东与西，孔径均为 65 mm，连接型式均为 FBD。两端的引用均为 `0/0`。核对前后三库的 SHA-256 均未变化。
- 门禁在 Studio 提交前后读取实际会话号，要求仅前进一次，并检查报告中的目标路径、库号、父管和提交状态。SAVEWORK 后重新提取两个直管分支，核对名称、显式 CACHID 和 CLI 分支的描述。拒绝了 10 个错误提交报告、7 个错误 Studio 读回和 10 个错误 CLI 读回。单独传 `-StudioExe` 或指定缺失文件均在复制或构建前被拒绝。

### 七域对拍

| 运行 | 场景 | 逐库比较 | session 原始 | page0 原始 | 其余五域原始 | 未豁免 |
|---|---:|---:|---:|---:|---:|---:|
| [X3 工程写入](2026-12-09-x3-project-apply-parity.md) · `40a85ff` | 8 | 10 | 83 | 20 | 0 | 0 |
| [X5 等价输入](2026-12-14-x5-empty-bran-cachid-design.md) · `206ab82` | 6 | 6 | 53 | 13 | 0 | 0 |
| 附加几何对照 · `206ab82` | 8 | 8 | 74 | 16 | 0 | 0 |
| 合计 | 22 | 24 | 210 | 49 | 0 | 0 |

两次提交之间写入实现相同。两端各自执行操作，在对应业务会话上比较 session、page0、base、elements、record、table、page1。**22 个场景均通过，仍有 259 项原始差异**，全部位于 session 和 page0，沿用原豁免。相同起点下的级联观察未复现历史 X3-R1。V2 重复试验发现的差异单列如下。交互式 GUI、compact PIPE 与异源 Oracle 签核均未覆盖。

### V2 重复验证

在 `206ab82` 的写入实现上，使用相同宏和操作文件，再从相同会话 242 独立运行四次 V2。三次通过，第三次仅 `record` 域的 `explicit:CACHID` 有 1 项未豁免差异。E3D 依次写出 1、1、6,085,561、1。写入器四次都是 1，BRAN 记录字节相同。四次复测产生 49 项原始差异，其中 session 40 项、page0 8 项、record 1 项。与上表合计，28 次逐库比较中 27 次通过，308 项原始差异中有 1 项未豁免。另行执行的副本恢复测试单列。见 [X5 实验](2026-12-14-x5-empty-bran-cachid-design.md)。

使用第四次的 IO 副本让 E3D 重新打开分支并执行 CHECK CE。修改描述后 SAVEWORK，库 7999 从 243 前进到 244。优化版描述器读到新描述 `V2-SAVEWORK-VERIFIED`，显式 CACHID 仍为 1，SPAMAP 检查通过。

### 实机复验命令

用有权使用的本机安装和启动器。以下沿用前文的 `$work`、`$project`，给实机门禁和对拍各自分配目录。门禁需一份副本，对拍需两份，另留单库暂存、构建与日志空间。默认遇到其他设计会话立即停止，设置 `-WaitForIdleSeconds 150` 时每次检查最多等待 150 秒。脚本不会关闭其他会话。

```powershell
$install = 'E:\reverse\e3d\shadow_e3d31_gen_model_test'
$runner = 'D:\work\plant-code\old\gen-model\scripts\e3d\run_ams_c_entrymacro.bat'
$liveGate = Join-Path $work 'live-gate'
$parity = Join-Path $work 'x3'
pwsh -NoProfile -File tools/e3d/project_write_gate.ps1 -OriginalProject $project -WorkRoot $liveGate -E3dInstallDir $install -E3dRunner $runner -WaitForIdleSeconds 150
if ($LASTEXITCODE) { throw 'Inspect gate reports and sessions before any further write' }
$cases = @(
    'parity_cases/project/a-wide-pipe-1-member'
    'parity_cases/project/a-wide-pipe-20-members'
    'parity_cases/project/a-pipe-cascade-observe'
    'parity_cases/project/a-pipe-cascade-e3d-set'
    'project_parity_cases/b-empty-bran-spamap'
    'project_parity_cases/b-fitted-bran-spamap'
    'project_parity_cases/d-conn-ph-nozz'
    'project_parity_cases/d-conn-pt-tee'
)
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw 'Frozen input check failed' }
try {
    foreach ($case in $cases) {
        pwsh -NoProfile -File tools/e3d/project_parity.ps1 -Case "tools/e3d/$case" -Project $project -Scratch $parity -InstallDir $install -Runner $runner -WaitForIdleSeconds 150
        if ($LASTEXITCODE) { throw "Inspect $case and its databases before continuing" }
    }
} finally {
    pwsh -NoProfile -File tools/mission/check-samples.ps1
    if ($LASTEXITCODE) { throw 'Frozen input changed' }
}
```

对拍退出 1 表示完成比较但有未豁免差异，退出 2 表示无法判定。两种情况均需先检查当次日志及副本。X5 的复验命令见[实验记录第 10 节](2026-12-14-x5-empty-bran-cachid-design.md)。

要复验 Studio，请把 `$studioExe` 设为已确认依赖当前写入工作树的程序路径，使用另一个空目录。不传 `-StudioExe` 时，`-IncludeGui` 会按相邻 Studio 工程自己的依赖配置构建。启动前用 `cargo tree` 核对其指向。

```powershell
if (-not $studioExe -or -not (Test-Path -LiteralPath $studioExe -PathType Leaf)) { throw 'Set $studioExe to the candidate Studio binary' }
$studioGate = Join-Path $work 'studio-gate'
pwsh -NoProfile -File tools/e3d/project_write_gate.ps1 -OriginalProject $project -WorkRoot $studioGate -E3dInstallDir $install -E3dRunner $runner -WaitForIdleSeconds 150 -IncludeGui -StudioExe $studioExe
if ($LASTEXITCODE) { throw 'Inspect Studio, CLI and SAVEWORK results before another write' }
```

### 中断与恢复

- 早一轮门禁在 CLI 已写入后遇到其他设计会话。核对副本和已发布记录后，只接续实机与空间检查。上表采用此后另一份全新副本从头通过的结果。
- X5 第四例在恢复 `amssys` 时磁盘空间不足，未启动当次 E3D，未进行业务写入。保留失败日志，重新核对两份副本各 2,450 个文件后继续。脚本现按单个文件恢复，先核对目标哈希，需要还原时写到同目录临时文件，核对 SHA-256 后再替换。复制中断或内容截短时原文件保持不变，前置写入不启动。该保证只针对单个文件。换回真实 AMS 副本后，四次准备均通过。再用 `a-pipe-cascade-observe` 实机复验，两侧同步前置会话 1215 后均写入 1216，分支读回正确，七域未豁免为 0。此复验未重复计入上表。
- 优化版首轮在准备第六例时空间不足。随后用独立 IO 副本从冻结起点完成八例，测试前后均核对 2,450 个文件和 575 份冻结样本。没有重放结果不明的写入。

## 运行时预检及历史记录

**当前规则**　自 `a075920` 起，工程门禁与对拍共用的[实机预检](../../tools/e3d/project_runtime.ps1)只确认 `des.exe`、`core.dll` 两个文件存在。两个入口都不再查询运行时签名或发布者。工程变量、设计会话、样本与数据库哈希检查保持不变。

**规则复验**　默认和隔离目录均通过文件检查。对两个脚本分别测试两套安装和缺少 `core.dll` 的目录。前两种输入都进入了后续的设计会话检查，第三种报告缺失文件。六次文件检查均未启动 E3D。后续完整实机门禁使用隔离安装，已顺利完成初始化。

**变更前记录**　当时对拍脚本默认目录的 `des.exe` 签名有效，`core.dll` 为 `HashMismatch`。另一个隔离安装通过了当时对入口和核心文件的预检。对 A 的单成员用例尝试启动一次，初始化 165 秒后超时，启动器退出 124，对拍脚本退出 2。没有执行入口宏，没有新增业务会话。后续核查发现该安装下还有两个未签名的启动模块。旧预检曾拒绝这种组合。下表保留当时的观测结果，不作为启动条件。

| 本轮核对对象 | 版本或签名 | SHA-256 |
|---|---|---|
| 对拍默认目录 core.dll | 1.3.13.0，HashMismatch | `A6CF7129EACE0D277ED877804109CD60322BDD7D0C62BB39EC94A05E97953C4F` |
| 隔离目录 des.exe | 3.1.9.0，Valid | `0B94792B6958E6557BC51BA066C31180AE874C42FB218FDB804A5C09CB109AD0` |
| 隔离目录 core.dll | 1.3.13.0，Valid | `2BDD22EC3222B382E760F50FF927238F65BB9BA70C298A4A9855693F5FEF5271` |
| 隔离目录 Startup.dll | NotSigned | `030D5643B6F83132A6784ECAD8D1D8D9C8AFBB900FD75534D98F4324DE7F9F5B` |
| 隔离目录 E3DNativeFixup.dll | NotSigned | `C11B5B9EC95A2C65F99AF358A42B6C07A7A123D22954FB5EAEAFA50CB3FEC9AA` |

[12 月 9 日的历史回放](2026-12-09-x3-project-apply-parity.md)记录 A 的四例中三例匹配，一例在前置 PIPE 已有 `explicit:order` 差异。当前找到的同名输出为替身结果，哈希与固定归档不匹配，未用它更新历史结论。保留原 X3-R1 差异和豁免表。

当前实机结论只覆盖上述已核对的副本和当次运行。出现报告或提交错误时，先按[恢复指南](2026-12-15-partial-commit-not-atomic.md)读回各库，切勿直接重放 `create_branch`。

## Issue #35 · 双向编辑和独立复测

在 507ad7f 上从 AMS 7999 会话 242 重置并写到 243。20 次 IO 分支提取结果完全一致，显式 CACHID 均为 1。16 次通过，第 4、5、13、14 次 E3D 分别写出 16572025、8708089、16571513、10280441。唯一未豁免差异为 explicit:CACHID。最终脚本另测一次，原生写出 14474361，IO 为 1，退出 1。

原生创建的分支经 IO 修改尾端后由 E3D 保存到 245。IO 创建的分支经原生保存到 244，再由 IO 修改尾端、新增和删除 ELBO，缓存值依次为 1、2、3。E3D 再次保存到 248，读回描述 V2-AFTER-DELETE 和显式值 3，空间检查通过。575 份冻结样本通过。保留精确比较，原生波动原因尚未确定。

## Issue #35 · 成对副本首次分歧

从同一份会话 243 的原生大值库复制两份，分别用 IO 和 E3D 执行操作。另以 IO 初值 1 的库复制两份作为对照。每步保存后读回。四份副本均可由 E3D 保存至 249。

| 会话 | 操作 | 大值 IO | 大值 E3D | 初值 1 两侧 |
|---|---|---:|---:|---:|
| 244 | 修改描述 | 14474361 | 14474361 | 1 |
| 245 | 尾端东向从 12000 移到 13000 mm | 14474361 | 1 | 1 |
| 246 | 插入 ELBO | 14474362 | 2 | 2 |
| 247 | E3D 复开并修改描述 | 14474362 | 2 | 2 |
| 248 | 删除 ELBO | 14474363 | 3 | 3 |
| 249 | E3D 再次保存描述 | 14474363 | 3 | 3 |

首次差异在 245。IO 同时重写了原方向 TDIR，原生只设置 TPOS。两侧后续增删各自加一。当前只有一个大值起点，不能推导所有端点修改都应重置缓存。下一步在同一大值起点分别测只改 TPOS、原值 TDIR 和两者同时设置，并用正常增删产生的 3 做对照。保留精确比较与原始失败。

## Issue #35 · 位置与方向分离对照

从相同起点分别恢复 7999、系统库与通信库，另写相同描述 AXIS-TEST 以确保保存。pos 将 TPOS 东向改到 14000 mm，dir 将 TDIR 重写为原方向西，both 同时执行。下列各行最后两列为显式 CACHID 起值和终值。high 来自原生 243，three 来自增删后的 249。初次方向实验启动器临时盘不足，未新增会话，该次未判定，另用独立副本完成。

- RESULT axis35-high-pos-io 14474361 14474361
- RESULT axis35-high-pos-native 14474361 1
- RESULT axis35-high-dir-io 14474361 14474361
- RESULT ax35r-high-dir-native 14474361 14474361
- RESULT ax35r-high-both-io 14474361 14474361
- RESULT ax35r-high-both-native 14474361 1
- RESULT axis3ctl-three-pos-io 3 3
- RESULT axis3ctl-three-pos-native 3 10280825
- RESULT axis3ctl-three-dir-io 3 3
- RESULT axis3ctl-three-dir-native 3 3
- RESULT axis3ctl-three-both-io 3 3
- RESULT axis3ctl-three-both-native 3 16832633
