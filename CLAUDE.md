# Mystify

A Windows client for Spotify in Rust: Spotify's web player in a WebView2 window with the real Spicetify
and its Marketplace in it. `README.md` says what is where. `LICENSE` and the `NOTICE.md` files name whose
work it builds on; those lines have to stay.

Files in `spicetify/` and `marketplace/` are not edited here, only replaced by newer versions, with the
commit in `NOTICE.md`.

## Releases

Only make a release when the owner asks for one. Merging, finishing a feature or raising a version
is not a reason. When they ask:

1. Raise `version` in `Cargo.toml` and let cargo update `Cargo.lock`. New features raise the middle
   number, fixes the last one.
2. Write `RELEASE_NOTES.md` for this version, in plain words for listeners. The first line is
   `# Mystify <version>`. Under `## What’s new` goes a list. Then, under `## Downloads`, the
   download: `Mystify-<version>-Portable.exe` runs without installing.
3. Get that into `main`.
4. Run the `Release` workflow on `main`. It tests, builds, and publishes the release with its tag,
   checksums and list of changes.
5. Look at the finished release, then give the owner its link.
