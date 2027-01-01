"""python -m unittest discover tools/ci"""

import unittest
from unittest import mock

import errors
from errors import errors_in

STAMP = "2026-12-30T12:17:50.1077521Z "


def log(*lines):
    return "\n".join(STAMP + line for line in lines)


class Waiting(unittest.TestCase):
    def test_all_waits_for_the_jobs_not_listed_yet(self):
        build = {"name": "windows-build", "status": "completed"}
        tests = {"name": "windows-test (1)", "status": "completed"}
        answers = [
            {"status": "in_progress"}, {"jobs": [build]},
            {"status": "completed"}, {"jobs": [build, tests]},
        ]
        with mock.patch.object(errors, "asked", side_effect=answers), mock.patch.object(errors.time, "sleep"):
            self.assertEqual(errors.wait_for({"id": 1, "status": "queued"}, "all"), [build, tests])


class Errors(unittest.TestCase):
    def test_a_build_error_is_whole_and_without_colours(self):
        found = errors_in(log(
            "\x1b[1m\x1b[91merror[E0425]\x1b[0m\x1b[1m: cannot find value `A`\x1b[0m",
            "  --> a.rs:1:2",
            "",
            "error: could not compile `a` (lib) due to 1 previous error",
        ))
        self.assertEqual(found, ["error[E0425]: cannot find value `A`\n  --> a.rs:1:2"])

    def test_a_failed_test_is_told_once_with_why(self):
        told = (
            "        FAIL [   2.700s] ( 116/1732) game a::b",
            "    thread 'a::b' (38) panicked at a.rs:3:1:",
            "    left is not right",
            "    note: run with `RUST_BACKTRACE=1`",
        )
        again = ("        FAIL [   2.701s] game a::b",)
        found = errors_in(log(*told, "        PASS [   0.1s] game a::c", *again))
        self.assertEqual(found, [
            "FAIL game a::b",
            "    thread 'a::b' (38) panicked at a.rs:3:1:\n    left is not right",
        ])

    def test_a_log_that_goes_well_has_none(self):
        self.assertEqual(errors_in(log("warning: unused", "   Compiling a v0.0.0", "   0 error(s)")), [])

    def test_an_error_without_end_is_cut(self):
        found = errors_in(log("xtask: error: many", *(f"  {n}" for n in range(500))))
        self.assertLess(len(found[0].splitlines()), 20)


class Before(unittest.TestCase):
    """What the run before had already is no news, and what cannot be told is not said to be new."""

    def told_before(self, job, log_before, holds=True):
        runs = {"workflow_runs": [
            {"id": 3, "head_sha": "c", "status": "completed"},
            {"id": 2, "head_sha": "b", "status": "in_progress"},
            {"id": 1, "head_sha": "a", "status": "completed"},
        ]}
        answers = [runs, {"jobs": [job]}]
        with mock.patch.object(errors, "asked", side_effect=answers), \
                mock.patch.object(errors, "is_in", return_value=holds), \
                mock.patch.object(errors, "log_of", return_value=log_before):
            return errors.errors_before({"id": 3, "head_sha": "c"}, {"tests"})

    def test_the_last_run_that_is_over_is_looked_at(self):
        job = {"name": "tests", "conclusion": "failure"}
        before, known = self.told_before(job, log("error: old", "  --> a.rs:1:2"))
        self.assertEqual(before, "a")
        self.assertTrue(errors.was_known("error: old\n  --> a.rs:7:2", known["tests"]))
        self.assertFalse(errors.was_known("error: new\n  --> a.rs:1:2", known["tests"]))

    def test_a_job_that_passed_makes_every_error_new(self):
        _, known = self.told_before({"name": "tests", "conclusion": "success"}, "")
        self.assertEqual(known["tests"], set())

    def test_a_job_that_was_stopped_tells_nothing(self):
        _, known = self.told_before({"name": "tests", "conclusion": "cancelled"}, "")
        self.assertNotIn("tests", known)

    def test_a_job_that_failed_without_a_known_error_tells_nothing(self):
        _, known = self.told_before({"name": "tests", "conclusion": "failure"}, log("lost"))
        self.assertNotIn("tests", known)

    def test_the_run_of_another_branch_is_none_before(self):
        before, known = self.told_before({"name": "tests", "conclusion": "success"}, "", holds=False)
        self.assertEqual((before, known), (None, {}))

    def test_a_test_that_fails_for_another_reason_is_not_new(self):
        known = {errors.key_of("FAIL game a::b"), errors.key_of("thread 'a::b' (1) panicked at a.rs:1:1:\n    one")}
        now = ["FAIL game a::b", "    thread 'a::b' (2) panicked at a.rs:1:1:\n    two", "FAIL game a::c"]
        self.assertEqual(errors.new_among(now, known), ["FAIL game a::c"])

    def test_what_changes_at_each_run_is_left_out(self):
        one = "    thread 'a' (33351) panicked at crates/a/b.rs:16:5:\n    left"
        other = "    thread 'a' (5380) panicked at crates\\a\\b.rs:18:5:\n    left"
        self.assertEqual(errors.key_of(one), errors.key_of(other))



if __name__ == "__main__":
    unittest.main()
