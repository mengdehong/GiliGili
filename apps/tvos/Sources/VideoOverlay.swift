import UIKit
@preconcurrency import AVFoundation
import CoreText

private struct GiliGiliOverlayMotion {
    private var state = [Double](repeating: 0, count: 6)
    private var sampledAt = 0.0
    private var lastFrame = 0.0
    private var anchored = false

    var lastReport: Double? { anchored ? state[3] : nil }

    mutating func reset() { anchored = false }

    mutating func project(timestamp: Double, positionMs: Int64, speed: Float) -> Double {
        lastFrame = anchored ? max(timestamp, lastFrame) : timestamp
        let active = anchored
        let ageMs = active ? (lastFrame - sampledAt) * 1000.0 : 0.0
        let at = active ? min(state[2], state[0] + ageMs * state[1]) : Double(positionMs)
        if active && state[4] == Double(speed) && (ageMs < 50.0 || Double(positionMs) <= state[3]) {
            return at
        }
        let status = state.withUnsafeMutableBufferPointer {
            giligili_next_motion(ageMs, positionMs, speed, active ? 1 : 0, $0.baseAddress, $0.count)
        }
        if status < 0 {
            reset()
            return Double(positionMs)
        }
        if status > 0 {
            anchored = true
            sampledAt = lastFrame
            return state[0]
        }
        return at
    }
}

private struct GiliGiliLiveClock {
    private var positionMs = 0.0
    private var anchorTime = 0.0
    private var running = false

    mutating func reset() {
        positionMs = 0
        anchorTime = 0
        running = false
    }

    mutating func pause(timestamp: Double = CACurrentMediaTime()) {
        _ = sample(timestamp: timestamp, playing: false)
    }

    mutating func sample(timestamp: Double = CACurrentMediaTime(), playing: Bool) -> Double {
        let now = running ? max(anchorTime, timestamp) : timestamp
        if running { positionMs += (now - anchorTime) * 1000.0 }
        anchorTime = now
        running = playing
        return positionMs
    }
}

private struct GiliGiliLiveStyle: Equatable {
    let scale, weight, lineHeight, outline, area, opacity, scrollMs, fixedMs: Int
    let fixedSpeed, massive: Bool
}

private struct GiliGiliLiveItem {
    let lane: Int
    let comment: GiliGiliOverlayComment
}

private final class GiliGiliLiveState {
    let id: Int64
    let size: CGSize
    let scale: CGFloat
    let style: GiliGiliLiveStyle
    let opacity: Float
    let font: CTFont
    let stroke: Double
    let usableHeight: CGFloat
    var step: CGFloat
    var nextCommentID = 0
    var items: [GiliGiliLiveItem] = []

    init(id: Int64, size: CGSize, scale: CGFloat, style: GiliGiliLiveStyle, opacity: Float,
         font: CTFont, stroke: Double, usableHeight: CGFloat, step: CGFloat) {
        self.id = id
        self.size = size
        self.scale = scale
        self.style = style
        self.opacity = opacity
        self.font = font
        self.stroke = stroke
        self.usableHeight = usableHeight
        self.step = step
    }
}

private struct GiliGiliLivePayload: Decodable {
    struct Style: Decodable {
        let scale, weight, lineHeight, outline, area, opacity, scrollMs, fixedMs: Int?
        let fixedSpeed, massive: Bool?
    }
    struct Comment: Decodable {
        let seq: UInt64
        let text: String
        let mode: String?
        let color: UInt32?
        let own: Bool?
    }
    let id: Int64
    let live: Bool
    let danmaku: [Comment]?
    let style: Style?
}

private struct GiliGiliVideoViewport: Equatable, Sendable {
    let picture: CGRect
    let rect: CGRect
    let transform: CGAffineTransform
}

@MainActor
final class GiliGiliVideoOverlay: UIView {
    private struct WeakMpv {
        weak var value: MpvPlayback?
    }

    private enum ClockSource {
        case detached
        case avPlayer(player: AVPlayer, observations: [NSKeyValueObservation], notifications: [NSObjectProtocol])
        case mpv(WeakMpv)
    }

    private enum RenderSchedule {
        case idle
        case displayLink(CADisplayLink)
        case boundary(player: AVPlayer, observer: Any, time: Double, revision: Int)
        case liveTimer(Task<Void, Never>)
    }

    private enum LayoutState {
        case empty
        case ready(layout: GiliGiliOverlayLayout, subjectChanges: [Int: [Double]], maskTask: Task<Void, Never>?)
        case live(GiliGiliLiveState)
        case disposed
    }

    private let preparation = GiliGiliOverlayPreparation()
    private var motion = GiliGiliOverlayMotion()
    private var liveClock = GiliGiliLiveClock()
    private var liveSessionID: Int64 = -1
    private var lastLiveSeq: UInt64 = 0
    private var layoutState: LayoutState = .empty
    private var layoutTask: Task<Void, Never>?
    private var clockSource: ClockSource = .detached
    private var renderSchedule: RenderSchedule = .idle
    private var subjectKey: Int64 = 0
    private var viewport = GiliGiliVideoViewport(picture: .zero, rect: CGRect(x: 0, y: 0, width: 1, height: 1), transform: .identity)
    private var generation = 0
    private var lastJSON = ""
    private var preparedSize = CGSize.zero
    private var preparedScale: CGFloat = 0
    private var sessionID: Int64 = -1
    private var active = true
    private var danmakuEnabled = true
    private var subtitlesEnabled = true
    private lazy var displayTarget = GiliGiliOverlayDisplayTarget(self)
    private var boundaryRevision = 0
    private var nextChange = Double.infinity
    private var lastPosition = 0.0
    private var visible: [Int: GiliGiliOverlayGlyphLayer] = [:]
    private var advancedVisible: [Int: GiliGiliOverlayGlyphLayer] = [:]
    private var advancedBatch: [Double] = []
    private var advancedAnimating = false
    private var moving: [GiliGiliOverlayComment] = []
    private var subtitle: GiliGiliOverlayGlyphLayer?
    private var subtitleIndex: Int?
    private var placement = "bottom"
    private var customPosition: CGFloat?
    private var draggable = false
    private struct CaptionHit: Equatable {
        let id: Int64
        let rect: CGRect
        let start: CGFloat
        let travel: CGFloat
    }
    private var lastHit: CaptionHit?
    var captionBounds: (([String: Any]) -> Void)?
    private var controlsTop: CGFloat = 0
    private var controlsBottom: CGFloat = 0

    private var isDisposed: Bool {
        switch layoutState {
        case .disposed: return true
        case .empty, .ready, .live: return false
        }
    }

    private var playing: Bool {
        switch clockSource {
        case .detached: return false
        case .avPlayer(let player, _, _): return player.timeControlStatus == .playing
        case .mpv(let ref): return ref.value?.playing ?? false
        }
    }

    var isAnimating: Bool {
        switch renderSchedule {
        case .displayLink: return true
        case .idle, .boundary, .liveTimer: return false
        }
    }

