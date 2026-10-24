#!/usr/bin/env python3
"""Fail-closed readiness, bounded-attempt and raw-export boundary tests."""
import copy
import importlib.util
import json
import subprocess
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


def module(name):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(name+".py"))
    m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m);return m


ready=module("w2-macos-readiness")
attempts=module("w2-macos-attempts")
exporter=module("export-w2-macos-summary")
noise=module("w2-macos-noise-check")


class WarmupTests(unittest.TestCase):
    def test_discarded_pair_precedes_unchanged_measured_pairs(self):
        source=Path(__file__).with_name("w2-run-macos.sh").read_text()
        function=source.split("run_warmed_pairset() {",1)[1].split("\n}\n",1)[0]
        script='out=/external\nrun_pairset() { printf "%s|%s|%s|%s\\n" "$@"; }\n'
        script+='run_warmed_pairset() {'+function+'\n}\n'
        script+='run_warmed_pairset gateway-aa-1 1\nrun_warmed_pairset gateway-aa-2 2\nrun_warmed_pairset w2 3\n'
        result=subprocess.run(["bash","-euc",script],capture_output=True,text=True,check=True)
        commands=[line for line in result.stdout.splitlines() if line.startswith("/external/")]
        expected=[]
        for index,stage in enumerate(("gateway-aa-1","gateway-aa-2","w2"),1):
            expected.extend((f"/external/discarded-warmup/{stage}|{index}|1|300000",
                             f"/external/{stage}|{index}|10|300000"))
        self.assertEqual(commands,expected)

    def test_discarded_outputs_cannot_enter_aa_statistics(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            for index in (1,2):
                folder=root/f"gateway-aa-{index}";folder.mkdir()
                trials=[{"arm":arm,"summary":{key:1000 for key in
                        ("p50_ns","p95_ns","p99_ns","p99_9_ns")}}
                        for _ in range(10) for arm in ("direct","gateway")]
                (folder/f"gateway-run{index:02d}.json").write_text(json.dumps({
                    "run_index":index,"warmup":1000,"measured":300000,"trials":trials}))
            discarded=root/"discarded-warmup";discarded.mkdir()
            (discarded/"gateway-run01.json").write_text('invalid deliberately excluded data')
            result=noise.summarize(noise.load_runs(root))
            self.assertEqual(result["status"],"pass")
            self.assertEqual(len(result["rows"]),8)
            self.assertTrue(all(row["sample_count"]==20 for row in result["rows"]))


class ReadinessTests(unittest.TestCase):
    def test_spotlight_requires_explicit_disabled_success(self):
        for text,code,expected in (("Indexing enabled.",0,"enabled"),
                                   ("Indexing disabled.",0,"disabled"),
                                   ("Indexing disabled.",1,"unknown"),
                                   ("",0,"unknown")):
            self.assertEqual(ready.spotlight_status({"stdout":text,"exit_code":code}),expected)

    def test_enabled_spotlight_fails_whole_readiness(self):
        def probe(argv):
            text="Indexing enabled." if argv[0]=="mdutil" else ""
            if argv==["pmset","-g","batt"]:text="Now drawing from 'AC Power'"
            if argv[0]=="osascript":text="0"
            return {"stdout":text,"stderr":"","exit_code":0,"command":argv}
        with patch.object(ready,"probe",probe):
            result=ready.collect()
        self.assertEqual(result["status"],"fail")
        self.assertTrue(any("Spotlight" in x for x in result["failure_reasons"]))
        self.assertIsNone(result["low_power_mode"])


class AttemptTests(unittest.TestCase):
    def baseline(self):
        return {"host_id_sha256":"host","attempts":[{"attempt":1,"status":"failed_noise"}],
                "host_outcome":"pending","w2_reserved_by_attempt":None}

    def test_three_attempt_limit_and_no_replacement(self):
        doc=self.baseline()
        attempts.update(doc,"begin",2,"host")
        with self.assertRaises(ValueError):attempts.update(doc,"begin",2,"host")
        with self.assertRaises(ValueError):attempts.update(doc,"begin",3,"host")
        attempts.update(doc,"noise-fail",2,"host")
        attempts.update(doc,"begin",3,"host");attempts.update(doc,"noise-fail",3,"host")
        self.assertEqual(doc["host_outcome"],"not measurable on this host")
        with self.assertRaises(ValueError):attempts.update(doc,"begin",4,"host")

    def test_interrupted_attempt_remains_counted(self):
        doc=self.baseline();attempts.update(doc,"begin",2,"host");attempts.update(doc,"interrupt",2,"host")
        self.assertEqual(len(doc["attempts"]),2)
        with self.assertRaises(ValueError):attempts.update(doc,"begin",2,"host")

    def test_w2_reserved_at_most_once_even_after_interruption(self):
        doc=self.baseline();attempts.update(doc,"begin",2,"host")
        with self.assertRaises(ValueError):attempts.update(doc,"reserve-w2",2,"host")
        attempts.update(doc,"gate-pass",2,"host");attempts.update(doc,"reserve-w2",2,"host")
        attempts.update(doc,"interrupt",2,"host")
        with self.assertRaises(ValueError):attempts.update(doc,"reserve-w2",2,"host")
        with self.assertRaises(ValueError):attempts.update(doc,"begin",3,"host")

    def test_wrong_host_is_rejected(self):
        with self.assertRaises(ValueError):attempts.update(self.baseline(),"begin",2,"other-host")


class ExportTests(unittest.TestCase):
    def test_raw_stays_external_and_only_metadata_copied(self):
        with tempfile.TemporaryDirectory() as temp:
            raw=Path(temp)/"raw";out=Path(temp)/"summary";raw.mkdir()
            (raw/"samples.csv").write_text("request_index,duration_ns\n0,1000\n")
            (raw/"capture.stderr").write_text("raw protocol")
            (raw/"platform.json").write_text('{"scope":"test"}')
            doc=exporter.export(raw,out)
            self.assertTrue((raw/"samples.csv").exists())
            self.assertFalse((out/"samples.csv").exists())
            self.assertFalse((out/"capture.stderr").exists())
            self.assertTrue((out/"platform.json").exists())
            self.assertEqual(len(doc["raw_files"]),2)
            self.assertIn("raw-artifacts-manifest.json",(out/"SHA256SUMS").read_text())


if __name__=="__main__":unittest.main()
