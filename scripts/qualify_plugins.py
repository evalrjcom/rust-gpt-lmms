#!/usr/bin/env python3
"""Bounded compatibility probe of explicitly selected, trusted audio plugins.

Not a sandbox. Run only plugins you trust, preferably on a disposable CI
machine. A pass covers the specific binary, class and tested operations, not
arbitrary plugins, GUI compatibility, or physical audio hardware.
"""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import struct
import subprocess
import tempfile

BLOCK = 256
BLOCKS = 256
RATE = 44100
TIMEOUT = 30

def run(exe, *args, data=None):
    result = subprocess.run([str(exe), *map(str, args)], input=data or b"",
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            timeout=TIMEOUT, check=False)
    if result.returncode:
        raise RuntimeError(f"worker exit {result.returncode}: " +
                           result.stderr.decode("utf-8", "replace")[-2000:])
    return result.stdout

def pcm_signal():
    return b"".join(struct.pack("<hh", int(8000 * math.sin(2*math.pi*220*i/RATE)),
                                int(6000 * math.sin(2*math.pi*330*i/RATE)))
                    for i in range(BLOCK * BLOCKS))

def float_signal():
    return b"".join(struct.pack("<ff", l / 32768.0, r / 32768.0)
                    for l, r in struct.iter_unpack("<hh", pcm_signal()))

def notes():
    blocks = []
    for i in range(BLOCKS):
        if i == 0:
            blocks.append(struct.pack("<HHBB", 1, 0, 60, 100))
        elif i == BLOCKS // 2:
            blocks.append(struct.pack("<HHBB", 1, 0, 60, 0))
        else:
            blocks.append(struct.pack("<H", 0))
    return b"".join(blocks)

def check_stream(raw):
    if len(raw) != 8 + BLOCKS * BLOCK * 8 or raw[:4] != b"RGM1":
        raise ValueError("invalid stream framing or length")
    latency, = struct.unpack_from("<I", raw, 4)
    if latency > RATE * 2:
        raise ValueError("unsupported reported latency")
    values = [x[0] for x in struct.iter_unpack("<f", raw[8:])]
    if not all(math.isfinite(v) for v in values):
        raise ValueError("nonfinite stream samples")
    peak = max(map(abs, values), default=0)
    if peak < 1e-6:
        raise ValueError("silent output from non-silent test")
    return {"latency_frames": latency, "peak": peak, "frames": BLOCKS * BLOCK}

def probe(exe, kind, role, path, test_gui=False):
    out = {"format": kind, "role": role, "path": str(path), "passed": False}
    try:
        path = path.resolve(strict=True)
        with tempfile.TemporaryDirectory(prefix="rgm-qualification-") as tmp:
            tmp = Path(tmp)
            scan = tmp / "scan.json"
            run(exe, f"--{kind}-scan", path, scan)
            desc = json.loads(scan.read_text(encoding="utf-8"))
            if not desc:
                raise ValueError("no audio plugin class discovered")
            out["classes"] = []
            for item in desc[:16]:
                row = {"id": item["id"], "name": item["name"], "passed": False}
                out["classes"].append(row)
                try:
                    preset = tmp / "settings.json"
                    preset.write_text(json.dumps({"plugin_id": item["id"], "values": [],
                                                   "wet": 1.0, "native_state": None}), encoding="utf-8")
                    if role == "effect":
                        source, dest = tmp / "in.pcm", tmp / "out.pcm"
                        payload = pcm_signal()
                        source.write_bytes(payload)
                        dest.unlink(missing_ok=True)
                        if kind == "clap":
                            run(exe, "--clap-render", path, item["index"], source, dest, preset)
                        else:
                            run(exe, "--vst3-render", path, item["index"], item["id"], source, dest, "1.0")
                        raw = dest.read_bytes()
                        if len(raw) != len(payload) or not any(raw):
                            raise ValueError("offline render wrong length or silent")
                        row["offline_frames"] = len(raw) // 4
                        data = float_signal()
                        command = f"--{kind}-stream"
                    else:
                        command = f"--{kind}-instrument-stream"
                        data = notes()
                    row["stream"] = check_stream(run(exe, command, path, item["index"], preset, data=data))
                    row["passed"] = True
                    out["passed"] = True
                    if test_gui:
                        try:
                            applied, cancelled = tmp / "applied.json", tmp / "cancelled.json"
                            applied.unlink(missing_ok=True)
                            cancelled.unlink(missing_ok=True)
                            run(exe, f"--{kind}-editor-smoke-apply", path, item["index"], preset, applied)
                            saved = json.loads(applied.read_text(encoding="utf-8"))
                            if saved["plugin_id"] != item["id"] or saved["wet"] != 1.0:
                                raise ValueError("editor preset identity mismatch")
                            run(exe, f"--{kind}-editor-smoke-cancel", path, item["index"], applied, cancelled)
                            if cancelled.exists():
                                raise ValueError("cancel unexpectedly published a preset")
                            row["editor_recall"] = check_stream(run(exe, command, path, item["index"], applied, data=data))
                            row["editor_passed"] = True
                        except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired) as exc:
                            row["editor_passed"] = False
                            row["editor_error"] = str(exc)
                except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired) as exc:
                    row["error"] = str(exc)
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired) as exc:
        out["error"] = str(exc)
    return out

