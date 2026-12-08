#!/usr/bin/env bash
# Runs the native payout tests (tests-math) and then every test file of tests-svm, one at
# a time, so that a file that does not compile cannot hide the others. One log per file
# goes into <log folder>; a table (file, passed, failed) is printed and also written to
# <log folder>/_summary.txt. The exit code is 0 only if everything compiled and passed.
# The logs also hold what the passing tests print (--show-output): the compute units of
# limits, the attacker's SOL before and after in forcing, the balances of lifecycle.
#
# Usage (Git Bash, from any folder):  ./run_all_tests.sh <log folder> [file glob]
#   <log folder>  created if missing; a relative path is relative to the current folder
#   [file glob]   optional: only the tests-svm files whose name matches, e.g. 'settle_*'
#
# Build the program first (anchor.exe build --no-idl in this folder): the sandbox tests
# load target/deploy/graduation_markets.so and the launchpad's frozen 0.4.3 dumfun.so.
set -u

ROOT="$(cd "$(dirname "$0")" && pwd)"
if [ $# -lt 1 ] || [ -z "$1" ]; then
  echo "usage: $0 <log folder> [file glob]" >&2
  exit 2
fi
mkdir -p "$1" || exit 2
LOGS="$(cd "$1" && pwd)"
GLOB="${2:-*}"
SUMMARY="$LOGS/_summary.txt"
: > "$SUMMARY"
problems=0

if [ ! -f "$ROOT/target/deploy/graduation_markets.so" ]; then
  echo "note: target/deploy/graduation_markets.so is missing - build the program first" | tee -a "$SUMMARY"
fi

# Prints "<passed> <failed>" summed over every 'test result:' line of a log, or nothing
# when the log has none (the file did not compile, or the test binary crashed).
count_results() {
  grep -E '^test result: ' "$1" \
    | sed -E 's/.* ([0-9]+) passed; ([0-9]+) failed.*/\1 \2/' \
    | awk '{ p += $1; f += $2; n++ } END { if (n) print p, f }'
}

# One table row: name, exit code of cargo, log file.
row() {
  local name="$1" code="$2" log="$3" counts passed failed status
  counts="$(count_results "$log")"
  if [ -z "$counts" ]; then
    passed="-"
    failed="-"
    status="DID NOT COMPILE OR RUN (exit $code)"
    problems=$((problems + 1))
  else
    passed="${counts% *}"
    failed="${counts#* }"
    if [ "$code" -eq 0 ] && [ "$failed" -eq 0 ]; then
      status="ok"
    else
      status="FAILED (exit $code)"
      problems=$((problems + 1))
    fi
  fi
  printf '%-32s %8s %8s  %s\n' "$name" "$passed" "$failed" "$status" | tee -a "$SUMMARY"
}

printf '%-32s %8s %8s  %s\n' "file" "passed" "failed" "status" | tee -a "$SUMMARY"

# 1. Payout arithmetic, native (DESIGN.md 3.1).
(cd "$ROOT/tests-math" && cargo +stable test -- --show-output) > "$LOGS/tests-math.log" 2>&1
row "tests-math" $? "$LOGS/tests-math.log"

# 2. Sandbox tests (DESIGN.md 3.2), one file at a time. Run from inside tests-svm so that
#    its rust-toolchain.toml and .cargo/config.toml (DUMFUN_FIXTURES_DIR) apply.
cd "$ROOT/tests-svm" || exit 2
for f in tests/$GLOB.rs; do
  [ -e "$f" ] || continue
  name="$(basename "$f" .rs)"
  cargo test --test "$name" -- --include-ignored --show-output > "$LOGS/$name.log" 2>&1
  row "$name" $? "$LOGS/$name.log"
done

if [ "$problems" -eq 0 ]; then
  echo "ALL PASSED" | tee -a "$SUMMARY"
  exit 0
fi
echo "PROBLEMS: $problems file(s) failed or did not compile - see the logs in $LOGS" | tee -a "$SUMMARY"
exit 1