    var visibleLayerCount: Int { visible.count + advancedVisible.count + (subtitle == nil ? 0 : 1) }

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isAccessibilityElement = false
        accessibilityElementsHidden = true
        clipsToBounds = true
        backgroundColor = .clear
    }
    required init?(coder: NSCoder) { nil }

    deinit {
        layoutTask?.cancel()
        if case .ready(_, _, let maskTask) = layoutState { maskTask?.cancel() }
        switch renderSchedule {
        case .idle:
            break
        case .displayLink(let link):
            link.invalidate()
        case .boundary(let player, let observer, _, _):
            player.removeTimeObserver(observer)
        case .liveTimer(let item):
            item.cancel()
        }
        switch clockSource {
        case .detached, .mpv:
            break
        case .avPlayer(_, _, let notifications):
            for observer in notifications { NotificationCenter.default.removeObserver(observer) }
        }
    }

    func setTimeline(_ json: String) {
        guard !isDisposed, json != lastJSON else { return }
        lastJSON = json.utf8.count <= 2 * 1024 * 1024 ? json : ""
        prepare()
    }

    func setViewport(_ picture: CGRect, crop: CGRect, transform: CGAffineTransform) {
        let next = GiliGiliVideoViewport(picture: picture, rect: crop, transform: transform)
        guard !isDisposed, viewport != next else { return }
        let pictureChanged = viewport.picture != picture
        viewport = next
        if pictureChanged {
            if case .live = layoutState { return }
            prepare()
            return
        }
        guard subjectKey != 0 else { return }
        switch layoutState {
        case .ready(let layout, _, let maskTask):
            maskTask?.cancel()
            layoutState = .ready(layout: layout, subjectChanges: [:], maskTask: nil)
            if preparedSize == bounds.size { updateSubjects() }
        case .empty, .live, .disposed:
            break
        }
    }

    func setSubjects(_ key: Int64) {
        guard !isDisposed, subjectKey != key else { return }
        subjectKey = key
        switch layoutState {
        case .ready(let layout, let existingChanges, let maskTask):
            maskTask?.cancel()
            if key == 0 {
                layoutState = .ready(layout: layout, subjectChanges: [:], maskTask: nil)
                refresh()
            } else {
                layoutState = .ready(layout: layout, subjectChanges: existingChanges, maskTask: nil)
                updateSubjects()
            }
        case .empty, .live, .disposed:
            break
        }
    }

    // Updating coverage must never recreate text or stop an active clock.
    private func updateSubjects() {
        guard layoutTask == nil, case .ready(let layout, let existingChanges, let existingMask) = layoutState, subjectKey > 0 else { return }
        existingMask?.cancel()
        let key = subjectKey
        let crop = viewport
        let token = generation
        let preparation = preparation
        let task = Task { @MainActor [weak self] in
            let changes = await preparation.occlusions(layout, key: key, crop: crop)
            guard !Task.isCancelled, let self,
                  case .ready(let currentLayout, _, _) = self.layoutState,
                  self.generation == token, self.subjectKey == key, self.viewport == crop else { return }
            self.layoutState = .ready(layout: currentLayout, subjectChanges: changes, maskTask: nil)
            self.refresh()
        }
        layoutState = .ready(layout: layout, subjectChanges: existingChanges, maskTask: task)
    }

    func setSessionID(_ id: Int64) {
        guard sessionID != id else { return }
        sessionID = id
        if case .live(let state) = layoutState, state.id != id {
            liveClock.reset()
            lastLiveSeq = 0
            liveSessionID = -1
            layoutState = .empty
            clearLayers()
        }
        refresh()
    }

    func setCaptionLayout(position: String, top: CGFloat, bottom: CGFloat, custom: CGFloat?, draggable: Bool) {
        let nextCustom = custom.flatMap { (0...1).contains($0) ? $0 : nil }
        let nextTop = max(0, min(1, top))
        let nextBottom = max(0, min(1, bottom))
        guard placement != position || self.draggable != draggable || customPosition != nextCustom
                || controlsTop != nextTop || controlsBottom != nextBottom else { return }
        placement = position
        self.draggable = draggable
        customPosition = nextCustom
        controlsTop = nextTop
        controlsBottom = nextBottom
        if subtitlesEnabled, case .ready(let layout, _, _) = layoutState, !layout.subtitles.isEmpty {
            refresh()
        }
    }

    func setEnabled(danmaku: Bool, subtitles: Bool) {
        guard danmakuEnabled != danmaku || subtitlesEnabled != subtitles else { return }
        danmakuEnabled = danmaku
        subtitlesEnabled = subtitles
        refresh()
    }

    func setActive(_ value: Bool) {
        guard active != value else { return }
        active = value
        refresh()
    }

    func attach(_ next: AVPlayer?, mpv: MpvPlayback? = nil) {
        switch clockSource {
        case .detached:
            if next == nil && mpv == nil { return }
        case .avPlayer(let current, _, _):
            if mpv == nil && current === next { return }
        case .mpv(let ref):
            if next == nil && ref.value === mpv { return }
        }
        cancelSchedule()
        motion.reset()
        switch clockSource {
        case .detached, .mpv:
            break
        case .avPlayer(_, _, let notifications):
            for observer in notifications { NotificationCenter.default.removeObserver(observer) }
        }
        if let mpv {
            clockSource = .mpv(WeakMpv(value: mpv))
        } else if let next {
            var observations: [NSKeyValueObservation] = []
            var notifications: [NSObjectProtocol] = []
            observations.append(next.observe(\.timeControlStatus, options: [.new]) { [weak self] _, _ in
                Task { @MainActor in self?.refresh() }
            })
            observations.append(next.observe(\.rate, options: [.new]) { [weak self] _, _ in
                Task { @MainActor in self?.refresh() }
            })
            if let item = next.currentItem {
                notifications.append(NotificationCenter.default.addObserver(forName: .AVPlayerItemTimeJumped, object: item, queue: .main) { [weak self] _ in
                    Task { @MainActor in self?.refresh() }
                })
            }
            clockSource = .avPlayer(player: next, observations: observations, notifications: notifications)
        } else {
            clockSource = .detached
        }
        refresh()
    }

    func dispose() {
        guard !isDisposed else { return }
        attach(nil)
        generation += 1
        cancelLayoutTasks()
        layoutState = .disposed
        liveClock.reset()
        liveSessionID = -1
        lastLiveSeq = 0
        lastJSON = ""
        advancedBatch = []
        clearLayers()
        let preparation = preparation
        Task { await preparation.clear() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let scale = max(1, min(2, traitCollection.displayScale))
        if preparedSize != bounds.size || preparedScale != scale { prepare() }
    }

    override func didMoveToWindow() { super.didMoveToWindow(); refresh() }

    private func cancelLayoutTasks() {
        layoutTask?.cancel()
        layoutTask = nil
        if case .ready(_, _, let maskTask) = layoutState { maskTask?.cancel() }
    }

    private func decodeLivePayload(_ json: String) -> GiliGiliLivePayload? {
        guard json.utf8.count <= 65_536, json.contains("\"live\":true") else { return nil }
        guard let payload = try? JSONDecoder().decode(GiliGiliLivePayload.self, from: Data(json.utf8)),
              payload.live else { return nil }
        return payload
    }

    private func applyLivePayload(_ payload: GiliGiliLivePayload) {
        generation += 1
        cancelLayoutTasks()
        let size = bounds.size
        let scale = max(1, min(2, traitCollection.displayScale))
        preparedSize = size
        preparedScale = scale
        if payload.id != liveSessionID {
            liveSessionID = payload.id
            lastLiveSeq = 0
            liveClock.reset()
            layoutState = .empty
            clearLayers()
            cancelSchedule()
        }
        guard size.width > 0, size.height > 0 else {
            layoutState = .empty
            clearLayers()
            cancelSchedule()
            return
        }
        let s = payload.style
        let nextStyle = GiliGiliLiveStyle(
            scale: max(50, min(200, s?.scale ?? 100)),
            weight: max(100, min(900, s?.weight ?? 600)),
            lineHeight: max(10, min(30, s?.lineHeight ?? 16)),
            outline: max(0, min(50, s?.outline ?? 15)),
            area: max(10, min(100, s?.area ?? 50)),
            opacity: max(0, min(100, s?.opacity ?? 100)),
            scrollMs: max(1000, min(20000, s?.scrollMs ?? 7000)),
            fixedMs: max(1000, min(20000, s?.fixedMs ?? 4000)),
            fixedSpeed: s?.fixedSpeed ?? false,
            massive: s?.massive ?? false
        )
        let state: GiliGiliLiveState
        if case .live(let current) = layoutState,
           current.id == payload.id,
           current.size == size,
           current.scale == scale,
           current.style == nextStyle {
            state = current
        } else {
            let base = max(22, min(36, size.height / 22))
            let fontSize = base * CGFloat(nextStyle.scale) / 100
            let defaultFont = CTFontCreateUIFontForLanguage(.system, fontSize, nil)
                ?? CTFontCreateWithName("Helvetica" as CFString, fontSize, nil)
            let weight: UIFont.Weight
            switch nextStyle.weight {
            case 0..<450: weight = .regular
            case 450..<550: weight = .medium
            case 550..<650: weight = .semibold
            default: weight = .bold
            }
            let traits = [kCTFontWeightTrait as String: weight.rawValue]
            let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontTraitsAttribute as String: traits] as CFDictionary)
            let font = CTFontCreateCopyWithAttributes(defaultFont, fontSize, nil, descriptor)
            let lane = fontSize * CGFloat(nextStyle.lineHeight) / 10
            let usableHeight = max(1, size.height * CGFloat(nextStyle.area) / 100)
            let stroke = 7.0 * Double(nextStyle.outline) / 15
            state = GiliGiliLiveState(
                id: payload.id,
                size: size,
                scale: scale,
                style: nextStyle,
                opacity: Float(nextStyle.opacity) / 100,
                font: font,
                stroke: stroke,
                usableHeight: usableHeight,
                step: lane
            )
            clearLayers()
            cancelSchedule()
            layoutState = .live(state)
        }
        if let incoming = payload.danmaku, !incoming.isEmpty {
            var drafts: [(glyph: GiliGiliOverlayGlyph, mode: Double, own: Bool)] = []
            var maxSeq = lastLiveSeq
            let collect = danmakuEnabled && state.opacity > 0
            for item in incoming.prefix(64) {
                guard item.seq > lastLiveSeq else { continue }
                if item.seq > maxSeq { maxSeq = item.seq }
                guard collect else { continue }
                let text = String(item.text.prefix(240))
                    .replacingOccurrences(of: "\n", with: " ")
                    .replacingOccurrences(of: "\r", with: " ")
                guard !text.isEmpty else { continue }
                let glyph = GiliGiliOverlayPreparation.makeGlyph(
                    text,
                    font: state.font,
                    color: item.color ?? 0xffffff,
                    width: size.width * 1.5,
                    multiline: false,
                    stroke: state.stroke
                )
                guard !glyph.lines.isEmpty else { continue }
                state.step = max(state.step, glyph.height)
                let mode: Double
                switch item.mode ?? "scroll" {
                case "reverse": mode = 1
                case "top": mode = 2
                case "bottom": mode = 3
                default: mode = 0
                }
                drafts.append((glyph: glyph, mode: mode, own: item.own ?? false))
            }
            lastLiveSeq = maxSeq
            if !drafts.isEmpty {
                enqueueLiveDrafts(drafts, into: state)
            }
        }
        refresh()
    }

    private func enqueueLiveDrafts(_ drafts: [(glyph: GiliGiliOverlayGlyph, mode: Double, own: Bool)],
                                   into state: GiliGiliLiveState) {
        let now = floor(liveClock.sample(playing: playing))
        state.items.removeAll { $0.comment.end <= now }
        let activeSlice = state.items.suffix(32)
        let activeCount = activeSlice.count
        var batch: [Double] = [
            2,
            Double(state.size.width),
            Double(state.usableHeight),
            Double(state.step),
            Double(state.style.scrollMs),
            Double(state.style.fixedMs),
            state.style.fixedSpeed ? 1 : 0,
            state.style.massive ? 1 : 0,
            Double(activeCount),
        ]
        batch.reserveCapacity(9 + activeCount * 6 + drafts.count * 4)
        for item in activeSlice {
            batch.append(Double(item.lane))
            batch.append(item.comment.start)
            batch.append(item.comment.end)
            batch.append(Double(item.comment.glyph.width))
            batch.append(Double(item.comment.left))
            batch.append(Double(item.comment.velocity))
        }
        let newBase = batch.count
        var starts: [Double] = []
        starts.reserveCapacity(drafts.count)
        for (index, draft) in drafts.enumerated() {
            let offset = drafts.count > 1 ? floor(240.0 * Double(index) / Double(drafts.count)) : 0.0
            let start = now + offset
            starts.append(start)
            batch.append(start)
            batch.append(Double(draft.glyph.width))
            batch.append(draft.mode)
            batch.append(draft.own ? 1 : 0)
        }
        let valid = batch.withUnsafeMutableBufferPointer { giligili_plan_comments($0.baseAddress, $0.count) }
        guard valid != 0 else { return }
        for (index, draft) in drafts.enumerated() {
            let off = newBase + index * 4
            guard batch[off + 1] >= 0 else { continue }
            let y = CGFloat(batch[off + 1])
            let lane = max(0, min(31, Int((y / max(1, state.step)).rounded())))
            let start = starts[index]
            let duration = batch[off + 3]
            let commentID = state.nextCommentID
            state.nextCommentID += 1
            let comment = GiliGiliOverlayComment(
                id: commentID,
                start: start,
                end: start + duration,
                y: y,
                left: CGFloat(batch[off]),
                velocity: CGFloat(batch[off + 2]),
                glyph: draft.glyph
            )
            state.items.append(GiliGiliLiveItem(lane: lane, comment: comment))
        }
    }

    private func prepare() {
        guard !isDisposed else { return }
        if let livePayload = decodeLivePayload(lastJSON) {
            applyLivePayload(livePayload)
            return
        }
        liveSessionID = -1
        lastLiveSeq = 0
        liveClock.reset()
        generation += 1
        let token = generation
        let key = subjectKey
        let crop = viewport
        cancelLayoutTasks()
        let size = bounds.size
        let scale = max(1, min(2, traitCollection.displayScale))
        if case .ready(let layout, let changes, _) = layoutState, layout.id == sessionID,
           preparedSize == size, preparedScale == scale, layout.picture == crop.picture, !lastJSON.isEmpty {
            layoutState = .ready(layout: layout, subjectChanges: changes, maskTask: nil)
        } else {
            layoutState = .empty
            advancedBatch = []
            clearLayers()
            cancelSchedule()
        }
        preparedSize = size
        preparedScale = scale
        guard !lastJSON.isEmpty, size.width > 0, size.height > 0, !crop.picture.isEmpty else { return }
        let json = lastJSON
        let preparation = preparation
        layoutTask = Task { @MainActor [weak self] in
            do {
                let result = try await preparation.prepare(json, size: size, picture: crop.picture)
                let changes = await preparation.occlusions(result, key: key, crop: crop)
                try Task.checkCancellation()
                guard let self, self.generation == token else { return }
                self.layoutTask = nil
                let matched = self.subjectKey == key && self.viewport == crop
                self.layoutState = .ready(layout: result, subjectChanges: matched ? changes : [:], maskTask: nil)
                self.advancedBatch = result.advancedBatch
                self.clearLayers(resetMotion: result.id != self.sessionID)
                self.refresh()
                if !matched { self.updateSubjects() }
            } catch {
                guard let self, self.generation == token else { return }
                self.layoutTask = nil
                self.layoutState = .empty
                self.advancedBatch = []
                self.clearLayers()
                self.cancelSchedule()
            }
        }
    }

    private func viewDrawable(id: Int64) -> Bool {
        guard active, window != nil, sessionID >= 0, id == sessionID else { return false }
        var ancestor: UIView? = self
        while let view = ancestor {
            if view.isHidden || view.alpha <= 0 { return false }
            ancestor = view.superview
        }
        return true
    }

    private func eligible() -> Bool {
        switch layoutState {
        case .ready(let layout, _, _):
            return viewDrawable(id: layout.id)
        case .live(let state):
            return viewDrawable(id: state.id)
        case .empty, .disposed:
            return false
        }
    }

    private func position(timestamp: Double = CACurrentMediaTime()) -> Double {
        switch clockSource {
        case .detached:
            motion.reset()
            return 0
        case .avPlayer(let player, _, _):
            let time = player.currentTime().seconds * 1000
            return time.isFinite ? max(0, time) : 0
        case .mpv(let ref):
            guard let mpv = ref.value else {
                motion.reset()
                return 0
            }
            guard mpv.playing else {
                motion.reset()
                return Double(mpv.position)
            }
            return motion.project(timestamp: timestamp, positionMs: mpv.reportedPosition, speed: mpv.speed)
        }
    }

    func clockChanged() {
        guard case .mpv(let ref) = clockSource, let mpv = ref.value else { return }
        if case .live(let state) = layoutState {
            if !mpv.playing || (!isAnimating && !state.items.isEmpty) {
                refresh()
            }
            return
        }
        if !mpv.playing {
            motion.reset()
            refresh()
            return
        }
        let reported = Double(mpv.reportedPosition)
        if reported < (motion.lastReport ?? lastPosition) - 100 {
            motion.reset()
            refresh()
            return
        }
        let now = isAnimating ? position() : reported
        if ((!moving.isEmpty || advancedAnimating) && !isAnimating) || now < lastPosition || now >= nextChange { refresh() }
    }

    private func refreshLive(_ state: GiliGiliLiveState, timestamp: Double = CACurrentMediaTime()) {
        guard viewDrawable(id: state.id) else {
            liveClock.pause(timestamp: timestamp)
            state.items.removeAll(keepingCapacity: false)
            cancelSchedule()
            clearLayers()
            return
        }
        switch clockSource {
        case .detached:
            liveClock.pause(timestamp: timestamp)
            state.items.removeAll(keepingCapacity: false)
            cancelSchedule()
            clearLayers()
            return
        case .avPlayer:
            break
        case .mpv(let ref):
            guard ref.value != nil else {
                liveClock.pause(timestamp: timestamp)
                state.items.removeAll(keepingCapacity: false)
                cancelSchedule()
                clearLayers()
                return
            }
        }
        let now = liveClock.sample(timestamp: timestamp, playing: playing)
        lastPosition = now
        nextChange = .infinity
        if !danmakuEnabled {
            state.items.removeAll(keepingCapacity: false)
            cancelSchedule()
            clearLayers()
            return
        }
        state.items.removeAll { $0.comment.end <= now }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        var keep: Set<Int> = []
        moving.removeAll(keepingCapacity: true)
        var bytes = 0.0
        for item in state.items {
            let comment = item.comment
            if comment.start > now {
                nextChange = min(nextChange, comment.start)
                continue
            }
            if comment.end <= now { continue }
            nextChange = min(nextChange, comment.end)
            let frame = comment.frame(now: now)
            let cost = Double(comment.glyph.width * comment.glyph.height * preparedScale * preparedScale * 4)
            guard keep.count < 64, bytes + cost <= 16 * 1024 * 1024 else { continue }
            bytes += cost
            keep.insert(comment.id)
            let layer: GiliGiliOverlayGlyphLayer
            if let existing = visible[comment.id] {
                layer = existing
            } else {
                layer = GiliGiliOverlayGlyphLayer(comment.glyph, subtitle: false, scale: preparedScale)
                self.layer.addSublayer(layer)
                visible[comment.id] = layer
            }
            layer.opacity = state.opacity
            layer.frame = frame
            if comment.velocity != 0 { moving.append(comment) }
        }
        for id in Array(visible.keys) where !keep.contains(id) {
            visible.removeValue(forKey: id)?.removeFromSuperlayer()
        }
        CATransaction.commit()
        scheduleLive(playing: playing, now: now)
    }

    private func scheduleLive(playing: Bool, now: Double) {
        guard playing else { cancelSchedule(); return }
        if !moving.isEmpty {
            switch renderSchedule {
            case .displayLink:
                return
            case .boundary(let player, let observer, _, _):
                player.removeTimeObserver(observer)
                boundaryRevision += 1
            case .liveTimer(let item):
                item.cancel()
            case .idle:
                break
            }
            let link = CADisplayLink(target: displayTarget, selector: #selector(GiliGiliOverlayDisplayTarget.tick(_:)))
            let maxFps = Float(max(60, window?.windowScene?.screen.maximumFramesPerSecond ?? 60))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: maxFps, preferred: maxFps)
            link.add(to: .main, forMode: .common)
            renderSchedule = .displayLink(link)
        } else if nextChange.isFinite {
            cancelSchedule()
            let delayNs = UInt64(max(1_000_000.0, min(60_000_000_000.0, (nextChange - now) * 1_000_000.0)))
            let task = Task { @MainActor [weak self] in
                try? await Task.sleep(nanoseconds: delayNs)
                guard !Task.isCancelled, let self else { return }
                self.renderSchedule = .idle
                self.refresh()
            }
            renderSchedule = .liveTimer(task)
        } else {
            cancelSchedule()
        }
    }

    private func refresh(at framePosition: Double? = nil) {
        if case .live(let state) = layoutState {
            refreshLive(state)
            return
        }
        guard eligible(), case .ready(let layout, let subjectChanges, _) = layoutState else {
            cancelSchedule()
            clearLayers()
            return
        }
        switch clockSource {
        case .detached:
            cancelSchedule()
            clearLayers()
            return
        case .avPlayer:
            break
        case .mpv(let ref):
            guard ref.value != nil else { cancelSchedule(); clearLayers(); return }
        }
        let now = framePosition ?? position()
        lastPosition = now
        nextChange = .infinity
        var cue: GiliGiliOverlayCue?
        var cueIndex: Int?
        if subtitlesEnabled {
            for (index, candidate) in layout.subtitles.enumerated() {
                if candidate.start > now { nextChange = min(nextChange, candidate.start); break }
                if candidate.end <= now { continue }
                nextChange = min(nextChange, candidate.end)
                if cue == nil { cue = candidate; cueIndex = index }
            }
        }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        var subtitleFrame = CGRect.null
        if let cue {
            let picture = layout.picture
            let upper = max(0, controlsTop * bounds.height - picture.minY)
            let lower = max(0, picture.maxY - (1 - controlsBottom) * bounds.height)
            let height = cue.glyph.height
            let y: CGFloat
            if let customPosition {
                y = layout.captionMargin + max(0, picture.height - height - 2 * layout.captionMargin) * customPosition
            } else {
                switch placement {
                case "top": y = picture.height * 0.05 + layout.captionMargin
                case "raised": y = picture.height * 0.78 - height - layout.captionMargin
                default: y = picture.height - max(12, picture.height * 0.04) - height - layout.captionMargin
                }
            }
            subtitleFrame = CGRect(x: picture.midX - cue.glyph.width / 2,
                                   y: picture.minY + max(0, min(picture.height - lower - height, max(y, upper))),
                                   width: cue.glyph.width, height: height)
            if subtitleIndex != cueIndex {
                subtitle?.removeFromSuperlayer()
                let layer = GiliGiliOverlayGlyphLayer(cue.glyph, subtitle: true, scale: preparedScale)
                layer.zPosition = 10_000
                self.layer.addSublayer(layer)
                subtitle = layer
                subtitleIndex = cueIndex
            }
            subtitle?.frame = subtitleFrame
        } else {
            subtitle?.removeFromSuperlayer()
            subtitle = nil
            subtitleIndex = nil
        }
        publishCaption(subtitleFrame, margin: layout.captionMargin)
        var keep: Set<Int> = []
        moving.removeAll(keepingCapacity: true)
        var bytes = 0.0
        if danmakuEnabled {
            for comment in layout.comments {
                if comment.start > now { nextChange = min(nextChange, comment.start); break }
                if comment.end <= now { continue }
                nextChange = min(nextChange, comment.end)
                let frame = comment.frame(now: now)
                // Reserve the whole lane. A moving glyph can cross the
                // subtitle between refreshes without a new boundary event.
                if !subtitleFrame.isNull && frame.minY < subtitleFrame.maxY && frame.maxY > subtitleFrame.minY { continue }
                let cost = Double(comment.glyph.width * comment.glyph.height * preparedScale * preparedScale * 4)
                guard keep.count < 64, bytes + cost <= 16 * 1024 * 1024 else { continue }
                bytes += cost
                keep.insert(comment.id)
                let layer: GiliGiliOverlayGlyphLayer
                if let existing = visible[comment.id] { layer = existing }
                else {
                    layer = GiliGiliOverlayGlyphLayer(comment.glyph, subtitle: false, scale: preparedScale)
                    self.layer.insertSublayer(layer, below: subtitle)
                    visible[comment.id] = layer
                }
                var hidden = false
                if let changes = subjectChanges[comment.id] {
                    for change in changes {
                        if change > now { nextChange = min(nextChange, change); break }
                        hidden.toggle()
                    }
                }
                layer.opacity = hidden ? 0 : layout.opacity
                if !hidden {
                    layer.frame = frame
                    if comment.velocity != 0 { moving.append(comment) }
                }
            }
        }
        for id in Array(visible.keys) where !keep.contains(id) { visible.removeValue(forKey: id)?.removeFromSuperlayer() }
        updateAdvanced(layout: layout, now: now, updateBoundary: true)
        CATransaction.commit()
        schedule(playing: playing)
    }

    private func updateAdvanced(layout: GiliGiliOverlayLayout, now: Double, updateBoundary: Bool) {
        advancedAnimating = false
        guard danmakuEnabled, !layout.advanced.isEmpty, !advancedBatch.isEmpty else {
            for layer in advancedVisible.values { layer.removeFromSuperlayer() }
            advancedVisible.removeAll(keepingCapacity: false)
            return
        }
        advancedBatch[1] = now
        let valid = advancedBatch.withUnsafeMutableBufferPointer { giligili_plan_comments($0.baseAddress, $0.count) }
        guard valid != 0 else { return }
        var keep: Set<Int> = []
        var bytes = 0.0
        for (index, item) in layout.advanced.enumerated() {
            let offset = 6 + index * 26
            let change = advancedBatch[offset + 25]
            if updateBoundary && change >= 0 {
                nextChange = min(nextChange, change)
            }
            guard advancedBatch[offset + 20] != 0 else { continue }
            let w = max(1, item.glyph.width)
            let h = max(1, item.glyph.height)
            let rawW = w * preparedScale
            let rawH = h * preparedScale
            let scaleRatio = min(1, min(4096 / max(rawW, rawH), sqrt(1_048_576 / (rawW * rawH))))
            let layerScale = max(0.25, preparedScale * scaleRatio)
            let cost = Double(w * h * layerScale * layerScale * 4)
            guard keep.count < 64, bytes + cost <= 16 * 1024 * 1024 else { continue }
            bytes += cost
            keep.insert(index)
            let layer: GiliGiliOverlayGlyphLayer
            if let existing = advancedVisible[index] {
                layer = existing
            } else {
                layer = GiliGiliOverlayGlyphLayer(item.glyph, subtitle: false, scale: layerScale)
                layer.anchorPoint = CGPoint(x: item.glyph.insetX / max(1, item.glyph.width),
                                            y: item.glyph.insetY / max(1, item.glyph.height))
                layer.zPosition = CGFloat(index + 1)
                let transform = CGAffineTransform.identity
                    .rotated(by: item.rotateZ * .pi / 180)
                    .scaledBy(x: item.horizontalScale, y: 1)
                layer.transform = CATransform3DMakeAffineTransform(transform)
                self.layer.insertSublayer(layer, below: subtitle)
                advancedVisible[index] = layer
            }
            layer.position = CGPoint(x: CGFloat(advancedBatch[offset + 21]), y: CGFloat(advancedBatch[offset + 22]))
            layer.opacity = Float(advancedBatch[offset + 23])
            if advancedBatch[offset + 24] != 0 { advancedAnimating = true }
        }
        for id in Array(advancedVisible.keys) where !keep.contains(id) {
            advancedVisible.removeValue(forKey: id)?.removeFromSuperlayer()
        }
    }

    fileprivate func frameTick(timestamp: CFTimeInterval) {
        if case .live(let state) = layoutState {
            guard viewDrawable(id: state.id), playing else { refreshLive(state, timestamp: timestamp); return }
            let now = liveClock.sample(timestamp: timestamp, playing: true)
            if now >= nextChange {
                refreshLive(state, timestamp: timestamp)
                return
            }
            lastPosition = now
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            for comment in moving { visible[comment.id]?.frame = comment.frame(now: now) }
            CATransaction.commit()
            return
        }
        guard eligible(), playing, case .ready(let layout, _, _) = layoutState else { refresh(); return }
        let now = position(timestamp: timestamp)
        if now >= nextChange || now < lastPosition - 100 { refresh(at: now); return }
        lastPosition = now
        let wasAnimating = advancedAnimating
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for comment in moving { visible[comment.id]?.frame = comment.frame(now: now) }
        if wasAnimating {
            updateAdvanced(layout: layout, now: now, updateBoundary: false)
        }
        CATransaction.commit()
        if wasAnimating && !advancedAnimating && moving.isEmpty {
            refresh(at: now)
        }
    }

    private func schedule(playing: Bool) {
        guard playing else { cancelSchedule(); return }
        if !moving.isEmpty || advancedAnimating {
            switch renderSchedule {
            case .displayLink:
                return
            case .boundary(let player, let observer, _, _):
                player.removeTimeObserver(observer)
                boundaryRevision += 1
            case .liveTimer(let item):
                item.cancel()
            case .idle:
                break
            }
            let link = CADisplayLink(target: displayTarget, selector: #selector(GiliGiliOverlayDisplayTarget.tick(_:)))
            let maxFps = Float(max(60, window?.windowScene?.screen.maximumFramesPerSecond ?? 60))
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: maxFps, preferred: maxFps)
            link.add(to: .main, forMode: .common)
            renderSchedule = .displayLink(link)
        } else {
            motion.reset()
            if case .displayLink(let link) = renderSchedule {
                link.invalidate()
                renderSchedule = .idle
            }
            guard case .avPlayer(let player, _, _) = clockSource, nextChange.isFinite else {
                cancelSchedule()
                return
            }
            if case .boundary(let boundPlayer, _, let boundTime, _) = renderSchedule,
               boundPlayer === player && boundTime == nextChange {
                return
            }
            cancelSchedule()
            let revision = boundaryRevision
            let ticks = Int64(ceil((nextChange / 1000.0) * 60_000.0))
            let time = CMTime(value: max(0, ticks), timescale: 60_000)
            let observer = player.addBoundaryTimeObserver(forTimes: [NSValue(time: time)], queue: .main) { [weak self] in
                Task { @MainActor in
                    guard let self,
                          case .boundary(let activePlayer, let activeObserver, _, let activeRevision) = self.renderSchedule,
                          activeRevision == revision else { return }
                    activePlayer.removeTimeObserver(activeObserver)
                    self.renderSchedule = .idle
                    self.refresh()
                }
            }
            renderSchedule = .boundary(player: player, observer: observer, time: nextChange, revision: revision)
        }
    }

    private func cancelSchedule() {
        boundaryRevision += 1
        switch renderSchedule {
        case .idle:
            break
        case .displayLink(let link):
            link.invalidate()
        case .boundary(let player, let observer, _, _):
            player.removeTimeObserver(observer)
        case .liveTimer(let item):
            item.cancel()
        }
        renderSchedule = .idle
    }

    private func publishCaption(_ glyph: CGRect, margin: CGFloat) {
        let travel = viewport.picture.height - glyph.height - margin * 2
        guard draggable, !glyph.isNull, travel > 1, let stage = superview,
              stage.bounds.width > 0, stage.bounds.height > 0 else {
            if let hit = lastHit {
                lastHit = nil
                captionBounds?(["id": hit.id])
            }
            return
        }
        let rect = convert(glyph, to: stage).intersection(stage.bounds)
        guard !rect.isEmpty else {
            publishCaption(.null, margin: 0)
            return
        }
        let hit = CaptionHit(id: sessionID,
                             rect: rect.applying(CGAffineTransform(scaleX: 1 / stage.bounds.width, y: 1 / stage.bounds.height)),
                             start: max(0, min(1, (glyph.minY - viewport.picture.minY - margin) / travel)),
                             travel: travel / stage.bounds.height)
        guard hit != lastHit else { return }
        lastHit = hit
        captionBounds?(["id": hit.id, "rect": [hit.rect.minX, hit.rect.minY, hit.rect.maxX, hit.rect.maxY],
                        "start": hit.start, "travel": hit.travel])
    }

    private func clearLayers(resetMotion: Bool = true) {
        if resetMotion { motion.reset() }
        publishCaption(.null, margin: 0)
        for layer in visible.values { layer.removeFromSuperlayer() }
        visible.removeAll(keepingCapacity: false)
        for layer in advancedVisible.values { layer.removeFromSuperlayer() }
        advancedVisible.removeAll(keepingCapacity: false)
        advancedAnimating = false
        moving.removeAll(keepingCapacity: false)
        subtitle?.removeFromSuperlayer()
        subtitle = nil
        subtitleIndex = nil
    }
}

