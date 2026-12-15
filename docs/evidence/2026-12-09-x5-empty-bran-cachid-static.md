# X5 静态复核：空 `BRAN` 的 `CACHID`

日期：2026-12-09。范围：原型 B 的留存会话、W5 基线写出路径，以及已有的 `ida-bridge` 反编译记录。**现有证据足以更正差异描述，尚不足以改写规则。** 未另启 E3D/IDA，未写数据库、IDB 或冻结样本，未改 `src/write`。

## 结论

- N2 的空分支 `BRAN 24383/101743`：E3D 存在 `CACHID=[3072, 1]`，同场景的 e3d-io 没有该字段。W5 的带 `ELBO` 分支：E3D 和 e3d-io **都**有 `CACHID=[3072, 1]`。不应把「带成员对拍无差异」解释为「E3D 没写该字段」。
- N2 文档 §4 写的是 `[3072, 20765113]`。当前保留下来的 N2 `session-diff` 和两份相应的原始副本都支持前述 `1 / 缺`，不支持 `20765113`。不能把当前文件当作当时所有运行的副本；旧数值的来源未找到，不将它删去或按它实现。
- 当前实现何以这两次写出不同，可以从 `cachid.rs` 解释。E3D 为何在这个无成员的样本上生成该值、何时会生成，以及是否另有高值路径，仍未证实。不要硬编码 `20765113`，也不要把本次的 `1` 推广为所有新建 `BRAN` 的固定初值。

## 环境与证据身份

| 项 | 本次只读核对 |
|---|---|
| 仓库 | `wp/project-write-next`，源码基线 `cb6c2c9`；另外读 `src/record/block.rs` 和 `src/write/record.rs` 确认磁盘布局。 |
| IDA Bridge | Windows 本机现有安装；经仓库 `tools/ida/ib.ps1` 访问 `127.0.0.1:8765`。`env` 返回 93：没有已连接的实例打开目标 `core.dll.i64`。本次没有获取任何新的 IDA 反编译/交叉引用结果。 |
| 本地 IDA | `ida.exe`、`idalib.dll` 版本为 `9.2.25.0904`，Authenticode 返回 `NotSigned`。无法按本轮条件验证启动来源，未打开分析副本，也未触碰已有 IDB/服务。 |
| 静态 IDB 文件 | `D:/ida_scratch/plant3/core.dll.i64`，SHA-256 `353EAD22B0A834972F2CD209AEA4564F7C618E9D5CAE92DA27FBC49A00401B91`。只读取文件标识，没有从当前 IDB 内读取加载器或输入哈希。 |
| 两份 DLL | 与 IDB 同目录的 `core.dll`：`3C1F52DA4E893D939ED646B8AD91DB7DABBD8307BFCE66AB7F4D5AE5A419417D`；N2 证据指定的真机目录 `E:/reverse/e3d/shadow_e3d31_gen_model_test/core.dll` 现存文件：`A6CF7129EACE0D277ED877804109CD60322BDD7D0C62BB39EC94A05E97953C4F`。大小均为 `50071544`，SHA 不同；不能把现存 DLL 等同于 IDB 的输入或已证明当时载入的镜像。 |
| 采用的历史 IDA 记录 | `docs/evidence/2026-09-22-core-dll-record-draft-data-flow.md` §2.1、§2.3、§2.7：`4CEIL` `0x5AB2D40`、`4SCEA` `0x5AB7B90`、块写入 `0x5AEC110`。这些是历史环境里的地址，不是本次重新验证的现场地址；没有取得针对 `CACHID` 值生成者的新调用链。 |

## 直接复查留存副本

输入均为之前隔离工作目录中的 `side/AvevaMarineSample/ams000/ams7999_0001`。用只读映射按大端字扫描并定位同一 `refno=24383/101743`、名词 `BRAN`、属主 `PIPE 24383/66458` 的记录；核对头部的 explicit 块指针、块 kind/属主、`NAME` 标记，再逐项解码。不是重新执行 `session-diff` 或真机写盘。

