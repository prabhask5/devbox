---
name: qa-mobile
description: Run and look at a mobile app while you build it — Android in an emulator, iOS in the Simulator on one of GitHub's Macs, both driven by tap, type and screenshot — and a web app as phones show it. Use for every change to a native, React Native, Expo, Flutter or Capacitor app, or when something must be right on a phone.
---

# Seeing it on a phone

| What | Where |
|---|---|
| A web app or PWA on phones | no device needed: `qa-web`, with `--webkit` for iPhones and `playwright-cli open --device="iPhone 15"` to use it. Only what the browser does not have (the installed app, push, the share sheet) needs a simulator |
| Android app | the emulator, on a machine of GitHub's; here when there is none |
| A web app on a real iPhone's Safari, or an iPhone app of the shared kit | the user's own Mac, where they connected one: the skills `try-on-iphone` and `iphone-app` (`standards machine run mymac -- iphone …`) |
| iOS app | the Simulator on one of GitHub's Macs, which `mac` gets by itself |

Pictures go to `.qa/`. Read them: they are how you see it.

## Android

```bash
android=~/.claude/skills/qa-mobile/scripts/android.sh
$android start                                       # a few minutes the first time: it installs what is missing
$android run ./gradlew --no-daemon installDebug      # builds it there and installs it
$android adb shell monkey -p com.example.app 1       # opens it
$android look .qa/home.png
```

In a session of DevRex's all of it is on a machine of GitHub's, and `$android run` runs there with the repository as it is; what it builds stays there (`standards machine get` brings a file here). `ANDROID_ON=devbox` keeps it here: then the emulator takes 3.3 GB, most of this machine, and Gradle nearly 2 (`-Dorg.gradle.jvmargs=-Xmx1536m`): **build first, then start the emulator**, and stop the dev server and browsers you do not need.

`$android adb shell uiautomator dump /sdcard/ui.xml && $android adb shell cat /sdcard/ui.xml` gives every element with its bounds; tap the middle of one with `$android adb shell input tap X Y`, type with `input text`, go back with `input keyevent 4`. `$android adb logcat -d -b crash` after each flow. An Expo or React Native dev server beside the emulator is `http://10.0.2.2:8081` from it: start it with `qa start metro --on github -- …`, on the same machine.

`$android remove` when the repository will not need it again soon: here, it gives 3 GB of disk back.

## iOS

**The user's own Mac comes first**, when `standards machine start mymac` says there is one: an iPhone is there in seconds, and nothing counts minutes. What may be done on it is a fixed list (open, tap, type, picture, record, build and test an app of the shared kit), which `standards machine run mymac -- iphone` says. What is not on it, such as `xcodebuild` in words of your own, goes to GitHub's.

A repository whose iPhone app is described for the shared kit: the skill `iphone-app` (`standards iphone open --picture .qa/home.png` builds it on one of GitHub's Macs, opens it and takes the picture). Any other app:

`mac run` copies the repository to one of GitHub's Macs as it is and runs there:

```bash
mac run xcodebuild -scheme App -sdk iphonesimulator -derivedDataPath .build/dd build -quiet
mac sim
mac run sh -c 'xcrun simctl install devbox .build/dd/Build/Products/Debug-iphonesimulator/App.app && xcrun simctl launch devbox com.example.app'
mac look .qa/home.png
```

Then use it as a person would:

```bash
mac ui                      # every element on the screen, with its label, id and frame, in points
mac tap "Settings"          # by label; '#id' by id; or tap 200 400
mac type "Ada"              # into the field that has the cursor
mac swipe 200 600 200 200
mac look .qa/settings.png
mac record .qa/rename.mp4 8 # eight seconds of it: start it in the background, then tap
```

Look at `mac ui` before you tap, never guess a place from a picture. A deep link reaches a screen faster (`mac run xcrun simctl openurl devbox myapp://settings`). A flow that matters becomes a UI test: `mac run xcodebuild test -scheme App -destination 'name=devbox' -only-testing:AppUITests/SettingsTests/testRename`. The app's log: `mac run xcrun simctl spawn devbox log show --last 2m --predicate 'process == "App"'`.

The Mac is new for the session and has nothing of yours but the repository: the first command takes some minutes, and a simulator that was booted there is gone once the machine is, after ten quiet minutes. In a private repository its minutes count ten times. When GitHub has no Mac free, `mac` waits, and devbox asks the user after ten minutes; it ends with 3 when they want it skipped. `standards iphone open` does not wait: `devbox machine start --on mac` before it does.

## What to look at

On the smallest and the largest screen the app supports: text at the largest size (`adb shell settings put system font_scale 1.3`; `xcrun simctl ui devbox content_size accessibility-large`), dark (`adb shell cmd uimode night yes`; `simctl ui devbox appearance dark`), the keyboard over a field, notch and home bar, turned sideways. Then: leaving and coming back, killed and opened again, no network (`adb shell cmd connectivity airplane-mode enable`), a permission refused, the back gesture, a fresh install and an update over the last release with data in it.

`qa clean` at the end.
