# Changelog

<!--
  Do NOT hand-write `### Changes` - the release tooling generates it from merged
  PR titles. Other subsections like `### Deployment notes` are hand-written. Anything
  written under `## [Unreleased]` will be included in the next release.
  See https://github.com/kroeplex/dev-docs/blob/main/docs/changelog-convention.md
-->

## [Unreleased]

## <span id="0-1-0" /> [0.1.0](https://github.com/kroeplex/squintly/releases/tag/0.1.0) - 2026-12-20

### Changes

* Add the Apache 2.0 license
* Read a blood pressure monitor's display from a photo ([#1](https://github.com/kroeplex/squintly/pull/1))
* Give the phone apps a scanner that waits for frames to agree ([#2](https://github.com/kroeplex/squintly/pull/2))
* Read the monitor live through an Android app ([#3](https://github.com/kroeplex/squintly/pull/3))

### Screenshots

The Android app on an emulator, after **Read a photo** saved sample `07`'s
reading. The emulator's camera shows a virtual room, so the live view finds no
display.

<img src="docs/screenshots/android-read-a-photo.png" alt="The app's camera view of a virtual room, with the saved reading below it" width="300">

With the camera refused twice, the app points to its settings page, and can
still read photos.

<img src="docs/screenshots/android-camera-refused.png" alt="The app's permission screen, with Allow the camera in settings and Read a photo" width="300">

How a display is read, from `squintly read --debug` on sample `03`: each digit
boxed, its segments green where lit and red where not, and each indicator
boxed green where shown. The pulse field still reads 118 beside a glare spot.

<img src="docs/screenshots/cli-debug-display.png" alt="The Omron's display flattened head-on, reading 119, 90 and 118, with every segment marked" width="400">

