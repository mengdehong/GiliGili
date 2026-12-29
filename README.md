<p align="center">
  <img src="./assets/brand/logo.svg" alt="GiliGili logo" width="128">
</p>

<h1 align="center">GiliGili</h1>

<p align="center">简体中文 · <a href="README.en.md">English</a></p>

GiliGili 是一个用 Rust 和 GPUI 构建的第三方哔哩哔哩桌面客户端，支持 macOS、Windows 和 Linux。

[![GiliGili 首页「入站必刷」、自定义外观、标准播放和影院模式](docs/screenshot/overview.webp)](docs/screenshot/overview.webp)

## 主要功能

- **浏览与搜索**　浏览每周必看、入站必刷和热门榜单，悬停在视频封面上即可静音预览。
- **视频与直播**　支持影院模式、画质切换和投屏。看视频时可按章节跳转，全屏时也能在侧栏选集、看评论。
- **弹幕与字幕**　可调整弹幕速度和显示区域，合并重复弹幕。搜索字幕全文，点击匹配的句子即可跳到对应片段。
- **桌面操作**　支持多窗口、画中画、自定义快捷键和触控板手势。返回列表时恢复筛选条件和滚动位置。
- **外观与布局**　可自定义主题配色、壁纸和字体，调整侧栏宽度和视频卡片密度。
- **动态与消息**　支持图文动态定时发布、查看评论上下文、收发私信和查看互动通知。

更多功能见[功能清单](docs/FEATURES.md)。部分功能取决于视频内容和账号权限。

## 安装

安装包随版本发布，可在 [GitHub Releases](https://github.com/mengdehong/GiliGili/releases) 下载。

- macOS
  - 打开 `giligili-macos-arm64.dmg`，将 `GiliGili.app` 拖到「应用程序」。
  - 当前安装包未经 Apple 公证。如果首次打开时 [macOS 拦截了应用](https://support.apple.com/zh-cn/102445)，在终端运行以下命令。`xattr` 移除这个应用包及其内容的下载隔离属性。
  ```sh
  xattr -dr com.apple.quarantine "/Applications/GiliGili.app"
  open "/Applications/GiliGili.app"
  ```
- Windows（x64）
  - 从 [Microsoft Store](https://apps.microsoft.com/detail/9nwjwfppwdzq) 安装 GiliGili。
  - 或下载并运行 `giligili-windows-x64.exe`。
  - GitHub Releases 提供的 Windows 安装包未签名，Edge 等浏览器可能拦截下载，如要使用请选择保留下载
- Linux（x86-64）
  - Flatpak
  ```sh
  flatpak install --user --from https://download.giligili.wenmou.top/flatpak/top.wenmou.giligili.flatpakref
  ```
  - AppImage
  ```sh
  chmod +x ./giligili-linux-x64.AppImage
  ./giligili-linux-x64.AppImage
  ```
- Arch Linux
  - 从 AUR 安装预编译版 [giligili-bin](https://aur.archlinux.org/packages/giligili-bin)，例如运行 `paru -S giligili-bin`。
  - 如需从源码构建，安装 [giligili](https://aur.archlinux.org/packages/giligili)，例如运行 `paru -S giligili`。

## 声明

GiliGili 是出于个人兴趣开发的第三方哔哩哔哩客户端，供学习、研究和测试使用。使用时请遵守适用法律和平台规则。[哔哩哔哩用户使用协议](https://www.bilibili.com/blackboard/account-useragreement.html)

客户端展示的视频、直播、弹幕等内容的相关权利归各自的权利人所有。软件按 [MIT 许可证](LICENSE) 提供。

## 致谢

- [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus)
- [GPUI](https://gpui.rs/)
- [GPUI Kit](https://github.com/longbridge/gpui-kit)
- [libmpv](https://github.com/mpv-player/mpv)
- [Iconoir](https://github.com/iconoir-icons/iconoir)
