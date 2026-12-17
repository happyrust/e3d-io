# 取证：原型 A 的项目级写入（X3）

2026-12-09 以 `wp/project-write-next` 的 `cb6c2c90` 为基线完成离线验证。2026-12-17 已完成 X3 八例实机对拍，十次逐库比较均无未豁免差异。详见文末的实机记录。

## 实现与本次验证

四个案例沿用 `tools/e3d/parity_cases/project/` 原目录及原有 PML、前置和离线矩阵数据。每个案例新增 `project.json`、`dbs.txt`。前三项调用原生 `create_branch`；最后一项用 `project-apply` 的 batch 功能执行原始、属性有序的 `ops.json`，不把一次 SAVEWORK 人为拆开。两个 setup 的父 PIPE 只创建一次，使用实际分配的 refno；走真机路径时会把同一份前置 DB 复制给 E3D。

| 案例 | 父 PIPE / 原始目的 | 本轮真实项目 CLI 离线 dry-run | 本轮 E3D |
|---|---|---|---|
| a-wide-pipe-1-member | 24384/2499，原有 1 个成员 | 通过，拟分配 BRAN 24384/26731 | 未运行 |
| a-wide-pipe-20-members | 24384/2528，原有 20 个成员 | 通过，拟分配 BRAN 24384/26731 | 未运行 |
| a-pipe-cascade-observe | 含 17 个非默认属性的前置 PIPE；观测 BRAN 继承 | 前置会话 1215 实际提交，PIPE 24384/26731；拟分配 BRAN 24384/26732 | 未运行 |
| a-pipe-cascade-e3d-set | 同会话先设 TPRESS 后设 PLANU，再插入 BRAN | 前置会话 1215 实际提交，同一批 2 项操作；拟分配 BRAN 24384/26732 | 未运行 |

四份退出码均为 0；报告均为 `dry_run=true`、`error=null`，主库均为隔离 IO 副本中的 `ams8000_0001`（DB 8000）。每例 dry-run 前后比较目标 DB 哈希；只复制了一份 IO 项目，未生成 E3D 副本、日志或 `diff_*.json`。契约测试核对独立 PML 的父、命名、两操作次序，以及七项统计缺失/矛盾时不能判通过。既有 B/D 的四份清单均保留兼容。

## 可复现命令（隔离的 Windows 工作树）

```powershell
$env:CARGO_NET_OFFLINE = 'true'
$cases = 'a-wide-pipe-1-member','a-wide-pipe-20-members','a-pipe-cascade-observe','a-pipe-cascade-e3d-set'
$project = 'D:\work\plant-code\e3d-io-samples\AvevaMarineSample'
$scratch = Join-Path (Split-Path -Qualifier $project) ('\e3dio-x3-' + [guid]::NewGuid().ToString('N'))
pwsh -NoProfile -File tools/e3d/test_project_parity_fixtures.ps1
foreach ($case in $cases) {
  pwsh -NoProfile -File tools/e3d/project_parity.ps1 -Case "tools/e3d/parity_cases/project/$case" -Project $project -Scratch $scratch -PrepareOnly
  if ($LASTEXITCODE) { throw "case failed: $case" }
}
```

编译使用当前工作树的 `forge build --bin e3d-write --bin e3d-descriptor`。冻结源 SHA-256（每个案例前后核验）：

- `ams000\ams8000_0001`：`B866295A5ECCA16C3114D508143FFEB34C7E6473EACB4B0B7BCEB5BD14B3CD56`
- `ams000\amssys`：`B07A37D33036E10A18C50FA0B22C5641040AE65C8673D27CBF1CB45C9464AF69`
- `ams000\amscom`：`BBC963FE89EE74A7ACFC714B9D602AC29B08E08EB0D466C928F283152EE82D07`

## 12 月 9 日尚未满足的验收条件

当时默认 E3D 3.1 安装的 `des.exe` 厂商签名有效，但 `core.dll` 的 Authenticode 状态为 `HashMismatch`；检查的其他标准位置也没有确认完整且签名有效的安装。因此没有启动 E3D、没有报告本轮七域字段对拍通过或新 NF。后续对拍使用能正常初始化的 E3D 运行目录、冻结 AMS 的隔离副本和逐例独立 PID，逐例核对 `session/page0/base/elements/record/table/page1` 的原始/未豁免差异。此前 `apply` 的真机记录和 StandIn 不能代替本轮 `project-apply` 的真机验收。compact PIPE 无对应样本，未测。

## 补充：实际提交与历史快照回放（不是本轮真机验收）

在另一份新建的 IO 副本上实际提交四个操作。参考侧只读取 12 月 8 日每例保存的 `e3d_db`；没有执行归档中的程序、脚本或宏。用固定 SHA-256、逐例 PML 完成标记、原 diff 标识的数据库与会话、随后正常退出的会话一起核对参考数据。归档根的汇总表后来被其他案例复用，不能作为这四例的成绩单。当前侧保留每例实际提交后的 DB、副本前置对照与正式 diff。参考文件和冻结源在前后复核未变。

下表为各域的**原始差异数/未豁免数**。相同的是“没有未豁免差异”，不是字节完全相同。

