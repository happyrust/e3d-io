"""Inspect or create the local AMS /E3DIO demonstration. Never publish into an installed project."""

import argparse
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_full_mdb as gate
import write_full_mdb as full
from check_write_readiness import local, regular, digest
from pml_fixture import tree_hashes, tree_files
from pml_route import compare
from write_evidence import load, require

OBJECTS = {
    "/E3DIO-P101": "24382/3",
    "/E3DIO-T101": "24382/5",
    "/IO-EQUIP-065/B1": "24384/26732",
}


def inspect(args, project):
    """Inspect the actual files. Never trust a manifest for a path or an answer."""
    for f in tree_files(local(project)):
        require(not f.name.lower().endswith(".e3dio-pending"), "pending recovery in demonstration")
    for code, (name, expected) in full.PROJECTS.items():
        require(
            digest(regular(project / name / f"evars{name}.bat")) == expected,
            "unexpected project settings: " + code,
        )
    names = [arg for name in OBJECTS for arg in ("--name", name)]
    raw = full.query(
        args.mdb, "bind", "--root", project, "--project", "AMS", "--schema", args.schema, *names, full.NAME
    )
    require(
        raw["declaration"]["mdb"] == full.NAME
        and raw["declaration"]["complete"] is True
        and not raw["declaration"]["problems"]
        and raw["declaration"]["named_matches"] == 1
        and raw["bound"] == raw["resolver"]["pins"] == len(raw["databases"]) == 71
        and raw["unbound"] == 0
        and not raw["problems"]
        and not raw["resolver"]["problems"]
        and not raw["header_mismatches"]
        and len(raw["sites"]) == 40
        and len({r["dbno"] for r in raw["databases"]}) == 71,
        "incomplete MDB",
    )
    require(
        raw["names"] == [dict(name=n, hits=[r], problems=[]) for n, r in OBJECTS.items()],
        "missing or ambiguous model objects",
    )
    for db in raw["databases"]:
        code = db["project"]
        require(
            regular(Path(db["path"])).parent == project / full.PROJECTS[code][0] / (code + "000")
            and db["dbno"] == db["header_dbno"],
            "wrong DB source",
        )
    require(
        sum(row["name"] == "/E3DIO-PLANT" and row["dbno"] == 7998 for row in raw["sites"]) == 1,
        "missing new SITE",
    )
    view = project / "AvevaMarineSample"
    unit = full.verify_unit(args, view / "ams000")
    expected, disk, heads, _ = gate.pipe_fields(args, view, 3)
    fields = compare(expected, disk)
    require(len(fields) == 107 and all(row["matched"] for row in fields), "cross-database model mismatch")
    return dict(
        format="ams-showcase-check/1",
        mdb=full.NAME,
        refno=raw["declaration"]["root"],
        current=raw["bound"],
        sites=len(raw["sites"]),
        names=raw["names"],
        unit_objects=unit["objects"],
        pipe_fields=len(fields),
        sessions={**heads, "7998": unit["session"]},
        native_run=False,
        production_accepted=False,
    )


def make(args):
    """Start with a verified snapshot. Build and check the overlay before publishing a fresh folder."""
    require(os.name == "nt" and gate.tty.design_idle(), "idle Windows Design environment required")
    model = local(args.model)
    manifest = regular(model / "manifest.json")
    require(digest(manifest) == args.expected_sha256, "snapshot manifest digest differs")
    pin = load(manifest)
    require(
        pin["format"] == full.FORMAT
        and pin["programs"] == {n: digest(args.bin / n) for n in full.BINARIES},
        "model and binaries are not from the same build",
    )
    files = gate.inventory_guard(model, pin)
    args.participants = tuple(files)
    dest = args.project
    require(
        dest.is_absolute()
        and not os.path.lexists(dest)
        and dest.name not in (".", "..", "")
        and not any(dest.is_relative_to(p) for p in (model, args.bin, args.schema)),
        "use a new independent directory",
    )
    parent = local(dest.parent)
    require(
        shutil.disk_usage(parent).free
        > 2 * sum((model / "project" / n).stat().st_size for n in files) + 2**30,
        "insufficient staging space",
    )
    stage = local(Path(tempfile.mkdtemp(prefix=".e3dio-demo-", dir=parent)))
    try:
        for f in tree_files(model / "project"):
            target = stage / f.relative_to(model / "project")
            target.parent.mkdir(exist_ok=True, parents=True)
            full.copy_one(f, target, digest(f))
        require(tree_hashes(stage) == tree_hashes(model / "project"), "staged inputs do not match")
        require(full.bind_result(args, stage, pin["source"]) == pin["mdb"], "changed registration")
        with tempfile.TemporaryDirectory(prefix="e3dio-demo-proof-") as state:
            proof = gate.connect(args, stage / "AvevaMarineSample", local(Path(state)))
            require(
                proof["status"] == "verified" and not proof["replay_allowed"], "publication not confirmed"
            )
        empty = regular(stage / full.EMPTY)
        source = next(r for r in pin["results"] if r["dbno"] == 7998)
        require(
            source["comparison"]["elements_b"] == 0 and digest(empty) == source["output_sha256"],
            "target is not the empty snapshot",
        )
        require(gate.tty.design_idle(), 'unknown or busy Design state')
        empty.unlink()
        full.copy_one(model / "new-db/ams7998_0001", empty, pin["unit"]["sha256"])
        report = inspect(args, stage)
        actual = tree_hashes(stage)
        before = tree_hashes(model / "project")
        require(
            actual.keys() == before.keys()
            and {n for n in before if before[n] != actual[n]}
            == {f"AvevaMarineSample/ams000/ams{n}_0001" for n in (7997, 7998, 8000)},
            "unexpected demonstration write",
        )
        require(
            gate.tty.design_idle()
            and not os.path.lexists(dest)
            and digest(manifest) == args.expected_sha256
            and gate.inventory_guard(model, pin) == files,
            "inputs or destination changed",
        )
        stage.rename(dest)
        return report
    finally:
        if stage.exists():
            require(
                local(stage).parent == parent and stage.name.startswith(".e3dio-demo-"), "invalid stage"
            )
            for _ in tree_files(stage):
                pass
            shutil.rmtree(stage)


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("action", choices=("inspect", "make"))
    for key in ("bin", "schema", "project"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--model", type=Path)
    parser.add_argument("--expected-sha256")
    args = parser.parse_args()
    if (args.action == "make") != (args.model is not None) or (args.action == "make") != (
        args.expected_sha256 is not None
    ):
        parser.error("make alone requires --model and --expected-sha256")
    try:
        full.cli.safe_environment()
        local(args.schema)
        local(args.bin)
        args.reader = regular(args.bin / "e3d-descriptor.exe")
        args.mdb = regular(args.bin / "e3d-mdb.exe")
        regular(args.bin / "pml_points.exe")
        result = make(args) if args.action == "make" else inspect(args, local(args.project))
        print(json.dumps(result, ensure_ascii=False, indent=2))
    except gate.tty.ERRORS as e:
        parser.exit(2, f"BLOCKED: {e}\n")


if __name__ == "__main__":
    main()
