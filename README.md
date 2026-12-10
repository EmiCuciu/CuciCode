# CuciCode

A desktop workspace for Claude Code that makes agentic software development visible, controllable and repeatable.

CuciCode runs Claude Code through the official Claude Agent SDK and shows every step of its work: messages, tool calls, subagents, hooks, permissions and cost. It does not replace Claude Code or keep its own copy of the configuration. It reads and edits the same files Claude Code uses (`~/.claude`, `<project>/.claude`), so a project set up in CuciCode behaves the same when opened with `claude` in a terminal.

## What it does

| Area | What you get |
|---|---|
| Transparent sessions | Chat with a live timeline of tool calls, nested subagent threads, hook runs and permission requests, with context, rewind and per-turn cost |
| Agentic workflows | Plan, stories, build, review and merge as approval-gated pipelines, each story in its own git worktree; or a team plugin's own pipelines, with their commands and settings |
| Guardrails | Code Rules, protected paths, branch protection and tool budgets enforced by hooks, so they hold in the app and in the terminal alike |
| Toolkit | Agents, skills, commands, MCP servers, plugins, marketplaces and memory, with secrets kept in the operating system keychain |
| Usage and cost | Token and cost figures per session and project, plan limits, and tips grounded in the recorded usage |
| Daily work | Integrated terminal, local voice input, Rust Mode, a command palette, notifications and signed automatic updates |

## Plugins

CuciCode ships two Claude Code plugins in the marketplace at the repository root:

- **`cucicode-extras`**, for every project and beside a team plugin such as nexttech-toolkit: the guard hooks behind CuciCode's settings, the `rust-dev` and `rust-checks` agents, the `rust` skill, and the ADHD Caveman output style.
- **`cucicode`**, the workflow for projects without a team plugin: roles, stage skills and the delegation rule.

Both are installed from Settings → Workflow (CuciCode). See [ADR 44](docs/DECISIONS.md).

## Built with

| Layer | Technology |
|---|---|
| Desktop shell | Tauri 2 and Rust |
| Interface | React, TypeScript, Vite, Tailwind CSS, Zustand |
| Agent runtime | Node.js sidecar on the Claude Agent SDK |
| Contracts | zod schemas shared by the interface and the sidecar; Rust types exported to TypeScript |
| Terminal and voice | xterm.js over a native pseudo-terminal; on-device Whisper transcription |
| Native trial | GPUI, evaluated for a future native interface (`apps/native`); not used by the app |

## Install

