use super::{DETAIL_LABEL, METHOD, Page, PageKind, Panel, Table, html};
use std::fmt::Write;

pub(super) fn render(page: &Page<'_>) -> String {
    let mut out = format!("# {}\n\n{}\n\n", escape(&page.title), escape(&page.environment_line()));
    if page.kind != PageKind::Single && !page.cards.is_empty() {
        for (index, card) in &page.cards {
            let panel = &page.panels[*index];
            let qualifier = if page.kind == PageKind::Suite {
                format!("{} · {}", panel.title, card.target)
            } else {
                card.target.clone()
            };
            let delta = card
                .comparison
                .as_ref()
                .map_or_else(String::new, |change| format!(" · {}", escape(change)));
            let _ = writeln!(
                out,
                "- {} · {} **{}**{delta}",
                escape(&qualifier),
                escape(card.label),
                escape(&card.value)
            );
        }
        out.push('\n');
    }
    notes(&mut out, "共用口径", &page.shared_scope);
    for (index, panel) in page.panels.iter().enumerate() {
        if page.panel_heading(index) {
            let _ = writeln!(out, "## {}\n", escape(&panel.title));
            if page.kind == PageKind::Suite
                && let Some(link) = panel.columns[0].input.scene_link()
            {
                let _ = writeln!(out, "[单场报告]({link})\n");
            }
            let line = panel.environment.without(&page.environment);
            if !line.is_empty() {
                let _ = writeln!(out, "{}\n", escape(&line));
            }
        }
        table(&mut out, &panel.core_table());
        notes(&mut out, "口径与边界", &panel.scope);
        if let Some(evidence) = super::danmaku::table(panel) {
            out.push_str("**弹幕与蒙版逐轮核验**\n\n");
            table(&mut out, &evidence);
        }
        details(&mut out, panel);
    }
    let _ = writeln!(out, "{METHOD}");
    out
}

fn notes(out: &mut String, label: &str, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    let _ = writeln!(out, "**{label}**\n");
    for note in notes {
        let _ = writeln!(out, "- {}", escape(note));
    }
    out.push('\n');
}

fn table(out: &mut String, table: &Table) {
    if table.rows.is_empty() {
        out.push_str("暂无可用指标。\n\n");
        return;
    }
    let _ = writeln!(
        out,
        "| {} |",
        table
            .headers
            .iter()
            .map(|label| escape(label))
            .collect::<Vec<_>>()
            .join(" | ")
    );
    let _ = writeln!(out, "| --- |{}", " ---: |".repeat(table.headers.len().saturating_sub(1)));
    for row in &table.rows {
        let _ = write!(out, "| {} |", escape(&row.label));
        for cell in &row.values {
            if let Some(link) = &cell.link {
                let _ = write!(out, " [{}]({link})", escape(&cell.text));
            } else {
                let _ = write!(out, " {}", escape(&cell.text));
            }
            if let Some(relative) = &cell.relative {
                let _ = write!(out, " {}", escape(relative));
            }
            out.push_str(" |");
        }
        out.push('\n');
    }
    out.push('\n');
}

fn details(out: &mut String, panel: &Panel<'_>) {
    let _ = writeln!(out, "<details>\n<summary>{DETAIL_LABEL}</summary>\n");
    for column in panel.sources() {
        let label = column.version.map_or("原始结果", |_| column.label());
        let path = column.input.source();
        let _ = writeln!(
            out,
            "{label} [<code>{}</code>]({})\n",
            html::escape(&path),
            super::paths::href(&path)
        );
        let _ = writeln!(out, "{}\n", escape(super::scope::cache_summary(column.input.result)));
    }
    let rounds = panel.rounds();
    if !rounds.is_empty() {
        out.push_str("**逐轮汇总**\n\n");
        table(out, &panel.round_table(&rounds));
    }
    if let Some(deltas) = panel.comparison_deltas() {
        out.push_str("**候选相对基准的变化**\n\n");
        table(out, &deltas);
    }
    for item in panel.secondary() {
        let _ = writeln!(out, "**{}**\n", escape(&item.label));
        table(out, &item.table);
    }
    for round in rounds {
        if round.warmup.is_some() || round.run.playback.is_some() || round.run.online.is_some() {
            let _ = writeln!(
                out,
                "<details><summary>{}</summary>\n<pre>{}</pre>\n</details>\n",
                html::escape(&round.label()),
                html::escape(&round.evidence())
            );
        }
    }
    out.push_str("</details>\n\n");
}

fn escape(value: &str) -> String {
    let value = html::escape(value);
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '\n' | '\r' => out.push(' '),
            '\\' | '`' | '*' | '_' | '[' | ']' | '|' | '#' | '~' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}