@MainActor
private final class GiliGiliOverlayDisplayTarget: NSObject {
    weak var overlay: GiliGiliVideoOverlay?
    init(_ overlay: GiliGiliVideoOverlay) { self.overlay = overlay }
    @objc func tick(_ link: CADisplayLink) { overlay?.frameTick(timestamp: link.timestamp) }
}

private struct GiliGiliOverlayTextLine {
    let line: CTLine
    let outline: CTLine
    let width: CGFloat
    let ascent: CGFloat
}

private struct GiliGiliOverlayGlyph {
    let lines: [GiliGiliOverlayTextLine]
    let width: CGFloat
    let height: CGFloat
    let lineHeight: CGFloat
    let insetX: CGFloat
    let insetY: CGFloat
    let textWidth: CGFloat
    let textHeight: CGFloat
    let backgroundOpacity: CGFloat
    let hasOutline: Bool
}

private struct GiliGiliOverlayAdvancedComment {
    let rotateZ: CGFloat
    let horizontalScale: CGFloat
    let glyph: GiliGiliOverlayGlyph
}

private struct GiliGiliOverlayComment {
    let id: Int
    let start: Double
    let end: Double
    let y: CGFloat
    let left: CGFloat
    let velocity: CGFloat
    let glyph: GiliGiliOverlayGlyph

