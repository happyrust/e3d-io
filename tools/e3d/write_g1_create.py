"""Validate shared-workspace and per-round X5 captures with the same V2 evidence rules."""
import hashlib
import json
from pathlib import Path, PureWindowsPath
import re
import tempfile

from write_evidence import document_hash, load, require, strict_result

SPEC = Path(__file__).resolve().parent / "parity_cases/project/x5-v2"
ROUNDS = range(1, 21)
DB = PureWindowsPath("AvevaMarineSample/ams000/ams7999_0001")
TARGET = "24383/101743"


def read_file(base, relative, hashes, output):
    path = base / relative
    require(path.resolve(strict=True) == path and path.is_file() and path.stat().st_nlink == 1,
            f"linked or missing X5 creation file {relative}")
    content = path.read_bytes()
    key = path.relative_to(base).as_posix()
    require(key not in hashes, f"reused X5 creation file {key}")
    hashes[key] = hashlib.sha256(content).hexdigest()
    if output is not None:
        dest = output / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("xb") as stream:
            stream.write(content)
    return path


def check_inputs(meta, preflight, originals, pins):
    require(type(meta["repeat"]) is int and meta["repeat"] == 20
            and type(meta["base"]) is int and meta["base"] == 242
            and type(meta["extraction_session"]) is int and meta["extraction_session"] == 243
            and type(meta["evidence_version"]) is int and meta["evidence_version"] == 2
            and isinstance(meta["version"], str) and meta["version"].strip()
            and meta.get("preflight") == {n: item["sha256"] for n, item in preflight.items()},
            "invalid X5 creation batch or preflight")
    paths = [PureWindowsPath(p) for p in meta["files"]]
    hashes = [h.lower() for h in meta["sha256"]]
    require(isinstance(meta["files"], list) and isinstance(meta["sha256"], list)
            and len(paths) == len(set(paths)) == len(hashes) == 13
            and PureWindowsPath(meta["install"]) == paths[3].parent
            and all(p.is_absolute() and ".." not in p.parts for p in paths), "invalid X5 creation inputs")
    for pos, slot in enumerate((7, 8, 9, 0, 1, 2, 3, 5, 4)):
        require(paths[pos] == PureWindowsPath(originals[slot]["Path"])
                and hashes[pos] == originals[slot]["Hash"].lower(), "mixed X5 creation inputs")
    for pos, name in enumerate(("project.json", "e3d.pml", "dbs.txt"), 9):
        require(paths[pos].name == name and hashes[pos] == hashlib.sha256((SPEC / name).read_bytes()).hexdigest(),
                f"wrong X5 creation fixture {name}")
    require(paths[12].name == "parity_exempt.tsv" and hashes[12] == pins["exemptions"],
            "wrong X5 creation exemptions")


def check_macro(path, log, directory):
    lines = path.read_text(encoding="ascii").splitlines()
    require(len(lines) > 3 and re.fullmatch(r"\$P PARITY-BEGIN [0-9a-f]{32}", lines[2]),
            "missing X5 creation token")
    token = lines[2].split()[-1]
    commands = ["ONERROR CONTINUE", f'ALPHA LOG "{(directory / "e3d.log").as_posix()}" OVER', lines[2]]
    for i, line in enumerate((SPEC / "e3d.pml").read_text(encoding="utf-8-sig").splitlines(), 1):
        if line.strip() and not line.lstrip().startswith("--"):
            commands.extend([line, "handle any", f"  $P PML-ERR line {i} $!!error.text", "endhandle"])
    commands.extend(["SAVEWORK", "handle any", "  $P PML-ERR savework $!!error.text", "endhandle",
                     f"$P PARITY-END {token}", "ALPHA LOG END", "FINISH"])
    require(lines == commands, "changed X5 creation macro")
    replies = [s.strip() for s in log.read_text(encoding="utf-8-sig").splitlines()]
    require([s for s in replies if re.match(r"PARITY-(BEGIN|END)\b|BRANCH\s", s)] ==
            [f"PARITY-BEGIN {token}", "BRANCH /E3DIO-X5-V2-BRAN", f"PARITY-END {token}"]
            and not any(re.search(r"(?i)PML-ERR|^\(\d+,\d+\)", s) for s in replies),
            "wrong X5 creation log")
    return token


