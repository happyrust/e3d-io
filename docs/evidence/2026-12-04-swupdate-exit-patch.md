# 取证：E3D 退出时的 swupdate 更新检查导致 QUIT 卡死

日期：2026-12-04
任务：E3D 3.1 退出路径的本地补丁（非 write-path 规则）
规则：无（本文不坐实 `src/core_rules.rs` 中的规则）

> 按 `tools/ida/EVIDENCE_TEMPLATE.md` 的取证口径写。本轮只读 Core_IDB，未保存；`ib.ps1` 的 `exec`
> 路径本身拒绝任何可能写盘的调用。补丁对象是运行目录里的 `core.dll`，不是 IDB。

## 环境

| 项 | 值 |
|---|---|
| Core_IDB | `D:\ida_scratch\plant3\core.dll.i64` |
| Core_IDB SHA-256（首条调用前） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| IDA 版本 | 9.2 |
| HEAD | `da94cb22f59a2fc4580748ebe4f028871b9ff830` |
| Core_IDB SHA-256（末条调用后） | `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` |
| 运行目录（取证的样本） | `E:\reverse\e3d\shadow_e3d31_aps_all` |
| 运行中进程 | `des.exe` PID 57296，命令行 `des.exe ams SYSTEM/XXXXXX /ALL`，模块基址 `0x0FB30000` |
| `core.dll`（原版，备份） | `core.dll.pre-swupdate-patch-20261204`，哈希 `668783707A924C343759E99E8676FA8482D14987F4D83F10A83246001A7F5C18` |
| `core.dll`（已打补丁） | 哈希 `8C9E1089C316A1AC89AFC7030DE5D8F2EA0359C314FE1B196EADC8268878E745` |

同一份 `core.dll` 的字节在 `D:\work\plant-code\old\e3d31-runtime`、`E:\reverse\e3d\shadow_e3d31_aps_all`
以及 `D:\AVEVA\Everything3D3.1` 的分析副本里，目标 RVA 处完全相同；三个文件的整体 SHA-256 不同（签名/资源差异），
不影响本节地址。

## 结论

### 根因

- `des.exe` 是 32 位 .NET 启动器，实际发请求的是进程内加载的 `core.dll`。
- 退出时更新检查的调用链（Core_IDB 地址，IDB 基址 `0x5170000`；运行地址 = 模块基址 + RVA）：

  ```text
  sub_5B6DAF0  (0x5B6DAF0, 退出收尾/上报循环)
    └─ sub_5B849F0  (0x5B849F0, 唯一调用者 0x5B6DF79；返回值 200/210/215..224)
         └─ sub_5B83FB0  (0x5B83FB0, 唯一调用者 0x5B84B01)
              ├─ WinHttpOpen
              ├─ WinHttpConnect("swupdate.aveva.com", 80)
              ├─ WinHttpOpenRequest(POST, "/aveva/swupdatecheck")
              ├─ WinHttpSendRequest
              └─ WinHttpReceiveResponse
  ```

- 上一轮在同一运行目录用 Frida 抓到的调用栈（模块相对偏移）与参数：

  ```text
  WinHttpConnect        core.dll+0xa1429b  server="swupdate.aveva.com" port=80
  WinHttpOpenRequest    core.dll+0xa142d9  verb="POST" object="/aveva/swupdatecheck"
  WinHttpGetProxyForUrl core.dll+0xa143aa  url="http://swupdate.aveva.com:80/aveva/swupdatecheck"
  栈：core.dll+0xa14b06 → core.dll+0x9fdf7e
  ```

  RVA `0xA1429B`、`0xA142D9`、`0xA143AA` 都落在 `sub_5B83FB0`（RVA `0xA13FB0`）内，
  `0xA14B06` 落在 `sub_5B849F0`（RVA `0xA149F0`）内，与静态调用链逐帧对齐。
- WinHTTP 走的是机器级自动代理（WinHTTP 代理配置为 `127.0.0.1:7890`）。该端口无监听时，TCP 停在
  `SynSent`；该函数在退出路径上同步等待响应，没有可用的短超时，于是 `QUIT` 永远等不到返回。
- 只起一个“接受但不回应”的假代理仍会卡，说明它等的是完整响应（`WinHttpReceiveResponse` 之后的
  状态机），不是连接建立本身。

### 补丁

- 位置：`sub_5B83FB0` 入口，RVA `0xA13FB0`，文件偏移 `0xA133B0`（PE 节映射，`core.dll`）。
- 返回约定：`__userpurge`，9 个栈参数，函数尾部 `retn 24h`；返回值在 `eax`。
- 原字节（10 字节，含后续指令）：

  ```text
  55 8B EC 81 EC D8 04 00 00 A1 ...
  push ebp; mov ebp,esp; sub esp,4D8h; mov eax,__security_cookie ...
  ```

- 补丁字节（7 字节）：

  ```text
  B8 C8 00 00 00 C2 24 00
  mov eax,0C8h   ; 200 = 服务端“已是最新”的正常返回码
  retn 24h       ; 弹出 9 个栈参数，直接返回调用者
  ```

- 为什么用 200 而不是 210：`sub_5B84530` 解析响应，第 4 字节为 1 时返回 200，即“无需更新”；
  `sub_5B6DAF0` 对 200 走 `sub_5B6E980(200)` 后立即结束循环。210 是“未配置/失败”的默认码，
  会继续走重试/错误上报分支。