def qualification_gate(results):
    # A duplicated format/class ID in distinct modules is ambiguous even if
    # both descriptors use exactly the same display name.
    ids = {}
    for result in results:
        for item in result.get("classes", []):
            ids.setdefault((result["format"], item["id"]), []).append(
                {"name": item["name"], "path": result["path"]})
    collisions = [{"format": kind, "id": ident, "plugins": entries}
                  for (kind, ident), entries in ids.items()
                  if len({e["path"] for e in entries}) > 1 or
                     len({e["name"] for e in entries}) > 1]
    return bool(results) and all(r.get("passed") is True for r in results), collisions

def self_test():
    first = {"format": "clap", "path": "a.clap", "passed": True,
             "classes": [{"id": "shared", "name": "Same"}]}
    second = {"format": "clap", "path": "b.clap", "passed": False,
              "classes": [{"id": "shared", "name": "Same"}]}
    assert qualification_gate([first]) == (True, [])
    passed, collisions = qualification_gate([first, second])
    assert not passed and len(collisions) == 1
    assert qualification_gate([]) == (False, [])
    second["format"] = "vst3"
    assert qualification_gate([first, second]) == (False, [])
    print("Qualification gate regression tests passed (synthetic only).")

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--exe", type=Path)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--plugin", nargs=3, action="append", metavar=("FORMAT", "ROLE", "PATH"), default=[])
    parser.add_argument("--dpf-root", type=Path, help="Extracted trusted DISTRHO v1.7 archive; select only the six named test configurations")
    parser.add_argument("--require-effects-both-formats", action="store_true")
    parser.add_argument("--require-instruments-both-formats", action="store_true")
    parser.add_argument("--test-gui", action="store_true")
    parser.add_argument("--require-editors-both-formats", action="store_true")
    parser.add_argument("--require-all-editors", action="store_true")
    parser.add_argument("--require-all-processing", action="store_true", help="require every selected plugin to process and reject ambiguous identities")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.exe or not args.report:
        parser.error("--exe and --report are required")
    exe = args.exe.resolve(strict=True)
    if args.dpf_root:
        root = args.dpf_root.resolve(strict=True)
        # Windows VST3 may be a bundle or a single binary. Prefer the
        # outer bundle and never select its internal executable separately.
        for name, role in (("3BandEQ", "effect"), ("MVerb", "effect"), ("Nekobi", "instrument")):
            for kind in ("clap", "vst3"):
                candidates = [p for p in root.rglob(f"{name}.{kind}")
                              if not any(x.suffix.lower() == ".vst3" for x in p.parents if x != root)
                              and (p.is_file() or (kind == "vst3" and p.is_dir()))
                              and p.resolve().is_relative_to(root)]
                if len(candidates) != 1:
                    parser.error(f"expected one {name}.{kind} in official archive; found {len(candidates)}")
                args.plugin.append((kind, role, str(candidates[0])))
    if not args.plugin:
        parser.error("provide --plugin or --dpf-root")
    if len(args.plugin) > 16:
        parser.error("maximum 16 explicitly selected plugins")
    results = []
    for kind, role, path in args.plugin:
        if kind not in ("clap", "vst3") or role not in ("effect", "instrument"):
            parser.error("format must be clap/vst3 and role effect/instrument")
        result = probe(exe, kind, role, Path(path), args.test_gui or args.require_editors_both_formats or args.require_all_editors)
        results.append(result)
        print(json.dumps(result, ensure_ascii=False), flush=True)
    gates = {kind: any(r["format"] == kind and r["role"] == "effect" and r["passed"]
                       for r in results) for kind in ("clap", "vst3")}
    instruments = {kind: any(r["format"] == kind and r["role"] == "instrument" and r["passed"] for r in results) for kind in ("clap", "vst3")}
    all_processing, collisions = qualification_gate(results)
    editors = {kind: any(r["format"] == kind and any(c.get("editor_passed") for c in r.get("classes", [])) for r in results) for kind in ("clap", "vst3")}
    all_editors = bool(results) and all(any(c.get("editor_passed") for c in r.get("classes", [])) for r in results)
    report = {"platform": platform.platform(), "commit": os.getenv("GITHUB_SHA"),
              "binary_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
              "package_versions": os.getenv("RGM_QUALIFICATION_PACKAGES", "not supplied"),
              "upstream_archive_sha256": os.getenv("RGM_QUALIFICATION_ARCHIVE_SHA256"),
              "results": results, "effect_gate": gates, "instrument_gate": instruments, "identity_collisions": collisions, "all_selected_processing_passed": all_processing,
              "physical_hardware_tested": False, "native_gui_tested": args.test_gui or args.require_editors_both_formats or args.require_all_editors, "editor_gate": editors, "all_selected_editors_passed": all_editors}
    args.report.parent.mkdir(parents=True, exist_ok=True)
    args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return 0 if (not args.require_effects_both_formats or all(gates.values())) and (not args.require_instruments_both_formats or all(instruments.values())) and (not args.require_editors_both_formats or all(editors.values())) and (not args.require_all_editors or all_editors) and (not args.require_all_processing or (all_processing and not collisions)) else 1

if __name__ == "__main__":
    raise SystemExit(main())
