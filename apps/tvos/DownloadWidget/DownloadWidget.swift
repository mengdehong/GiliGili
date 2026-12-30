import ActivityKit
import SwiftUI
import UIKit
import WidgetKit

private struct Mark: View {
    private static let icon = Bundle.main.path(forResource: "GiliGili", ofType: "png")
        .flatMap(UIImage.init(contentsOfFile:))
    let size: CGFloat

    var body: some View {
        if let icon = Self.icon {
            Image(uiImage: icon).resizable().scaledToFit()
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
                .accessibilityLabel("GiliGili")
        } else {
            Text("G").bold().accessibilityLabel("GiliGili")
        }
    }
}

private struct ProgressLabel: View {
    let context: ActivityViewContext<DownloadAttributes>

    var body: some View {
        Text(context.isStale ? "等待更新" : "下载中 · 剩余 \(context.state.remaining) 项")
            .font(.subheadline).lineLimit(1)
    }
}

@main
struct DownloadWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: DownloadAttributes.self) { context in
            HStack(spacing: 12) {
                Mark(size: 36)
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        ProgressLabel(context: context)
                        Spacer()
                        Text("\(context.state.percent)%").monospacedDigit()
                    }
                    ProgressView(value: Double(context.state.percent), total: 100)
                }
            }
            .padding()
            .tint(.cyan)
        } dynamicIsland: { context in
            DynamicIsland {
                DynamicIslandExpandedRegion(.leading) { Mark(size: 26) }
                DynamicIslandExpandedRegion(.center) { ProgressLabel(context: context) }
                DynamicIslandExpandedRegion(.trailing) { Text("\(context.state.percent)%").monospacedDigit() }
                DynamicIslandExpandedRegion(.bottom) {
                    ProgressView(value: Double(context.state.percent), total: 100).tint(.cyan)
                }
            } compactLeading: {
                Mark(size: 20)
            } compactTrailing: {
                Text("\(context.state.percent)%").font(.caption2).monospacedDigit().foregroundStyle(.cyan)
            } minimal: {
                ProgressView(value: Double(context.state.percent), total: 100).progressViewStyle(.circular)
            }
        }
    }
}
