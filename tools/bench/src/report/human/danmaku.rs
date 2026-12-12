use super::{Cell, Panel, Table, TableRow};
use crate::danmaku_mask::{MaskVerification, Snapshot};

pub(super) fn table(panel: &Panel<'_>) -> Option<Table> {
    let rows = panel
        .rounds()
        .into_iter()
        .filter_map(|round| {
            let p = round.run.online.as_ref()?;
            let evidence = p.danmaku_mask.as_ref()?;
            let window = match (p.video_start_secs, p.video_end_secs) {
                (Some(start), Some(end)) => format!("{start:.2}–{end:.2} s"),
                _ => "—".into(),
            };
            let size = p
                .video_width
                .zip(p.video_height)
                .map_or_else(|| "—".into(), |(w, h)| format!("{w}×{h}"));
            let image = evidence
                .steady_screenshot
                .as_ref()
                .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
                .map(|path| round.column.input.artifact(path));
            let dm = [&evidence.before, &evidence.middle, &evidence.after]
                .map(|snapshot| toggle(snapshot.danmaku_enabled))
                .join(" / ");
            let mask = [&evidence.before, &evidence.middle, &evidence.after]
                .map(|snapshot| toggle(snapshot.smart_mask_enabled))
                .join(" / ");
            Some(TableRow {
                label: round.label(),
                values: vec![
                    Cell::new(dm),
                    Cell::new({
                        let middle = evidence.rendering.as_ref().map_or_else(
                            || activity(&evidence.middle),
                            |data| {
                                format!(
                                    "稳态均值 {:.1} 条 · 峰值 {} 条 · 遮罩命中 {:.1}%（{}/{} 帧）",
                                    data.rendered_mean,
                                    data.rendered_peak,
                                    data.mask_hit_ratio * 100.0,
                                    data.mask_hit_frames,
                                    data.frames
                                )
                            },
                        );
                        let delta = evidence
                            .before
                            .cumulative_danmaku_exposures
                            .zip(evidence.after.cumulative_danmaku_exposures)
                            .and_then(|(start, end)| end.checked_sub(start));
                        delta.map_or(middle.clone(), |count| format!("{middle} · 全段曝光 +{count}"))
                    }),
                    Cell::new(mask),
                    Cell::new(evidence.mask_status().label().into()),
                    Cell::new(size),
                    Cell::new(window),
                    image.map_or_else(Cell::missing, |text| Cell {
                        link: Some(super::paths::href(&text)),
                        text,
                        relative: None,
                    }),
                ],
            })
        })
        .collect::<Vec<_>>();
    (!rows.is_empty()).then(|| Table {
        headers: [
            "轮次",
            "弹幕 开始/中段/末尾",
            "弹幕渲染证据",
            "蒙版开关 开始/中段/末尾",
            "生效核验",
            "解码尺寸",
            "媒体时钟",
            "稳态截图",
        ]
        .map(str::to_owned)
        .to_vec(),
        rows,
    })
}

fn activity(snapshot: &Snapshot) -> String {
    snapshot.active_danmaku_nodes.map_or_else(
        || {
            if snapshot.canvas_danmaku_visible {
                "Canvas 可见，数量未知".into()
            } else {
                snapshot
                    .evidence_source
                    .as_ref()
                    .map_or_else(|| "—".into(), |_| "见截图或逐轮证据".into())
            }
        },
        |count| format!("{count} 个可见节点"),
    )
}

fn toggle(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "开",
        Some(false) => "关",
        None => "未知",
    }
}

pub(super) fn statuses(panel: &Panel<'_>) -> Option<String> {
    let states = panel
        .columns
        .iter()
        .filter_map(|column| {
            let mut all = column
                .runs()
                .filter_map(|run| run.online.as_ref()?.danmaku_mask.as_ref())
                .map(|evidence| evidence.mask_status());
            let first = all.next()?;
            let label = if all.all(|status| status == first) {
                first.label()
            } else {
                "各轮不一致"
            };
            Some(format!("{} {label}", column.label()))
        })
        .collect::<Vec<_>>();
    (!states.is_empty()).then(|| format!("防挡蒙版核验 · {}", states.join(" / ")))
}

pub(super) fn comparable(panel: &Panel<'_>, other: usize) -> bool {
    let status = |index: usize| {
        let column = panel.columns[index];
        let mut states = column
            .runs()
            .filter(|run| super::failure(run).is_none())
            .filter_map(|run| Some(run.online.as_ref()?.danmaku_mask.as_ref()?.mask_status()));
        let first = states.next()?;
        states.all(|status| status == first).then_some(first)
    };
    matches!(
        (status(0), status(other)),
        (Some(MaskVerification::Verified), Some(MaskVerification::Verified))
            | (Some(MaskVerification::Inactive), Some(MaskVerification::Inactive))
    )
}
