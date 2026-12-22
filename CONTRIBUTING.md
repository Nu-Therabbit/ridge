# Contributing to Ridge

Bug reports, ideas and pull requests are welcome. For anything larger than a small fix, open an issue first so we can agree on the approach. Before a pull request, run `npm run typecheck`, `npm test`, `npm run i18n` and `cargo test`. Ridge runs on Windows only, x64 and ARM64, and its interface is English only. Write new interface text in English inside `t()`; older text has a German id whose English is in `src/i18n/en.json`. Contributions are released under the GPL-3.0, like the rest of the project.

## Build from source

Built with **Tauri 2, React 19, TypeScript, Motion and Tailwind 4**. The app uses WebView2 instead of bundling Chromium, which keeps the release build at a few megabytes. Animations stay smooth because the window itself never resizes. Only the content inside it moves.

Motion uses the springs in `src/design/motion.ts` and moves transform and opacity where it can. The panel is never blurred with CSS as it opens or switches tools: a blur over the whole panel cost a 50-70 ms frame on every open in WebView2 at 200%. The glass (`src/notch/glass`) blurs without CSS: it blurs each copy of the screen once, into the mip levels of a WebGL texture (1-2 ms), and each frame only reads them, in about 0.1 ms of GPU; its canvas is sized at the start of a transition, never per frame.

Prerequisites:

- Node.js 24. Node 22 or newer builds the app; `npm test` runs the TypeScript test files directly, which needs Node 22.18 or later.
- Rust (stable).
- WebView2 (part of Windows 11; on Windows 10 the installer fetches it).
- The .NET SDK, for the sensor reader: `tauri build` needs it, `tauri dev` does without the reader.
- The Visual Studio Build Tools with the C++ workload and a Windows 11 SDK, required for linking.

```bash
npm install
npm run dev        # browser with a fake desktop, ?slow=4 slows animations for tuning
npm run tauri dev  # the real app, run it in PowerShell
npm test           # frontend tests
npm run typecheck  # before every commit
npm run i18n       # finds German text outside t() and German ids missing from en.json (add --fix for TODO entries)
npm run sensors    # builds the sensor reader (x64), which the installer bundles
npm run icons      # regenerate the app's SVG, PNG and ICO assets after editing src/ui/ridgeArtwork.ts
npm run audit      # known security advisories for npm, Rust and NuGet packages; exceptions go in scripts/audit-exceptions.json (package, id, until, why)
cd src-tauri && cargo test   # backend tests
```

In the browser, `?showcase` switches to English with curated demo data (music and other tools).

To build a standalone executable:

```bash
npx tauri build --no-bundle   # result: src-tauri/target/release/ridge.exe
```

Run Tauri and Cargo commands from PowerShell. In Git Bash, `/usr/bin/link` shadows the MSVC linker and the build fails.

### Releasing

Releases are built by GitHub Actions (`.github/workflows/release.yml`). First write the notes: an entry for the version at the top of `src/changelog.json` (the app's What's new screen), `docs/releases/v0.2.0.md` (shown on the release page) and, for a feature release, the README's "New in" section. Then bump the version, commit and push; the bump refuses to run while the changelog entry or the release notes file is missing:

```bash
npm run bump 0.2.0
git commit -am "Release 0.2.0"
git push
```

Then start the **Release** workflow by hand on `main`, in GitHub's Actions tab. It does not run on a push: Ridge has no update feed (`plugins.updater.endpoints` in `src-tauri/tauri.conf.json` is empty) or signing key of its own yet, so installed copies are not offered updates. Setting both up, with `bundle.createUpdaterArtifacts` in the same file, comes before the first release.

The workflow builds the signed installers and portable zips for x64 and arm64 (arm64 cross-compiled on the x64 runner) and publishes release `v0.2.0` with them, their signatures and `latest.json`, which installed apps and portable copies use to offer the update. A last job adds `SHA256SUMS` with the SHA-256 of every file of the release. A run for a version that is already released stops without publishing. The signing key lives in the repository secret `TAURI_SIGNING_PRIVATE_KEY`.

### Project layout

```
src/            React frontend: notch shape, tools, design tokens, i18n
src-tauri/      Rust backend: window, hit testing, tray and the Windows APIs
scripts/        Helper scripts such as the version bump and the i18n check
docs/           Longer guides, such as live notices and ridge-notify
```
