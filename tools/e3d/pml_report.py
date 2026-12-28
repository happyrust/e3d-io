"""Static tables for the field operator. Treat all returned strings as text."""

from html import escape
import json


def audit_html(report, results, *, native=False):
    def cell(value):
        return escape(json.dumps(value, ensure_ascii=False, allow_nan=False))

    def rows(items):
        return "".join(
            f'<tr class="{"ok" if v["matched"] else "bad"}">'
            f"<td>{escape(v['refno'])}</td><th>{escape(v['field'])}</th>"
            f"<td>{cell(v['expected'])}</td><td>{cell(v['disk'])}</td>"
            f"<td>{cell(v['actual'])}</td><td>{'一致' if v['matched'] else '差异'}</td></tr>"
            for v in items
        )

    def table(items):
        return (
            "<table><thead><tr><th>对象</th><th>字段</th><th>请求或参考值</th>"
            "<th>写后磁盘实读</th><th>回传 PML 实读</th><th>核对</th></tr></thead>"
            f"<tbody>{rows(items)}</tbody></table>"
        )

    count = sum(len(r["mismatches"]) for r in report["cases"])
    scope = (
        "完整九步"
        if report["complete_sequence"]
        else "单步"
        if len(report["requested"]) == 1
        else "提前停止"
    )
    notice = (
        "本页复算普通 TTY 的实际日志与磁盘记录，不代表原厂独立建模、G1 或生产验收。"
        if native
        else "本页只复核回传文件。本地未启动 E3D，不代表独立原厂建模、G1 或生产验收。"
    )
    parts = [
        """<!doctype html><html lang="zh-CN"><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>AMS DN65 · 现场回传复核</title>
<style>
body{font:16px/1.55 system-ui,sans-serif;color:#142e3e;max-width:1200px;margin:2rem auto;padding:0 1rem}
h1,h2{line-height:1.3}table{border-collapse:collapse;table-layout:fixed;width:100%;font-size:14px}
td,th{padding:.45rem;border:1px solid #cbd9dd;text-align:left;overflow-wrap:anywhere}
thead{color:white;background:#1e485b}.bad{background:#ffe3d7;color:#802700}summary{cursor:pointer;font-weight:600;padding:.65rem}
aside{background:#ffefcc;padding:.65rem}details{border:1px solid #cbd9dd;margin:.6rem 0;overflow:auto}
code{overflow-wrap:anywhere}th:first-child{width:10%}th:last-child{width:6%}
@media(max-width:750px){table{min-width:740px}body{overflow:auto}}
</style><h1>AMS DN65 · 现场回传复核</h1>""",
        f"<p>{escape(report['environment'])} · {scope} · 已核对 {report['fields']} 项，差异 {count} 项。</p>",
        f"<aside>{notice}</aside>",
        f"<p>未运行：{escape('、'.join(report['not_run']) or '无（仅限所选范围）')}</p>",
        f"<p>回执 SHA-256：<code>{escape(report['receipt_sha256'])}</code></p>",
    ]
    if native:
        parts.append(
            f"<p>双库会话 {report['sessions']} 条，CHECK CE {report['check_ce']} 次。"
            f"{escape(report.get('extra', ''))}</p>"
        )
    for entry in report["cases"]:
        if entry["mismatches"]:
            parts.extend([f"<h2>{escape(entry['case'])} · 差异</h2>", table(entry["mismatches"])])
    parts.append(
        "<h2>逐步读回</h2><p>位置和口径单位为 mm。方向为单位向量；空引用为 null。成员按原顺序核对。</p>"
    )
    for result in results:
        s = result["sessions"]
        title = result["case"] + (" · 独立副本" if result.get("copy") else "")
        parts.extend(
            [
                f"<details><summary>{escape(title)} · 8000/{s['8000']}，7997/{s['7997']} · "
                f"{len(result['comparisons'])} 项</summary>",
                f"<p>操作：<code>{escape(result['operation_id'])}</code></p>",
                "".join(
                    f"<p>{escape(db)} · {escape(info['date'])} · {escape(info['user'])} · "
                    f"{escape(info['comment'])}（PML 时间核至分钟）</p>"
                    for db, info in result["session_details"].items()
                ),
                table(result["comparisons"]),
                "</details>",
            ]
        )
    return "\n".join(parts) + "\n</html>\n"
