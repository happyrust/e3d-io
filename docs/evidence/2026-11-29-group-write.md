# 取证：分组容器写入（GPWL / GPSET / GPITEM，`GPREF` 与 `GPRFTY`）

日期：2026-11-29
任务：`docs/plans/2026-11-29-write-path-audit-and-next-plan.md` P0.3
规则：无。本文不涉及 `src/core_rules.rs` 的规则，记的是 `src/write/group.rs` 所依的 core 行为。

> 按 `tools/ida/EVIDENCE_TEMPLATE.md` 的四节写，另加一节「E3D 读回门」。分组功能的计划与真库 dump 在 gen-model 仓库的
> `docs/plans/2026-11-08-gpwl-gpset-group-nodes.md` 与 `docs/plans/2026-11-08-gpwl-gpset-m5-write-side.md`；本文只记 e3d-io 写侧用到的结论。

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| Core3D_IDB | `D:\ida_scratch\plant3\Core3D.dll.i64` |
| Core3D_IDB SHA-256（首条调用前） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| IDA 版本 | `9.2` |
| HEAD | `19283af8d2551dc8f52ec3ee18a0ee680d854c41` |
| Core3D_IDB SHA-256（末条调用后） | `03129C29C5D87E7F465ADCC6DB79B49B04DE631E10F738CE57CFDFC91F9DA712` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |

取证时工作区在 HEAD 之上还有 3 个文件的未提交改动（`src/write/group.rs`、`src/write/transaction.rs`、`tests/write_stage11_groups.rs`，即 `GPRFTY` 那一笔），下文的 cargo 结果是在这个状态上跑的。

Core_IDB 开工时没有实例开着，按 `tools/ida/ib.ps1` 的提示用 `supervisor start-idalib` 起了一个 idalib 实例，取证后用 `supervisor stop` 关掉，不保存。Core3D_IDB 用的是已经开着的实例，没有动它。

## 结论

### GPITEM 的成员引用：`GPREF` 是元素引用，`GPRFTY` 是整数

- 状态：坐实（IDA）。E3D 侧读回只覆盖 `GPREF`，见「E3D 读回门」。
- 例程：`sub_108BAB50` @ `0x108BAB50`（Core3D_IDB），`DB_PseudoGroupSITEM` 的 putAtt。
  - 指令 @ `0x108BACFF` 至 `0x108BAD14`：`DB_Element::putAtt(ATT_GPREF, target)`，重载是 `(DB_Attribute const *, DB_Element const &)`。
  - 指令 @ `0x108BAD25` 至 `0x108BAD51`：`DB_Element::type(target) == NOUN_TUBI` 时取 `DB_Element::hashValue(target)`，否则取 0。
  - 指令 @ `0x108BAD53` 至 `0x108BAD62`：`DB_Element::putAtt(ATT_GPRFTY, 上一步的值)`，重载是 `(DB_Attribute const *, int)`。
- 例程：`DB_Element::hashValue` @ `0x593DD00`（Core_IDB），`pseudocode.n` = 12 至 14：返回 `DB_Noun::hashValue(DB_Noun::hardType(元素的类型))`。`DB_Noun::hashValue` @ `0x58D9860`（Core_IDB），`pseudocode.n` = 3：返回 noun 对象里存的 hash。所以目标是 TUBI 时写进 `GPRFTY` 的是 TUBI 这个 noun 的 hash。
- 例程：`sub_108B4700` @ `0x108B4700`（Core3D_IDB），同一个类的 getAtt。
  - 指令 @ `0x108B470E` 至 `0x108B472F`：读 `ATT_GPREF`，得到一个元素。
  - 指令 @ `0x108B4765` 至 `0x108B4774`：读 `ATT_GPRFTY`，得到一个整数。
  - 指令 @ `0x108B477E` 至 `0x108B47A7`：`GPRFTY` 非 0 时用 `DB_Ref(asPointer(元素), GPRFTY)` 重建引用；为 0 时原样返回 `GPREF` 指的元素。
- 模板：`e3d-descriptor describe --schema schema/e3d31 --noun GPITEM`（复现命令第 10 条）。`GPREF` 的 hash 3832063，存储类型 16，wide 偏移 11，占 2 个词，在隐式区。`GPRFTY` 的 hash 370014595，存储类型 3（整数），偏移 0，不在隐式区，写出来是显式属性。
- e3d-io 的对应：`Transaction::insert_gpset_member_with_gprfty(gpset, target, at, gprfty)`（`src/write/group.rs`）。`GPREF` 写进模板声明的隐式槽；`gprfty != 0` 时再写一个显式整数属性 `GPRFTY`（type code `3 << 10`），为 0 时不写。目标是不是隐含管身由调用方判断并把 hash 传进来，e3d-io 不查：目标可以在别的库。
- Corpus 核对：库 `aps250218_0001` 的临时副本；命令见「复现命令」第 11、12 条；一致数 / 总数 = 10 / 10（单元 2 条，集成 8 条，全过）。其中 `gprfty_is_stored_only_when_the_caller_passes_a_nonzero_noun_hash` 断言：非 0 的 `GPRFTY` 按显式整数读回，传 0 和走 `insert_gpset_member` 都不留下非 0 的 `GPRFTY`，`GPREF` 不受影响。

### `GPRFTY` 的值与隐含管身的判断