| 案例 | 原/现会话 | session | page0 | base | elements | record | table | page1 | 结果 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---|
| a-wide-pipe-1-member | 1215/1215 | 9/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 | 匹配 |
| a-wide-pipe-20-members | 1215/1215 | 9/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 | 匹配 |
| a-pipe-cascade-observe | 1216/1216 | 11/0 | 4/0 | 0/0 | 0/0 | 1/1 | 2/0 | 0/0 | 有差 |
| a-pipe-cascade-e3d-set | 1216/1216 | 12/0 | 4/0 | 0/0 | 0/0 | 0/0 | 2/0 | 0/0 | 匹配 |

**X3-R1（历史基线差异，保留非零判定）：** 级联观察的父 PIPE `24384/26731` 在操作前会话 1215 即有 `explicit:order` 差异：历史数据中 `TPRESS` 在 `PTSP` 后，当前前置数据中在 `DSCO` 前。操作后会话 1216 的这条差异对象与操作前完全相同。没有新 BRAN 的未豁免记录差异，不能把旧父记录的顺序差归为此次建 BRAN 所致；亦未修改 writer、夹具属性顺序或豁免表去消掉它。前置会话另有一个 page1 差异，不能将两个起点称为逐字节相同；正式提交的 page1 为 0/0。严格结果是 **4/4 已提交、3/4 历史回放匹配、1/4 保留差异、当前 E3D 运行 0 次**。

离线复现（`$archive` 指向保存四个原始 A 案例的目录，`$fresh` 必须不存在）：

```powershell
pwsh -NoProfile -File tools/e3d/project_parity_replay.ps1 -Archive $archive -Project $project -Scratch $fresh
```

退出 1 表示已正常比较且有未豁免差异，不是四笔事务失败；退出 2 为不可判定。复核 `historical-replay.json` 和各案例的 `replay.commit.json`、`replay.current.db`、`replay.baseline.diff.json`、`replay.diff.json`。四份参考 SHA 固定在[回放脚本](../../tools/e3d/project_parity_replay.ps1)；历史差异的上下文见[原型 A 取证](2026-12-08-n1-prototype-a-bran-under-pipe.md)。

复制的 AMS evars 必须与审过的固定版本哈希一致，且 `AMS000` 解析到私有副本。启动器的 PID 文件限定为当次新路径。启动前再次检查 `des.exe` 和 `core.dll` 两个文件是否存在，以及是否已有设计会话。运行时签名要求已于 `a075920` 移除。已在不启动 E3D 的情况下验证本次副本可通过路径检查、错根会被拒绝。

## 2026-12-17 实机对拍

E3D 3.1 和 `project-apply` 分别使用 AMS 的独立副本。先核对数据库起点哈希，再检查宏的当次标记、退出码、PML 错误和新增的业务会话。级联用例只创建一次父管，把同一份前置库复制给两端。每个对比域均使用原有的 [豁免表](../../tools/e3d/parity_exempt.tsv)。

在 `c71d07f` 上，八例中七例匹配，十次逐库比较中九次匹配。唯一差异出现在 `b-empty-bran-spamap` 的 BRAN `24383/101743`。E3D 的头字 10 为 `0x200E0000`，显式 CACHID 为 1。IO 的头字为 `0x200D4000`，CACHID 为模板默认值 0。record 域的两项差异均未豁免。[X5 实验](2026-12-14-x5-empty-bran-cachid-design.md)给出了触发条件与反例。

以下为写入实现 `40a85ff` 的完整复验。两端业务会话号一致。每个数字为**原始差异数 / 未豁免数**。最后一列的五个域分别为 base、elements、record、table、page1，每个域均为 0/0。

| 案例 | 库号 | 业务会话 | session | page0 | 其余五域各自 |
|---|---:|---:|---:|---:|---:|
| a-wide-pipe-1-member | 8000 | 1215 | 7/0 | 2/0 | 0/0 |
| a-wide-pipe-20-members | 8000 | 1215 | 7/0 | 2/0 | 0/0 |
| a-pipe-cascade-observe | 8000 | 1216 | 9/0 | 2/0 | 0/0 |
| a-pipe-cascade-e3d-set | 8000 | 1216 | 10/0 | 3/0 | 0/0 |
| b-empty-bran-spamap | 7999 | 243 | 10/0 | 2/0 | 0/0 |
| b-fitted-bran-spamap | 7999 | 243 | 12/0 | 3/0 | 0/0 |
| d-conn-ph-nozz | 7999 | 243 | 9/0 | 2/0 | 0/0 |
| d-conn-ph-nozz | 7997 | 524 | 5/0 | 1/0 | 0/0 |
| d-conn-pt-tee | 7999 | 243 | 9/0 | 2/0 | 0/0 |
| d-conn-pt-tee | 7997 | 524 | 5/0 | 1/0 | 0/0 |

**八例、十次逐库比较均通过。** 共 103 项原始差异，其中 session 83 项，page0 20 项，未豁免差异为 0。空分支两侧均读到 `0x200E0000` 和显式 CACHID 1。跨库两例分别核对 NOZZ 和 TEE 的 CREF。级联观察的父管读回一致，同一起点未复现 X3-R1。前文记录的历史回放仍保留那一项差异。当前样本仍未覆盖 compact PIPE。

[验收记录](2026-12-17-write-validation.md)给出本轮实机命令和范围。
