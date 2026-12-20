# squintly

Reads the numbers off a device's display from a photo. Point a phone at a
blood pressure monitor, and the reading is captured without typing it in and
without the device needing an app or a connection of its own.

squintly is starting with one device, an Omron upper-arm blood pressure
monitor. It has a command-line tool and an [Android app](#the-android-app);
see the [roadmap](#roadmap) for what comes next.

## Usage

```bash
cargo run --release -p squintly-cli -- read samples/omron-upper-arm/*.jpg
```

Each photo gets one line of JSON:

```json
{"photo":"samples/omron-upper-arm/07.jpg","taken":null,"device":"omron-upper-arm","values":{"diastolic":76,"irregular_heartbeats":2,"pulse":109,"systolic":122},"unreadable":[],"indicators":{"high":false,"irregular_heartbeat":true,"sync":false},"complete":true,"window":[…]}
```

- **`values`**: each field read as a number. A field the display isn't
  showing, such as the irregular-heartbeat count, is left out.
- **`unreadable`**: fields that show, or may show, something squintly
  couldn't read as a number in the field's range, such as a field with glare
  over one of its segments.
- **`indicators`**: which icons are lit.
- **`complete`**: every required field was read, and the values agree with
  each other (systolic above diastolic).
- **`taken`**: when the photo was taken, from its EXIF data, if it has any.
- **`window`**: the display's corners in the photo, in pixels.
- **`error`**: in place of the above, why the photo couldn't be read.

The command exits with status 1 if any photo couldn't be read.

`--debug <dir>` also writes two images per photo: the photo with the display
outlined, and the display seen head-on with every segment marked (green lit,
red unlit, magenta hidden by glare) and every indicator boxed where it was
checked.

## How it works

1. **Find the display window.** The display is a light panel in a dark frame.
   squintly finds the photo's strongest straight edges with a Hough transform
   that tells an edge's light side from its dark side, tries them four at a
   time as the window's sides, and keeps the outline whose sides most clearly
   read as light inside and dark outside. Glare or a reflection that hides part
   of the frame weakens one side's score instead of losing the window.
2. **Flatten it.** A homography maps the window's four corners onto a
   rectangle in *display units*, so the display can be sampled as if seen
   head-on.
3. **Read the digits.** A device profile says where each field's seven-segment
   digits are, in display units. Each field is shifted a little to where its
   segments are darkest, to absorb error in the corners. Each segment's
   darkness is measured against the blank spaces inside its own digit, so
   shading across the display matters less. The field's segments are split
   into lit and unlit at the widest gap between their darknesses, and each
   digit's lit segments are decoded.

   A misread has to come out unreadable rather than as a wrong number, so a
   field is unreadable when glare touches any of its digits, and when its
   best alignment lies at the edge of the search. Glare that hides one
   segment, or lights up the gaps a digit's segments are judged against, can
   turn the digit into another valid one, such as an 8 into a 0. It shows as
   a sampled point well above the digit's gaps, gaps well above each other,
   or a digit's gaps well above the rest of its field's. A test paints white
   discs of several sizes over every segment of several fields and requires
   that none reads as a different number.
4. **Check the indicators.** Each icon is compared with the display just
   around it.
5. **Check the result.** Values must fall in each field's range, and pairs the
   profile orders, such as systolic over diastolic, must agree.

No machine learning is involved, and nothing leaves the machine.

**Finding the window is a separate step on purpose.** Everything after it
depends only on its result, the window's four corners and how sure the finder
is of them ([`window.rs`](crates/squintly/src/window.rs)), so a different
finder, such as a learned model, can replace the edge search without touching
the rest.

## The phone apps' interface

The phone apps call squintly through [UniFFI](https://mozilla.github.io/uniffi-rs/),
which generates Kotlin and Swift bindings from
[`crates/squintly-ffi`](crates/squintly-ffi/src/lib.rs). Its `Scanner`:

- **`scan_frame`** reads one camera frame, as the camera hands over its
  brightness plane: row stride, rotation and all. It returns what to draw (the
  display's outline, each field's and indicator's outline and value, in the
  upright frame's pixels) and how many frames in a row have agreed.
- **`capture`** returns the agreed reading as a `Record` once three frames in a
  row are complete, have nothing unreadable, and read the same values. It
  catches misreads that come and go from frame to frame, such as a passing
  reflection or motion blur. A misread every frame repeats, such as one from
  steady glare, is the reader's to catch.
- **`read_photo`** reads a saved photo on its own, and returns its `Record` if
  the reading is complete.
- **`reset`** forgets the run of agreeing frames.

The apps pass in the time a reading is taken as an instant and the device's
UTC offset, and Rust writes it as RFC 3339. A photo's EXIF time is used
instead when it has one; if it records no offset, it gets the device's current
one.

**`record_to_line`** writes a record as one line of JSON, to store, and
**`record_from_line`** reads one back:

```json
{"taken":"2000-01-01T09:00:00-06:00","device":"omron-upper-arm","source":"camera","values":{"diastolic":83,"pulse":76,"systolic":128},"unreadable":[],"indicators":{"high":true,"irregular_heartbeat":false,"sync":false}}
```

A field in neither `values` nor `unreadable` isn't being shown. An indicator
in a camera record is shown if most of the agreeing frames saw it, since an
icon may blink. To generate the Kotlin bindings:

```bash
cargo build -p squintly-ffi
cargo run -p uniffi-bindgen -- generate --library target/debug/libsquintly_ffi.dylib --language kotlin --out-dir <dir>
```

## The Android app

[`android/`](android/) holds the Android app, for Android 11 and later:
- **A live camera view** with the display and each field outlined, and the
  values drawn beside them. Green means read, orange means something is there
  that can't be trusted (such as glare), and grey means the field is blank.
- **Capture** unlocks once three frames in a row agree. A reading is captured
  once; showing the next reading allows another.
- **Read a photo** reads one from the phone's photos instead. It's available
  even without the camera.

<img src="docs/screenshots/android-read-a-photo.png" alt="The app's camera view, with a reading saved from a photo below it" width="300">

Each reading is appended, as a record, to `readings.jsonl` in the app's files:

```bash
adb pull /sdcard/Android/data/io.github.kroeplex.squintly/files/readings.jsonl
```

**Pull the readings before uninstalling the app.** Uninstalling deletes them,
and until sync exists that file is the only copy.

Android only installs a build over one signed with the same key. CI signs
each build with the app's own key and attaches it to the run as
`squintly-apk`, so any of those builds can update another. A local build
uses the same key when it's pointed at it; otherwise it gets the machine's
debug key, and swapping between the two means uninstalling:

```bash
export SQUINTLY_KEYSTORE_FILE=<path to the keystore>
export SQUINTLY_KEYSTORE_PASSWORD=<its password>
```

To build it you need JDK 21, the Android SDK with platform 37.2 and NDK
29.0.14206865, Rust's Android targets, and `cargo-ndk`:

```bash
rustup target add aarch64-linux-android x86_64-linux-android
cargo install cargo-ndk
android/gradlew -p android assembleDebug
adb install android/app/build/outputs/apk/debug/app-debug.apk
```

The build compiles `squintly-ffi` for each Android ABI and generates its
Kotlin bindings itself.

## Device profiles

A profile ([`profile.rs`](crates/squintly/src/profile.rs)) describes one
device's display: its proportions, each field's digit boxes and segment
thickness, its indicators, and the checks its values must pass. The Omron's
profile was measured from the sample photos. Profiles are plain data, so that
a later version can create them from photos instead of code.

## Samples

[`samples/omron-upper-arm/`](samples/omron-upper-arm/) holds photos of the
Omron monitor taken at home, with the readings transcribed by hand in
[`readings.json`](samples/omron-upper-arm/readings.json). They include glare,
a hand reflected in the display, and photos taken at an angle and in hand. The
tests read every one.

## Development

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Roadmap

Each step is useful on its own:

1. **A command-line reader** for one device with a hand-made profile.
2. **An Android app with that one device built in:** a live camera view with
   the detected fields outlined, and capture enabled once several consecutive
   frames agree on every required field. Readings are stored on the phone.
   *(This is where squintly is now.)*
3. **A device builder** that creates profiles from a few photos, with several
   devices to pick from by hand.
4. **Sync** of readings off the phone.
5. **Recognizing which device** the camera is looking at, and automating the
   builder.

The Rust core holds everything except the camera and the UI, so that an iOS
app could share it.

## License

[Apache 2.0](LICENSE).
