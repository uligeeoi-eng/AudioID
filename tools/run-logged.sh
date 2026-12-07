#!/usr/bin/env bash
# CI helper: runs a command, keeps its log, and on failure puts the relevant lines into an annotation
# on the run page. The exit code of the command is preserved.
# Usage: tools/run-logged.sh <name> <command...>
set -uo pipefail
name="$1"; shift
logs="${LOG_DIR:-${RUNNER_TEMP:-/tmp}/logs}"
mkdir -p "$logs"
"$@" 2>&1 | tee "$logs/$name.log"
status="${PIPESTATUS[0]}"
if [ "$status" -ne 0 ]; then
  excerpt="$(
    { grep -E -A3 '^e: |^error|\) FAILED|^FAILURE|What went wrong|panicked at|Error:|Exception:' "$logs/$name.log" | head -c 24000
      echo '--- last lines ---'
      tail -n 30 "$logs/$name.log" | tail -c 6000
    } | sed 's/%/%25/g; s/\r//g' | awk '{printf "%s%%0A", $0}'
  )"
  echo "::error title=$name failed (exit $status)::$excerpt"
fi
exit "$status"
