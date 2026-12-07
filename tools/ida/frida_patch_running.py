# -*- coding: utf-8 -*-
"""Read (and optionally patch) the swupdate check in a live des.exe process."""
import argparse
import json
import sys
import time

import frida

RVA = 0xA13FB0
ORIGINAL = bytes.fromhex("558bec81ecd80400")
PATCHED = bytes.fromhex("b8c8000000c22400")

JS = r"""
function hex(p, n) {
  var b = new Uint8Array(p.readByteArray(n));
  var s = '';
  for (var i = 0; i < b.length; i++) s += ('0' + b[i].toString(16)).slice(-2);
  return s;
}
var m = Process.findModuleByName('core.dll');
if (!m) { send({ error: 'core.dll not loaded' }); }
else {
  var p = m.base.add(0x%X);
  send({ event: 'module', base: m.base.toString(), path: m.path,
         address: p.toString(), before: hex(p, 10) });
}
""" % RVA


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("pid", type=int)
    ap.add_argument("--write", action="store_true")
    args = ap.parse_args()

    session = frida.attach(args.pid)
    script = session.create_script(JS)
    result = {}

    def on_message(message, data):
        result.update(message.get("payload", {}))

    script.on("message", on_message)
    script.load()
    for _ in range(50):
        if result:
            break
        time.sleep(0.1)

    if "error" in result:
        print(json.dumps(result, indent=1))
        session.detach()
        return 1

    before = bytes.fromhex(result.get("before") or "")
    print(json.dumps({k: v for k, v in result.items() if k != "before"}, indent=1))
    print("before_bytes", before.hex())

    if not args.write:
        session.detach()
        return 0

    if before[:len(PATCHED)] == PATCHED:
        print("already patched in memory")
        session.detach()
        return 0
    if before[:len(ORIGINAL)] != ORIGINAL:
        print("unexpected bytes; refusing to write", file=sys.stderr)
        session.detach()
        return 2

    write_js = r"""
    function hex(p, n) {
      var b = new Uint8Array(p.readByteArray(n));
      var s = '';
      for (var i = 0; i < b.length; i++) s += ('0' + b[i].toString(16)).slice(-2);
      return s;
    }
    var m = Process.findModuleByName('core.dll');
    var p = m.base.add(0x%X);
    Memory.protect(p, 8, 'rwx');
    p.writeByteArray([0xB8,0xC8,0x00,0x00,0x00,0xC2,0x24,0x00]);
    send({ event: 'written', after: hex(p, 8) });
    """ % RVA
    wscript = session.create_script(write_js)
    written = {}

    def on_write(message, data):
        written.update(message.get("payload", {}))

    wscript.on("message", on_write)
    wscript.load()
    for _ in range(50):
        if written:
            break
        time.sleep(0.1)
    print(json.dumps(written, indent=1))
    session.detach()
    return 0 if written.get("event") == "written" else 3


if __name__ == "__main__":
    raise SystemExit(main())
