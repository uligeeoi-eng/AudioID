#!/usr/bin/env bash
# Verifies that every .so under the given directory has LOAD segments aligned to >= 16 KB (0x4000).
# Usage: tools/check-elf-alignment.sh <dir-with-.so>
set -euo pipefail
dir="${1:?usage: $0 <dir>}"
readelf_bin="$(command -v llvm-readelf || command -v readelf || true)"
[ -n "$readelf_bin" ] || { echo "readelf/llvm-readelf not found"; exit 2; }
fail=0; count=0
while IFS= read -r so; do
  count=$((count + 1))
  # 'LOAD' rows end with the alignment column (e.g. 0x4000 / 0x1000)
  while read -r align; do
    if [ $((align)) -lt 16384 ]; then
      echo "FAIL: $so has LOAD segment alignment $align (< 16384)"; fail=1
    fi
  done < <("$readelf_bin" -lW "$so" | awk '$1=="LOAD"{print $NF}')
done < <(find "$dir" -name '*.so' -type f)
[ "$count" -gt 0 ] || { echo "No .so files found in $dir"; exit 3; }
[ "$fail" -eq 0 ] && echo "OK: $count libraries aligned for 16 KB pages"
exit "$fail"
