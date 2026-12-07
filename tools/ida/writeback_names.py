# -*- coding: utf-8 -*-
"""Write the swupdate analysis names and comments into core.dll.i64 and save it.

Run through ida-bridge (the repository wrapper refuses saving Core_IDB by design):
  python -m ida_bridge exec <instance> --json -f tools/ida/writeback_names.py
"""
import json
import sys

import ida_funcs
import ida_hexrays
import ida_loader
import ida_name
import idc

print("wb: start", flush=True)

FLAGS = ida_name.SN_NOWARN | ida_name.SN_FORCE

FUNCS = {
    0x5B83FB0: "SwUpdate_PostCheck",
    0x5B849F0: "SwUpdate_SendCheck",
    0x5B6DAF0: "SwUpdate_ExitWorker",
    0x5B84530: "SwUpdate_ParseResponse",
    0x5B6E980: "SwUpdate_ReportResult",
    0x5B847A0: "WinHttp_LoadApiPointers",
    0x5B85A00: "Http_RequestEntry",
    0x5B8BAE0: "Http_RequestWorker",
    0x5B83E20: "Http_RequestBuild",
}

GLOBALS = {
    0x6A6D91C: "g_pfnWinHttpOpen",
    0x6A6D920: "g_pfnWinHttpConnect",
    0x6A6D924: "g_pfnWinHttpOpenRequest",
    0x6A6D928: "g_pfnWinHttpSendRequest",
    0x6A6D92C: "g_pfnWinHttpReceiveResponse",
    0x6A6D930: "g_pfnWinHttpGetProxyForUrl",
    0x6A6D934: "g_pfnWinHttpSetOption",
    0x6A6D938: "g_pfnWinHttpReadData",
    0x6A6D93C: "g_pfnWinHttpSetTimeouts",
    0x6A6D940: "g_pfnWinHttpGetIEProxyConfig",
    0x6A6D944: "g_pfnWinHttpCloseHandle",
    0x6B13640: "g_pHttpMgr",
}

FUNC_COMMENTS = {
    0x5B83FB0: (
        "退出时软件更新检查：POST http://swupdate.aveva.com/aveva/swupdatecheck。\n"
        "WinHTTP 走机器级代理；本机代理 127.0.0.1:7890 无人监听时会同步卡在 QUIT。\n"
        "2026-12-04 运行版在入口打补丁：mov eax,200; ret 0x24（RVA 0xA13FB0）。"
    ),
    0x5B849F0: (
        "构造更新检查报文并调用 SwUpdate_PostCheck。\n"
        "返回 200=已是最新，210=失败，215..224=服务端状态。"
    ),
    0x5B6DAF0: (
        "退出收尾的更新/上报循环。\n"
        "调用 SwUpdate_SendCheck（swupdate）与 Http_RequestEntry（另一条 HTTP 路径）。"
    ),
    0x5B84530: (
        "解析 swupdate 响应：第 4 字节 1 -> 200，-2..-11 -> 215..224，其余 213/214。"
    ),
    0x5B6E980: (
        "记录最终状态到 dword_600FD30 / dword_600FD38，并调用回调 dword_600FD3C。"
    ),
    0x5B847A0: (
        "把 WinHTTP 导出解析到 g_pfnWinHttp* 指针；由 Http_RequestEntry 等路径调用。"
    ),
    0x5B85A00: (
        "另一条 HTTP 入口：先 WinHttp_LoadApiPointers，再 Http_RequestWorker。"
    ),
    0x5B8BAE0: "另一条 HTTP 请求实现（与 SwUpdate_PostCheck 同族）。",
    0x5B83E20: "HTTP 请求构造/发送辅助。",
}