| 留存根 / 侧 / `NAME` | SHA-256（DB） | 头字 10；成员字 / 显式字 | `CACHID` |
|---|---|---|---|
| `D:/e3dio-parity-n2` / `e3d` / `…B-EMPTY` | `E4E121F76C86FC9DB605BEC3260AF140FF27481EB7A5E6A8637426EA5184F9FE` | `0x200E0000`；`0 / 56` | `[3072, 1]` |
| `D:/e3dio-parity-n2` / `io` / `…B-EMPTY` | `05E68206902FF6910472EB0DF85B34F6582324CF3669A66DC5566645CD34C257` | `0x200D4000`；`0 / 53` | 缺 |
| `D:/e3dio-parity-w5-b` / `e3d` / `…B-FITTED` | `ACED85746B0EC2106C5FB4F078566426F589FCC8BC0FC20A747B662EDCD2DC99` | `0x200E0002`；`2 / 56` | `[3072, 1]` |
| `D:/e3dio-parity-w5-b` / `io` / `…B-FITTED` | `AA5BCA96D2D316BDBD94A59FBE555E19E1FE2CD2A54900098DA7AD85C16A991E` | `0x200E0002`；`2 / 56` | `[3072, 1]` |

- 核对位置：四条 BRAN 记录均在 2048 字节页的第 `30050` 页，偏移分别为 `400 / 4 / 400 / 4` 字节；各自 explicit 块页内偏移为 `744 / 348 / 772 / 376` 字节。块里有 `E3DIO-N2-B-EMPTY` 或 `E3DIO-N2-B-FITTED` 名称，避免把复用同一目录/RefNo 的不同场景混起来。
- 留存 JSON：`D:/e3dio-parity-n2/b-empty-bran-spamap/diff_ams7999_0001.json`，SHA-256 `13A678851732D0A7CC4403B903F99C619178DCC2008EA38438EF281203E1055A`。`session_a=session_b=243`，`input_a` 是 `e3d`，`input_b` 是 `io`；仅有两个未豁免记录差异 `header:10` 和 `explicit:CACHID`，后一项 `a=[3072,1]`、`b=null`。
- 留存 fitted 比对：N2 的 `b-fitted-bran-spamap/diff_ams7999_0001.json` SHA-256 `0A0A336B32ACBBF4F3C9BE957F1DC1A73A0D0B0DFB79E2F8FB1A9F9895274168` 只差 `ELBO.DELDSG`；W5 同名 JSON SHA-256 `ABDC99DF71F2870B58248E9FE246A36CCFDD86666C7EF15B97BD5FDA6D4D6E74` 记录零差异。JSON 的零差异本身不能断言一个字段存在或不存在，存在由上表的两份 W5 原始副本坐实。

## 序列化与生成条件，分开判断

1. **字段形状已核对。** 已存在的项磁盘三字为 `[0x03BF50D7, 0x0C000001, 0x00000001]`，依次为属性哈希、`type_code << 16 | word_count`、一字值。`0x0C00` 是头部高 16 位（存储类型号 3 的编码部分），不是值；比对器输出 `[3072,1]` 时省略了哈希和长度。空分支头字的显式长度从 53 到 56 正好加三个字，低 14 位成员计数均为 0，和一个显式项的长度吻合，不是独立的头标记变化。
2. **已有 IDA 记录只回答怎么写。** 9 月的导出中，模板 `4CEIL` 的播种会跳过描述子第 6 字 bit 1，`BRAN.CACHID` 的该字是 `0x3`；一般属性写入 `4SCEA` 接收调用者已给的数据并进入显式流，块写入 `sub_5AEC110` 回填 wide 记录长度。这个链条支持字段后加及长度变化的解释，但没有指出在 N2 场景中是谁决定了值或调用时机。不能把 `0x0C00` 一次命中当成触发函数。
3. **仓库为什么漏写这个空分支，静态可解释。** `src/write/cachid.rs::carriers_to_raise` 对某些插入的载体直接标记，当前 `BORN_RAISED` 只有 `SCTN`，不含 `BRAN`。在这两例，如新建非载体 `ELBO`，其属主链能命中 `BRAN`，`raise` 对缺字段写 `1`、已有值加一；单独插入空 `BRAN` 不走这条标记路径。该差异与四个副本相符，不是原厂算法的证明。

## 进入修复之前

原型 B 的两份 PML 不只改成员：同一 `PIPE` 和头端，但尾端位置/方向也不同，不能用它们单独归因。以后在已批准、合法且可验证的 E3D 环境，用同一初始快照、同一头尾、同一 `SAVEWORK` 节点依次补验：裸 `NEW BRAN`；设置原空例端部属性但不加成员；与其几何一致的带连接或增删成员变体。每次保留独立的 E3D/io 副本、源 DLL 身份、完整字段和比较 JSON，避免共用输出根覆盖前一次。只有条件与调用/实测都能复现才补失败对拍并改实现。`NF-X0-01` 的 `DELDSG` 另项取证，不混入这条。
