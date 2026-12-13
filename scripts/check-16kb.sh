#!/bin/bash
# 16 KB page-size gate for Android artifacts (required by Google Play for
# apps targeting API 35+; new apps already, updates from 2027-02-01).
#
# Checks every native library in the APK two ways:
#   1. ELF LOAD segments must be aligned to >= 16384 (readelf)
#   2. Uncompressed zip entries must sit on 16 KB boundaries (zipalign -c -P 16);
#      compressed (legacy-packaged) libraries are rejected outright because the
#      OS cannot mmap them directly.
#
# Usage: ./scripts/check-16kb.sh [path/to.apk]

set -e

APK="${1:-gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk}"
ZIPALIGN=$(ls -d "$HOME/Android/build-tools"/* 2>/dev/null | sort -V | tail -1)/zipalign
[ -x "$ZIPALIGN" ] || ZIPALIGN=$(command -v zipalign || true)
[ -f "$APK" ] || { echo "APK not found: $APK"; exit 2; }

fail=0
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Checking 16 KB compatibility of $APK"

# 1. ELF LOAD segment alignment (arm64 - the ABI Play checks for 64-bit)
mkdir -p "$tmp/libs"
unzip -qo "$APK" "lib/arm64-v8a/*.so" -d "$tmp/libs" || true
for so in "$tmp"/libs/lib/arm64-v8a/*.so; do
    [ -e "$so" ] || continue
    align=$(readelf -lW "$so" | awk '/LOAD/{print $NF; exit}')
    if [ -z "$align" ] || [ "$((align))" -lt $((0x4000)) ]; then
        echo "  FAIL $(basename "$so"): LOAD align $align (< 0x4000)"
        fail=1
    else
        echo "  ok   $(basename "$so"): LOAD align $align"
    fi
done
ls "$tmp"/libs/lib/arm64-v8a/*.so >/dev/null 2>&1 || echo "  (no arm64-v8a libraries found)"

# 2. Zip alignment: every stored (uncompressed) lib entry must be 16 KB aligned,
#    and no lib entry may be Deflated (legacy packaging hides libraries from mmap).
if unzip -l "$APK" | grep -q "lib/.*\.so"; then
    while read -r method name; do
        if [ "$method" != "Stored" ]; then
            echo "  FAIL $name: compressed in APK (useLegacyPackaging?) - must be Stored"
            fail=1
        fi
    done < <(unzip -v "$APK" | awk '/lib\/.*\.so/{print $2, $NF}')
fi
if [ -n "$ZIPALIGN" ] && [ -x "$ZIPALIGN" ]; then
    if "$ZIPALIGN" -c -P 16 4 "$APK" >/dev/null 2>&1; then
        echo "  ok   zipalign -P 16"
    else
        echo "  FAIL zipalign -P 16 (native libraries not on 16 KB boundaries)"
        fail=1
    fi
else
    echo "  skip zipalign (not found)"
fi

if [ "$fail" -ne 0 ]; then
    echo "NOT 16 KB compatible"
    exit 1
fi
echo "16 KB compatible"