ADDR_COMMENTS = {
    0x5B8420C: "WinHttpGetIEProxyConfigForCurrentUser(&cfg)",
    0x5B84244: "WinHttpOpen(agent=0, accessType=proxy?3:0, ...)",
    0x5B84264: "WinHttpSetTimeouts(hSession, resolve, connect, send, receive)",
    0x5B84295: "WinHttpConnect(hSession, host, port, 0)",
    0x5B842D3: "WinHttpOpenRequest(hConnect, verb, path, ...)",
    0x5B843A4: "WinHttpGetProxyForUrl(hSession, request_url, &opts, &proxy_info)",
    0x5B843EA: "WinHttpSetOption(hRequest, WINHTTP_OPTION_SECURITY_FLAGS=31, &0x3300, 4)",
    0x5B8440D: "WinHttpSetOption(hRequest, 0x26, &hMem, 12)",
    0x5B84455: "WinHttpSendRequest(hRequest, headers, -1, body, body_len, ...)",
    0x5B84565: "WinHttpReceiveResponse(hRequest, 0)：旧版在此无限等待代理响应",
    0x5B845A6: "WinHttpReadData(hRequest, buf, 0x100, &read)",
    0x5B84B01: "call SwUpdate_PostCheck；运行版已把该函数入口改成 mov eax,200; ret 0x24",
    0x5B6DF79: "退出时更新检查调用点",
}

LOCALS = {
    0x5B83FB0: {
        "v37": "status_code",
        "v41": "hSession",
        "v34": "hConnect",
        "Str": "hRequest",
        "Block": "request_body",
        "v27": "ie_proxy_config",
        "v31": "http_verb",
        "v32": "http_headers",
        "Destination": "request_url",
        "hHandle": "cancel_event",
        "v39": "request_flags",
        "v28": "body_len",
        "v36": "url_path",
        "v35": "port",
    },
    0x5B849F0: {
        "v9": "pfn_check_enabled",
        "v10": "pfn_on_disabled",
        "v11": "alloc_size",
        "v12": "payload_alloc",
        "v13": "payload",
        "v14": "payload_len",
        "v15": "status_code",
    },
    0x5B84530: {
        "v1": "total_read",
        "v4": "status_byte",
    },
}


def main():
    report = {"renamed": [], "globals": [], "func_comments": [], "addr_comments": [], "locals": [], "save": None}

    for ea, name in FUNCS.items():
        report["renamed"].append({"ea": hex(ea), "name": name, "ok": bool(idc.set_name(ea, name, FLAGS))})
    for ea, name in GLOBALS.items():
        report["globals"].append({"ea": hex(ea), "name": name, "ok": bool(idc.set_name(ea, name, FLAGS))})
    for ea, text in FUNC_COMMENTS.items():
        report["func_comments"].append({"ea": hex(ea), "ok": bool(idc.set_func_cmt(ea, text, 1))})
    for ea, text in ADDR_COMMENTS.items():
        report["addr_comments"].append({"ea": hex(ea), "ok": bool(idc.set_cmt(ea, text, 1))})
    print("wb: names+comments done", flush=True)

    for ea, mapping in LOCALS.items():
        if not ida_funcs.get_func(ea):
            continue
        existing = {lv.name for lv in ida_hexrays.decompile(ea).get_lvars()}
        for old, new in mapping.items():
            if old not in existing:
                report["locals"].append({"ea": hex(ea), "old": old, "new": new, "ok": False, "why": "not present"})
                continue
            try:
                ok = bool(ida_hexrays.rename_lvar(ea, old, new))
            except Exception as exc:  # noqa: BLE001
                report["locals"].append({"ea": hex(ea), "old": old, "new": new, "ok": False, "why": str(exc)})
                continue
            report["locals"].append({"ea": hex(ea), "old": old, "new": new, "ok": ok})

    print("wb: locals done", flush=True)
    try:
        report["save"] = bool(ida_loader.save_database(idc.get_idb_path(), 0))
    except Exception as exc:  # noqa: BLE001 - report what the instance raised
        report["save"] = f"error: {exc}"
    report["idb"] = idc.get_idb_path()
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
