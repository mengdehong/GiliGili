# tvOS 品牌资源

在 macOS/Xcode 主机执行，使用 `scripts/mobile/tvos` 已设置的实验 `TMPDIR`。传入已链接且尚未签名的应用绝对路径。

```sh
apps/tvos/Brand/build appletvsimulator /absolute/path/GiliGiliLab-tvos-debug-simulator.app
# 实体目标使用 appletvos。设备目标需要后续签名和描述文件。
```

脚本在 `TMPDIR/giligili-brand.*` 编译 macOS 原生绘制工具，生成临时 asset catalog，调用所选 SDK 的 `actool`，递归合并其 partial Info.plist，再将编译产物放入应用。原有 bundle ID、可执行文件、版本和其他宿主配置保留。若 actool 没有产生 `CFBundleIcons` 则拒绝写入应用。临时 PNG、工具、module cache 和 catalog 在退出时清理，不入库。脚本不签名、不安装、不运行应用，也不读取账号或网络。

`Generate.swift` 直接读取本仓 `assets/brand/mobile/drawable/icon.xml` 和 `banner.xml`。沿用浅色圆角牌、深色字形、蓝色点缀和横向深蓝渐变。tvOS 矩形图标将背景、浅色牌、完整字形分别置于三个图层，前两层透明、底层不透明。列表顺序为字形、牌、背景。系统负责外轮廓和视差。标志居中并留出余量，没有额外字体或外部图像。Top Shelf 保持 Android banner 的 76/90 标志高度比例和居中构图。

临时 `Brand.xcassets/App Icon & Top Shelf Image.brandassets` 内容如下。

| 角色 | Catalog 尺寸 | 生成像素 |
| --- | --- | --- |
| 首页多层图标 | 400×240 | 每层 400×240、800×480 |
| App Store 多层图标 | 1280×768 | 每层 1280×768 |
| Top Shelf | 1920×720 | 1920×720、3840×1440 |
| Top Shelf Wide | 2320×720 | 2320×720、4640×1440 |

每个图层嵌入 `Content.imageset`，使用 `idiom: tv` 和对应 1x/2x。PNG 使用 sRGB，由 CoreGraphics 和 ImageIO 逐张生成。路径解析器仅支持当前源实际使用的绝对 M/L/H/V/C/A/Z，A 限于无旋转圆弧。将来矢量添加其他指令或变换时会明确失败，需扩展工具。中间牌和上层字形存在视差错位属于分层效果，需要在实际首页聚焦/移动时验收留白和裁切。

格式依据 Apple 的 [Brand Assets](https://developer.apple.com/library/archive/documentation/Xcode/Reference/xcode_ref-Asset_Catalog_Format/BrandAssetsType.html)、[Image Stack](https://developer.apple.com/library/archive/documentation/Xcode/Reference/xcode_ref-Asset_Catalog_Format/ImageStackType.html)、[Image Stack Layer](https://developer.apple.com/library/archive/documentation/Xcode/Reference/xcode_ref-Asset_Catalog_Format/ImageStackLayerType.html)、[App icons](https://developer.apple.com/design/human-interface-guidelines/app-icons) 与 [Top Shelf](https://developer.apple.com/design/human-interface-guidelines/top-shelf)。保留标准 Top Shelf 兼容槽，同时提供当前 HIG 推荐的 Wide 静态回退。没有动态 Top Shelf 扩展。

2026-12-19 在 Apple Silicon、Xcode 27.2、tvOS 27.2 模拟器中验证。Swift 工具编译成功，actool 生成 Assets.car，合并后存在 CFBundleIcons、TVTopShelfPrimaryImage 和 TVTopShelfPrimaryImageWide。已在系统主屏看到普通状态的图标。实体设备、主屏焦点移动视差和 Wide 展示待验证。没有上传 App Store。
