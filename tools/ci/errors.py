#!/usr/bin/env python3
"""What GitHub's CI says of a commit: how each job ended, and the errors of those that failed.

    python tools/ci/errors.py                 the last push
    python tools/ci/errors.py <commit>        that commit, or the first push that holds it
    python tools/ci/errors.py --wait          first waits for `clippy`, some minutes after a push: does it build?
    python tools/ci/errors.py --wait all      waits for every job, tests included: up to an hour
    python tools/ci/errors.py --job clippy    the errors of the jobs whose name holds that word alone

The owner's machine cannot compile for every agent: GitHub does it at each push. `gh run view --log-failed` says
nothing before the slowest job is over; here the errors of a job are read as soon as that one is.

Ends with 0 when every job asked about passed, 1 when one failed, 2 when it cannot be told, 3 when none failed but some
are not over. Needs `gh`, signed in.
"""

import argparse
import json
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

ACTIONS = "repos/{owner}/{repo}/actions"  # `gh` fills in the two names from the repository it stands in.
RUNS_LOOKED_AT = 50
WAIT_EVERY_S = 20
MOST_LINES_OF_ERROR = 16
MOST_ERRORS = 40
BAD = {"failure", "timed_out", "startup_failure"}

STAMP = re.compile(r"^\ufeff?\d{4}-\d\d-\d\dT[\d:.]+Z ?")
ESCAPE = re.compile(r"\x1b\[[0-9;?]*[ -/]*[@-~]")
CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")
# Where an error begins: rustc and clippy (whose warnings are errors in CI), xtask, a test that panicked, cargo fmt.
BEGINS = re.compile(r"^(error(\[E\d+\])?:|xtask: error|thread '.*panicked at|Diff in )")
FAILED_TEST = re.compile(r"^(FAIL|TIMEOUT|SIG[A-Z]+|ABORT) +\[")
# Where it is over, besides an empty line.
ENDS = re.compile(r"^((PASS|SLOW|FAIL|TIMEOUT|LEAK) +\[|##\[|Post job cleanup|note: run with|Compiling |warning: |stderr ───|stdout ───)")
# They say no more than the errors before them.
IDLE = re.compile(r"^(error: (could not compile|test run failed|command `|process didn't exit))")


class CannotTell(Exception):
    pass


def output_of(*command):
    done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if done.returncode != 0:
        raise CannotTell(f"`{' '.join(command[:3])} ...` failed: {done.stderr.strip() or done.stdout.strip()}")
    return done.stdout


def asked(path):
    return json.loads(output_of("gh", "api", f"{ACTIONS}/{path}"))


def run_of(commit):
    """The run of `commit`, or of the first push that holds it: several commits are often pushed together."""
    runs = asked(f"workflows/ci.yml/runs?per_page={RUNS_LOOKED_AT}")["workflow_runs"]
    if commit is None:
        if not runs:
            raise CannotTell("no run yet")
        return runs[0]
    sha = output_of("git", "rev-parse", "--verify", f"{commit}^{{commit}}").strip()
    # The newest first: the last that holds it is the first push that did.
    holds = None
    for run in runs:
        if run["head_sha"] == sha:
            return run
        held = subprocess.run(["git", "merge-base", "--is-ancestor", sha, run["head_sha"]], capture_output=True)
        if held.returncode == 0:
            holds = run
    if holds is None:
        raise CannotTell(f"no push among the last {RUNS_LOOKED_AT} holds {sha[:9]}: it is not pushed yet, or too old")
    return holds


def jobs_of(run):
    return asked(f"runs/{run['id']}/jobs?per_page=100")["jobs"]


def lines_of(log):
    for line in log.splitlines():
        yield CONTROL.sub("", ESCAPE.sub("", STAMP.sub("", line))).rstrip()


def errors_in(log):
    """The errors of a job's log, each once, in their order."""
    found, block = [], None
    for line in lines_of(log):
        bare = line.strip()
        if FAILED_TEST.match(bare):
            block = None
            found.append([re.sub(r"\[ *[\d.]+s\] *(\( *\d+/\d+\) *)?", "", bare)])
        elif BEGINS.match(bare):
            block = [line]
            found.append(block)
        elif block is not None:
            if not bare or ENDS.match(bare) or len(block) >= MOST_LINES_OF_ERROR:
                block = None
            else:
                block.append(line)
    # A test that fails is told twice, and a library's error once for each of its builds.
    told = dict.fromkeys("\n".join(block) for block in found if not IDLE.match(block[0].strip()))
    return list(told)


def log_of(job):
    try:
        return output_of("gh", "api", "--allow-escape-sequences", f"{ACTIONS}/jobs/{job['id']}/logs")
    except CannotTell as problem:
        return f"error: its log cannot be read: {problem}"


def wait_for(run, word):
    """The jobs of `run`, once those whose name holds `word` are over."""
    while True:
        # Asked before its jobs: a job that waits for another may be listed only once that one is over.
        whole = word != "all" or asked(f"runs/{run['id']}")["status"] == "completed"
        jobs = jobs_of(run)
        waited = [job for job in jobs if word == "all" or word in job["name"]]
        if not waited and (jobs or run["status"] == "completed"):
            raise CannotTell(f"no job is named {word}")
        if waited and whole and all(job["status"] == "completed" for job in waited):
            return jobs
        time.sleep(WAIT_EVERY_S)


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("commit", nargs="?")
    options.add_argument("--wait", nargs="?", const="clippy", metavar="JOB")
    options.add_argument("--job", default="", metavar="WORD")
    options = options.parse_args()

    run = run_of(options.commit)
    jobs = wait_for(run, options.wait) if options.wait else jobs_of(run)
    print(f"{run['head_sha'][:9]} {run['display_title']}\n{run['html_url']}")
    for job in sorted(jobs, key=lambda job: job["name"]):
        print(f"  {job['conclusion'] or job['status']:<12} {job['name']}")

    asked_about = [job for job in jobs if options.job in job["name"]]
    if not asked_about:
        raise CannotTell(f"no job is named {options.job}" if options.job else "its jobs are not made yet")
    failed = [job for job in asked_about if job["conclusion"] in BAD]
    with ThreadPoolExecutor(max_workers=8) as pool:
        logs = list(pool.map(log_of, failed))
    # The same error stops several jobs: told once, under the first.
    seen = {}
    for job, log in zip(failed, logs):
        errors = errors_in(log)
        print(f"\n=== {job['name']}" + ("" if errors else f": no error known in its log, read {job['html_url']}"))
        for error in errors[:MOST_ERRORS]:
            if error in seen:
                print(f"(as in {seen[error]}) {error.splitlines()[0]}")
            else:
                seen[error] = job["name"]
                print(error)
        if len(errors) > MOST_ERRORS:
            print(f"... and {len(errors) - MOST_ERRORS} more: {job['html_url']}")
    if failed:
        return 1
    passed = all(job["conclusion"] in ("success", "skipped") for job in asked_about)
    print("\nall that was asked about passed" if passed else "\nnone failed so far, but they are not all over: this says nothing of those")
    return 0 if passed else 3


if __name__ == "__main__":
    try:
        sys.exit(main())
    except CannotTell as problem:
        print(f"cannot tell: {problem}", file=sys.stderr)
        sys.exit(2)
    except KeyboardInterrupt:
        sys.exit(2)
