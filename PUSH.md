# Shipping TokGlass

When I say **push**, **ship**, "publish it", or "put it on GitHub", do the whole
thing in this file. No half steps: version bump, installer, commit, push, GitHub
release with the setup file attached, then verify what the app's updater sees.

`desktop/tools/ship.ps1` does the mechanical part:

```powershell
powershell -File C:\Users\hi\tokglass\desktop\tools\ship.ps1 -Version 2.1.1
```

## What a ship means

1. **Decide the version.** Patch (`2.1.1`) for fixes, minor (`2.2.0`) for new
   features. Never reuse a version that already has a tag.
2. **Bump it in all three places** (the script does this):
   - `desktop/src-tauri/src/api.rs` → `pub const VERSION`
   - `desktop/src-tauri/Cargo.toml` → `[package] version`
   - `desktop/src-tauri/tauri.conf.json` → `version`
3. **Update the docs the change touches.** `README.md` only ever says how to
   install, what agents it reads and what you get, in plain sentences. Keep it
   human; no feature tables, no badges. `desktop/RELEASE.md` and
   `desktop/README.md` describe the internals.
4. **Build the installer** (`desktop/tools/build-installer.ps1`). Output:

   ```
   desktop/src-tauri/target/release/bundle/nsis/TokGlass_<version>_x64-setup.exe
   ```

5. **Commit and push** to `main` on `origin` (github.com/qa5u/tokglass).
6. **Create the release**: tag `v<version>`, title `TokGlass <version>`, notes
   that read like a changelog a person wrote, and the setup `.exe` attached.
   Release notes must list what changed, not "misc fixes".
7. **Verify** `gh release view v<version>` shows the asset, and that the asset
   size is not zero.
8. **Optionally install it** and check the app's Settings card says up to date;
   if the previous version is still installed, the card should offer the update
   first (that is the updater being tested).

## Rules

- Never publish a release with a tag that already exists; bump instead. To
  replace the asset of an existing release, use `gh release upload v<version>
  <file> --clobber`.
- The updater only looks at the **latest** GitHub release. Draft or pre-release
  releases are ignored, so publish normally.
- The asset name must keep the `-setup.exe` ending; the updater only downloads
  assets matching that.
- Never commit `docs/API-KEYS.local.md`, `.env` files or anything from
  `%LOCALAPPDATA%\TokGlass` (user data).
- `desktop/src-tauri/target/`, `desktop/src-tauri/gen/` and `desktop/brand/out/`
  are gitignored. If the tree is clean, the commit should be source only.
- If the legacy `.NET` host under `src/` changed, commit it in the same push;
  it is still the reference implementation for the card renderer.

## Verify after a ship

```powershell
gh release view v<version> --json tagName,assets
# app: Settings -> Updates -> Check now, expect "up to date"
```

If the update card still shows the old version, the release is probably not the
latest one, or the tag is behind a draft.
