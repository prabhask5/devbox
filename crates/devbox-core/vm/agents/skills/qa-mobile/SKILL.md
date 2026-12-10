---
name: qa-mobile
description: Run and look at a mobile app while you build it — Android in a lean emulator on this machine, iOS in the Simulator on a Mac the owner connected (or a macOS CI runner) — and a web app as phones show it. Use for every change to a native, React Native, Expo, Flutter or Capacitor app, or when something must be right on a phone.
---

# Seeing it on a phone

| What | Where |
|---|---|
| A web app or PWA on phones | no device needed: `qa-web`, with `--webkit` for iPhones and `playwright-cli open --device="iPhone 15"` to use it. Only what the browser does not have (the installed app, push, the share sheet) needs a simulator |
| Android app | the emulator here |
| iOS app | the Simulator on the owner's Mac: `mac status`. None connected: a macOS runner in CI |

Pictures go to `.qa/`. Read them: they are how you see it.

## Android

```bash
android=~/.claude/skills/qa-mobile/scripts/android.sh
$android start                                  # the first time it installs the SDK
eval "$($android env)"                          # ANDROID_HOME and adb for Gradle
./gradlew --no-daemon -Dorg.gradle.jvmargs=-Xmx1536m installDebug
adb shell monkey -p com.example.app 1           # opens it
$android look .qa/home.png
```

The emulator takes 3.3 GB, most of this machine, and Gradle nearly 2. **Build first, then start the emulator**, and stop the dev server and browsers you do not need. `adb shell uiautomator dump /sdcard/ui.xml && adb shell cat /sdcard/ui.xml` gives every element with its bounds; tap the middle of one with `adb shell input tap X Y`, type with `input text`, go back with `input keyevent 4`. `adb logcat -d -b crash` after each flow. An Expo or React Native dev server on this machine is `http://10.0.2.2:8081` from the emulator.

`$android remove` when the repository will not need it again soon: it gives 3 GB of disk back.

## iOS

`mac run` copies the repository to the Mac as it is and runs there:

```bash
mac status
mac run xcodebuild -scheme App -sdk iphonesimulator -derivedDataPath .build/dd build -quiet
mac sim
mac run sh -c 'xcrun simctl install devbox .build/dd/Build/Products/Debug-iphonesimulator/App.app && xcrun simctl launch devbox com.example.app'
mac look .qa/home.png
```

`simctl` does not tap. Reach a screen with a deep link (`mac run xcrun simctl openurl devbox myapp://settings`) or a launch argument, and write a flow as a UI test, which takes pictures too: `mac run xcodebuild test -scheme App -destination 'name=devbox' -only-testing:AppUITests/SettingsTests/testRename`. Its log: `mac run xcrun simctl spawn devbox log show --last 2m --predicate 'process == "App"'`.

It is the owner's own computer. Work only through `mac run` in the copy, change no settings, install nothing without asking, touch no simulator but `devbox`, and `mac clean` at the end.

**No Mac connected:** say so once, with the command `mac status` prints, and go on in CI. A CI job on a macOS runner builds the app, makes the same pictures with `xcrun simctl io booted screenshot`, and uploads them; push, `gh run watch`, `gh run download <id>`, and look. Standard macOS runners cost nothing in public repositories; in a private one ask the owner first.

## What to look at

On the smallest and the largest screen the app supports: text at the largest size (`adb shell settings put system font_scale 1.3`; `xcrun simctl ui devbox content_size accessibility-large`), dark (`adb shell cmd uimode night yes`; `simctl ui devbox appearance dark`), the keyboard over a field, notch and home bar, turned sideways. Then: leaving and coming back, killed and opened again, no network (`adb shell cmd connectivity airplane-mode enable`), a permission refused, the back gesture, a fresh install and an update over the last release with data in it.

`qa clean`, and `mac clean` if you used the Mac.
