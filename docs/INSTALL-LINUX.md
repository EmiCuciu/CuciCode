# Installing CuciCode on Linux

CuciCode for Linux ships as a `.deb` for x64. One script installs, upgrades and removes it on any distribution: Debian, Ubuntu, Arch (Omarchy included), Fedora and the rest.

## The short way

Install, or upgrade to the newest release:

```bash
curl -fsSL https://raw.githubusercontent.com/EmiCuciu/CuciCode/tauri/apps/desktop/scripts/linux-install.sh | bash -s -- install
```

Install a given version (also the way to go back to an older one):

```bash
curl -fsSL https://raw.githubusercontent.com/EmiCuciu/CuciCode/tauri/apps/desktop/scripts/linux-install.sh | bash -s -- install 0.4.7
```

Uninstall:

```bash
curl -fsSL https://raw.githubusercontent.com/EmiCuciu/CuciCode/tauri/apps/desktop/scripts/linux-install.sh | bash -s -- uninstall
```

To read the script before running it, download it first:

```bash
curl -fsSLO https://raw.githubusercontent.com/EmiCuciu/CuciCode/tauri/apps/desktop/scripts/linux-install.sh
less linux-install.sh
bash linux-install.sh install
```

The script asks for your password through `sudo`, because the app lives in `/usr/bin` and `/usr/share`. Settings, projects and your Claude login live in `~/.config` and `~/.claude`, so upgrading or uninstalling keeps them.

## What the script does

| Distribution | Install and upgrade | Uninstall |
|---|---|---|
| Debian, Ubuntu and others with `apt` | `apt-get install` on the downloaded `.deb`; apt replaces the old version and pulls the dependencies | `apt-get remove cuci-code` |
| Arch and others without `apt` | Removes the files of the installed version, unpacks the new `.deb` into `/`, and saves the list of its files in `/usr/local/share/cucicode/files.txt`; on Arch it first installs `webkit2gtk-4.1` | Removes every file in that list |

## Why not just unpack the new version over the old one

On Debian and Ubuntu, apt knows which files belong to the package, so an upgrade is one command and the script only downloads the right file for you.

Arch has no `.deb` support. The usual converter, `debtap`, often fails because it needs a file database (`pkgfile`) that is empty on a fresh system. So the `.deb` is unpacked by hand, and then no package manager knows which files are CuciCode's. Unpacking a new version over the old one replaces the files both versions have, but leaves behind any file the old version had and the new one dropped, and it gives you no way to uninstall later. That is why the script first removes the files of the version it installed, then unpacks the new one and saves the new list: an upgrade leaves no stale files, and uninstalling removes exactly what was installed.

The Linux app does not update itself: the in-app updater installs the Windows and macOS releases, not a `.deb`. Run the install command again when a new release comes out.

## If you installed CuciCode by hand before

If you unpacked an older `.deb` by hand with `ar x` and `tar`, the script does not know those files. Pass the `files.txt` you saved then, once, to remove them; from then on the script tracks the files itself:

```bash
bash linux-install.sh uninstall /path/to/files.txt
bash linux-install.sh install
```

Without a saved list, installing over the old version is fine: the new files replace the old ones, and only files the new version dropped stay behind.

## Requirements

- x64 Linux with `curl`; on distributions without `apt`, also `ar` (package `binutils`).
- `webkit2gtk-4.1` and GTK 3 (apt and the Arch path install them; on other distributions install them with your package manager).
- The `claude` CLI, signed in once with `claude` in a terminal.

CuciCode Native, the GPU-drawn client, has its own Linux build (a tar.gz with `install.sh`); see its README on the `gpui` branch.
