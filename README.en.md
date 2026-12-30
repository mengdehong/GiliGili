<p align="center">
  <img src="./assets/brand/logo.svg" alt="GiliGili logo" width="128">
</p>

<h1 align="center">GiliGili</h1>

<p align="center"><a href="README.md">简体中文</a> · English</p>

<p align="center">An open-source third-party Bilibili client for macOS, Windows, and Linux, built with Rust and GPUI.</p>

<p align="center">
  <a href="https://giligili.wenmou.top/">Website</a> ·
  <a href="#installation">Download and install</a> ·
  <a href="https://github.com/mengdehong/GiliGili/releases">GitHub Releases</a> ·
  <a href="docs/BENCHMARK.md">Benchmarks</a>
</p>

[![GiliGili home screen, appearance settings, standard playback, and theater mode](docs/screenshot/overview.webp)](docs/screenshot/overview.webp)

## Installation

Choose one installation method for your operating system. For manual installation, download the package from the [website](https://giligili.wenmou.top/#download) or [GitHub Releases](https://github.com/mengdehong/GiliGili/releases).

### macOS (Apple silicon and Intel)

**Manual installation (DMG)**

Choose `giligili-macos-arm64.dmg` for Apple silicon or `giligili-macos-x64.dmg` for Intel Macs. Open the disk image and drag `GiliGili.app` into Applications.

**Homebrew**

Run the following command in Terminal. Homebrew selects the right version for your Mac.

```sh
brew install --cask mengdehong/tap/giligili
```

**First launch**

Open GiliGili from Applications. Apple has not notarized the current build. If [macOS blocks the app](https://support.apple.com/en-us/102445) on first launch, verify the download source and file integrity before running these commands in Terminal. The first command removes the quarantine attribute from the app bundle and its contents.

```sh
xattr -dr com.apple.quarantine "/Applications/GiliGili.app"
open "/Applications/GiliGili.app"
```

### Windows (x64 and ARM64)

Install from the [Microsoft Store](https://apps.microsoft.com/detail/9nwjwfppwdzq) or run `winget install 9NWJWFPPWDZQ`.

For a manual installation, download and run `giligili-windows-x64.exe` or `giligili-windows-arm64.exe`. The standalone installer is unsigned, so your browser may block the download. Select **Keep** only if you trust the file.

### Linux (x86-64 and ARM64)

- Flatpak (x86-64)
```sh
flatpak install --user --from https://download.giligili.wenmou.top/flatpak/top.wenmou.giligili.flatpakref
```
- AppImage (on ARM64, use `giligili-linux-arm64.AppImage` in both commands)
```sh
chmod +x ./giligili-linux-x64.AppImage
./giligili-linux-x64.AppImage
```

### Arch Linux

Choose one of the following AUR packages. These examples use `paru`.

- Install the prebuilt [giligili-bin](https://aur.archlinux.org/packages/giligili-bin) package with `paru -S giligili-bin`.
- Build [giligili](https://aur.archlinux.org/packages/giligili) from source with `paru -S giligili`.

### Launch from a terminal (optional)

For all installations except Flatpak, open a new terminal and run `gili` or `giligili` to start the app.

- **Homebrew, Microsoft Store, and AUR** register both commands automatically.
- **Standalone Windows installer** — Leave the option to add GiliGili to your user PATH checked.
- **DMG and AppImage** — Open GiliGili and enable **终端命令** under **设置 → 系统 → 通用 → 窗口与系统** ([macOS screenshot](docs/screenshot/terminal-commands.webp)). If your shell cannot find the commands, add `export PATH="$HOME/.local/bin:$PATH"` to your shell configuration (such as `~/.zshrc`) and open a new terminal.
- **Flatpak** — Run `flatpak run top.wenmou.giligili` to launch the app.

## Disclaimer and license

GiliGili is an unofficial Bilibili client developed as a personal project for learning, research, and testing. Please follow applicable laws and platform rules, including the [Bilibili User Agreement](https://www.bilibili.com/blackboard/account-useragreement.html).

All rights to videos, live streams, danmaku, and other content displayed in the client remain with their respective owners. GiliGili is available under the [MIT License](LICENSE).

## Acknowledgments

- [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)
- [GPUI](https://gpui.rs/)
- [GPUI Kit](https://github.com/longbridge/gpui-kit)
- [libmpv](https://github.com/mpv-player/mpv)
- [Iconoir](https://github.com/iconoir-icons/iconoir)
