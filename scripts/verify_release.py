#!/usr/bin/env python3
"""Verify release-package evidence and check human hardware report completeness.

This checks consistency and structure, not authenticity of human observations.
It never runs a native plugin and never publishes a release.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import sys

PLUGINS = {"3 Band EQ": "effect", "MVerb": "effect", "Nekobi": "instrument"}
GATES = ("audio_output", "recording", "monitoring", "midi", "native_compatibility", "clean_install")
HEX = re.compile(r"[0-9a-f]{64}")
COMMIT = re.compile(r"[0-9a-f]{40}")

def require(condition, reason):
    if not condition:
        raise ValueError(reason)

def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()

def read_json(path):
    require(path.stat().st_size <= 2 * 1024 * 1024, "JSON evidence exceeds 2 MiB")
    return json.loads(path.read_text(encoding="utf-8"))

def valid_stream(row):
    return (isinstance(row, dict) and type(row.get("frames")) is int
            and row["frames"] == 65536 and type(row.get("latency_frames")) is int
            and 0 <= row["latency_frames"] <= 88200
            and type(row.get("peak")) in (int, float)
            and math.isfinite(row["peak"]) and row["peak"] >= 1e-6)

def verify_package(root, os_name, commit):
    require(COMMIT.fullmatch(commit), "Invalid expected commit")
    name = "rust-gpt-lmms.exe" if os_name == "windows" else "rust-gpt-lmms"
    require((root / "BUILD-COMMIT.txt").read_text(encoding="utf-8-sig").strip() == commit,
            "Package commit mismatch")
    report = read_json(root / "qualification" / "plugins.json")
    require(report.get("commit") == commit, "Plugin report commit mismatch")
    require(report.get("binary_sha256") == digest(root / name), "Plugin report binary hash mismatch")
    require(str(report.get("platform", "")).lower().startswith(os_name), "Plugin report platform mismatch")
    require(report.get("native_gui_tested") is True and report.get("all_selected_editors_passed") is True,
            "Native GUI qualification missing")
    require(report.get("physical_hardware_tested") is False,
            "Automated plugin report must not claim physical hardware testing")
    for gate in ("effect_gate", "instrument_gate", "editor_gate"):
        require(report.get(gate) == {"clap": True, "vst3": True}
                and all(v is True for v in report[gate].values()), "Incomplete " + gate)
    results = report.get("results")
    require(isinstance(results, list) and len(results) == 6, "Expected six named plugin configurations")
    expected = {(name, kind, role) for name, role in PLUGINS.items() for kind in ("clap", "vst3")}
    seen = set()
    for result in results:
        require(result.get("passed") is True, "Plugin processing failed")
        passed = [c for c in result.get("classes", []) if c.get("passed") is True
                  and c.get("editor_passed") is True]
        require(len(passed) == 1, "Missing or ambiguous qualified class")
        c = passed[0]
        key = (c.get("name"), result.get("format"), result.get("role"))
        require(key in expected and key not in seen, "Unexpected or duplicate qualified configuration")
        require(valid_stream(c.get("stream")) and valid_stream(c.get("editor_recall")),
                "Invalid processing or preset-recall evidence")
        if result["role"] == "effect":
            require(c.get("offline_frames") == 65536, "Offline effect duration mismatch")
        seen.add(key)
    require(seen == expected, "Missing named configuration")
    if os_name == "windows":
        require(isinstance(report.get("upstream_archive_sha256"), str)
                and HEX.fullmatch(report["upstream_archive_sha256"]), "Missing upstream archive digest")
    require((root / "Cargo.lock").stat().st_size > 0, "Empty dependency lock")
    return {"platform": os_name, "commit": commit, "binary_sha256": report["binary_sha256"],
            "qualified_configurations": len(seen)}

def nonblank(value):
    return isinstance(value, str) and bool(value.strip())

def verify_hardware(report, commit, windows_sha, linux_sha):
    require(COMMIT.fullmatch(commit), "Invalid expected commit")
    require(report.get("commit") == commit, "Hardware report commit mismatch")
    require(report.get("schema") == 1, "Unsupported hardware evidence schema")
    require(set(report.get("platforms", {})) == {"windows", "linux"}, "Both physical platforms required")
    for os_name, sha in (("windows", windows_sha), ("linux", linux_sha)):
        require(HEX.fullmatch(sha), "Invalid expected package digest")
        p = report["platforms"][os_name]
        require(p.get("package_sha256") == sha, os_name + ": package digest mismatch")
        require(p.get("physical_machine") is True, os_name + ": physical machine not confirmed")
        for field in ("tester", "tested_at_utc", "os_version", "audio_interface", "audio_driver",
                      "midi_controller", "plugin_versions", "evidence_location"):
            require(nonblank(p.get(field)), os_name + ": missing " + field)
        for field in ("sample_rate_hz", "buffer_frames"):
            require(type(p.get(field)) is int and p[field] > 0, os_name + ": invalid " + field)
        require(set(p.get("gates", {})) == set(GATES), os_name + ": incomplete gates")
        for name in GATES:
            gate = p["gates"][name]
            require(gate.get("status") == "pass", os_name + ": " + name + " not passed")
            require(nonblank(gate.get("observations")) and nonblank(gate.get("evidence")),
                    os_name + ": " + name + " lacks observations/evidence")
    return {"commit": commit, "structurally_complete": True,
            "warning": "Human review of original evidence is still required; this does not authenticate tests."}

def main():
    p = argparse.ArgumentParser(description=__doc__)
    commands = p.add_subparsers(dest="command", required=True)
    pkg = commands.add_parser("package")
    pkg.add_argument("--root", type=Path, required=True)
    pkg.add_argument("--os", choices=("windows", "linux"), required=True)
    pkg.add_argument("--commit", required=True)
    hw = commands.add_parser("hardware")
    hw.add_argument("--report", type=Path, required=True)
    hw.add_argument("--commit", required=True)
    hw.add_argument("--windows-sha256", required=True)
    hw.add_argument("--linux-sha256", required=True)
    a = p.parse_args()
    try:
        result = verify_package(a.root, a.os, a.commit) if a.command == "package" else verify_hardware(
            read_json(a.report), a.commit, a.windows_sha256, a.linux_sha256)
        print(json.dumps(result, indent=2))
        return 0
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as exc:
        print("Qualification rejected: " + str(exc), file=sys.stderr)
        return 1

if __name__ == "__main__":
    raise SystemExit(main())
