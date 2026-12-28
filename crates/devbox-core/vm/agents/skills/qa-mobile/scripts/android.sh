#!/usr/bin/env bash
# One lean Android emulator, without a window, to run an app and look at it:
#
#   android.sh start             boots it (the first time it installs the SDK: about 3 GB of disk)
#   android.sh look <file.png>   what is on its screen
#   android.sh adb <args…>       adb, for this emulator
#   android.sh run <command…>    a command with its SDK, such as ./gradlew installDebug
#   android.sh stop              ends it
#   android.sh remove            ends it and deletes the SDK and the device
#
# In a session of DevRex's all of it is on a machine of GitHub's (`standards machine`), with the
# repository as it is, and it ends with 3 when there is none now; ANDROID_ON=devbox keeps it here,
# where it is started through `qa`, so `qa clean` ends it too. It begins empty every time.
# Installing the SDK accepts Google's Android SDK license. ANDROID_API chooses the version.
set -euo pipefail
if [ -n "${DEVREX_SESSION:-}" ] && [ "${ANDROID_ON:-github}" != devbox ] && command -v standards >/dev/null; then
  # It is waited for, and the user is asked when that takes long.
  if command -v devbox >/dev/null; then devbox machine start --on github -- "android.sh $*" >&2 || exit 3; fi
  # The machine has no skills, so this script goes with its own text; only `run` needs the files.
  files=(--no-files); [ "${1:-}" != run ] || files=()
  there=(standards machine run ${files[@]+"${files[@]}"} -- env ANDROID_THERE=1 "ANDROID_API=${ANDROID_API:-35}" bash -c "$(cat "$0")" android.sh)
  echo "qa: on github: the emulator is there" >&2
  if [ "${1:-}" = look ]; then "${there[@]}" look /dev/stdout >"${2:?a file for the screenshot}"; echo "$2"; exit; fi
  exec "${there[@]}" "$@"
fi
if [ -n "${ANDROID_THERE:-}" ]; then
  # A runner of GitHub's has most of the SDK, and /dev/kvm for whoever asks.
  export QA_ANDROID_HOME=${ANDROID_HOME:-$HOME/android-sdk}
  [ ! -e /dev/kvm ] || [ -w /dev/kvm ] || sudo chmod 666 /dev/kvm
fi
API=${ANDROID_API:-35}
export ANDROID_HOME=${QA_ANDROID_HOME:-$HOME/.local/share/android-sdk}
export ANDROID_SDK_ROOT=$ANDROID_HOME ANDROID_AVD_HOME=$ANDROID_HOME/avd
case $(uname -m) in x86_64) abi=x86_64 ;; *) echo "android.sh: Google has no emulator for Linux on $(uname -m)" >&2; exit 1 ;; esac
image="system-images;android-$API;default;$abi"
port=5584; serial=emulator-$port
MEMORY=2048   # Android's own, the least the emulator gives it
NEEDS=3400    # with the emulator around it, measured
tools=$ANDROID_HOME/cmdline-tools/latest/bin
PATH=$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$tools:$PATH

output() { if [ -n "${ANDROID_THERE:-}" ]; then tail -20 "$HOME/android.log"; else qa logs android | tail -20; fi; }
end() { if [ -n "${ANDROID_THERE:-}" ]; then adb -s "$serial" emu kill; else qa stop android; fi; }

