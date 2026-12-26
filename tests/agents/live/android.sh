#!/usr/bin/env bash
# The Android emulator (the qa-mobile skill devbox ships) for real: installed from nothing, booted, used,
# looked at, and gone afterwards. The pictures are left in $LIVE_OUT.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../../.." && pwd); agents=$repo/crates/devbox-core/vm/agents
# As devbox puts them in the VM: qa on the PATH, the scripts executable.
bin=$(mktemp -d); printf '#!/bin/sh\nexec python3 "%s" "$@"\n' "$agents/qa" >"$bin/qa"; chmod 755 "$bin/qa"
export PATH="$bin:$PATH"
tmp=$(mktemp -d); out=${LIVE_OUT:-$tmp}; mkdir -p "$out"; out=$(cd "$out" && pwd)
export QA_ANDROID_HOME=$tmp/sdk; cp "$agents/skills/qa-mobile/scripts/android.sh" "$bin/android.sh"; chmod 755 "$bin/android.sh"; android=$bin/android.sh
cd "$tmp"; trap '"$android" remove; rm -rf "$tmp" "$bin"' EXIT
"$android" start
qa status
[ "$("$android" run sh -c 'adb shell getprop ro.build.version.sdk' | tr -d '\r')" = 35 ]
[ "$("$android" adb shell getprop ro.build.version.sdk | tr -d '\r')" = 35 ]
"$android" look "$out/home.png"
"$android" adb shell cmd uimode night yes
"$android" adb shell am start -W -a android.settings.SETTINGS
sleep 5
"$android" look "$out/settings-dark.png"
"$android" adb shell uiautomator dump /sdcard/ui.xml; "$android" adb shell cat /sdcard/ui.xml | grep 'bounds=' >/dev/null
qa status
for shot in "$out/home.png" "$out/settings-dark.png"; do
  python3 - "$shot" <<'PY'
import struct, sys, zlib
data, at, packed = open(sys.argv[1], "rb").read(), 8, b""
assert data[1:4] == b"PNG", "not a picture"
while at < len(data):
    size, kind = struct.unpack(">I4s", data[at : at + 8])
    packed += data[at + 8 : at + 8 + size] if kind == b"IDAT" else b""
    at += size + 12
raw = zlib.decompress(packed)
different = len({raw[i : i + 4] for i in range(0, len(raw), 4)})
print(f"{sys.argv[1]}: {struct.unpack('>II', data[16:24])}, {len(data)} bytes, {different} different pixels")
sys.exit(different < 500 and "it shows nothing")
PY
done
"$android" stop
! pgrep -f "$QA_ANDROID_HOME/emulator" || { echo "the emulator still runs"; exit 1; }
echo ok