def check_branch(doc):
    ref = doc["refno"]
    require(all(type(x) is int for x in (doc["selected_session_number"], doc["noun_hash"],
                                         ref["word0"], ref["word1"])) and doc["selected_session_number"] == 243
            and doc["noun_name"] == "BRAN" and doc["noun_hash"] == 808220
            and type(doc["format_word_10"]) is int and doc["format_word_10"] & 0x3fff == 0
            and (ref["display"], ref["word0"], ref["word1"]) == (TARGET, 24383, 101743),
            "wrong X5 creation branch")
    expected = dict(NAME="/E3DIO-X5-V2-BRAN", HPOS=[10000, 9341.29, -4004.8], TPOS=[12000, 9341.29, -4004.8],
                    HDIR=[1, 0, 0], TDIR=[-1, 0, 0], HBOR=65, TBOR=65, LHEA=True, LTAI=True,
                    HCON=dict(text="FBD", raw=534417), TCON=dict(text="FBD", raw=534417))
    for name, a, b in (("HSTU", 13245, 838807), ("HREF", 0, 0), ("TREF", 0, 0)):
        expected[name] = dict(display=f"{a}/{b}", word0=a, word1=b)
    fields = {}
    for item in doc["attributes"]:
        name = item["name"]
        if name in expected or name == "CACHID":
            require(name not in fields, f"duplicate X5 field {name}")
            fields[name] = item
    for name, want in expected.items():
        field = fields[name]
        value = field["value"]
        if isinstance(want, dict):
            value = {k: value[k] for k in want}
            require(all(type(value[k]) is type(want[k]) for k in want), f"invalid X5 identity {name}")
        elif isinstance(want, list):
            require(isinstance(value, list) and all(type(n) in (int, float) for n in value),
                    f"invalid X5 vector {name}")
        elif type(want) is bool:
            require(value is want, f"invalid X5 flag {name}")
        require(field["status"]["kind"] in ("decoded", "decoded_explicit") and value == want,
                f"wrong X5 field {name}")
    cache = fields["CACHID"]
    status = cache["status"]["kind"]
    require(status in ("decoded_explicit", "template_default")
            and all(type(n) is int for n in (cache["hash"], cache["storage_type_code"],
                                              cache["storage"]["storage_words"], cache["value"]))
            and cache["hash"] == 0x03bf50d7 and cache["storage_type_code"] == 3
            and cache["storage"]["storage_words"] == 1 and 0 <= cache["value"] < 2**32,
            "invalid X5 CACHID")
    return (status, cache["value"])


