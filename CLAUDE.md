# CLAUDE.md — squintly

## Kroeplex shared agent instructions

Conventions common to all Kroeplex repos live in **dev-docs**, imported at the
end of this file via the committed `.dev-docs` symlink, which chains up to a
one-time per-machine link beside the repo clones.

Everything below is specific to this repo and wins over the common guide on
conflict.

## What this is

squintly reads the numbers off a device's display from a photo. In
`crates/`: the Rust core library (`squintly`), a command-line front end
(`squintly-cli`), the phone apps' interface through UniFFI (`squintly-ffi`),
and UniFFI's bindings generator (`uniffi-bindgen`). [`README.md`](README.md)
covers how it works and the roadmap.

## Repo-specific notes

- **This repo is public.** Write everything (code, docs, commit messages, PR
  descriptions) for a public audience.
- **Sample photos are real readings, published by decision.** The Omron
  samples are real home readings that the repo owner chose to publish as
  generic monitor photos. Add real readings only on such a decision, and
  never anything that identifies a person or a place: no names, in the photo
  or around it, nothing in frame that would, and no metadata. Re-encoding a
  photo before adding it drops its EXIF (capture time, location) along with
  everything else.
- **Every sample photo is tested.** Add its hand-transcribed reading to the
  directory's `readings.json` alongside it.
- **The Android app** is in `android/`; build it with
  `android/gradlew -p android assembleDebug`. The README lists what it needs.
  Check UI changes on an emulator, and say in the PR what only a real phone
  can show.
- Before pushing, run `cargo fmt --all`,
  `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo test --workspace`. CI runs the same.

## Rust style

There's no dev-docs Rust guide yet, so these rules bind:

- **A commented line gets a blank line before it**, doc comments above all,
  even between consecutive struct fields. The exception is a comment directly
  after its block's opening line.
- **Topological order: define before use.** Nothing in a file may call
  something defined later in the same file.

## Common agent guide (auto-imported once `.dev-docs` is linked)

@.dev-docs/docs/agent-guide/README.md
