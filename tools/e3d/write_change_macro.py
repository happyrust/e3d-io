"""Check the command stream from the capture as data. Never run a submitted macro."""
import math
import re
from write_evidence import require


def _coordinates(words):
    require(len(words) == 6, "expected three position coordinates")
    result = []
    for plus, minus, axis, literal in zip("ENU", "WSD", words[::2], words[1::2]):
        require(axis in (plus, minus) and re.fullmatch(r"[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:E[+-]?\d+)?", literal),
                "invalid coordinate literal")
        value = float(literal)
        require(math.isfinite(value), "non-finite coordinate")
        result.append(value if axis == plus else -value)
    return result


def expected_actions(plan, action):
    if action == "move-multi":
        eq, pipes = plan["databases"]
        expected = {(plan["equipment"], "POS"): eq["equipment"]["after_mm"]}
        for row in pipes["branches"]:
            key = "HPOS" if row["end"] == "head" else "TPOS"
            expected[row["branch"], key] = row["after_mm"]
            for bend in row["elbows"]:
                expected[bend["refno"], "POS"] = bend["to_mm"]
        return expected
    if action in ("delete-branch", "delete-pipe"):
        return {(plan["target"], "DELETE"): "BRAN" if action == "delete-branch" else "PIPE"}
    return {(plan["target"], "DISCONNECT"): "HEAD" if action == "disconnect-head" else "TAIL"}


def check(commands, action, plan, selected, *, changing):
    """Require a closed, auditable subset of the project change macro language."""
    current = None
    saved = False
    seen = {}
    checks = set()
    wanted = expected_actions(plan, action) if changing else {}
    for command in commands:
        if not command or command in ("ONERROR CONTINUE", "PREC 6 DP", "HANDLE ANY",
                                       "$P PML-ERR $!!ERROR.TEXT", "ENDHANDLE", "ALPHA LOG END", "$P CHECK-DONE"):
            continue
        if re.fullmatch(r'ALPHA LOG "[^"]+/(?:ATTRIBUTES|CHECK)\.LOG" OVER', command):
            continue
        if re.fullmatch(r"=[0-9]+/[0-9]+", command):
            current = command[1:]
            require(current in selected or any(ref == current for ref, _ in wanted), "wrong macro object")
            continue
        if command in ("Q REFNO", "Q ATT", "Q MEM", "Q OWNER", "Q POS", "Q HPOS", "Q TPOS"):
            require(current in selected, "unbound change query")
            continue
        if command == "CHECK CE":
            require(not changing and current in selected and current not in checks, "unbound or duplicate CHECK CE")
            checks.add(current)
            continue
        if command == "SAVEWORK":
            require(changing and not saved and seen.keys() == wanted.keys(), "missing change before SAVEWORK")
            saved = True
            continue
        words = command.split()
        key = current, words[0]
        require(changing and not saved and key in wanted and key not in seen, "wrong, repeated or unexpected macro action")
        target = wanted[key]
        if isinstance(target, str):
            require(words[1:] == [target], "wrong delete type or disconnect end")
        else:
            require(math.dist(_coordinates(words[1:]), target) <= 1e-6, "wrong macro position")
        seen[key] = True
    require(saved if changing else checks == selected, "missing save or per-object CHECK CE")
