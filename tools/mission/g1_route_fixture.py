"""Synthetic file bindings for the route collector. No native geometry is asserted here."""
from copy import deepcopy
from pathlib import PureWindowsPath

from write_evidence import document_hash, load
import write_g1_routes as routes


def capture(case, folder, key, comparison, pins):
    kind, env, end, *_ = key.split("/")
    target = folder / "routes" / kind / end
    if not target.exists():
        target.mkdir(parents=True)
        if kind == "reorient":
            routes.compare_turn.prepare(target, end)
        for name in routes.inventory(kind, end):
            out = target / name
            if not out.exists() and out.name not in ("preflight-sha256.json", "peer.json", "design.json"):
                out.parent.mkdir(parents=True, exist_ok=True)
                out.write_bytes(b"synthetic test input")
        preflight = load(folder / "pins/inputs")["g1"]["preflight"]
        case.write(target / "preflight-sha256.json", {k: v["sha256"] for k, v in preflight.items()})
        templates = routes._templates(target, kind, end)
        original = PureWindowsPath("D:/route-tests") / env / kind / end
        serial = 30000 + 1000 * int(env == "secondary") + 100 * int(kind == "reconnect") + 10 * int(end.startswith("tail"))
        for step, number, change, export in routes.layout(kind, end):
            command, report = templates[step]
            for i, (name, text) in enumerate(((change, command), ("native/" + export, report),
                                               ("writer/" + export, report))):
                pid = serial + 3 * number + i
                launch = target / name
                (launch / "tty.pid").write_text(str(pid), encoding="ascii")
                (launch / "run.mac").write_text(text.replace("@DIR@", (original / name).as_posix()), encoding="ascii")
                case.runtime(launch / "runtime.jsonl", "run.mac", pid, pins["core"], pins["core3d"])
            for db, (role, base) in routes.ROLES.items():
                item = deepcopy(comparison)
                for field, side in (("input_a", "native"), ("input_b", "writer")):
                    item[field] = (original / side / "AvevaMarineSample/ams000" / f"ams{db}_0001").as_posix()
                item["content"]["base_session"] = base
                item["session_a"] = item["session_b"] = base + number
                case.write(target / (step or "") / (role + ".json"), item)
    step = key.split("/")[3] if kind == "reorient" else None
    change = next(item[2] for item in routes.layout(kind, end) if item[0] == step)
    db = int(key.rsplit("/", 1)[1])
    role = routes.ROLES[db][0]
    return (target, target / (step or "") / (role + ".json"), target / change,
            document_hash(routes.snapshot(target, kind, end)))
