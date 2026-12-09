#!/usr/bin/env bash
# Self-test for tools/resolve-version.sh: runs it with a fake `gh` and checks version, previous release and rejection.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
base="$(sed -n 's/^val appVersionName = "\(.*\)".*/\1/p' "$root/android/app/build.gradle.kts")"
fail=0

mkdir -p "$tmp/bin"
cat > "$tmp/bin/gh" <<'GH'
#!/usr/bin/env bash
[[ -n "${FAKE_TAG:-}" ]] && { echo "$FAKE_TAG"; exit 0; }
exit 1
GH
chmod +x "$tmp/bin/gh"

# run <name> <expected exit> <expected output line or ''> <INPUT_VERSION> <FAKE_TAG>
run() {
  local name="$1" want_exit="$2" want_line="$3" input="$4" tag="$5"
  : > "$tmp/out"; : > "$tmp/env"
  PATH="$tmp/bin:$PATH" INPUT_VERSION="$input" FAKE_TAG="$tag" GITHUB_REPOSITORY=o/r GITHUB_RUN_NUMBER=40 \
    GITHUB_OUTPUT="$tmp/out" GITHUB_ENV="$tmp/env" GITHUB_STEP_SUMMARY="$tmp/sum" \
    "$root/tools/resolve-version.sh" > "$tmp/log" 2>&1
  local code=$?
  if [[ "$code" != "$want_exit" ]]; then echo "FAIL $name: exit $code, expected $want_exit"; cat "$tmp/log"; fail=1; return; fi
  if [[ -n "$want_line" ]] && ! grep -qxF "$want_line" "$tmp/out" "$tmp/env"; then
    echo "FAIL $name: missing '$want_line'"; cat "$tmp/out" "$tmp/env"; fail=1; return
  fi
  echo "ok   $name"
}

run "empty input keeps the base version"      0 "AUDIOID_VERSION=$base"   ""        ""
run "typed version is used"                   0 "AUDIOID_VERSION=0.2.0"   "0.2.0"   ""
run "spaces around the version are trimmed"   0 "version=0.2.0"           " 0.2.0 " ""
run "suffix is allowed"                       0 "version=0.3.0-rc.1"      "0.3.0-rc.1" ""
run "previous release is read from the tag"   0 "prev_version=0.1.0"      "0.2.0"   "v0.1.0-b31"
run "previous build is read from the tag"     0 "prev_build=31"           "0.2.0"   "v0.1.0-b31"
run "suffix in the previous tag"              0 "prev_version=0.2.0-rc.1" "0.2.0"   "v0.2.0-rc.1-b33"
run "no release yet"                          0 "prev_version=none"       "0.2.0"   ""
run "garbage tag is ignored"                  0 "prev_version=none"       "0.2.0"   "nightly"
run "two parts are rejected"                  1 ""                        "1.2"     ""
run "command injection is rejected"           1 ""                        '1.2.3; echo hacked' ""
run "newline is rejected"                     1 ""                        $'1.2.3\nAUDIOID_X=1' ""
run "leading v is rejected"                   1 ""                        "v1.2.3"  ""

exit "$fail"
