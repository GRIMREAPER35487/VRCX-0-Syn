<div align="center">

# <img src="images/brand/VRCX-0.png" alt="VRCX-0-Syn logo" width="25"> VRCX-0-Syn

### VRCX-0 with a native interface

[![Release](https://img.shields.io/github/v/release/GRIMREAPER35487/VRCX-0-Syn?style=flat&color=4c566a&labelColor=1f2328&logo=github&logoColor=white)](https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases/latest)
[![CI](https://img.shields.io/github/actions/workflow/status/GRIMREAPER35487/VRCX-0-Syn/ci.yml?branch=master&label=ci&style=flat&labelColor=1f2328)](https://github.com/GRIMREAPER35487/VRCX-0-Syn/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-GPL--3.0-4c566a?style=flat&labelColor=1f2328)](LICENSE)

Windows

</div>

VRCX-0-Syn is an independent fork of [VRCX-0](https://github.com/Map1en/VRCX-0), the VRChat desktop companion. It keeps VRCX-0's Rust backend and replaces its web-based interface (React in a WebView) with a native one, written in Rust with [GPUI](https://www.gpui.rs/).

The aim is the same app, lighter: every VRCX-0 screen, dialog and setting, drawn natively instead of by a browser engine. On our machines the native window uses about half the memory of VRCX-0's WebView window (roughly 100 MB RAM and 42 MB VRAM, against 216 MB and 142 MB).

**This is not VRCX-0.** It is not affiliated with or endorsed by VRCX-0, VRCX or their developers. Please report problems with this fork here, not to them.

## What's different from VRCX-0

- **Native interface** (`crates/native-app`, `crates/native-kit`): the screens are ported one for one from VRCX-0's React code; `scripts/native-parity-audit.py` tracks what is ported.
- **No usage data is sent.** VRCX-0's anonymous usage reporting is removed in this fork.

For what the app does (social automation, notifications, the VR overlay, Activity, Social AI, the MCP server and more), see [VRCX-0's README](https://github.com/Map1en/VRCX-0#readme). This fork has the same features.

## Install

Download `VRCX-0-Syn_<version>_windows_x86_64-setup.exe` from the [latest release](https://github.com/GRIMREAPER35487/VRCX-0-Syn/releases/latest) and run it. It installs for your user only, without an admin prompt, to `%LOCALAPPDATA%\Programs\VRCX-0-Syn`. Installed copies update themselves.

The installer isn't code-signed, so Windows SmartScreen may warn on first run: choose **More info → Run anyway**.

### Alongside VRCX-0

VRCX-0-Syn uses the same data folder as VRCX-0 (`%APPDATA%\VRCX-0`): the same database, login and settings. That means you can switch between them, but:

- **Don't run both at once.** Only one can run at a time; the second one hands over to the first and closes.
- **Back up first.** This is a young fork: before trying it, copy `%APPDATA%\VRCX-0` somewhere safe.
- Uninstalling VRCX-0-Syn leaves the data folder alone.

## Privacy

VRCX-0-Syn sends no usage or analytics data. It talks to VRChat, to GitHub (update checks and the changelog), and to the services you turn on. A few features use services hosted by VRCX-0's developer: share links (`open.vrcx-0.dev`), world collections (`worlds.vrcx-0.dev`) and community theme stats (`theme.vrcx-0.dev`).

## Feedback

Bug reports and feature requests: [GitHub Issues](https://github.com/GRIMREAPER35487/VRCX-0-Syn/issues).

## Building from source

Requirements: a stable Rust toolchain via rustup, and on Windows the **Visual Studio Build Tools** with the **Desktop development with C++** workload. Node.js ≥ 24.10 and npm are needed for the scripts and the web app.

```bash
git clone https://github.com/GRIMREAPER35487/VRCX-0-Syn
cd VRCX-0-Syn
npm install
```

Run the native app (debug):

```bash
cargo run -p vrcx-0-native-app
```

Release-optimised build, as the Windows release uses:

```bash
cargo build --profile release-fast -p vrcx-0-native-app
```

The exe is `target/release-fast/vrcx-0-native.exe`. The installer script is `crates/native-app/installer/vrcx-0-syn.nsi`, and `.github/workflows/release-windows.yml` shows the full release (build, installer, updater signature).

VRCX-0's WebView app still builds as before (`npm run tauri:dev`). See [ARCHITECTURE.md](ARCHITECTURE.md) for how the backend is laid out, and [CONTRIBUTING.md](CONTRIBUTING.md) before contributing.

## Credits

VRCX-0 is by [Map1en](https://github.com/Map1en), a former VRCX maintainer; nearly all of the backend, features and design here are theirs. VRCX-0 is itself a sibling of [VRCX](https://github.com/vrcx-team/VRCX). The translated READMEs in this repository (`README.*.md`) are VRCX-0's and describe VRCX-0, not this fork.

## License

GNU General Public License v3.0 (GPLv3), like VRCX-0. The `vrchat-output-log` and `vrchat-location` crates in [crates/vrchat-output-log](crates/vrchat-output-log) and [crates/vrchat-location](crates/vrchat-location) are licensed separately under MIT or Apache-2.0.

VRCX-0-Syn is not endorsed by VRChat Inc. VRChat and all associated properties are trademarks or registered trademarks of VRChat Inc.