java_home() {
  [ -z "${JAVA_HOME:-}" ] || return 0
  if command -v java >/dev/null && [ "$(java -version 2>&1 | sed -n 's/.*version "\([0-9]*\).*/\1/p')" -ge 17 ]; then return 0; fi
  mise install java@temurin-21 >&2
  JAVA_HOME=$(mise where java@temurin-21); export JAVA_HOME; PATH=$JAVA_HOME/bin:$PATH
}

install_sdk() {
  java_home
  if [ ! -x "$tools/sdkmanager" ]; then
    local tmp repository=https://dl.google.com/android/repository; tmp=$(mktemp -d)
    curl -fsSL "$repository/repository2-3.xml" -o "$tmp/index.xml"
    # The index names each archive with its checksum: the newest command line tools for Linux.
    python3 - "$tmp/index.xml" >"$tmp/archive" <<'PY'
import sys, xml.etree.ElementTree as tree
for package in tree.parse(sys.argv[1]).getroot().iter("remotePackage"):
    if package.get("path") == "cmdline-tools;latest":
        for archive in package.iter("archive"):
            if archive.findtext("host-os") == "linux":
                print(archive.findtext("complete/url"), archive.findtext("complete/checksum"))
                sys.exit()
sys.exit("no command line tools in Google's index")
PY
    read -r name sum <"$tmp/archive"
    curl -fsSL "$repository/$name" -o "$tmp/tools.zip"
    echo "$sum  $tmp/tools.zip" | sha1sum --check --quiet
    mkdir -p "$ANDROID_HOME/cmdline-tools"
    unzip -q "$tmp/tools.zip" -d "$tmp"
    rm -rf "$ANDROID_HOME/cmdline-tools/latest"; mv "$tmp/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
    rm -rf "$tmp"
  fi
  if [ ! -d "$ANDROID_HOME/${image//;//}" ] || [ ! -x "$ANDROID_HOME/emulator/emulator" ]; then
    (yes || true) | sdkmanager platform-tools emulator "$image" >/dev/null
  fi
  if [ ! -d "$ANDROID_AVD_HOME/qa-$API.avd" ]; then
    mkdir -p "$ANDROID_AVD_HOME"
    echo no | avdmanager create avd --name "qa-$API" --package "$image" --device pixel_6 >/dev/null
    printf '%s\n' "hw.ramSize=$MEMORY" hw.cpu.ncore=2 disk.dataPartition.size=2G hw.keyboard=yes \
      hw.lcd.width=720 hw.lcd.height=1600 hw.lcd.density=280 skin.name=720x1600 skin.path=720x1600 hw.audioInput=no hw.audioOutput=no >>"$ANDROID_AVD_HOME/qa-$API.avd/config.ini"
  fi
}

case ${1:-} in
  start)
    if [ ! -e /dev/kvm ]; then
      echo "android.sh: this machine has no /dev/kvm, so an emulator would be too slow to use. In the devbox it is there when the server allows nested virtualization (on the server: cat /sys/module/kvm_*/parameters/nested). Use the user's Mac (mac status) or CI instead." >&2; exit 1
    fi
    [ -w /dev/kvm ] || { echo "android.sh: $(id -un) may not use /dev/kvm yet: the kvm group takes effect when the devbox next boots" >&2; exit 1; }
    install_sdk
    if [ -n "${ANDROID_THERE:-}" ]; then
      nohup "$ANDROID_HOME/emulator/emulator" -avd "qa-$API" -port "$port" -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics \
        -wipe-data -camera-back none -camera-front none -gpu swiftshader_indirect -memory "$MEMORY" -cores 2 </dev/null >"$HOME/android.log" 2>&1 &
    else
    qa start android --needs "$NEEDS" --wait 5 -- "$ANDROID_HOME/emulator/emulator" -avd "qa-$API" -port "$port" \
      -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics -wipe-data \
      -camera-back none -camera-front none -gpu swiftshader_indirect -memory "$MEMORY" -cores 2
    fi
    # shellcheck disable=SC2016 # expanded in the loop's own shell
    if ! timeout 300 sh -c 'until [ "$(adb -s "$0" shell getprop sys.boot_completed 2>/dev/null | tr -d "\r")" = 1 ]; do sleep 2; done' "$serial"; then
      output >&2; end; echo "android.sh: it did not boot in five minutes" >&2; exit 1
    fi
    for scale in window_animation_scale transition_animation_scale animator_duration_scale; do adb -s "$serial" shell settings put global "$scale" 0; done
    # Booted is not yet a home screen. A picture of an empty one is a few kilobytes, of one with its
    # wallpaper and icons hundreds: up is when there is something to see.
    adb -s "$serial" shell wm dismiss-keyguard
    for _ in $(seq 90); do
      [ "$(adb -s "$serial" exec-out screencap -p | wc -c)" -lt 50000 ] || break
      sleep 1
    done
    echo "Android $API is up as $serial" ;;
  look)
    adb -s "$serial" exec-out screencap -p >"${2:?a file for the screenshot}"
    [ -n "${ANDROID_THERE:-}" ] || echo "$2" ;;
  adb) shift; exec adb -s "$serial" "$@" ;;
  run)
    shift; install_sdk
    export ANDROID_SERIAL=$serial
    exec "$@" ;;
  stop) end; adb kill-server 2>/dev/null || true ;;
  remove)
    end 2>/dev/null || true; adb kill-server 2>/dev/null || true
    [ -n "${ANDROID_THERE:-}" ] || rm -rf "$ANDROID_HOME" ;;
  *) sed -n '2,16s/^# \{0,1\}//p' "$0" >&2; exit 2 ;;
esac
