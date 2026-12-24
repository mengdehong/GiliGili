# 离线弹幕对照

`io.github.giligili.lab.overlaybench` 只含原生播放器、弹幕层、Rust 排版库和测量代码。无网络及唤醒锁权限，不读实验客户端或正式客户端的数据。两个变体用相同包名和签名轮换安装。使用无混淆 Release 便于在采样结束后核对实际排版。完整客户端还要承担 NSH、网络和其他控件开销。

## 复现

从含有 0.2 历史的仓库根目录执行。先用 `scripts/mobile/lab setup` 和主应用构建准备 SDK、JDK 21、Gradle 依赖、Rust 缓存与实验签名。另需 ffmpeg、libx264 和 flock。装置离线构建，Gradle 只读复用主工程依赖缓存。LAB_MAVEN_MIRROR 要与准备缓存时一致。

```sh
scripts/mobile/overlay-benchmark-build both
python3 scripts/mobile/overlay_run.py --ace3 --pairs 2 --seconds 20
```

A 从 `fd08d9685fbc930c0678f7e499788e896fe25a4a` 导出 VideoOverlay.java，可通过 LAB_OVERLAY_BASE 指定具有相同媒体接口的完整提交号。B 取当前工作树中的该文件。两版共用当前的 PictureTransform 和 native-overlay 排版库。构建后逐包复核合成视频、ARM64 和 x86_64 库的字节摘要，写入 `.lab/build/overlaybench/build-manifest.json`。传入 a 或 b 可单独检查构建，重新运行比较前用 both。

`--ace3` 需要唯一的 USB 实验设备 PJE110，默认端口 5037。也可用 `--serial emulator-5588` 选择 Lab 平板模拟器。运行器唤醒设备并多次替换安装、重启本装置。需要解锁并保持前台。仅该窗口播放时常亮，结束清除，不改系统设置。运行器在结束或出错时尝试停止本装置。

- 20 秒 testsrc2、1080p30 AVC、无音轨循环播放。输入 58 条合成中文弹幕和 5 段双行字幕。排版后允许入场的条数取决于尺寸和密度。
- 每轮实出首帧后预热 10 秒，暂停、定位到 1000 ms，重新出画才开始统计。`--pairs 2` 是 16 轮，1×、2× 各自先后跑 ABBA，另各跑关闭弹幕和字幕的 BAAB。速度顺序也交错。4 对时为 24 轮。失焦、停顿、熄屏、超时和定位偏差超限均中止。每轮落入 `.lab/tmp/measurements/` 中的一次性日志，完整运行另存 report.json。
- 对两版排入时间线的文字核对起止时刻、颜色、宽度、基线、起点和速度。字幕核对时间和分行内容。仅对固定样本计算 CRC32 作比较，原文不输出。计数、校验值、尺寸、密度或字号不同会中止。变化只发生在每帧的位置更新时，仍需额外检查平滑度。

## 判读

- CPU 为进程 CPU 时间差除以墙钟时间差，单核百分比乘 1000 保存，包含渲染和观测器开销。解码计数取 Media3 DecoderCounters 的增量。
- [Window FrameMetrics](https://developer.android.com/reference/android/view/FrameMetrics) 的 TOTAL_DURATION、GPU_DURATION、DEADLINE 均针对应用窗口，不覆盖独立视频平面。每个时间分布取均值和 P95 所在桶上界，桶宽 250 µs。无样本或 P95 达到 64 ms 时上界为 -1。单独记录回调丢失数。关闭弹幕和字幕时窗口可能没有帧回调。
- `ui_gaps` 统计相邻窗口回调的预定垂直同步时间相差超过 1.5 个显示周期的次数。每秒取样 Display.getRefreshRate，只适合同一稳定刷新率对照。时间轴没有移动文字、切循环时的空档和回调遗失也可计入。不是解码丢帧或面板刷新次数。
- `overlay_ticks` 为绘制层累计处理时钟更新次数。`translations` 为属性平移次数，`text_recordings` 为文字重新记录次数。`load_dropped` 为超过活动上限的丢弃数。不能推断 GPU 拷贝。
- API 35 起使用 [SystemHealthManager](https://developer.android.com/reference/android/os/health/SystemHealthManager#getSupportedPowerMonitors(java.util.concurrent.Executor,%20java.util.function.Consumer)) 检查硬件电源轨和系统估算项的数量。power_status 为 1 表示查询成功，-1 为版本不足，-2 为未返回，-3 为接口异常。[BatteryManager](https://developer.android.com/reference/android/os/BatteryManager) 在计时窗口外各读取一次，电池净电流为 µA，电荷和剩余能量记录结束减开始的差值。缺失就不输出。USB 供电、电池控制策略和量化精度会影响读数，无法据此得到应用功率。

Ace 3 的历史轮次使用旧版绘制和排版，不能跨排版器比较。
