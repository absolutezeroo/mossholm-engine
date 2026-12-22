#!/usr/bin/env bash
# SessionStart: once a day, `cargo xtask target-gc` in the background, so the build folders stop
# growing (AGENTS.md, "Working trees and build folders"). Never blocks the session: detached, its
# output in target/target-gc.log. Skip it (human): CLAUDE_SKIP_TARGET_GC=1.
set -uo pipefail

[ "${CLAUDE_SKIP_TARGET_GC:-0}" = "1" ] && exit 0
cd "${CLAUDE_PROJECT_DIR:-.}" 2>/dev/null || exit 0
command -v cargo >/dev/null 2>&1 || exit 0
[ -f Cargo.toml ] || exit 0

mkdir -p target
stamp="target/.target-gc-stamp"
# A stamp younger than a day: it already ran today (another session, or this one earlier).
if [ -n "$(find "$stamp" -mmin -1440 2>/dev/null)" ]; then
  exit 0
fi
touch "$stamp"
# Every stream redirected: Claude Code does not wait for a detached process that holds none.
nohup cargo xtask target-gc > target/target-gc.log 2>&1 < /dev/null &
exit 0