- 为什么只打这一个函数：`sub_5B83FB0` 的交叉引用只有 `sub_5B849F0` 一处，`sub_5B849F0` 的交叉引用
  只有 `sub_5B6DAF0` 一处；函数体内部才创建 WinHTTP 会话，入口返回后不会再有任何网络调用。
  同文件的另一条 HTTP 路径 `sub_5B85A00` 在调用 `sub_5B8BAE0` 前会先走 `sub_5B847A0` 初始化函数指针，
  不依赖 `sub_5B83FB0` 的初始化，因此不受影响。

### 应用情况

- 磁盘：已把 `E:\reverse\e3d\shadow_e3d31_aps_all\core.dll` 改名为
  `core.dll.pre-swupdate-patch-20261204`（原版备份），把预先生成的补丁副本落位为 `core.dll`。
  下一次启动 `des.exe` 即加载补丁版。
- 当前进程：磁盘文件被运行中的进程占用，不能直接写。用 Frida 在同一进程的模块映射上打了同样的
  8 字节补丁，地址 `0x0FB30000 + 0xA13FB0 = 0x10543FB0`；写入前后读回：

  ```text
  before  55 8B EC 81 EC D8 04 00 00
  after   B8 C8 00 00 00 C2 24 00
  ```

  因此当前 PID 57296 这次退出也不会再发 swupdate 请求。

## 命名写回

按要求把本轮分析结果写回 Core_IDB 并保存（2026-12-04 16:49）：

- 写回内容：9 个函数名（`SwUpdate_PostCheck`、`SwUpdate_SendCheck`、`SwUpdate_ExitWorker`、`SwUpdate_ParseResponse`、`SwUpdate_ReportResult`、`WinHttp_LoadApiPointers`、`Http_RequestEntry`、`Http_RequestWorker`、`Http_RequestBuild`）；11 个 `g_pfnWinHttp*` 全局指针名与 `g_pHttpMgr`；上述函数的函数注释、12 个调用点/补丁点注释；`SwUpdate_PostCheck`、`SwUpdate_SendCheck`、`SwUpdate_ParseResponse` 的主要局部变量名（`status_code`、`hSession`、`hConnect`、`hRequest`、`request_body`、`request_url`、`http_verb`、`http_headers`、`payload` 等）。
- 写回脚本：`tools/ida/writeback_names.py`，经 ida-bridge 直接在该实例内执行；保存调用为 `ida_loader.save_database(idc.get_idb_path(), 0)`（显式路径、`flags=0`）。仓库的 `tools/ida/ib.ps1` 按设计拒绝保存 Core_IDB，所以写回这一步不走该包装器。
- 保存前后：`core.dll.i64` 421,729,160 → 421,729,212 字节；SHA-256 `18D5C15525696730E83D35A88D58B421DF0A15D699F82CCF0821908A72A9992C` → `040AFF0BBCF835151B33022AC947B53557846064BAF0FC37631CBA14D5795313`。
- 冷开验证：用 `exec-idb` 重新打开保存后的库，函数名、全局名、函数注释、调用点注释与局部变量名全部读回；`SwUpdate_PostCheck` 的反编译头部直接显示写回的函数注释。
- 上表 `18D5…` 是写回前只读分析轮次的哈希；写回后库已按用户要求变更，后续 `ib.ps1 env` 以 `040AFF…` 为准。写回前的 `.i64` 备份在 `D:\ida_scratch\plant3\backup-20261204-pre-writeback\core.dll.i64`。

## 验证

1. 静态字节校验（已做）：补丁文件在 RVA `0xA13FB0` 处为 `B8 C8 00 00 00 C2 24 00`，
   反汇编为 `mov eax,0xC8` / `ret 0x24`；整体 SHA-256 见上表。
2. 运行中内存校验（已做）：Frida 读回 `B8 C8 00 00 00 C2 24 00`。
3. 端到端（下次启动后做）：启动 E3D，正常 `QUIT`。退出过程中
   `Get-NetTCPConnection -OwningProcess <pid> | ? RemotePort -eq 7890` 应为空，进程应在数秒内退出；
   旧版在同一操作下会留下 `SynSent` 到 `127.0.0.1:7890` 的连接并一直停在 `QUIT`。
4. 回滚：关闭 E3D 后，把当前 `core.dll` 改名为 `core.dll.patched-<日期>`，
   把 `core.dll.pre-swupdate-patch-20261204` 改回 `core.dll`，比对 SHA-256 为
   `668783707A924C343759E99E8676FA8482D14987F4D83F10A83246001A7F5C18`。

## 复现命令

```powershell
powershell -NoProfile -File tools/ida/ib.ps1 env
powershell -NoProfile -File tools/ida/ib.ps1 exec -f tools/ida/winhttp_calls.py --json
powershell -NoProfile -File tools/ida/ib.ps1 exec -f tools/ida/probe_swexit.py --json
powershell -NoProfile -File tools/ida/ib.ps1 exec -f tools/ida/probe_result_codes.py --json
powershell -NoProfile -File tools/ida/ib.ps1 exec -f tools/ida/dump_patch_sites.py --json
powershell -NoProfile -File tools/ida/ib.ps1 env
```

补丁脚本本身（放在 `tools/ida/`，用仓库 Python 环境执行；应用前先 `--check`）：

- `python tools/ida/patch_core_swupdate.py <core.dll 副本路径> --check`
- `python tools/ida/patch_core_swupdate.py <core.dll 副本路径>`
- `python tools/ida/frida_patch_running.py <pid>`（只读）
- `python tools/ida/frida_patch_running.py <pid> --write`（写当前进程内存）

## 反例

无。唯一需要说明的是：本次没有主动触发运行中 E3D 的 `QUIT`（会丢失未保存的会话），
端到端退出验证留到用户下一次正常退出时执行；入口字节与调用链已足以证明该路径不再创建 WinHTTP 会话。
