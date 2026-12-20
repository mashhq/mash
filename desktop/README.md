# Mash desktop app

The Mash dashboard in its own window, with `mash://` links, and Mash in the
menu bar: click the icon (or press ⌥⇧Space) to search as you type. The app bundles
the `mash` binary and runs `mash dash` on loopback; it has no front end of its
own beyond a loading page. Design notes: `docs/internal/desktop-app.md`.

## Build

Build the dashboard into the `mash` binary, then stage the engine and the
agent reader package for the app:

```sh
(cd dashboard && pnpm install && pnpm build)
MASH_REQUIRE_DASHBOARD=1 cargo build --release --bin mash --bin mash-agent-connector
mkdir -p desktop/src-tauri/binaries
host=$(rustc -vV | sed -n 's/^host: //p')
suffix=
case "$host" in *-windows-*) suffix=.exe ;; esac
cp "target/release/mash$suffix" "desktop/src-tauri/binaries/mash-$host$suffix"
bash tools/stage-connector-readers.sh "target/release/mash-agent-connector$suffix" \
  desktop/src-tauri/binaries/connectors/agent-readers
```

On Windows the engine needs the Visual C++ runtime (`VCRUNTIME140.dll`,
`MSVCP140.dll` and their `_1` companions), which Windows does not include, so
the installer puts it beside the engine (`src-tauri/tauri.windows.conf.json`).
Copy it from Visual Studio before building the app or running its tests:

```sh
python .github/scripts/windows-runtime.py --into desktop/src-tauri/binaries \
  target/release/mash.exe target/release/mash-agent-connector.exe
cp desktop/src-tauri/binaries/*.dll desktop/src-tauri/binaries/connectors/agent-readers/
```

The CEF build needs CMake and Ninja on macOS and Windows. On Debian
and Ubuntu, install `libgtk-4-dev libayatana-appindicator3-dev librsvg2-dev
libxdo-dev`. The first build downloads the pinned Chromium distribution.
Build the installer from the desktop workspace on macOS or Linux.

```sh
cd desktop && pnpm install && pnpm tauri build
```

On Windows, the build script packages the sandboxed CEF launcher and the
desktop library together. Use `-Profile debug` for a faster development installer.

```powershell
cd desktop
pnpm install --frozen-lockfile
pwsh -NoProfile -File ./build-windows.ps1
```

On macOS and Linux, `pnpm tauri dev` runs the app. `MASH_DESKTOP_ENGINE`
names a `mash` binary to use instead of the bundled one. Run the unit tests
with `cargo test` in `src-tauri/`.

The app icons in `src-tauri/icons/` are generated from `icons/mash-app.svg`:
render it to `icons/mash-app.png` at 1024 pixels, then run `pnpm icons`. The
macOS menu bar icon is `icons/tray.svg`, rendered with `pnpm tray-icon`, which
uses Playwright's Chromium from the dashboard's packages (run `pnpm install`
in `dashboard/` first). Windows and Linux show the app icon in the tray.

On macOS 26 and later the app's icon comes from `src-tauri/icons/Assets.car`,
compiled from the layered `icons/Mash.icon` (editable in Icon Composer). Its
dark appearance keeps a blue tile, a shade deeper, so the icon still reads as
Mash when the system's icon style is Dark. Rebuild it on a Mac after changing the icon:

```sh
xcrun actool icons/Mash.icon --compile /tmp/mash-icon --app-icon Mash \
  --platform macosx --minimum-deployment-target 11.0 --target-device mac \
  --output-partial-info-plist /tmp/mash-icon/partial.plist
cp /tmp/mash-icon/Assets.car src-tauri/icons/Assets.car
```

## Updates

The app updates itself from a stable or a main channel once a signing key
exists; until then a build has updates off. Channels, the key, testing with
a throwaway key and taking a bad build back are in
`docs/internal/desktop-app.md` under Updates.

## Try a link

With the app installed, open `mash://search?q=deploy` from a browser or a
terminal (`xdg-open`, `open` or `start`). A link is the dashboard's route with
`mash://` in place of `#/`.
