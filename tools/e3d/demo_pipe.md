# AMS DN65 管道写入与 E3D 原生导出对比

使用两份独立的冻结 AvevaMarineSample 副本，默认创建直管 /IO-DEMO-065，也可选用带 90° 弯头的 /IO-L-065 或带法兰、垫片和对焊止回阀的 /IO-V-065。writer 使用 e3d-write project-apply，native 使用 E3D NEW PIPE、NEW BRAN 和 SAVEWORK。每侧都另起一个 E3D Design TTY 会话，按名称找到管道，执行 Q ATT 和 EXPORT。整个流程不需要图形窗口。

## 重跑

需要 Windows、PowerShell 7.2 以上、Python 3.10 以上、已配置的 E3D 3.1 TTY 环境、与样本匹配的 schema/e3d31 和同目录的 e3d-write.exe、e3d-descriptor.exe。使用现有的 run_ams_c_entrymacro.bat 和本机登录设置。数据库源路径应指向包含 ams000 的样本工程目录。Root 使用新的独立目录，预留两个样本副本的空间。

```powershell
pwsh -NoProfile -File tools/mission/check-samples.ps1
if ($LASTEXITCODE) { throw '检查冻结样本' }
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner
if ($LASTEXITCODE) { throw '检查本轮日志，勿重放写入' }
pwsh -NoProfile -File tools/mission/check-samples.ps1
```

单独运行 write_demo_pipe.ps1 只做写入和描述符提取。需要核对几何时，使用上面的 verify_demo_pipe.ps1，一次完成写入、原生建模和两侧重开。出现异常时保留现场，查看各自的 runner.txt、attributes.log 和 writer/commit.json。请勿在已有项目中手动执行任一建模宏。

已有完整输出时，从仓库根目录离线复核，不需要再打开 E3D。

```powershell
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer"
python -B tools/e3d/test_demo_pipe.py "$root"
```

| 输出 | 内容 |
|---|---|
| writer/AvevaMarineSample | 写入后的工程，AMS、/ALL、设计库 8000 |
| native/AvevaMarineSample | E3D 原生建模对照工程 |
| 两侧的 export/pipe.rvm | E3D 独立导出的实体模型，关闭保温和障碍物，开启隐式管段 |
| 两侧的 export/attributes.log | 元素名称、引用号、所属关系、关键属性和完整 Q ATT |
| 两侧的 PIPE.json、BRAN.json | e3d-descriptor 提取结果 |
| comparison.json | 成功比对后生成的属性计数、几何、RVM 差异字节位置和归一化哈希 |
| database-check.json | 每一侧导出前后的 EXPNG 及排除该计数器的设计库哈希 |

## 直管实测（2026-12-17）

E3D Design 3.1.9.0。两个工程均从会话 1214 到 1215。PIPE =24384/26731，BRAN =24384/26732。PSPE 为 /UAC1，HSTU 为 /UAC1/CPP00124:P,65。两端开放，未连接设备，无弯头、阀门等管件。这个用例验证单根隐式直管。

