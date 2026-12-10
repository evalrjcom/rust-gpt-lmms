#!/usr/bin/env python3
"""Prepare/check a human hardware acceptance record against an immutable release.

Use trusted release SHA256SUMS.txt and independently confirm the commit.
This tool validates package identity and report completeness, not the truth
of human observations. It never runs plugins or publishes a release.
"""
import argparse
import hashlib
import json
import re
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

GATES = ("audio_output", "recording_alignment", "monitoring", "midi",
         "native_plugin_interaction", "clean_install")
PLATFORMS = {
    "windows": ("rust-gpt-lmms-windows-x64.zip", "rust-gpt-lmms.exe"),
    "linux": ("rust-gpt-lmms-linux-x64.tar.gz", "rust-gpt-lmms"),
}
FIELDS = ("tester", "test_date", "os_version", "audio_interface", "driver",
          "sample_rate_hz", "buffer_frames", "midi_controller", "plugin_versions",
          "signing_status")
HEX = re.compile(r"[0-9a-f]{64}")
SHA = re.compile(r"[0-9a-f]{40}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(stream):
    h = hashlib.sha256()
    for chunk in iter(lambda: stream.read(1024 * 1024), b""):
        h.update(chunk)
    return h.hexdigest()


def identity(package, checksums, commit, platform):
    expected_name, binary = PLATFORMS[platform]
    require(package.name == expected_name, "wrong package filename for platform")
    require(SHA.fullmatch(commit), "expected full lowercase Git commit SHA")
    hashes = []
    for line in checksums.read_text(encoding="utf-8").splitlines():
        parts = line.split(maxsplit=1)
        if len(parts) == 2 and parts[1].lstrip("*") == expected_name:
            hashes.append(parts[0].lower())
    require(len(hashes) == 1 and HEX.fullmatch(hashes[0]), "missing/duplicate/invalid package checksum")
    with package.open("rb") as f:
        actual = digest(f)
    require(actual == hashes[0], "package checksum mismatch")
    # Inspect only expected members, never extract or execute an archive.
    names = ("BUILD-COMMIT.txt", "qualification/plugins.json", binary)
    if platform == "windows":
        with zipfile.ZipFile(package) as archive:
            require(all(archive.namelist().count(n) == 1 for n in names), "missing/duplicate ZIP member")
            require(all(not archive.getinfo(n).is_dir() for n in names), "invalid ZIP member")
            require(archive.getinfo(names[0]).file_size <= 1024 and archive.getinfo(names[1]).file_size <= 4*1024*1024, "oversize metadata")
            packaged_commit = archive.read(names[0]).decode("utf-8-sig").strip()
            qualification = json.loads(archive.read(names[1]))
            with archive.open(binary) as f:
                binary_hash = digest(f)
    else:
        with tarfile.open(package, "r:gz") as archive:
            members = archive.getmembers()
            selected = {}
            for n in names:
                matches = [m for m in members if m.name == n]
                require(len(matches) == 1 and matches[0].isfile(), "missing/duplicate/nonregular TAR member: " + n)
                selected[n] = matches[0]
            require(selected[names[0]].size <= 1024 and selected[names[1]].size <= 4*1024*1024, "oversize metadata")
            with archive.extractfile(selected[names[0]]) as f:
                packaged_commit = f.read().decode("utf-8-sig").strip()
            with archive.extractfile(selected[names[1]]) as f:
                qualification = json.load(f)
            with archive.extractfile(selected[binary]) as f:
                binary_hash = digest(f)
    require(packaged_commit == commit, "package commit mismatch")
    require(qualification.get("commit") == commit, "qualification commit mismatch")
    require(qualification.get("binary_sha256") == binary_hash, "qualification binary hash mismatch")
    require(qualification.get("all_selected_editors_passed") is True, "independent editor gate not passed")
    for gate in ("effect_gate", "instrument_gate", "editor_gate"):
        values = qualification.get(gate, {})
        require(all(values.get(kind) is True for kind in ("clap", "vst3")), gate + " not passed")
    return {"platform": platform, "commit": commit, "package_sha256": actual,
            "binary_sha256": binary_hash}


def template(build):
    return {"schema": 1, "build": build, "physical_hardware_tested": False,
            "environment": {k: None for k in FIELDS},
            "gates": {k: {"status": "not_tested", "observations": "", "evidence": []} for k in GATES}}


def validate(report, build):
    require(report.get("schema") == 1 and report.get("build") == build, "report schema/build identity mismatch")
    require(report.get("physical_hardware_tested") is True, "physical testing not attested")
    environment = report.get("environment", {})
    for field in FIELDS:
        value = environment.get(field)
        if field in ("sample_rate_hz", "buffer_frames"):
            require(type(value) is int and value > 0, "invalid environment: " + field)
        else:
            require(isinstance(value, str) and bool(value.strip()), "missing environment: " + field)
    gates = report.get("gates", {})
    require(set(gates) == set(GATES), "missing/unknown acceptance gates")
    for name in GATES:
        gate = gates[name]
        require(gate.get("status") == "pass", "unpassed gate: " + name)
        observations = gate.get("observations")
        require(isinstance(observations, str) and bool(observations.strip()), "missing observations: " + name)
        evidence = gate.get("evidence")
        require(isinstance(evidence, list) and evidence and all(isinstance(x, str) and x.strip() for x in evidence),
                "missing evidence references: " + name)


def self_test():
    import io
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        commit = "a" * 40
        binary_bytes = b"synthetic binary"
        qualification = json.dumps({"commit": commit, "binary_sha256": hashlib.sha256(binary_bytes).hexdigest(),
                                    "all_selected_editors_passed": True,
                                    **{gate: {"clap": True, "vst3": True} for gate in ("effect_gate", "instrument_gate", "editor_gate")}}).encode()
        def rejects(action):
            try:
                action()
            except ValueError:
                return
            raise AssertionError("expected rejection")
        for platform, (name, binary) in PLATFORMS.items():
            package = root / name
            contents = {"BUILD-COMMIT.txt": commit.encode(), "qualification/plugins.json": qualification, binary: binary_bytes}
            if platform == "windows":
                with zipfile.ZipFile(package, "w") as archive:
                    for n, data in contents.items():
                        archive.writestr(n, data)
            else:
                with tarfile.open(package, "w:gz") as archive:
                    for n, data in contents.items():
                        member = tarfile.TarInfo(n)
                        member.size = len(data)
                        archive.addfile(member, io.BytesIO(data))
            sums = root / "SHA256SUMS.txt"
            sums.write_text(hashlib.sha256(package.read_bytes()).hexdigest() + "  " + name + "\n")
            build = identity(package, sums, commit, platform)
            report = template(build)
            rejects(lambda: validate(report, build))
            report["physical_hardware_tested"] = True
            report["environment"] = {k: "synthetic self-test only" for k in FIELDS}
            report["environment"].update(sample_rate_hz=48000, buffer_frames=256)
            for gate in report["gates"].values():
                gate.update(status="pass", observations="synthetic test", evidence=["fixture"])
            validate(report, build)
            report["gates"]["midi"]["status"] = "fail"
            rejects(lambda: validate(report, build))
            rejects(lambda: identity(package, sums, "b"*40, platform))
            sums.write_text("0"*64 + "  " + name + "\n")
            rejects(lambda: identity(package, sums, commit, platform))
    print("Acceptance schema self-tests passed (synthetic only).")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--platform", choices=PLATFORMS)
    parser.add_argument("--package", type=Path)
    parser.add_argument("--checksums", type=Path)
    parser.add_argument("--commit")
    modes = parser.add_mutually_exclusive_group()
    modes.add_argument("--prepare", type=Path, help="create a blank report; refuse overwrite")
    modes.add_argument("--check", type=Path, help="check filled report against same release package")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not all((args.platform, args.package, args.checksums, args.commit, args.prepare or args.check)):
        parser.error("provide platform, package, checksums, full commit and --prepare or --check")
    try:
        build = identity(args.package, args.checksums, args.commit, args.platform)
        if args.prepare:
            with args.prepare.open("x", encoding="utf-8") as f:
                json.dump(template(build), f, indent=2)
                f.write("\n")
            print("Blank report created; perform HARDWARE-ACCEPTANCE.md and fill actual observations.")
        else:
            validate(json.loads(args.check.read_text(encoding="utf-8")), build)
            print("Report structure and package identity verified. Human evidence review still required.")
    except (OSError, ValueError, TypeError, AttributeError, KeyError, tarfile.TarError, zipfile.BadZipFile) as exc:
        print("Acceptance check failed: " + str(exc), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
