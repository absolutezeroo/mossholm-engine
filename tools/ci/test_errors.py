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


if __name__ == "__main__":
    unittest.main()
