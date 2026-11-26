# /// script
# requires-python = ">=3.11"
# ///
"""Regression checks for gate decisions from sat-bench run JSONL (no solvers)."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).with_name("screen-compare.py")
ARMS = ("base", "base-twin", "candidate")
A, B, C = (letter * 32 for letter in "abc")


def digest(text):
    return hashlib.sha256(text.encode()).hexdigest()


def record(arm, copy, gbd, verdict="sat_verified", wall=1.0):
    # Field names and statuses from sat-bench's build_record/classify; the
    # positive proof check has the shape of the archived G2 proof lane.
    status, exit_code = {
        "sat_verified": ("SAT", 10),
        "sat_invalid_model": ("SAT", 10),
        "unsat_unchecked": ("UNSAT", 20),
        "unsat_proof_verified": ("UNSAT", 20),
        "timeout": ("UNKNOWN", None),
    }[verdict]
    path = f"{copy}/{gbd}.cnf"
    exe = "/tmp/candidate" if arm == "candidate" else "/tmp/incumbent"
    proof = None
    if verdict == "unsat_proof_verified":
        proof = {
            "verified": True, "wall_seconds": 0.05, "timeout": False,
            "exit_code": 0, "signal": None, "output": "s VERIFIED\n", "stderr_tail": "",
        }
    return {
        "jobs": 13,
        "instance": {"path": path, "sha256": digest(path), "vars": 1, "clauses": 1, "warnings": []},
        "solver": {"name": arm, "executable": exe, "sha256": digest(exe), "command": f"{exe} {{input}} {{proof}}"},
        "repeat": 0, "timeout_seconds": 20.0, "tick_limit": None, "wall_seconds": wall,
        "exit_code": exit_code, "signal": None, "claimed_status": status, "verdict": verdict,
        "proof_check": proof, "proof_path": None,
    }


def cohort(copy="race/s1", *members):
    return [record(arm, copy, gbd) for gbd in (members or (A, B)) for arm in ARMS]


class GateTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.race = self.manifest("race", (A, "sat"), (B, "sat"))

    def manifest(self, name, *members, labelled=True):
        path = self.root / f"{name}.tsv"
        path.parent.mkdir(parents=True, exist_ok=True)
        header = "hash\tsha256\tfamily" + ("\tresult" if labelled else "")
        rows = [f"{gbd}\t{digest(gbd)}\tfamily-{name}" + (f"\t{status}" if labelled else "") for gbd, status in members]
        path.write_text("\n".join([header, *rows]) + "\n")
        return path

    def compare(self, records, *manifests, gate=True, wall=True, extra=()):
        run = self.root / "run.jsonl"
        run.write_text("".join(json.dumps(r) + "\n" for r in records))
        cmd = [sys.executable, str(SCRIPT), "--base", "base"]
        if wall:
            cmd.append("--wall")
        for manifest in manifests or (self.race,):
            cmd.extend(["--set", str(manifest)])
        if gate:
            cmd.extend(["--twin", "base-twin", "--gate"])
        return subprocess.run([*cmd, *extra, str(run)], capture_output=True, text=True)

    def assert_invalid(self, proc, reason):
        self.assertEqual(proc.returncode, 2, proc.stdout + proc.stderr)
        self.assertIn("RUN INVALID:", proc.stderr)
        self.assertIn(reason, proc.stderr)
        self.assertNotIn("PASS", proc.stdout + proc.stderr)
        self.assertNotIn("GATE FAIL", proc.stdout + proc.stderr)

    def assert_pass(self, proc):
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("GATE PASS: candidate", proc.stdout)

    def test_single_set_counts_proof_verified_unsat_and_ignores_timeout_claim(self):
        manifest = self.manifest("race", (A, "sat"), (B, "unsat"))
        rows = [record(arm, "race/s1", A, "timeout", wall=20.0) for arm in ARMS]
        rows[-1]["claimed_status"] = "UNSAT"  # A late claim is not a completed answer.
        rows.extend(record(arm, "race/s1", B, "unsat_proof_verified") for arm in ARMS)
        proc = self.compare(rows, manifest)
        self.assert_pass(proc)
        self.assertIn("UNSAT: wall_seconds geo ratio on 1 commonly solved 1.000", proc.stdout)

    def test_missing_candidate_cell_is_invalid_only_in_gate(self):
        rows = cohort()[:-1]  # B's candidate row is missing, so the old intersection passes.
        self.assert_invalid(self.compare(rows), "missing cells for candidate")
        incumbent_only = [r for r in rows if r["solver"]["name"] != "candidate"]
        self.assert_invalid(self.compare(incumbent_only, extra=("--arm", "candidate")), "no records for arm candidate")
        proc = self.compare(rows, gate=False, extra=("--arm", "candidate"))
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("base 1, candidate 1", proc.stdout)
        self.assertNotIn("GATE", proc.stdout)

    def test_missing_cell_for_every_arm_is_invalid(self):
        rows = cohort("race/s1", A, B) + cohort("race/s2", A)
        self.assert_invalid(self.compare(rows), "race/s2: no complete manifest match (race: 1 missing, 0 extra)")

    def test_pairing_requires_matching_input_hash(self):
        rows = cohort()
        rows[-1]["instance"]["sha256"] = digest("different CNF bytes")
        self.assert_invalid(self.compare(rows), "candidate and base have different input hashes")

    def test_overlapping_manifests_use_whole_copies(self):
        confirm = self.manifest("confirm", (B, "sat"), (C, "sat"))
        rows = cohort() + cohort("confirm/s1", B, C)
        for manifests in ((self.race, confirm), (confirm, self.race)):
            with self.subTest(manifests=manifests):
                proc = self.compare(rows, *manifests)
                self.assert_pass(proc)
                self.assertIn("race race/s1: base 2, candidate 2", proc.stdout)
                self.assertIn("confirm confirm/s1: base 2, candidate 2", proc.stdout)
        self.assert_invalid(self.compare(cohort(), self.race, confirm), "no copies for supplied manifests: confirm")
        ambiguous = self.manifest("ambiguous", (A, "sat"), (B, "sat"))
        self.assert_invalid(self.compare(cohort(), self.race, ambiguous), "ambiguous manifest match")

    def test_conflicting_answers_are_never_treated_as_two_solves(self):
        unlabeled = self.manifest("unlabeled", (A, ""), (B, ""), labelled=False)
        rows = cohort()
        rows[-1] = record("candidate", "race/s1", B, "unsat_unchecked")
        self.assert_invalid(self.compare(rows, unlabeled), "UNSAT contradicts SAT from base")
        self.assert_invalid(self.compare(rows), "UNSAT contradicts SAT from manifest")
        rows = cohort()
        rows.extend(record(arm, "race/s2", B, "unsat_unchecked") for arm in ARMS)
        rows.extend(record(arm, "race/s2", A) for arm in ARMS)
        self.assert_invalid(self.compare(rows, unlabeled), "UNSAT contradicts SAT from base")

    def test_wall_comparison_needs_the_same_launch_environment(self):
        on, off = "glibc.malloc.hugetlb=1", "glibc.malloc.hugetlb=0"
        for base, candidate in ((on, off), (None, on)):
            with self.subTest(base=base, candidate=candidate):
                rows = cohort()
                for r in rows:
                    value = candidate if r["solver"]["name"] == "candidate" else base
                    if value is not None:
                        r["launch_glibc_tunables"] = value
                self.assert_invalid(self.compare(rows), "started under different GLIBC_TUNABLES")
                proc = self.compare(rows, gate=False, extra=("--arm", "candidate"))
                self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
                for r in rows:
                    r["work_ticks"] = 20
                    r["solver"]["command"] += " --tick-limit 100"
                proc = self.compare(rows, gate=False, wall=False, extra=("--arm", "candidate"))
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                self.assertNotIn("pair left out", proc.stdout + proc.stderr)
                rows[-1].update(verdict="timeout", claimed_status="UNKNOWN", exit_code=None)
                proc = self.compare(rows, gate=False, wall=False, extra=("--arm", "candidate"))
                self.assertIn("under different GLIBC_TUNABLES; pair left out", proc.stdout + proc.stderr)
        rows = cohort()
        for r in rows:
            r["launch_glibc_tunables"] = on
        self.assert_pass(self.compare(rows))

    def test_twins_must_use_same_binary_and_command(self):
        for field, value in (("sha256", digest("wrong binary")), ("command", "/tmp/incumbent --other {input}")):
            with self.subTest(field=field):
                rows = cohort()
                for r in rows:
                    if r["solver"]["name"] == "base-twin":
                        r["solver"][field] = value
                self.assert_invalid(self.compare(rows), "base and base-twin differ in solver binary SHA-256 or command")

    def test_copy_requires_uniform_jobs_wall_timeout_and_repeat(self):
        for field, value, first_row in (("jobs", 1, -1), ("timeout_seconds", 100.0, 3), ("repeat", 1, 3)):
            with self.subTest(field=field):
                rows = cohort()
                for row in rows[first_row:]:
                    row[field] = value
                self.assert_invalid(self.compare(rows), "mixed jobs/timeout/repeat in race/s1")
        rows = cohort() + cohort("race/s2")
        for row in rows[6:]:
            row.update(jobs=1, timeout_seconds=100.0, repeat=1)
        self.assert_pass(self.compare(rows))

    def test_copy_settings_must_be_in_harness_range(self):
        for field, value, reason in (
            ("jobs", 0, "invalid jobs count"),
            ("timeout_seconds", 0.0, "invalid wall time"),
            ("repeat", -1, "invalid jobs count or repeat index"),
        ):
            with self.subTest(field=field):
                rows = cohort()
                for row in rows:
                    row[field] = value
                self.assert_invalid(self.compare(rows), reason)

    def test_wall_gate_rejects_caps_but_tick_screens_still_work(self):
        rows = cohort()
        rows[-1]["tick_limit"] = 100
        self.assert_invalid(self.compare(rows), "wall gate cannot use a recorded tick cap")
        for flag in ("--tick-limit 100", "--tick-limit=100", "'--tick-limit=100'"):
            with self.subTest(flag=flag):
                rows = cohort()
                for row in rows:
                    row["solver"]["command"] += f" {flag}"
                    row["work_ticks"] = 20
                self.assert_invalid(self.compare(rows), "wall gate cannot use --tick-limit in command")
                if "'" not in flag:
                    proc = self.compare(rows, gate=False, wall=False, extra=("--arm", "candidate"))
                    self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                    self.assertIn("work_ticks geo ratio on 2 commonly solved", proc.stdout)

    def test_wall_gate_rejects_direct_time_and_conflict_caps(self):
        for option in ("--time-limit", "--conflicts"):
            for separator in (" ", "="):
                with self.subTest(option=option, separator=separator):
                    rows = cohort()
                    for row in rows:
                        row["solver"]["command"] += f" {option}{separator}1"
                        row.update(verdict="unknown", claimed_status="UNKNOWN", exit_code=0)
                    self.assert_invalid(self.compare(rows), f"wall gate cannot use {option} in command")

    def test_timeout_before_wall_deadline_is_invalid(self):
        rows = cohort()
        rows[-1] = record("candidate", "race/s1", B, "timeout", wall=19.999)
        self.assert_invalid(self.compare(rows), "timeout recorded before the wall deadline")

    def test_invalid_twin_noise_never_prints_candidate_pass(self):
        rows = cohort()
        rows[1] = record("base-twin", "race/s1", A, "timeout", wall=20.0)
        self.assert_invalid(self.compare(rows), "race/s1: 1 solved-status differences, 0 within 2 s")
        rows[0]["wall_seconds"] = 19.0
        self.assert_pass(self.compare(rows))   # The existing two-second tolerance still applies.

    def test_proof_status_cannot_be_mislabeled(self):
        manifest = self.manifest("race", (A, "unsat"))
        rows = [record(arm, "race/s1", A, "unsat_unchecked") for arm in ARMS[:2]]
        rows.append(record("candidate", "race/s1", A, "unsat_proof_verified"))
        rows[-1]["proof_check"]["verified"] = False
        self.assert_invalid(self.compare(rows, manifest), "contradicts the recorded proof check")
        rows[-1]["verdict"] = "unsat_verified"  # The old comparator counted this as a solve and passed the arm.
        self.assert_invalid(self.compare(rows, manifest), "unrecognized verdict 'unsat_verified'")

    def test_verified_proof_needs_positive_checker_evidence(self):
        manifest = self.manifest("race", (A, "unsat"))
        for update in (
            {"timeout": True}, {"signal": 15}, {"exit_code": 1},
            {"output": "s NOT VERIFIED\ns VERIFIED\n"}, {"output": "s VERIFIED\ns TIMEOUT\n"},
            {"output": "c s VERIFIED\n"}, {"trivial": "input contains the empty clause"},
        ):
            with self.subTest(update=update):
                rows = [record(arm, "race/s1", A, "timeout", wall=20.0) for arm in ARMS[:2]]
                rows.append(record("candidate", "race/s1", A, "unsat_proof_verified"))
                rows[-1]["proof_check"].update(update)
                self.assert_invalid(self.compare(rows, manifest), "lacks successful proof-check evidence")

    def test_trivial_proof_is_only_valid_without_proof_file(self):
        manifest = self.manifest("race", (A, "unsat"))
        rows = [record(arm, "race/s1", A, "unsat_unchecked") for arm in ARMS[:2]]
        rows.append(record("candidate", "race/s1", A, "unsat_proof_verified"))
        rows[-1]["solver"]["command"] = rows[-1]["solver"]["command"].removesuffix(" {proof}")
        rows[-1]["proof_check"] = {"verified": True, "trivial": "input contains the empty clause"}
        self.assert_pass(self.compare(rows, manifest))
        rows[-1]["proof_check"]["trivial"] = "not the harness's empty-clause check"
        self.assert_invalid(self.compare(rows, manifest), "lacks successful proof-check evidence")

    def test_screen_keeps_same_basename_manifests_and_last_hash_override(self):
        left = self.manifest("left/race", (A, "sat"))
        right = self.manifest("right/race", (B, "sat"))
        other = self.manifest("other", (A, "sat"))
        extra = ("--arm", "candidate")
        proc = self.compare(cohort(), left, right, gate=False, extra=extra)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("race s1: base 2, candidate 2", proc.stdout)
        proc = self.compare(cohort(), left, other, right, gate=False, extra=extra)
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("race s1: base 1, candidate 1", proc.stdout)
        self.assertIn("other s1: base 1, candidate 1", proc.stdout)

    def test_screen_reports_opposite_completed_answers_and_excludes_pair(self):
        rows = cohort()
        rows[-1] = record("candidate", "race/s1", B, "unsat_proof_verified")
        proc = self.compare(rows, gate=False, extra=("--arm", "candidate"))
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        self.assertIn("WRONG OR FAILED: candidate UNSAT contradicts base SAT", proc.stdout)
        self.assertIn("base 1, candidate 1", proc.stdout)
        self.assertIn("SAT: wall_seconds geo ratio on 1 commonly solved", proc.stdout)
        self.assertIn("UNSAT: wall_seconds geo ratio on 0 commonly solved", proc.stdout)

    def test_screen_rejects_invalid_proof_evidence_without_scoring_the_pair(self):
        extra = ("--arm", "candidate")
        for arm, update in (("candidate", {"verified": False}), ("base", {"output": "s NOT VERIFIED\n"})):
            with self.subTest(arm=arm):
                proof_row = record(arm, "race/s1", B, "unsat_proof_verified")
                rows = cohort("race/s1", A) + [
                    proof_row if name == arm else record(name, "race/s1", B, "unsat_unchecked") for name in ARMS
                ]
                proc = self.compare(rows, gate=False, extra=extra)
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                self.assertIn("UNSAT: wall_seconds geo ratio on 1 commonly solved", proc.stdout)
                proof_row["proof_check"].update(update)
                proc = self.compare(rows, gate=False, extra=extra)
                self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
                self.assertIn(f"WRONG OR FAILED: {arm} unsat_proof_verified lacks successful proof-check evidence", proc.stdout)
                self.assertIn("base 1, candidate 1", proc.stdout)
                self.assertIn("UNSAT: wall_seconds geo ratio on 0 commonly solved n/a; PAR-2 ratio nan", proc.stdout)

    def test_valid_candidate_failure_is_not_invalid(self):
        rows = cohort()
        rows[-1] = record("candidate", "race/s1", B, "sat_invalid_model")
        proc = self.compare(rows)
        self.assertEqual(proc.returncode, 1, proc.stdout + proc.stderr)
        self.assertIn("GATE FAIL: candidate", proc.stdout)
        self.assertIn("WRONG OR FAILED: candidate sat_invalid_model", proc.stdout)
        self.assertNotIn("GATE PASS", proc.stdout)
        self.assertNotIn("RUN INVALID", proc.stderr)


if __name__ == "__main__":
    unittest.main()