def audit(source, preflight, check_runtime, pins, originals, *, output=None, preparation=False):
    require(source.resolve(strict=True) == source and source.is_dir(), "linked X5 creation source")
    hashes = {}

    def take(name):
        return read_file(source, name, hashes, output)

    meta = load(take("inputs.json"))
    check_inputs(meta, preflight, originals, pins)
    require(meta.get("prepare_variant", False) is preparation, "wrong X5 preparation or scored batch")
    require({p.name for p in source.glob("round-*.json")} == {f"round-{n}.json" for n in ROUNDS},
            "incomplete X5 creation rounds")
    tokens, launches, rounds = set(), set(), {}
    independent = meta.get("independent_roots", False)
    require(type(independent) is bool and not (preparation and independent),
            "invalid X5 working root mode")
    origins = set()
    ordered_ops = json.dumps(load(SPEC / "project.json")["ops"])
    for n in ROUNDS:
        key = f"X5 creation round {n}"
        record = load(take(f"round-{n}.json"))
        directory = record["directory"]
        require(type(record["round"]) is int and record["round"] == n and type(record["exit"]) is int
                and record["exit"] in (0, 1) and record["inputs_sha256"] == hashes["inputs.json"].upper()
                and re.fullmatch(r"x5-v2(?:\\run-[a-f0-9]{32})?", directory), f"invalid {key}")
        root = Path("live", *directory.split("\\"))
        if independent:
            root = Path(f"round-{n}") / root
        diff = load(take(root / "diff_ams7999_0001.json"))
        left = PureWindowsPath(diff["input_a"])
        require(left.is_absolute() and ".." not in left.parts and len(left.parents) >= 4,
                f"wrong native path {key}")
        origin = left.parents[3]
        require(re.fullmatch(r"[D-Zd-z]:\\[a-zA-Z0-9 _\\.-]+", str(origin))
                and all(not part.endswith((" ", ".")) for part in origin.parts[1:])
                and (independent or (len(origin.parts) >= 3 and origin.name == "live"))
                and diff["input_a"] == str(origin / "e3d" / DB)
                and diff["input_b"] == str(origin / "io" / DB),
                f"mixed original root {key}")
        origins.add(origin)
        require(len(origins) == (n if independent else 1), f"mixed or reused X5 original root {key}")
        passed = strict_result(diff, 243, key, ("SPAMAP",))
        require(type(diff["content"]["base_session"]) is int and diff["content"]["base_session"] == 242
                and passed == (record["exit"] == 0), f"wrong comparison {key}")
        out = origin / directory
        token = check_macro(take(root / "e3d.mac"), take(root / "e3d.log"), out)
        require(token not in tokens, f"duplicate token {key}")
        tokens.add(token)
        pid = f"runner-{token}.pid"
        launch = check_runtime(take(root / "runtime.jsonl"), take(root / pid), pins, creation=True)
        require(launch not in launches, f"wrong or reused runtime {key}")
        launches.add(launch)
        commit = load(take(root / "project.report.json"))
        require(commit["dry_run"] is False and not commit.get("error")
                and type(commit["primary_dbno"]) is int and commit["primary_dbno"] == 7999 and commit["project"] == "AMS" and commit["mdb"] == "/ALL"
                and commit["primary_path"] == str(origin / "io" / DB)
                and commit["ops_file"] == str(out / "project.ops.json")
                and type(commit["commit"]["previous"]["sesno"]) is int and commit["commit"]["previous"]["sesno"] == 242
                and type(commit["commit"]["written"]["sesno"]) is int and commit["commit"]["written"]["sesno"] == 243
                and isinstance(commit["ops"], list) and len(commit["ops"]) == 1
                and all(commit["ops"][0][k] == value for k, value in
                    dict(op="insert", owner="24383/66458", noun="BRAN", refno=TARGET).items())
                and json.dumps(load(take(root / "project.ops.json"))) == ordered_ops,
                f"wrong commit {key}")
        a, b = (check_branch(load(take(root / f"{side}-v2-branch.json"))) for side in ("e3d", "io"))
        records = diff["content"]["record"]
        changes = [d for d in records["diffs"] if d["key"] == "explicit:CACHID" and d["refno"] == TARGET]
        require(type(records["compared"]) is int and records["compared"] == 2
                and (not changes if a == b else len(changes) == 1 and changes[0]["exempt"] is False
                     and changes[0]["noun"] == "BRAN" and all(
                         document_hash(changes[0].get(k)) == document_hash(
                             [3072, value] if status == "decoded_explicit" else None)
                         for k, (status, value) in zip("ab", (a, b)))),
                f"CACHID disagrees with comparison {key}")
        names = {"runtime_log": "runtime.jsonl", "pid_file": pid, "comparison": "diff_ams7999_0001.json"}
        links = {k: {"file": "x5/create/" + (root / name).as_posix(),
                     "sha256": hashes[(root / name).as_posix()]} for k, name in names.items()}
        rounds[str(n)] = dict(token=token, passed=passed, cache=[a[1], b[1]], files=links,
                              independent=independent)
    return document_hash(hashes), rounds


def scored_batch(source, context, variant, *, output=None):
    require(variant and "preparation_tokens" in variant,
            "missing X5 preparation tokens; recompute variant from original preparation")
    preflight = {name: {"sha256": item["sha256"]} for name, item in context[0].items()}
    require(document_hash(preflight) != variant["preflight"], "reused X5 preparation preflight")
    digest, rounds = audit(source, *context, output=output)
    require(digest != variant["batch"] and
            set(variant["preparation_tokens"]).isdisjoint(r["token"] for r in rounds.values()),
            "X5 preparation reused for scoring")
    return digest, rounds


def verify_round(row, batch, captures):
    digest, rounds = batch
    key = row["case"]
    step = rounds[str(int(key.rsplit("/", 1)[1]))]
    require(row["x5_create_sha256"] == digest and all(
        row[field] == value for field, value in step["files"].items()), f"wrong X5 round {key}")
    token = step["token"]
    require(("x5-token", token) not in captures, f"reused X5 round {key}")
    captures.add(("x5-token", token))
    return None if step["independent"] else token


def collect(folder, source, *context, variant):
    require(source.resolve(strict=True) == source and not source.is_relative_to(folder)
            and not folder.is_relative_to(source), "overlapping X5 source and candidate")
    parent = folder / "x5"
    require(parent.resolve() == parent, "linked X5 output")
    parent.mkdir(exist_ok=True)
    dest = parent / "create"
    require(not dest.exists() and not dest.is_symlink(), "X5 creation already present")
    with tempfile.TemporaryDirectory(dir=parent) as tmp:
        stage = Path(tmp) / "new"
        digest, rounds = scored_batch(source, context, variant, output=stage)
        require((digest, rounds) == audit(stage, *context) == audit(source, *context),
                "X5 creation files changed during collection")
        stage.rename(dest)
    return {"passed": sum(v["passed"] for v in rounds.values()),
            "rounds": {n: dict(x5_create_sha256=digest, **v["files"]) for n, v in rounds.items()},
            "observations": {n: {k: v[k] for k in ("passed", "token", "cache")} for n, v in rounds.items()}}