CuciCode comes as two apps; both are on [Releases](https://github.com/EmiCuciu/CuciCode/releases):

- **CuciCode**: the main app (Tauri). Its releases are tagged `v*`; take the newest one marked Latest.
- **CuciCode Native**: an experimental GPU-drawn client without Node or a webview. Its releases are pre-releases tagged `native-v*`.

You can install either one, or both side by side.

### Before you start, on every system

1. Install Claude Code, the `claude` command, as its [setup guide](https://docs.claude.com/en/docs/claude-code/setup) explains.
2. Open a terminal, run `claude` once and sign in. CuciCode uses that login and never handles your credentials.

### Windows (x64)

CuciCode:

1. Download `CuciCode_<version>_x64-setup.exe` from the newest `v*` release.
2. Run it. If SmartScreen warns about an unknown publisher, choose More info, then Run anyway.
3. Open CuciCode from the Start menu. It updates itself when a new release comes out.

CuciCode Native:

1. Download `CuciCode-Native-<version>-windows-x64-setup.exe` from the newest `native-v*` pre-release.
2. Run it. It installs for your user only, into `%LOCALAPPDATA%\CuciCode Native`, with a Start menu entry and an uninstaller.
3. Open CuciCode Native from the Start menu. It updates itself from newer `native-v*` releases.

If you would rather not install anything, the `CuciCode-Native-<version>-windows-x64.zip` holds the program itself: unpack it and run the `.exe`.

To uninstall either app: Settings → Apps → Installed apps, then Uninstall.

### macOS (Apple silicon, macOS 12 or newer)

The apps are not notarized by Apple, so macOS blocks them the first time. One terminal command clears that, once per install.

CuciCode:

1. Download `CuciCode_<version>_aarch64.dmg` from the newest `v*` release.
2. Open the `.dmg` and drag CuciCode into Applications.
3. Open Terminal and run:
   ```sh
   xattr -cr /Applications/CuciCode.app
   ```
4. Open CuciCode from Applications or Launchpad. It updates itself when a new release comes out.

CuciCode Native:

1. Download `CuciCode-Native-<version>-macos-arm64.dmg` from the newest `native-v*` pre-release.
2. Open the `.dmg` and drag CuciCode Native into Applications.
3. Open Terminal and run:
   ```sh
   xattr -cr "/Applications/CuciCode Native.app"
   ```
4. Open CuciCode Native from Applications. It does not update itself: to upgrade, repeat these steps with the newer `.dmg`.

Both apps read the PATH of your login shell when they start, so `claude`, `git` and `gh` installed through Homebrew or into `~/.local/bin` are found. When push-to-talk is first used, macOS asks for microphone access.

To uninstall either app, drag it from Applications to the Trash.

### Linux (x64)

CuciCode ships as a `.deb`. One script installs, upgrades and uninstalls it on any distribution: Debian, Ubuntu, Arch (Omarchy included), Fedora and others.

CuciCode:

1. Download the script:
   ```sh
   curl -fsSLO https://raw.githubusercontent.com/EmiCuciu/CuciCode/tauri/apps/desktop/scripts/linux-install.sh
   ```
2. Install the newest release (the same command upgrades later):
   ```sh
   bash linux-install.sh install
   ```
3. Open CuciCode from your application launcher.

To uninstall: `bash linux-install.sh uninstall`. Where apt is available, the script installs and removes the package through apt; elsewhere it keeps a list of the installed files, so an upgrade removes the old version first and uninstalling removes exactly what was installed. On Debian or Ubuntu you can also install the downloaded `.deb` yourself with `sudo apt install ./CuciCode_<version>_amd64.deb`. See [the Linux install guide](https://github.com/EmiCuciu/CuciCode/blob/tauri/docs/INSTALL-LINUX.md) for details. The Linux app does not update itself; run the install command again when a new release comes out.

CuciCode Native (Wayland or X11):

1. Install the libraries it needs. On Arch: `sudo pacman -S --needed vulkan-icd-loader alsa-lib libxkbcommon fontconfig`. On Debian or Ubuntu: `sudo apt install libvulkan1 libasound2 libxkbcommon0 libxkbcommon-x11-0 fontconfig`.
2. Download `CuciCode-Native-<version>-linux-x64.tar.gz` from the newest `native-v*` pre-release and unpack it:
   ```sh
   tar -xzf CuciCode-Native-<version>-linux-x64.tar.gz
   ```
3. Run the installer inside the unpacked folder:
   ```sh
   ./CuciCode-Native-<version>-linux-x64/install.sh
   ```
   It puts `cucicode-native` in `~/.local/bin` and adds a launcher entry. Make sure `~/.local/bin` is on your PATH.
4. Open CuciCode Native from your launcher. It does not update itself: to upgrade, repeat steps 2 and 3 with the newer tar.gz.

To uninstall CuciCode Native:

```sh
rm ~/.local/bin/cucicode-native ~/.local/share/applications/cucicode-native.desktop ~/.local/share/icons/hicolor/256x256/apps/cucicode-native.png
```

Uninstalling either app keeps your settings and projects, which live in your home folder (`~/.config`, `~/.claude`).

### The cucicode-extras plugin with CuciCode Native only

CuciCode installs its plugins from Settings → Workflow. CuciCode Native does not install them for you, so on a computer with only CuciCode Native, add them through Claude Code. The steps are the same on Windows, macOS and Linux.

1. Add the CuciCode marketplace, in a terminal:
   ```sh
   claude plugin marketplace add EmiCuciu/CuciCode
   ```
2. Install cucicode-extras (guards, Rust agents, the ADHD Caveman output style and the GitHub workflow for personal projects):
   ```sh
   claude plugin install cucicode-extras@cucicode
   ```
3. Optionally, install the cucicode workflow plugin for projects without a team plugin:
   ```sh
   claude plugin install cucicode@cucicode
   ```
4. Restart CuciCode Native. The Personal projects tab finds cucicode-extras on its own.

Instead of the terminal, you can use CuciCode Native's add-ons screen: type `EmiCuciu/CuciCode` under Add a marketplace, then install cucicode-extras from the list.

To update the plugins later:

```sh
claude plugin marketplace update cucicode
claude plugin update cucicode-extras@cucicode
```

## Develop

```sh
npm install
npm run dev
```

| Check | Command |
|---|---|
| Types | `npm run typecheck` |
| UI, sidecar and plugin tests | `npm test` |
| Rust lints and format | `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` |
| Rust tests | `cargo test --workspace` |

## Documentation

- [Architecture](docs/ARCHITECTURE.md): processes, protocol, layout and internals
- [Workflows](docs/WORKFLOWS.md): how the pipelines and plugins are set up and used
- [Decisions](docs/DECISIONS.md): the architecture decision records
- [Roadmap](docs/ROADMAP.md): phases and status
- [AGENTS.md](AGENTS.md): conventions for contributors and coding agents

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org). This applies to the Windows builds of CuciCode Native; the policy, the team roles and the privacy statement are in the [CuciCode Native README](https://github.com/EmiCuciu/CuciCode/blob/gpui/apps/native/README.md#code-signing-policy).

## License

[MIT](LICENSE)
