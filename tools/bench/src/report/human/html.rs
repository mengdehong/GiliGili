use super::{DETAIL_LABEL, METHOD, Page, PageKind, Panel, Table, svg};
use std::fmt::Write;

pub(super) fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(super) fn render(page: &Page<'_>) -> String {
    let mut out = String::new();
    let title = escape(&page.title);
    let _ = write!(
        out,
        "<!doctype html>\n<html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'\"><title>{title}</title><style>{}</style></head><body><main><header class=\"masthead\"><h1>{title}</h1><p class=\"meta\">{}</p></header>\n",
        include_str!("report.css"),
        escape(&page.environment_line())
    );
    if !page.cards.is_empty() {
        out.push_str("<div class=\"kpis\" aria-label=\"关键指标\">");
        for (index, card) in &page.cards {
            let class = card.tone.class();
            let role = if page.kind == PageKind::Suite {
                page.panels[*index].title.as_str()
            } else {
                card.target.as_str()
            };
            let role = escape(role);
            let qualifier = match (page.kind, page.panels.len()) {
                (PageKind::Suite, _) | (PageKind::Comparison, 2..) => {
                    format!("<a href=\"#scene-{}\">{role}</a>", index + 1)
                }
                _ => role,
            };
            let _ = write!(
                out,
                "<div class=\"kpi {class}\"><div class=\"kpi-context\">{qualifier}</div><div class=\"kpi-label\">{}</div><div class=\"kpi-value\">{}</div>",
                escape(card.label),
                escape(&card.value)
            );
            if let Some(delta) = &card.comparison {
                let _ = write!(out, "<div class=\"kpi-delta\">{}</div>", escape(delta));
            }
            out.push_str("</div>");
        }
        out.push_str("</div>\n");
    }
    if page.panel_heading(0) {
        out.push_str("<nav class=\"scene-nav\" aria-label=\"场景目录\">");
        for (index, panel) in page.panels.iter().enumerate() {
            let number = index + 1;
            let _ = write!(
                out,
                "<a href=\"#scene-{number}\"><span>{number:02}</span>{}</a>",
                escape(&panel.title)
            );
        }
        out.push_str("</nav>\n");
    }
    notes(&mut out, &page.shared_scope, "共用口径");
    for (index, panel) in page.panels.iter().enumerate() {
        let number = index + 1;
        let _ = writeln!(out, "<section class=\"scene\" id=\"scene-{number}\">");
        if page.panel_heading(index) {
            let env = panel.environment.without(&page.environment);
            let meta = [
                if page.kind == PageKind::Suite {
                    panel.targets()
                } else {
                    String::new()
                },
                env,
            ]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
            let _ = write!(
                out,
                "<header class=\"scene-heading\"><span class=\"index\" aria-hidden=\"true\">{number:02}</span><div><h2>{}</h2>",
                escape(&panel.title)
            );
            if !meta.is_empty() {
                let _ = write!(out, "<p class=\"meta\">{}</p>", escape(&meta));
            }
            if page.kind == PageKind::Suite
                && let Some(link) = panel.columns[0].input.scene_link()
            {
                let _ = write!(out, "<a href=\"{link}\">单场报告</a>");
            }
            out.push_str("</div></header>");
        }
        if !panel.charts.is_empty() {
            out.push_str("<div class=\"surface plots\" aria-label=\"图表\">");
            for &spec in &panel.charts {
                svg::chart(&mut out, panel, spec);
            }
            out.push_str("</div>\n");
        }
        let base = panel
            .columns
            .first()
            .map(|column| svg::tone(column.target()).class())
            .unwrap_or("blue");
        let _ = write!(
            out,
            "<div class=\"surface core {base}\"><h{}>核心指标</h{}>",
            if page.panel_heading(index) { 3 } else { 2 },
            if page.panel_heading(index) { 3 } else { 2 }
        );
        table(&mut out, &panel.core_table(), true);
        out.push_str("</div>\n");
        notes(&mut out, &panel.scope, "口径与边界");
        if let Some(evidence) = super::danmaku::table(panel) {
            out.push_str("<div class=\"surface core\"><h3>弹幕与蒙版逐轮核验</h3>");
            table(&mut out, &evidence, false);
            out.push_str("</div>");
        }
        details(&mut out, panel);
        out.push_str("</section>\n");
    }
    let _ = writeln!(out, "<footer>{METHOD}</footer></main></body></html>");
    out
}

fn notes(out: &mut String, notes: &[String], label: &str) {
    if notes.is_empty() {
        return;
    }
    let _ = write!(
        out,
        "<aside class=\"scope\" aria-label=\"{label}\"><strong>{label}</strong><ul>"
    );
    for note in notes {
        let _ = write!(out, "<li>{}</li>", escape(note));
    }
    out.push_str("</ul></aside>\n");
}

fn table(out: &mut String, table: &Table, baseline: bool) {
    if table.rows.is_empty() {
        out.push_str("<p class=\"empty\">暂无可用指标。</p>");
        return;
    }
    let base = if baseline { " class=\"baseline\"" } else { "" };
    out.push_str("<div class=\"table-scroll\"><table><thead><tr>");
    for (index, label) in table.headers.iter().enumerate() {
        let style = if index == 1 { base } else { "" };
        let _ = write!(out, "<th scope=\"col\"{style}>{}</th>", escape(label));
    }
    out.push_str("</tr></thead><tbody>");
    for row in &table.rows {
        let _ = write!(out, "<tr><th scope=\"row\">{}</th>", escape(&row.label));
        for (index, cell) in row.values.iter().enumerate() {
            let style = if index == 0 { base } else { "" };
            let _ = write!(out, "<td{style}>");
            if let Some(link) = &cell.link {
                let _ = write!(out, "<a href=\"{link}\">{}</a>", escape(&cell.text));
            } else {
                out.push_str(&escape(&cell.text));
            }
            if let Some(relative) = &cell.relative {
                let _ = write!(out, "<span class=\"relative\">{}</span>", escape(relative));
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></div>");
}

fn details(out: &mut String, panel: &Panel<'_>) {
    let _ = write!(
        out,
        "<details class=\"surface details\"><summary>{DETAIL_LABEL}</summary><div class=\"detail-body\">"
    );
    for column in panel.sources() {
        let label = column.version.map_or("原始结果", |_| column.label());
        let path = column.input.source();
        let _ = write!(
            out,
            "<p>{label} <a href=\"{}\"><code>{}</code></a></p>",
            super::paths::href(&path),
            escape(&path)
        );
        let _ = write!(
            out,
            "<p class=\"meta\">{}</p>",
            escape(super::scope::cache_summary(column.input.result))
        );
    }
    let rounds = panel.rounds();
    if !rounds.is_empty() {
        out.push_str("<h3>逐轮汇总</h3>");
        table(out, &panel.round_table(&rounds), false);
    }
    if let Some(deltas) = panel.comparison_deltas() {
        out.push_str("<h3>候选相对基准的变化</h3>");
        table(out, &deltas, false);
    }
    for item in panel.secondary() {
        let _ = write!(out, "<h3>{}</h3>", escape(&item.label));
        table(out, &item.table, false);
    }
    if !rounds.is_empty() {
        out.push_str("<h3>逐轮采集证据</h3>");
        for round in rounds {
            let _ = write!(
                out,
                "<details class=\"evidence\"><summary>{}</summary><pre>{}</pre></details>",
                escape(&round.label()),
                escape(&round.evidence())
            );
        }
    }
    out.push_str("</div></details>\n");
}
