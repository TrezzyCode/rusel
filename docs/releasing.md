# Releasing a version

Rusel updates itself from the newest release of this repository, so the names below matter.

1. Raise `version` in `Cargo.toml`, and add an entry for it at the top of `NEWS` in `src/update.rs` (with the English texts in `src/i18n/en.rs`). It is shown once after the update.
2. Push the tag `vX.Y.Z`. GitHub Actions tests the source, builds the Windows program and puts `rusel-vX.Y.Z-windows.zip` into a draft release.
3. Try the package on a real Windows computer: the update from the version before, signing in, a chat and a change in Code.
4. Publish the draft. Drafts and pre-releases are ignored by Rusel, so nobody gets the update before this step.

To build the package yourself, on Linux with `gcc-mingw-w64-x86-64`:

```sh
cargo build --release --target x86_64-pc-windows-gnu
python3 bench/package.py vX.Y.Z
```

Rusel takes a package only if its address belongs to this repository, its SHA-256 is the one GitHub shows, and the new `rusel.exe --try-update X.Y.Z` answers that it is this version. If anything fails, the old version stays.

Anyone can check that a package was built here from the public source:

```sh
gh attestation verify rusel-vX.Y.Z-windows.zip --repo TrezzyCode/rusel
```