- 状态：未坐实
- 例程：`sub_108BAB50` @ `0x108BAB50`（Core3D_IDB）；行为所在：指令 @ `0x108BAD2F` 至 `0x108BAD49`。
- 所作假设：一是 `DB_Noun::hashValue` 对 TUBI 返回的数等于 `db1_hash("TUBI")`；二是调用方能判断出目标是隐含管身。E3D 的判断是 `DB_Element::type(target) == NOUN_TUBI`，问的是元素句柄的类型；隐含管身没有自己的记录，与所属管件共用 refno，所以按 refno 读记录头的 noun 读不出 TUBI。
- 须用到它的输入类别：把隐含管身加入分组。普通元素（`gprfty` 为 0）不用这条。
- 没有做的核对：装机语料里有没有 `GPRFTY` 非 0 的 GPITEM 没有普查；E3D 侧没有读回过带 `GPRFTY` 的 GPITEM（计划 P0.4）。反例见「反例」。

### putAtt 的两处拒绝，e3d-io 没有照做

- 状态：未坐实
- 例程：`sub_108BAB50` @ `0x108BAB50`（Core3D_IDB）。
  - 指令 @ `0x108BAC62` 至 `0x108BACB4`：同组第一个成员存在，且目标 `actualType` 的 noun hash 等于第一个成员的 `GPRFTY` 时，报消息 (2, 856) 并拒绝。普通成员的 `GPRFTY` 是 0，不会相等。
  - 指令 @ `0x108BACEC` 至 `0x108BACFD`：`DB_SecondaryHierarchyUtils::CircularReference(owner, target, msg)` 为真时拒绝。
- 所作假设：e3d-io 写入的分组不触发这两条。这两条只读了代码，没有在 E3D 里触发过。
- 须用到它的输入类别：第一个成员是隐含管身的分组再加隐含管身；把会形成环的元素加入分组。反例见「反例」。

## E3D 读回门

`tools/e3d/group_gate.ps1` 在 APS 样本的副本上用 `e3d-group-gate` 写入，再由真 E3D 3.1 Design 的 TTY 会话只读地读回。两次都写在 `aps250204_0001` 的副本上，源项目没有动。

- 2026-11-08（`c51cc0a` 的提交说明）：Q0 项目、Q1 GPWL、Q2 GPSET、Q3 GPITEM、Q4 目标、Q5 规则集，六问全 PASS。当时记下：`Q GPREF` 会让会话以 `0xC0000005` 退出，改用 `Q ATT`；`=A/B` 导航的 A 是记录的 word0，不是库号。
- 2026-11-23（存档 `D:\e3dio-parity\gp-gate-verify`，会话 53）：在 `aef171a` 之后重跑，补了跨库目标和展开断言。
  - `/E3DIO-GPWL/ITEMS` 的 `Q MEM` 列出两个 GPITEM（`=2013278556/5`、`=2013278556/6`）。
  - `Q SMEMB` 与 `Q SEXPND` 都展开成 `/KIOSK_PUMP_STANDBY`（EQUI，`=2013286654/2405`）和 `/100-B-1`（PIPE，`=2013286676/1251`，在另一个库）。
  - GPITEM 1 的 `Q ATT` 显示 `SItem /KIOSK_PUMP_STANDBY`。
  - `/E3DIO-GPWL/RULES` 的 `Q ATT` 显示 `Scosel  ALL ZONE WITH ( ATTRIB DESC OF ZONE  EQ 'AREA01PIPE' )`，`Q SMEMB` 与 `Q SEXPND` 展开成 `/KIOSK_PUMP_STANDBY` 和 `/ZONE-PIPING-AREA01`。

这两次门覆盖的都是普通元素（EQUI、PIPE）的 `GPREF`。带 `GPRFTY` 的成员没有进过门。

## 复现命令

在仓库根执行。本机 Windows PowerShell 的执行策略没有设，直接 `-File` 会被拒，所以每条带只对本进程生效的 `-ExecutionPolicy Bypass`。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 env
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108BAB50
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 exec --sql "SELECT address, disasm FROM instructions WHERE func_ea = 277588816 ORDER BY address"
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/pseudo.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 0x108B4700
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 exec --sql "SELECT address, disasm FROM instructions WHERE func_ea = 277563136 ORDER BY address"
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 exec --sql "SELECT name, start_ea FROM funcs WHERE name LIKE '%hashValue@DB_Element%' OR name LIKE '%hashValue@DB_Noun%'"
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/pseudo.ps1 0x593DD00
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/pseudo.ps1 0x58D9860
cargo run --offline --bin e3d-descriptor -- describe --schema schema/e3d31 --noun GPITEM
cargo test --offline --lib write::group
cargo test --offline --test write_stage11_groups
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 --target-idb D:\ida_scratch\plant3\Core3D.dll.i64 env
powershell -NoProfile -ExecutionPolicy Bypass -File tools/ida/ib.ps1 env
```

第 4、6 条里的 277588816 与 277563136 是 `0x108BAB50` 与 `0x108B4700` 的十进制写法。

## 反例

没有观察到反例。下面两类输入没有验证过，所依的都是上文标「未坐实」的节：

- 目标是隐含管身、`gprfty` 非 0 的 GPITEM：没有被 E3D 读回过，语料里也没有找过同样的真实记录来对照。
- 会触发 putAtt 两处拒绝的写入：e3d-io 不拒，E3D 读到这样的分组会怎样没有试过。
