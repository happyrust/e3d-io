# 取证：带 SPRE 的 SCTN 的 SPAMAP 包围盒——MBXSTL 目录型材扫掠（A7，wp/a7-sctn）

日期：2026-12-06
任务：`docs/plans/2026-12-03-full-database-write-out-plan.md` A7 的剩余缺口：带 SPRE 的 SCTN（目录型材）
场景：`tools/e3d/parity_cases/create/sctn-catalogued`、`create/sctn-catalogued-tos`、`structure/move-sctn-catalogued`

> 接 `docs/evidence/2026-12-06-a7-section-aabb.md`（`BOXELE`、`MBXSTL` 无目录分支、`GTPSPE`、`GTDIRS`、`MBXPOI`）与
> `docs/evidence/2026-12-06-a7-catalogued-nozzle.md`（目录链、参数求值）。交稿前跑
> `powershell -NoProfile -File tools/ida/check_evidence.ps1 docs/evidence/2026-12-06-a7-sctn-profile.md`。

## 环境

本轮首条与末条调用对两个 IDB 各跑一次 `ib.ps1 env`。

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | 9.2（两个实例相同） |
| HEAD | `c35ba9bca3dfd93426719718d0ee99f746741daa` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91` |

## 结论

SCTN 是 `getBoxType` 的 box type 1，`BOXELE` n = 101–102 以第 6 参 `&unk_10B68EF4`（= 0）调 `dbboxlib/MBXSTL` @ `0x10368418`。SPRE 给出目录型材时，`MBXSTL` n = 257–269：`CSTCAT`、`DGOTO(GSTR)`、`CONCAT(元素系, GTSTDT 局部系)` 交 `dbboxlib/MBXGST` @ `0x1036D98C`。整条链实现于 `src/spatial/branch/section_box.rs`，矩阵按 Core3D 的列主序 + 原点存放，乘加次序照抄。

### 局部系与端点（`dbboxlib/GTSTDT` @ `0x1036CEC4`）

- n = 41–49：SCTN（821683）跳过 TMPL 分支（反汇编 `0x1036CF0F`：`var_D8` 初值 0，只在非 SCTN/GENSEC 时置 −1）。
- n = 123–166：SPRE（@ `0x10B690EC`）→ `catdblib/CGOCAT` @ `0x103B7CE4`（SPRE；TABITE（83083448）走 PRTREF；有 CATR（@ `0x10B6EB9C`）就走一次）→ GSTR（@ `0x10B690F4`）。取不到时几何集为 0，`MBXSTL` n = 214–235 退到两端框（`SectionProfileBox::TwoEnds`）。
- n = 107–116：`IFCOMP(SCTN)` 非 0，局部系旋转 `pllib/PICAOR` @ `0x103A59EC`（n = 29–33：`GSCORI` 后 `ROTNAX`），原点 `pllib/PICOPS` @ `0x103992EC` → `pllib/GCORG3` @ `0x103AA08C`。
- n = 174–197：POSS（@ `0x10B69100`）、POSE（@ `0x10B69104`）经 `TRAVCI`，DRNS（@ `0x10B69108`）、DRNE（@ `0x10B6910C`）经 `MVMLTI` 进局部系；DRNS 的 z 绝对值小于 0.001 时取 `VUNIT(3)`，z 为负时乘 −1（@ `0x10B690B8` = `BFF0000000000000`）；DRNE 同样，z 为正时乘 −1。

`pllib/GSCORI` @ `0x103A306C`：`GTPSPE` 取 POSS、POSE；`sub_1039F128` → `pllib/GTDIRS` @ `0x103A4060` n = 92–116：方向 = `VNORM(POSE − POSS)`（长度不过 0.001（@ `0x10B6DD90`）时改用 DRNS，e3d-io 拒写），up = `VUNIT(3)`，方向的水平长度不过 5e-6（@ `0x10B6DD98`）时 up = `VUNIT(2)`；`ORNMAT(方向, up)`（Core_IDB @ `0x560F1C8`：v = norm(z × b)，x = −v、y = v × z、z = 方向，长度不过 5e-6 为错误 204）；BANG（@ `0x10B6DC84`，`DGETI` 读整数百分之一度）÷ 5729.577951308232（@ `0x10B6DC60`）后 `ROTMAT`（@ `0x560FECC`：列主序 [cos, sin; −sin, cos]）与 `MTMULT(…, 3, 2, 2)`（@ `0x560EB58`）转前两轴，第三轴原样。

`pllib/ROTNAX` @ `0x103A3398`：`pllib/GTNAID` @ `0x103AC154` 找中性轴 p-line——SPRE →（TABITE 的 PRTREF）→（SPCO（829324）/GPART（11515723）的 CATR）→ PSTR（@ `0x10B6E3EC`）；PSTR 的 NARE（@ `0x10B6E3F0`）设了时，它的 OWNER 须是 PSTR 且 PKEY（@ `0x10B6E3FC`）为 NA（531482）、NAXI（726125）或 ZAXI（726137）；没设时取 FIRST/NEXT 里第一个这样 PKEY 的成员。找到时 `pplib/GPLDET` @ `0x103C2724`（PLIN（813904）：PX、PY、DX、DY 经 `YPARAM`，PLAX 两字经 `GTPLAX`）给角 α，`ROTMAT(π/2 − α)`（π/2 @ `0x10B6DC90` = `3FF921FB54442D18`）转前两轴；没有 p-line 时 `MCOPY(dst, src)`（@ `0x5263A30`）原样。GPLDET 出错时 `PICAOR`、`GCORG3` 都失败，e3d-io 拒写。

`pllib/GCORG3` n = 32–47：`pllib/GJLORI` @ `0x10399B54` 取 JUSL p-line 的 (PX, PY)——`pllib/GTJLID` @ `0x103AC744`：`GATIN1(JUSL)`（@ `0x10B6E428`）成功时 `sub_103A89BC` @ `0x103A89BC` 在 PSTR（SPRE → SPCO 的 CATR）里 `DFINDI` PKEY = JUSL 的成员，找不到或 JUSL 读不出时退到 `GTNAID`；`GJLORI` 算的转角随后被 `ROTNAX` 的输出覆盖（两者写同一个 `v13`），只剩偏置。原点 = POSS − `MVMULT(R_rotnax, (PX, PY, 0))`。`ROTNAX` 开头 `*a7 = 0`，所以 JUSL p-line 的 PLAX 出错不影响结果。

### 型材扫掠（`MBXGST`、`QSPROF`、`MBXSPR`）

- `MBXGST` n = 67–161：FIRST/NEXT 遍历 GSTR 成员；`GATIN1(OBST)`（@ `0x10B6920C`）为 1 置 bit0、为 2 置 bit1（读不出时 `GATIN1` 不写，沿用上一个值）；`BOXELE` 传入的第 6 参为 0，n = 79 的筛选恒真，所有成员都框。SREC（594640）、SANN（817255）e3d-io 拒写；SPRO（840259）交 `pplib/QSPROF` @ `0x103B8410`；其他名词跳过。
- `QSPROF` n = 35–94：原点 (PX, PY, 0)（`YPARAM`，SPRO 的模板没有 PX/PY 时为 0），PLAX（@ `0x10B6EC98`）两字经 `pplib/PIPLAX` → `pplib/GTPLAX` @ `0x103C5FB8` 得角 X，旋转 X − π/2（`cos`、`sin` 填列主序 [c, s, 0; −s, c, 0; 0, 0, 1]）；错误 213（PLAX 是 p-line 键）走 `PIPLID` / `PIPLDT`，e3d-io 拒写；其他错误该 SPRO 不框。
- `GTPLAX` + `sub_103C42A0` @ `0x103C42A0`：码表 `dword_10DAA180` = 1、2、±12、±15、±21、±24、±42、±45、±51、±54。1、2 为 +、−，第二字 1、2 为 X、Y（+X 0、+Y π/2、−X π、−Y −π/2）；负码第二字是百分之一度（÷ 5729.577951308232 @ `0x10B6FC18`），按码的十位与个位取 θ、π/2 ± θ、π ± θ、θ − π/2、−θ − π/2；正码 > 2 时第二字由 `sub_103C12B8` 求值（未读，e3d-io 拒写）；不在表里而 `b + 1000·|a| − 531442` 不超过 `0x17179147` 时为错误 213；最后折回 (−π, π]。
- `MBXGST` n = 116–155：`CONCAT(截面系, 型材系)`；端点 `TRAVCI`、端向 `MVMLTI` 进型材系，端面 (n, n · 端点)；两端面的 z 分量都不为 0 才交 `dbboxlib/MBXSPR` @ `0x10375A70`，返回 0 时 `MBXADD`。
- `MBXSPR` n = 22–45：FIRST/NEXT 遍历 SPRO 成员，SPVE（646345）的 PX、PY 经 `YPARAM`，`mathlib/ZPRJPL` @ `0x5611A7C`（c 为 0 时 z = d，否则 (d − a·x − b·y) / c）分别投到两端面，各 `MBXPOI`；没有 SPVE 时返回 −1，不并入。

### flags 与成员

`BOXELE` n = 85–89 对 SCTN 自身 OBST 置位（SCTN 的模板没有 OBST），`MBXGST` 加 GSTR 成员的位；`GTGINS` 的保温位 e3d-io 不算，SCTN 有 ISPE 时拒写。`MPBOX2` 对 IMAP 5 的 SCTN 并入 IMAP 3 成员（SNOD）的框与 OBST 位，与无目录 SCTN 相同（`BuiltInAabb::compute_with_own_box`、`rules::flags_of_a_profiled_section`）。

## 核对

- Corpus（`tests/spamap_aabb_real.rs` 的 `every_catalogued_section_is_held_against_its_stored_entries`，挂 `ams5052`–`ams5054`、`ams7351`、`ams6890`）：E3D 写了条目、带 SPRE 的 SCTN 共 2 632 个；可达 1 985 个（`ams7999_0001` 1 981 个，GSTR 为三个或两个 SPRO；`ams8000_0001` 4 个，`ams6890` 的单 SPRO 型材）全部逐字相同，含 flags 2 与 SNOD 成员的并入。不可达：623 个的 SPRE 在 db 7600，安装里没有这个库；24 个（`ams8000_0001`）指向 `ams5052` 里已不存在的 13244/271598、13244/271629、13244/271645。
- 语料里 JUSL 全是 NA、NARE 全设、SPRO 的 PLAX 全是 [1, 2]（+Y，型材系不转），BANG 有 0、±90、180 与 40 多个其他角度，DRNS / DRNE 有斜端。
- 真机（`tools/e3d/parity_matrix.ps1`，先拿 cargo 锁再拿真机锁）：`create/sctn-catalogued`（SPRE 21438/3313，水平，BANG 30）、`create/sctn-catalogued-tos`（SPRE 21438/3250，竖直，BANG −90，JUSL TOS，原点偏 0.5 PARA[1]）、`structure/move-sctn-catalogued`（SCTN 24384/25639，`ams6890` 型材，移到 FRMW 24384/49）PASS，写侧报告 `aabb` 为 `BuiltIn`。同轮回归 create 22/22、structure 9/9、branch 6/6、smoke 5/5 PASS；`tools/mission/check-samples.ps1` 每轮前后 575 个文件全部一致。

## 复现命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036A31C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10368418
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036CEC4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x1036D98C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A59EC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A306C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A4060
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A3398
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103AC154
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103AC744
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103A89BC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103992EC
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103AA08C
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10399B54
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103C2724
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103C5FB8
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103C42A0
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B8410
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x10375A70
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103B7CE4
powershell -NoProfile -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x103C453C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x560F1C8
powershell -NoProfile -File tools/ida/pseudo.ps1 0x560FECC
powershell -NoProfile -File tools/ida/pseudo.ps1 0x560EB58
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526CA74
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C8EC
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526C67C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x526B724
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5263A30
powershell -NoProfile -File tools/ida/pseudo.ps1 0x5611A7C
powershell -NoProfile -File tools/ida/pseudo.ps1 0x55FB7B4
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, read_i32(a) AS v FROM (SELECT 0x10DAA180 AS a UNION ALL SELECT 0x10DAA184 UNION ALL SELECT 0x10DAA188 UNION ALL SELECT 0x10DAA18C UNION ALL SELECT 0x10DAA190 UNION ALL SELECT 0x10DAA194 UNION ALL SELECT 0x10DAA198 UNION ALL SELECT 0x10DAA19C UNION ALL SELECT 0x10DAA1A0 UNION ALL SELECT 0x10DAA1A4 UNION ALL SELECT 0x10DAA1A8 UNION ALL SELECT 0x10DAA1AC UNION ALL SELECT 0x10DAA1B0 UNION ALL SELECT 0x10DAA1B4 UNION ALL SELECT 0x10DAA1B8 UNION ALL SELECT 0x10DAA1BC UNION ALL SELECT 0x10DAA1C0 UNION ALL SELECT 0x10DAA1C4)"
powershell -NoProfile -File tools/ida/sql.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 "SELECT printf('0x%X', a) AS ea, printf('%016X', read_i64(a)) AS v FROM (SELECT 0x10B6EC60 AS a UNION ALL SELECT 0x10B6FC18 UNION ALL SELECT 0x10B6FC20 UNION ALL SELECT 0x10B6DC90 UNION ALL SELECT 0x10B6DD90 UNION ALL SELECT 0x10B6DD98 UNION ALL SELECT 0x10B690B8)"
cargo test --lib section_box
cargo test --release --test spamap_aabb_real every_catalogued_section -- --nocapture
cargo run --release --example sctn_profile_probe -- D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000\ams7999_0001 D:\AVEVA\Projects\E3D3.1\AvevaMarineSample\ams000 2
powershell -NoProfile -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -File tools/ida/ib.ps1 env
```

## 反例

无。曾按 IDA 把“目录元素不在挂载库里”当作 `DGOTO` 失败、退到两端框，`ams8000_0001` 的 24 个 SCTN 反证了这一点（E3D 存的是型材框，flags 2）：E3D 当时读的目录会话里有这些元素，e3d-io 现在把它们算作断链拒写。