    func frame(now: Double) -> CGRect {
        let x = left + CGFloat(now - start) * velocity
        return CGRect(x: x, y: y, width: glyph.width, height: glyph.height)
    }
}

private struct GiliGiliOverlayCue {
    let start: Double
    let end: Double
    let glyph: GiliGiliOverlayGlyph
}

private struct GiliGiliOverlayLayout: @unchecked Sendable {
    let id: Int64
    let opacity: Float
    let comments: [GiliGiliOverlayComment]
    let advanced: [GiliGiliOverlayAdvancedComment]
    let advancedBatch: [Double]
    let subtitles: [GiliGiliOverlayCue]
    let picture: CGRect
    let captionMargin: CGFloat
}

private actor GiliGiliOverlayPreparation {
    private struct Style: Decodable {
        let scale, weight, lineHeight, outline, area, opacity, scrollMs, fixedMs: Int
        let fixedSpeed, massive: Bool
    }

    private struct CaptionStyle: Decodable {
        let weight, outline, opacity, sideMargin, bottomMargin: Int
    }

    private struct Timeline: Decodable {
        let id: Int64
        let danmaku: [Comment]
        let subtitles: [Cue]
        let captionScale: Int
        let captionStyle: CaptionStyle?
        let style: Style?
        enum CodingKeys: CodingKey { case id, danmaku, subtitles, captionScale, captionStyle, style }
        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            id = try values.decode(Int64.self, forKey: .id)
            danmaku = Array(try values.decodeIfPresent([Comment].self, forKey: .danmaku)?.prefix(1056) ?? [])
            subtitles = Array(try values.decodeIfPresent([Cue].self, forKey: .subtitles)?.prefix(400) ?? [])
            style = try values.decodeIfPresent(Style.self, forKey: .style)
            captionScale = try values.decodeIfPresent(Int.self, forKey: .captionScale) ?? 100
            captionStyle = try values.decodeIfPresent(CaptionStyle.self, forKey: .captionStyle)
        }
    }
    private struct TrajectoryPayload: Decodable {
        let kind: String
        let fromX: Double?
        let fromXRel: Bool?
        let fromY: Double?
        let fromYRel: Bool?
        let toX: Double?
        let toXRel: Bool?
        let toY: Double?
        let toYRel: Bool?
        let points: [[Double]]?
    }
    private struct AdvancedPayload: Decodable {
        let durationMs: Int64
        let travelMs: Int64
        let delayMs: Int64
        let alphaStart: Double
        let alphaEnd: Double
        let easeIn: Bool
        let outline: Bool
        let rotateZ: Double
        let horizontalScale: Double
        let fontSize: Int
        let family: String?
        let layerSegment: Int64
        let layerOrder: Int
        let trajectory: TrajectoryPayload
        enum CodingKeys: CodingKey {
            case durationMs, travelMs, delayMs, alphaStart, alphaEnd, easeIn, outline, rotateZ
            case horizontalScale, fontSize, family, layerSegment, layerOrder, trajectory
        }
        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            durationMs = try values.decodeIfPresent(Int64.self, forKey: .durationMs) ?? 0
            travelMs = try values.decodeIfPresent(Int64.self, forKey: .travelMs) ?? 0
            delayMs = try values.decodeIfPresent(Int64.self, forKey: .delayMs) ?? 0
            alphaStart = try values.decodeIfPresent(Double.self, forKey: .alphaStart) ?? 1
            alphaEnd = try values.decodeIfPresent(Double.self, forKey: .alphaEnd) ?? alphaStart
            easeIn = try values.decodeIfPresent(Bool.self, forKey: .easeIn) ?? false
            outline = try values.decodeIfPresent(Bool.self, forKey: .outline) ?? true
            rotateZ = try values.decodeIfPresent(Double.self, forKey: .rotateZ) ?? 0
            horizontalScale = try values.decodeIfPresent(Double.self, forKey: .horizontalScale) ?? 1
            fontSize = try values.decodeIfPresent(Int.self, forKey: .fontSize) ?? 36
            family = try values.decodeIfPresent(String.self, forKey: .family)
            layerSegment = try values.decodeIfPresent(Int64.self, forKey: .layerSegment) ?? 0
            layerOrder = try values.decodeIfPresent(Int.self, forKey: .layerOrder) ?? 0
            trajectory = try values.decodeIfPresent(TrajectoryPayload.self, forKey: .trajectory)
                ?? TrajectoryPayload(kind: "line", fromX: 0, fromXRel: false, fromY: 0, fromYRel: false,
                                     toX: 0, toXRel: false, toY: 0, toYRel: false, points: nil)
        }
    }
    private struct Comment: Decodable {
        let timeMs: Int64
        let text: String
        let mode: String
        let color: UInt32
        let own: Bool
        let advanced: AdvancedPayload?
        enum CodingKeys: CodingKey { case timeMs, text, mode, color, own, advanced }
        init(from decoder: Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            timeMs = max(0, try values.decode(Int64.self, forKey: .timeMs))
            mode = try values.decodeIfPresent(String.self, forKey: .mode) ?? "scroll"
            let rawText = String(try values.decode(String.self, forKey: .text).prefix(240))
            if mode == "advanced" {
                text = rawText.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
            } else {
                text = rawText.replacingOccurrences(of: "\n", with: " ").replacingOccurrences(of: "\r", with: " ")
            }
            own = try values.decodeIfPresent(Bool.self, forKey: .own) ?? false
            color = try values.decodeIfPresent(UInt32.self, forKey: .color) ?? 0xffffff
            advanced = try values.decodeIfPresent(AdvancedPayload.self, forKey: .advanced)
        }
    }
    private struct Cue: Decodable {
        let startMs: Int64
        let endMs: Int64
        let text: String
    }
    private var cachedJSON = ""
    private var cachedTimeline: Timeline?

    func clear() { cachedJSON = ""; cachedTimeline = nil }

    // V4 in apps/mobile/overlay/src/subjects.rs transforms the visible rectangle into source coordinates.
    // Only the comments crossing the subject need a list of opacity changes.
    func occlusions(_ layout: GiliGiliOverlayLayout, key: Int64, crop: GiliGiliVideoViewport) -> [Int: [Double]] {
        let picture = crop.picture
        guard key > 0, !layout.comments.isEmpty, !picture.isEmpty, !Task.isCancelled else { return [:] }
        let header = 10
        var batch = [Double](repeating: 0, count: header + layout.comments.count * 32)
        batch[0] = 4
        batch[1] = Double(key)
        batch[2] = Double(crop.rect.minX)
        batch[3] = Double(crop.rect.minY)
        batch[4] = Double(crop.rect.width)
        batch[5] = Double(crop.rect.height)
        batch[6] = Double(crop.transform.a)
        batch[7] = Double(crop.transform.b)
        batch[8] = Double(crop.transform.c)
        batch[9] = Double(crop.transform.d)
        for (index, item) in layout.comments.enumerated() {
            let offset = header + 32 * index
            batch[offset] = item.start
            batch[offset + 1] = item.end
            batch[offset + 2] = Double((item.left - picture.minX) / picture.width)
            batch[offset + 3] = Double(item.velocity / picture.width)
            batch[offset + 4] = Double(item.glyph.width / picture.width)
            batch[offset + 5] = Double((item.y - picture.minY) / picture.height)
            batch[offset + 6] = Double((item.y + item.glyph.height - picture.minY) / picture.height)
        }
        let valid = batch.withUnsafeMutableBufferPointer { giligili_plan_comments($0.baseAddress, $0.count) }
        guard valid != 0, !Task.isCancelled else { return [:] }
        var result: [Int: [Double]] = [:]
        for (index, item) in layout.comments.enumerated() {
            let offset = header + 32 * index
            let count = Int(batch[offset])
            if count > 0 { result[item.id] = Array(batch[(offset + 1)...(offset + count)]) }
        }
        return result
    }

    func prepare(_ json: String, size: CGSize, picture: CGRect) throws -> GiliGiliOverlayLayout {
        try Task.checkCancellation()
        let timeline: Timeline
        if json == cachedJSON, let cachedTimeline { timeline = cachedTimeline }
        else {
            let decoded = try JSONDecoder().decode(Timeline.self, from: Data(json.utf8))
            try Task.checkCancellation()
            cachedJSON = json
            cachedTimeline = decoded
            timeline = decoded
        }
        let style = timeline.style
        let base = max(22, min(36, size.height / 22))
        let fontSize = base * CGFloat(max(50, min(200, style?.scale ?? 100))) / 100
        let defaultFont = CTFontCreateUIFontForLanguage(.system, fontSize, nil)
            ?? CTFontCreateWithName("Helvetica" as CFString, fontSize, nil)
        let weight: UIFont.Weight
        switch style?.weight ?? 600 {
        case 0..<450: weight = .regular
        case 450..<550: weight = .medium
        case 550..<650: weight = .semibold
        default: weight = .bold
        }
        let traits = [kCTFontWeightTrait as String: weight.rawValue]
        let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontTraitsAttribute as String: traits] as CFDictionary)
        let font = CTFontCreateCopyWithAttributes(defaultFont, fontSize, nil, descriptor)
        let scale = CGFloat(max(80, min(140, timeline.captionScale))) / 100
        let caption = timeline.captionStyle
        let weights: [UIFont.Weight] = [.ultraLight, .thin, .light, .regular, .medium, .semibold, .bold, .heavy, .black]
        let captionWeight = weights[max(1, min(9, (caption?.weight ?? 600) / 100)) - 1]
        let captionTraits = [kCTFontWeightTrait as String: captionWeight.rawValue]
        let captionDescriptor = CTFontDescriptorCreateWithAttributes([kCTFontTraitsAttribute as String: captionTraits] as CFDictionary)
        #if os(tvOS)
        let subtitleBase = max(26, min(40, picture.height / 22))
        #else
        let subtitleBase = max(16, min(28, picture.height / 20))
        #endif
        let subtitleSize = subtitleBase * scale
        let subtitleFont = CTFontCreateCopyWithAttributes(defaultFont, subtitleSize, nil, captionDescriptor)
        let side = CGFloat(max(2, min(20, caption?.sideMargin ?? 5))) / 100
        let margin = picture.height * CGFloat(max(0, min(15, caption?.bottomMargin ?? 0))) / 100
        let background = CGFloat(max(0, min(100, caption?.opacity ?? 35))) / 100
        let outlineSteps = Double(max(0, min(4, caption?.outline ?? 1)))
        let outlineWidth = max(1.2, Double(subtitleSize) * 0.055) * outlineSteps
        let outline = subtitleSize > 0 ? outlineWidth / Double(subtitleSize) * 100.0 : 0.0
        var subtitles: [GiliGiliOverlayCue] = []
        for cue in timeline.subtitles.sorted(by: { $0.startMs < $1.startMs }) {
            try Task.checkCancellation()
            guard cue.endMs > max(0, cue.startMs), !cue.text.isEmpty else { continue }
            let glyph = makeGlyph(String(cue.text.prefix(1000)), font: subtitleFont, color: 0xffffff,
                                  width: picture.width * (1 - 2 * side), multiline: true, stroke: outline, background: background)
            subtitles.append(GiliGiliOverlayCue(start: Double(max(0, cue.startMs)), end: Double(cue.endMs), glyph: glyph))
        }
        let captionTop = subtitles.map(\.glyph.height).max().map {
            picture.maxY - $0 - margin - max(12, picture.height * 0.04)
        } ?? size.height
        let comments = try prepareComments(timeline, font: font, size: size, captionTop: captionTop)
        let opacity = Float(max(0, min(100, style?.opacity ?? 100))) / 100
        let (advanced, advancedBatch) = try prepareAdvanced(timeline, size: size, opacity: opacity)
        return GiliGiliOverlayLayout(id: timeline.id, opacity: opacity, comments: comments, advanced: advanced,
                                    advancedBatch: advancedBatch, subtitles: subtitles, picture: picture, captionMargin: margin)
    }

    private func prepareComments(_ timeline: Timeline, font: CTFont, size: CGSize,
                                 captionTop: CGFloat) throws -> [GiliGiliOverlayComment] {
        let style = timeline.style
        if timeline.danmaku.isEmpty || style?.opacity == 0 { return [] }
        let regular = timeline.danmaku.filter { $0.mode != "advanced" }.prefix(800)
        if regular.isEmpty { return [] }
        let fontSize = CTFontGetSize(font)
        let lane = fontSize * CGFloat(max(10, min(30, style?.lineHeight ?? 16))) / 10
        let area = size.height * CGFloat(max(10, min(100, style?.area ?? 50))) / 100
        let stroke = 7.0 * Double(max(0, min(50, style?.outline ?? 15))) / 15
        // See apps/mobile/overlay for the one-batch-per-window placement contract.
        var batch: [Double] = [1, Double(size.width), Double(max(1, min(area, captionTop))), Double(lane),
            Double(style?.scrollMs ?? 7000), Double(style?.fixedMs ?? 4000),
            style?.fixedSpeed == true ? 1 : 0, style?.massive == true ? 1 : 0]
        batch.reserveCapacity(8 + regular.count * 4)
        var measured: [(start: Double, glyph: GiliGiliOverlayGlyph)] = []
        let ordered = regular.enumerated().sorted {
            ($0.element.timeMs, $0.offset) < ($1.element.timeMs, $1.offset)
        }
        for (_, comment) in ordered {
            try Task.checkCancellation()
            guard !comment.text.isEmpty else { continue }
            let glyph = makeGlyph(comment.text, font: font, color: comment.color,
                                  width: size.width * 1.5, multiline: false, stroke: stroke)
            guard !glyph.lines.isEmpty else { continue }
            let mode: Double
            switch comment.mode {
            case "reverse": mode = 1
            case "top": mode = 2
            case "bottom": mode = 3
            default: mode = 0
            }
            batch[3] = max(batch[3], Double(glyph.height))
            batch.append(Double(comment.timeMs))
            batch.append(Double(glyph.width))
            batch.append(mode)
            batch.append(comment.own ? 1 : 0)
            measured.append((Double(comment.timeMs), glyph))
        }
        try Task.checkCancellation()
        let valid = batch.withUnsafeMutableBufferPointer { giligili_plan_comments($0.baseAddress, $0.count) }
        guard valid != 0 else { return [] }
        var comments: [GiliGiliOverlayComment] = []
        for (index, item) in measured.enumerated() {
            let i = 8 + index * 4
            guard batch[i + 1] >= 0 else { continue }
            comments.append(GiliGiliOverlayComment(id: index, start: item.start, end: item.start + batch[i + 3],
                y: CGFloat(batch[i + 1]), left: CGFloat(batch[i]), velocity: CGFloat(batch[i + 2]), glyph: item.glyph))
        }
        return comments
    }

    private func prepareAdvanced(_ timeline: Timeline, size: CGSize, opacity: Float) throws -> ([GiliGiliOverlayAdvancedComment], [Double]) {
        guard opacity > 0 else { return ([], []) }
        let candidates = timeline.danmaku.enumerated().compactMap { (index, comment) -> (Int, Comment, AdvancedPayload)? in
            guard comment.mode == "advanced", let adv = comment.advanced, !comment.text.isEmpty, adv.durationMs > 0 else { return nil }
            return (index, comment, adv)
        }.sorted { lhs, rhs in
            if lhs.2.layerSegment != rhs.2.layerSegment { return lhs.2.layerSegment < rhs.2.layerSegment }
            if lhs.2.layerOrder != rhs.2.layerOrder { return lhs.2.layerOrder < rhs.2.layerOrder }
            return lhs.0 < rhs.0
        }.prefix(256)
        if candidates.isEmpty { return ([], []) }
        var items: [GiliGiliOverlayAdvancedComment] = []
        var rows: [[Double]] = []
        var pathCoords: [Double] = []
        for (_, comment, adv) in candidates {
            try Task.checkCancellation()
            let fontSize = CGFloat(max(1, min(256, adv.fontSize)))
            let font = advancedFont(family: adv.family, size: fontSize)
            let glyph = makeAdvancedGlyph(comment.text, font: font, color: comment.color, outline: adv.outline)
            guard !glyph.lines.isEmpty else { continue }
            var row = [Double](repeating: 0, count: 26)
            row[0] = Double(comment.timeMs)
            row[1] = Double(max(1, min(60_000, adv.durationMs)))
            row[2] = Double(max(0, min(60_000, adv.delayMs)))
            row[3] = Double(max(0, min(60_000, adv.travelMs)))
            row[4] = adv.alphaStart.isFinite ? max(0, min(1, adv.alphaStart)) : 1
            row[5] = adv.alphaEnd.isFinite ? max(0, min(1, adv.alphaEnd)) : row[4]
            row[6] = adv.easeIn ? 1 : 0
            row[7] = Double(glyph.textWidth)
            row[8] = Double(glyph.textHeight)
            let rotateZ = adv.rotateZ.isFinite ? adv.rotateZ : 0
            let horizontalScale = adv.horizontalScale.isFinite ? adv.horizontalScale : 1
            row[9] = rotateZ
            row[10] = horizontalScale
            if adv.trajectory.kind == "path" {
                guard let points = adv.trajectory.points, !points.isEmpty else { continue }
                let offset = pathCoords.count
                var count = 0
                for pair in points where pathCoords.count / 2 < 4096 {
                    guard pair.count >= 2, pair[0].isFinite, pair[1].isFinite else { continue }
                    pathCoords.append(pair[0])
                    pathCoords.append(pair[1])
                    count += 1
                }
                guard count > 0 else { continue }
                row[11] = 1
                row[12] = Double(offset)
                row[13] = Double(count)
            } else {
                let fx = adv.trajectory.fromX.flatMap { $0.isFinite ? $0 : nil } ?? 0
                let fy = adv.trajectory.fromY.flatMap { $0.isFinite ? $0 : nil } ?? 0
                let tx = adv.trajectory.toX.flatMap { $0.isFinite ? $0 : nil } ?? fx
                let ty = adv.trajectory.toY.flatMap { $0.isFinite ? $0 : nil } ?? fy
                let fxRel = adv.trajectory.fromXRel ?? false
                let fyRel = adv.trajectory.fromYRel ?? false
                let txRel = adv.trajectory.toXRel ?? fxRel
                let tyRel = adv.trajectory.toYRel ?? fyRel
                row[11] = 0
                row[12] = fx
                row[13] = fxRel ? 1 : 0
                row[14] = fy
                row[15] = fyRel ? 1 : 0
                row[16] = tx
                row[17] = txRel ? 1 : 0
                row[18] = ty
                row[19] = tyRel ? 1 : 0
            }
            items.append(GiliGiliOverlayAdvancedComment(rotateZ: CGFloat(rotateZ), horizontalScale: CGFloat(horizontalScale), glyph: glyph))
            rows.append(row)
        }
        guard !rows.isEmpty else { return ([], []) }
        var batch: [Double] = [5, 0, Double(max(1, size.width)), Double(max(1, size.height)), Double(opacity), Double(rows.count)]
        batch.reserveCapacity(6 + rows.count * 26 + pathCoords.count)
        for row in rows { batch.append(contentsOf: row) }
        batch.append(contentsOf: pathCoords)
        return (items, batch)
    }

    private func advancedFont(family: String?, size: CGFloat) -> CTFont {
        let fallbackBase = CTFontCreateUIFontForLanguage(.system, size, nil)
            ?? CTFontCreateWithName("Helvetica" as CFString, size, nil)
        let boldTraits = [kCTFontWeightTrait as String: UIFont.Weight.bold.rawValue]
        let boldDescriptor = CTFontDescriptorCreateWithAttributes([kCTFontTraitsAttribute as String: boldTraits] as CFDictionary)
        let fallback = CTFontCreateCopyWithAttributes(fallbackBase, size, nil, boldDescriptor)
        guard let raw = family?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return fallback
        }
        let candidates: [String]
        switch raw.lowercased() {
        case "simsun", "nsimsun", "宋体":
            candidates = [raw, "Songti SC", "STSong"]
        case "fangsong", "仿宋":
            candidates = [raw, "STFangsong", "Songti SC"]
        case "kaiti", "楷体":
            candidates = [raw, "Kaiti SC", "STKaiti"]
        case "simhei", "黑体", "microsoft yahei", "microsoft yahei ui", "微软雅黑":
            candidates = [raw, "PingFang SC", "Heiti SC"]
        case "monospace", "courier", "courier new", "consolas":
            candidates = [raw, "Menlo", "Courier New"]
        default:
            candidates = [raw]
        }
        for name in candidates {
            let descriptor = CTFontDescriptorCreateWithAttributes([
                kCTFontFamilyNameAttribute as String: name,
                kCTFontTraitsAttribute as String: boldTraits,
            ] as CFDictionary)
            let matched = CTFontCreateWithFontDescriptor(descriptor, size, nil)
            let actual = CTFontCopyFamilyName(matched) as String
            if actual.caseInsensitiveCompare(name) == .orderedSame {
                return matched
            }
        }
        return fallback
    }

    private func makeAdvancedGlyph(_ text: String, font: CTFont, color: UInt32, outline: Bool) -> GiliGiliOverlayGlyph {
        let ink = CGColor(red: CGFloat((color >> 16) & 255) / 255, green: CGFloat((color >> 8) & 255) / 255,
                          blue: CGFloat(color & 255) / 255, alpha: 1)
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): ink,
        ]
        let fontSize = CTFontGetSize(font)
        let luminance = 299 * ((color >> 16) & 255) + 587 * ((color >> 8) & 255) + 114 * (color & 255)
        let halo = luminance < 50_000
        let strokePoints: CGFloat = outline
            ? (halo ? max(1.2, min(1.6, fontSize * 0.05)) : max(1.5, min(3.0, fontSize * 0.08)))
            : 0
        let strokePercent = strokePoints > 0 ? Double(strokePoints / max(1, fontSize) * 100.0) : 0
        var contour = attributes
        contour[NSAttributedString.Key(kCTStrokeColorAttributeName as String)] = CGColor(gray: halo ? 1 : 0, alpha: halo ? 0.75 : 0.90)
        contour[NSAttributedString.Key(kCTStrokeWidthAttributeName as String)] = strokePercent
        let lineHeight = fontSize
        let normalized = text.hasSuffix("\n") ? String(text.dropLast()) : text
        var result: [GiliGiliOverlayTextLine] = []
        var verticalExtra: CGFloat = 0
        for rawLine in normalized.split(separator: "\n", omittingEmptySubsequences: false).prefix(32) {
            let piece = String(rawLine)
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: piece, attributes: attributes) as CFAttributedString)
            let outlineLine = CTLineCreateWithAttributedString(NSAttributedString(string: piece, attributes: contour) as CFAttributedString)
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            let measured = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading))
            verticalExtra = max(verticalExtra, max(0, (ascent + descent - lineHeight) / 2))
            let centeredAscent = (lineHeight + ascent - descent) / 2
            result.append(GiliGiliOverlayTextLine(line: line, outline: outlineLine, width: max(0, measured), ascent: centeredAscent))
        }
        let textWidth = result.map(\.width).max() ?? 0
        let textHeight = lineHeight * CGFloat(max(1, result.count))
        let pad = ceil(max(fontSize * 0.25, strokePoints / 2 + 2) + verticalExtra) + 2
        return GiliGiliOverlayGlyph(lines: result, width: max(1, ceil(textWidth + pad * 2)),
                                    height: max(1, ceil(textHeight + pad * 2)), lineHeight: lineHeight,
                                    insetX: pad, insetY: pad, textWidth: textWidth, textHeight: textHeight,
                                    backgroundOpacity: 0, hasOutline: strokePoints > 0)
    }

    private func makeGlyph(_ text: String, font: CTFont, color: UInt32, width: CGFloat,
                           multiline: Bool, stroke: Double = 7, background: CGFloat = 0) -> GiliGiliOverlayGlyph {
        Self.makeGlyph(text, font: font, color: color, width: width, multiline: multiline, stroke: stroke, background: background)
    }

    nonisolated static func makeGlyph(_ text: String, font: CTFont, color: UInt32, width: CGFloat,
                                      multiline: Bool, stroke: Double = 7, background: CGFloat = 0) -> GiliGiliOverlayGlyph {
        let ink = CGColor(red: CGFloat((color >> 16) & 255) / 255, green: CGFloat((color >> 8) & 255) / 255,
                          blue: CGFloat(color & 255) / 255, alpha: 1)
        let attributes: [NSAttributedString.Key: Any] = [
            NSAttributedString.Key(kCTFontAttributeName as String): font,
            NSAttributedString.Key(kCTForegroundColorAttributeName as String): ink,
        ]
        let luminance = 299 * ((color >> 16) & 255) + 587 * ((color >> 8) & 255) + 114 * (color & 255)
        var contour = attributes
        contour[NSAttributedString.Key(kCTStrokeColorAttributeName as String)] = CGColor(gray: luminance < 72_000 ? 1 : 0, alpha: 0.96)
        contour[NSAttributedString.Key(kCTStrokeWidthAttributeName as String)] = stroke
        let outline = CTTypesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: contour) as CFAttributedString)
        let attributed = NSAttributedString(string: text, attributes: attributes)
        let typesetter = CTTypesetterCreateWithAttributedString(attributed as CFAttributedString)
        var rawLines: [(line: CTLine, outline: CTLine, width: CGFloat, ascent: CGFloat, descent: CGFloat)] = []
        var offset = 0
        repeat {
            let count = multiline ? CTTypesetterSuggestLineBreak(typesetter, offset, Double(width)) : attributed.length
            if count <= 0 { break }
            func makeLine(_ setter: CTTypesetter, _ style: [NSAttributedString.Key: Any]) -> CTLine {
                let line = CTTypesetterCreateLine(setter, CFRange(location: offset, length: count))
                if multiline || CTLineGetTypographicBounds(line, nil, nil, nil) <= Double(width) { return line }
                let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: style) as CFAttributedString)
                return CTLineCreateTruncatedLine(line, Double(width), .end, token) ?? line
            }
            let line = makeLine(typesetter, attributes)
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            let measured = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading))
            rawLines.append((line: line, outline: makeLine(outline, contour), width: min(width, max(1, measured)), ascent: ascent, descent: descent))
            offset += count
        } while multiline && offset < attributed.length && rawLines.count < 3
        let fontSize = CTFontGetSize(font)
        let lineHeight: CGFloat
        let insetX: CGFloat
        let insetY: CGFloat
        let result: [GiliGiliOverlayTextLine]
        if multiline {
            let maxGlyphHeight = rawLines.map { $0.ascent + $0.descent }.max() ?? 0
            lineHeight = max(ceil(fontSize * 1.24), ceil(maxGlyphHeight))
            let strokePoints = stroke > 0 ? fontSize * CGFloat(stroke) / 100 : 0
            insetX = max(8, ceil(strokePoints / 2) + 4)
            insetY = max(3, ceil(strokePoints / 2) + 1)
            result = rawLines.map {
                GiliGiliOverlayTextLine(line: $0.line, outline: $0.outline, width: $0.width,
                                        ascent: (lineHeight + $0.ascent - $0.descent) / 2)
            }
        } else {
            lineHeight = ceil(fontSize * 1.35)
            insetX = 8
            insetY = 4
            result = rawLines.map {
                GiliGiliOverlayTextLine(line: $0.line, outline: $0.outline, width: $0.width, ascent: $0.ascent)
            }
        }
        let textWidth = result.map(\.width).max() ?? 1
        let textHeight = lineHeight * CGFloat(max(1, result.count))
        return GiliGiliOverlayGlyph(lines: result, width: ceil(textWidth + insetX * 2),
                               height: textHeight + insetY * 2, lineHeight: lineHeight,
                               insetX: insetX, insetY: insetY, textWidth: textWidth, textHeight: textHeight,
                               backgroundOpacity: background, hasOutline: stroke > 0)
    }
}

