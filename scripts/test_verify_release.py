import copy
import json
from pathlib import Path
import tempfile
import unittest
from verify_release import digest, verify_package, verify_hardware, GATES, PLUGINS

COMMIT = "a" * 40
SHA = "b" * 64

class VerifyRelease(unittest.TestCase):
    def test_package_rejects_stale_or_incomplete_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "qualification").mkdir()
            binary = root / "rust-gpt-lmms"
            binary.write_bytes(b"synthetic binary")
            (root / "Cargo.lock").write_text("synthetic lock")
            (root / "BUILD-COMMIT.txt").write_text(COMMIT)
            stream = {"frames": 65536, "latency_frames": 0, "peak": .25}
            report = {"commit": COMMIT, "platform": "Linux-test",
                      "binary_sha256": digest(binary), "native_gui_tested": True,
                      "physical_hardware_tested": False, "all_selected_editors_passed": True,
                      **{g: {"clap": True, "vst3": True} for g in ("effect_gate", "instrument_gate", "editor_gate")},
                      "results": [{"format": kind, "role": role, "passed": True,
                                   "classes": [{"name": name, "passed": True, "editor_passed": True,
                                                "stream": stream, "editor_recall": stream, "offline_frames": 65536}]}
                                  for name, role in PLUGINS.items() for kind in ("clap", "vst3")]}
            path = root / "qualification" / "plugins.json"
            def check(r):
                path.write_text(json.dumps(r))
                return verify_package(root, "linux", COMMIT)
            self.assertEqual(check(report)["qualified_configurations"], 6)
            for field, value in (("commit", "c"*40), ("binary_sha256", SHA),
                                 ("physical_hardware_tested", True), ("results", report["results"][:-1])):
                invalid = dict(report, **{field: value})
                with self.assertRaises(ValueError):
                    check(invalid)
            duplicate = copy.deepcopy(report)
            duplicate["results"][0] = duplicate["results"][1]
            with self.assertRaises(ValueError):
                check(duplicate)
            broken = copy.deepcopy(report)
            broken["results"][0]["classes"][0]["editor_recall"]["peak"] = 0
            with self.assertRaises(ValueError):
                check(broken)
    def test_hardware_rejects_missing_or_stale_observations(self):
        # Synthetic schema fixture, never evidence of actual hardware.
        fields = {k: "synthetic" for k in ("tester", "tested_at_utc", "os_version", "audio_interface",
                   "audio_driver", "midi_controller", "plugin_versions", "evidence_location")}
        platform = dict(fields, package_sha256=SHA, physical_machine=True, sample_rate_hz=44100,
                        buffer_frames=256, gates={g: {"status":"pass","observations":"synthetic",
                        "evidence":"synthetic"} for g in GATES})
        report = {"schema": 1, "commit": COMMIT,
                  "platforms": {"windows": copy.deepcopy(platform), "linux": copy.deepcopy(platform)}}
        self.assertTrue(verify_hardware(report, COMMIT, SHA, SHA)["structurally_complete"])
        for field, value in (("physical_machine", False), ("package_sha256", "c"*64), ("sample_rate_hz", True)):
            broken = copy.deepcopy(report)
            broken["platforms"]["linux"][field] = value
            with self.assertRaises(ValueError):
                verify_hardware(broken, COMMIT, SHA, SHA)
        broken = copy.deepcopy(report)
        broken["platforms"]["windows"]["gates"]["recording"]["status"] = "not_run"
        with self.assertRaises(ValueError):
            verify_hardware(broken, COMMIT, SHA, SHA)

if __name__ == "__main__":
    unittest.main()