- 两份 RVM 各 1760 字节，实测仅偏移 170 的时间数字不同。只将 HEAD 的导出时间置零后，SHA-256 均为 `115b19fe905a6be7d8d8c1d9ebcb8c3bb5f78bf9642a7237967b57f37e5258d3`。
- RVM 中恰有一个圆柱，外径 73 mm，公称通径 DN65，长 4000 mm。把局部 Z 轴和中心变换到世界坐标后，端点为 (50000, 50000, 50000) 和 (54000, 50000, 50000) mm。
- 两侧完整属性日志逐字节相同，PIPE 79 行、BRAN 107 行。描述符各自逐字节相同，PIPE 66 项、BRAN 98 项。两种计数来自不同接口。
- 首次打开写入器副本时，设计库第 0 页偏移 380 的 EXPNG 从 2744 变为 2746。导出前后其余字节一致。原生副本 EXPNG 保持 2746。冻结样本 575 个文件在测试前后均通过检查。
- [#36](https://github.com/happyrust/e3d-io/issues/36) 的旧输入在第 55 行出现 Deldsg unset。新输入沿用两个名词的 FALSE 默认值，并移除 DUTY、INSC、DSCO、PTSP 的字面文本 unset。分支显式提供 PSPE、LHEA 和 LTAI，确保规格和空间条目均正确。

比较器仅适用于该 AMS 样本和相同的 E3D 导出环境，按所选用例检查层级、尺寸和世界端点，且仅忽略 RVM 导出时间。它没有放宽其他模型数据、属性、引用号或运行时身份字段的比较。

## L 型管道验收

用 `-Shape Elbow` 选择 /IO-L-065，用默认的 `Straight` 保留原直管。两者分别使用新的输出根目录。设计会话忙时默认立即退出，可用 `-WaitForIdleSeconds 120` 在每次启动前等待空闲。验证脚本不会关闭其他会话。

```powershell
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner -Shape Elbow -WaitForIdleSeconds 120
if ($LASTEXITCODE) { throw '先检查本轮报告，勿重放写入' }
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Elbow
python -B tools/e3d/test_demo_pipe.py "$root" --shape Elbow
```

单独写入可运行 `pwsh -NoProfile -File tools/e3d/write_demo_pipe.ps1 -Root $freshRoot -Bin $bin -Project $sample -Shape Elbow`。这个命令只创建 writer 侧工程。原生参考宏 demo_elbow_create.mac 仅由验证脚本在独立副本内运行。

1. writer 读取 demo_elbow.json，在副本内借已有 PIPE =24384/2516 做 create_branch 选型预演。通过 UAC1、DN65 和 STYP ELA 选出 /UAC1/CPP00124:P,65 和 /UAC1/CPE00508:EL,65,65。selection.json 里的临时分支编号只供预演使用。
2. 以查询结果填写 PSPE、HSTU、SPRE 和 LSTU。在 /1RX03-MSUP 下预演并一次提交 PIPE、BRAN、ELBO。两次预演均核对设计库哈希，正式提交只增加一次会话。实际编号见 writer/commit.json。
3. native 用 E3D 的 NEW PIPE、NEW BRAN、NEW ELBO 和 SAVEWORK 独立建模。两侧各重开一个 TTY 会话，按名称查属性和管口，导出 RVM，执行 CHECK CE。只允许 A10 和 B10 两项开放端提示。spamap-check.json 记录 confirmed 规则检查，spamap.json 保存实际读取的三条空间索引。
4. 离线程序校验管道层级、两个圆柱和圆环弯头，按 RVM 变换换算世界坐标。管口与两段直管的接缝误差均须小于 0.01 mm。RVM 只排除 HEAD 内的导出时间，其余字节必须一致。完整属性日志、PIPE、BRAN 和 ELBO 的描述符文件分别逐字节比较。

### 2026-12-17 实测

E3D 3.1.9.0，AMS /ALL，设计库 8000。两侧从会话 1214 进入 1215。起点 (50000, 50000, 50000) mm，先向东再向北，转角交点 (54000, 50000, 50000) mm，终点 (54000, 52000, 50000) mm。弯头两端分别在 (53905, 50000, 50000) 和 (54000, 50095, 50000) mm。

| 项目 | 实测结果 |
|---|---|
| 直管净长 | 3905 mm 和 1905 mm，外径 73 mm |
| 弯头 | 90°，中心线半径 95 mm，全线中心线长 5959.226 mm |
| RVM 接缝误差 | 0.001407 mm 和 0.001382 mm |
| Q ATT | PIPE 79 行、BRAN 107 行、ELBO 60 行 |
| 数据库描述符 | PIPE 66 项、BRAN 98 项、ELBO 68 项 |
| 空间索引 | BRAN 头段、ELBO 本体、ELBO 后段共 3 条 |
| 离线错误样本 | L 型 18 组、直管 9 组均拒绝 |

RVM 各 1760 字节，归一化后 SHA-256 均为 `8a8d7d2d8068132ffc0074865298f8419b44efc0054763f3f4641f4fb95d888a`。设计库首次重开时 writer 侧 EXPNG 从 2744 变为 2746，native 侧保持 2746，两侧各自其余字节均未变。验收仅覆盖该 AMS 样本中的固定 DN65 线路，两个外端未接设备。

## 法兰、垫片与止回阀组合管道

用 `-Shape Valve` 创建 /IO-V-065，输出目录必须是新目录。已有验收结果可以直接运行下面两条 Python 命令。

```powershell
pwsh -NoProfile -File tools/e3d/verify_demo_pipe.ps1 -Root $root -Bin $bin -Project $sample -InstallDir $install -Runner $runner -Shape Valve -WaitForIdleSeconds 120
if ($LASTEXITCODE) { throw '先检查本轮报告，勿重放写入' }
python -B tools/e3d/compare_demo_pipe.py "$root/native" "$root/writer" --shape Valve
python -B tools/e3d/test_demo_pipe.py "$root" --shape Valve
```

只写入独立副本时，运行 `pwsh -NoProfile -File tools/e3d/write_demo_pipe.ps1 -Root $freshRoot -Bin $bin -Project $sample -Shape Valve`。以后需要原生对比时给 verify_demo_pipe.ps1 另一个新目录。

### 选型与布局

从 E 50000 沿东向走到 E 54000，N 和 U 均为 50000，单位 mm。管道和分支下依次挂接 7 个管件。阀门采用 UAC1 的对焊止回阀，两侧各通过一段直管连接到一组配对法兰。每组法兰之间有一片垫片。法兰的 FBH 面接垫片的 GBH 面，BWD 端接直管。

| 顺序 | 类型 | UAC1 选型 | 原点 E（mm） | 到达口 → 离开口 | 出口接管 |
|---|---|---|---:|---|---|
| F1 | FLAN | FWA | 51000 | 2 → 1 | 无 |
| G1 | GASK | 自动 | 51000 | 1 → 2 | 无 |
| F2 | FLAN | FWA | 51003.2 | 1 → 2 | 有 |
| V1 | VALV | SHOP=false、LCHKA | 52000 | 1 → 2 | 有 |
| F3 | FLAN | FWA | 53000 | 2 → 1 | 无 |
| G2 | GASK | 自动 | 53000 | 1 → 2 | 无 |
| F4 | FLAN | FWA | 53003.2 | 1 → 2 | 有 |

demo_valve.json 仅用于 create_branch 预演。写入器检查选型顺序和预演得到的出口管段，将管材赋给 BRAN 的 HSTU 及 F2、V1、F4 的 LSTU，再一次提交 PIPE、BRAN 和 7 个管件。重复类型按成员编号保存为 F1.json、G1.json 等独立文件。原生侧以 demo_valve_create.mac 独立建模。两侧分别重开并使用 demo_valve_export.mac，以 PREC 4 DP 查询 14 个管口，避免 3.2 mm 的垫片厚度被舍入。

### 2026-12-17 实测

E3D Design 3.1.9.0，AMS /ALL，设计库 8000。两侧均从会话 1214 进入 1215。PIPE、BRAN 及各管件的引用号依次为 =24384/26731 至 =24384/26739。CHECK CE 只有 A10 和 B10 两个开放端提示。

| 检查 | 结果 |
|---|---|
| 完整 Q ATT | 578 行。PIPE 79，BRAN 107，FLAN 各 56，GASK 各 53，VALV 62。两侧日志逐字节相同 |
| 数据库描述符 | 626 项。PIPE 66，BRAN 98，FLAN 各 67，GASK 各 63，VALV 68。9 份文件逐字节相同 |
| SPAMAP | 分支头段 1 条、管件本体 7 条、出口管段 3 条。共 11 条，confirmed 规则通过 |
| RVM | 两侧各 5280 字节，11 个分支子容器，20 个图元。仅 HEAD 中的时间不同 |
| DN65 直管 | 外径 73 mm，4 段净长依次为 888.88、777.68、780.88、885.68 mm |
| 连接 | 10 处接缝最大误差 0.001742 mm，小于 0.01 mm |
| E3D 重开 | writer 的 EXPNG 从 2744 变为 2746，native 保持 2746。各自设计库其余字节未变 |

RVM 仅对 HEAD 导出时间置零后，两侧 SHA-256 均为 `5a1b03b6cebf7a6c47466723e95d112816cadfc687a569320f2bd37788bdac77`。E3D 管口给出的阀门面间距为 216 mm，垫片厚度各为 3.2 mm。RVM 采用单精度米制坐标，换算后测得阀门面间距 215.999 mm，两组法兰间距各 3.197 mm。阀体的 8 个图元中有两个位于焊口的零长锥台。垫片仅有空容器，结合管口、法兰间距、属性和点状空间索引验证。该样本未接外部设备，未做图形界面验收。

三种线路均已用全新工程副本回归。离线测试覆盖直管 9 组、弯头 18 组、阀门组合 35 组错误输入，包含两侧同时缺件或索引出错的情况。