private final class GiliGiliOverlayGlyphLayer: CALayer {
    private let glyph: GiliGiliOverlayGlyph?
    private let subtitle: Bool

    init(_ glyph: GiliGiliOverlayGlyph, subtitle: Bool, scale: CGFloat) {
        self.glyph = glyph
        self.subtitle = subtitle
        super.init()
        contentsScale = scale
        drawsAsynchronously = true
        bounds = CGRect(x: 0, y: 0, width: glyph.width, height: glyph.height)
        setNeedsDisplay()
    }
    override init(layer: Any) {
        let original = layer as? GiliGiliOverlayGlyphLayer
        glyph = original?.glyph
        subtitle = original?.subtitle ?? false
        super.init(layer: layer)
    }
    required init?(coder: NSCoder) { nil }

    override func draw(in context: CGContext) {
        guard let glyph else { return }
        context.setShouldAntialias(true)
        if subtitle && glyph.backgroundOpacity > 0 {
            context.setFillColor(CGColor(gray: 0, alpha: glyph.backgroundOpacity))
            context.addPath(CGPath(roundedRect: bounds, cornerWidth: 4, cornerHeight: 4, transform: nil))
            context.fillPath()
        }
        context.textMatrix = .identity
        context.translateBy(x: 0, y: bounds.height)
        context.scaleBy(x: 1, y: -1)
        for (index, line) in glyph.lines.enumerated() {
            // A single negative stroke width overpaints narrow CJK stems.
            // Draw the contour first, then refill at the exact same baseline.
            let point = CGPoint(x: subtitle ? (glyph.width - line.width) / 2 : glyph.insetX,
                                y: bounds.height - glyph.insetY - line.ascent - CGFloat(index) * glyph.lineHeight)
            context.setLineJoin(.round)
            context.setLineCap(.round)
            context.textPosition = point
            if glyph.hasOutline { CTLineDraw(line.outline, context) }
            context.textPosition = point
            CTLineDraw(line.line, context)
        }
    }
}
