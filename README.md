<p align="center">
  <img src="./assets/brand/logo.svg" alt="GiliGili logo" width="128">
</p>

<h1 align="center">GiliGili</h1>

<p align="center">简体中文 · <a href="README.en.md">English</a></p>

<p align="center">用 Rust 和 GPUI 构建的开源第三方哔哩哔哩客户端，支持 macOS、Windows 和 Linux。</p>

<p align="center">
  <a href="https://giligili.wenmou.top/">官网</a> ·
  <a href="#安装">下载与安装</a> ·
  <a href="https://github.com/mengdehong/GiliGili/releases">GitHub Releases</a> ·
  <a href="docs/BENCHMARK.md">性能实测</a>
</p>

[![GiliGili 首页、外观设置、标准播放和影院模式](docs/screenshot/overview.webp)](docs/screenshot/overview.webp)

## 安装

按操作系统选择一种安装方式。手动安装时，可从[官网](https://giligili.wenmou.top/#download)或 [GitHub Releases](https://github.com/mengdehong/GiliGili/releases) 下载安装包。

- macOS
  - **手动安装（DMG）**<br>
    Apple 芯片选择 `giligili-macos-arm64.dmg`，Intel 芯片选择 `giligili-macos-x64.dmg`。打开 DMG，将 `GiliGili.app` 拖到「应用程序」。
  - **通过 Homebrew 安装**
    ```sh
    brew install --cask mengdehong/tap/giligili
    ```
  - **首次打开后**：在「应用程序」中打开 GiliGili。没签名，如果要用，在终端运行以下命令，移除整个应用包的下载隔离属性。
    ```sh
    xattr -dr com.apple.quarantine "/Applications/GiliGili.app"
    open "/Applications/GiliGili.app"
    ```
- Windows（x64、ARM64）
  - 从 [Microsoft Store](https://apps.microsoft.com/detail/9nwjwfppwdzq) 安装 GiliGili，或运行 `winget install 9NWJWFPPWDZQ`。
  - 也可以下载并运行 `giligili-windows-x64.exe` 或 `giligili-windows-arm64.exe`。
  - 直接下载的安装包未签名，浏览器可能拦截下载。请仅在确认文件可信后选择「保留」。
- Linux（x86-64、ARM64）
  - Flatpak（x86-64）
  ```sh
  flatpak install --user --from https://download.giligili.wenmou.top/flatpak/top.wenmou.giligili.flatpakref
  ```
  - AppImage（ARM64 用户请将以下两处文件名改为 `giligili-linux-arm64.AppImage`）
  ```sh
  chmod +x ./giligili-linux-x64.AppImage
  ./giligili-linux-x64.AppImage
  ```
- Arch Linux
  - 从 AUR 安装预编译版 [giligili-bin](https://aur.archlinux.org/packages/giligili-bin)，例如运行 `paru -S giligili-bin`。
  - 如需从源码构建，安装 [giligili](https://aur.archlinux.org/packages/giligili)，例如运行 `paru -S giligili`。

### 从终端启动（可选）

除 Flatpak 版外，可在新终端中运行 `gili` 或 `giligili` 启动应用。

- **Homebrew、Microsoft Store 和 AUR** 会自动注册这两个命令。
- **Windows 独立安装包**默认勾选「添加到当前用户的 PATH」，保留勾选即可。
- **DMG 和 AppImage** 用户请先打开应用，在「设置 → 系统 → 通用 → 窗口与系统」中开启[「终端命令」](docs/screenshot/terminal-commands.webp)。如果终端找不到命令，请在 shell 配置文件（如 `~/.zshrc`）中加入 `export PATH="$HOME/.local/bin:$PATH"`，再打开新终端。
- **Flatpak** 用户请运行 `flatpak run top.wenmou.giligili`。

## 声明

GiliGili 是出于个人兴趣开发的第三方哔哩哔哩客户端，供学习、研究和测试使用。使用时请遵守适用法律和平台规则。[哔哩哔哩用户使用协议](https://www.bilibili.com/blackboard/account-useragreement.html)

客户端展示的视频、直播、弹幕等内容的相关权利归各自的权利人所有。软件按 [MIT 许可证](LICENSE) 提供。

## 致谢

- [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)
- [GPUI](https://gpui.rs/)
- [GPUI Kit](https://github.com/longbridge/gpui-kit)
- [libmpv](https://github.com/mpv-player/mpv)
- [Iconoir](https://github.com/iconoir-icons/iconoir)
