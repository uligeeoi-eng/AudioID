#!/usr/bin/env bash
# Decides the app version for one CI build and finds the previous release, so a run shows "was -> becomes".
#
# Input  (env): INPUT_VERSION  optional, e.g. 0.2.0; empty = the base version from android/app/build.gradle.kts
#               GH_TOKEN, GITHUB_REPOSITORY  used to read the latest release (a missing release is fine)
#               GITHUB_RUN_NUMBER            becomes versionCode
# Output: AUDIOID_VERSION -> $GITHUB_ENV (Gradle reads it); version, prev_version, prev_build -> $GITHUB_OUTPUT;
#         a short line -> $GITHUB_STEP_SUMMARY. Exit 1 on a version that is not x.y.z[-suffix].
# The version is only ever passed around as an environment variable, never pasted into a command line.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
base="$(sed -n 's/^val appVersionName = "\(.*\)".*/\1/p' "$root/android/app/build.gradle.kts")"
if [[ -z "$base" ]]; then
  echo "::error title=Version::'val appVersionName = \"x.y.z\"' not found in android/app/build.gradle.kts"
  exit 1
fi

version="$(printf '%s' "${INPUT_VERSION:-}" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')"
version="${version:-$base}"
if ! [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+(\.[0-9A-Za-z]+)*)?$ ]]; then
  echo "::error title=Version::'${version//[^[:print:]]/?}' is not a version. Use x.y.z, for example 0.2.0 (a suffix like -rc.1 is allowed)."
  exit 1
fi

# The previous release. Tags look like v<version>-b<build>; no release yet is normal.
prev_tag=""
if command -v gh >/dev/null 2>&1 && [[ -n "${GITHUB_REPOSITORY:-}" ]]; then
  prev_tag="$(gh api "repos/${GITHUB_REPOSITORY}/releases/latest" -q .tag_name 2>/dev/null || true)"
fi
prev_version="none"
prev_build=""
if [[ "$prev_tag" =~ ^v(.+)-b([0-9]+)$ ]]; then
  prev_version="${BASH_REMATCH[1]}"
  prev_build="${BASH_REMATCH[2]}"
fi

# Android ignores versionName when updating (only versionCode counts), so a lower name is allowed but odd.
if [[ "$prev_version" != "none" && "$version" != "$prev_version" && "$version" != *-* && "$prev_version" != *-* ]]; then
  lowest="$(printf '%s\n%s\n' "$prev_version" "$version" | sort -V | head -n1)"
  if [[ "$lowest" != "$prev_version" ]]; then
    echo "::warning title=Version::$version is lower than the previous release $prev_version."
  fi
fi

build="${GITHUB_RUN_NUMBER:-?}"
if [[ "$prev_version" == "none" ]]; then
  line="Version: **$version** (build $build). No earlier release recorded."
else
  line="Version: was **$prev_version** (build $prev_build), now **$version** (build $build)."
fi
echo "$line"

{ [[ -n "${GITHUB_ENV:-}" ]] && echo "AUDIOID_VERSION=$version" >> "$GITHUB_ENV"; } || true
{
  [[ -n "${GITHUB_OUTPUT:-}" ]] && {
    echo "version=$version"
    echo "prev_version=$prev_version"
    echo "prev_build=$prev_build"
  } >> "$GITHUB_OUTPUT"
} || true
{ [[ -n "${GITHUB_STEP_SUMMARY:-}" ]] && printf '### %s\n\n' "$line" >> "$GITHUB_STEP_SUMMARY"; } || true
