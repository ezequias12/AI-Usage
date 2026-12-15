//! Render visible fields only. The standalone report never embeds raw JSON or scripts.
use crate::{Day, Report, view};
use base64::prelude::*;
use serde_json::Value;
use slint::Model;
use std::fmt::Write;

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn curve(values: impl ExactSizeIterator<Item = f32>, class: &str) -> String {
    let mut points = String::new();
    let width = values.len().saturating_sub(1).max(1) as f32;
    for (i, y) in values.enumerate() {
        write!(
            points,
            "{:.2},{:.2} ",
            i as f32 * 100. / width,
            100. * (1. - y.clamp(0., 1.))
        )
        .unwrap();
    }
    format!(
        r#"<svg viewBox="0 0 100 100" preserveAspectRatio="none" class="{class}" aria-hidden="true">
        <polygon points="0,100 {points}100,100"/><polyline points="{points}" vector-effect="non-scaling-stroke"/></svg>"#
    )
}

fn chart(out: &mut String, report: &Report, data: &Value, days: usize) {
    let offset = report.days.row_count().saturating_sub(days);
    let rows: Vec<Day> = report.days.iter().skip(offset).collect();
    let values: Vec<_> = data["daily_trend"]
        .as_array()
        .into_iter()
        .flatten()
        .skip(offset)
        .filter_map(|row| row["est_usd"].as_f64())
        .collect();
    let total: f64 = values.iter().sum();
    let max = values.into_iter().fold(0., f64::max);
    let peak = rows.iter().map(|r| r.agy + r.claude).fold(0., f32::max);
    let scale = if peak > 0. { 1. / peak } else { 1. };
    let agy = curve(rows.iter().map(|r| r.agy * scale), "agy");
    let claude = curve(rows.iter().map(|r| r.claude * scale), "claude");
    write!(
        out,
        r#"<div class="period p{days}"><p><b>&#36;{total:.2}</b> over {days} days
        <span class="key"><i class="agy">● Antigravity</i> <i class="claude">● Claude</i></span></p>
        <div class="plot" role="group" aria-label="Daily spend for {days} days">
        <div class="scale"><span>&#36;{max:.2}</span><span>&#36;{:.2}</span><span>&#36;{:.2}</span><span>&#36;0</span></div>
        <div class="areas" style="inset-inline:{:.3}%">{agy}{claude}</div>"#,
        max * 2. / 3.,
        max / 3.,
        50. / days as f32
    )
    .unwrap();
    for (i, row) in rows.iter().enumerate() {
        let checked = if row.selected { " checked" } else { "" };
        let date = if days == 30 && i % 3 != 0 && !row.selected {
            ""
        } else {
            row.label.as_str()
        };
        let tip = escape(&row.tip);
        write!(out, r#"<label class="bar-col"><input type="radio" name="day{days}" aria-label="{tip}"{checked}>
            <span class="claude" style="height:{:.3}%"></span><span class="agy" style="height:{:.3}%"></span>
            <small>{date}</small><em>{tip}</em></label>"#, row.claude * scale * 100., row.agy * scale * 100.).unwrap();
    }
    out.push_str("</div></div>");
}

fn tables(out: &mut String, report: &Report, data: &Value) {
    if !report.empty.is_empty() {
        write!(out, "<section>{}</section>", escape(&report.empty)).unwrap();
        return;
    }
    out.push_str(r#"<div class="tables"><section><h2>By model</h2><table>
        <thead><tr><th>Source</th><th>Model</th><th>Calls</th><th>In</th><th>Cache</th><th>Out</th><th>USD</th></tr></thead><tbody>"#);
    for row in report.models.iter() {
        write!(out, r#"<tr><td class="{}">{}</td><td class="model-name">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>"#,
            row.source, row.source, escape(&row.name), row.calls, row.input, row.cache, row.output, row.cost).unwrap();
    }
    out.push_str(r#"</tbody></table></section><section><h2>Top sessions</h2><table>
        <thead><tr><th>Source</th><th>Session</th><th>Last</th><th>Calls</th><th>In / Cache</th><th>USD</th></tr></thead><tbody>"#);
    for (index, row) in report.sessions.iter().enumerate() {
        let models = data["top_conversations"][index]["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(escape)
            .collect::<Vec<_>>()
            .join(" · ");
        let label = escape(&row.name);
        write!(out, r#"<tr><td class="{source}">{source}</td><td>
            <button popovertarget="session{index}" popovertargetaction="show">{label}</button>
            <section popover id="session{index}">
            <button class="close" popovertarget="session{index}" popovertargetaction="hide" aria-label="Close">×</button>
            <h2>{label}</h2><p>{source} · {time} · {calls} calls · {cost}</p>{models}</section></td>
            <td>{time}</td><td>{calls}</td><td>{} / {}</td><td>{cost}</td></tr>"#,
            row.input, row.cache, source=row.source, time=row.time, calls=row.calls, cost=row.cost).unwrap();
    }
    out.push_str("</tbody></table></section></div>");
}

fn monthly(out: &mut String, report: &Report) {
    write!(
        out,
        r#"<section><h2>Monthly overview <small>{}</small></h2><div class="summary">"#,
        report.month
    )
    .unwrap();
    for s in report.summary.iter() {
        let class = if s.danger { "danger" } else { "" };
        write!(
            out,
            r#"<div><small>{}</small><strong class="{class}">{}</strong><small>{}</small></div>"#,
            s.title, s.value, s.note
        )
        .unwrap();
    }
    out.push_str(
        "</div><details><summary>Monthly breakdown</summary><table><thead><tr><th>Month</th>",
    );
    for name in report.month_headings.iter() {
        write!(out, "<th>{name}</th>").unwrap();
    }
    out.push_str("</tr></thead><tbody>");
    for row in report.history.iter() {
        write!(out, "<tr><td>{}</td>", row.title).unwrap();
        for (amount, note) in row.amounts.iter().zip(row.notes.iter()) {
            write!(out, "<td>{amount}<small>{note}</small></td>").unwrap();
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table></details></section>");
}

pub fn snapshot(data: &Value) -> String {
    let report = view::report(data);
    let style = include_str!("../ui/snapshot.css");
    let geist = BASE64_STANDARD.encode(include_bytes!("../ui/fonts/geist.woff2"));
    let mono = BASE64_STANDARD.encode(include_bytes!("../ui/fonts/geist-mono.woff2"));
    let mut out = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; font-src data:; base-uri 'none'; form-action 'none'">
        <meta name="viewport" content="width=device-width,initial-scale=1"><title>AI Usage · {}</title>
        <style>@font-face{{font-family:Geist;src:url(data:font/woff2;base64,{geist})}}
        @font-face{{font-family:Mono;src:url(data:font/woff2;base64,{mono})}}{style}</style></head>
        <body><main><header><h1>AI Usage</h1><span>Offline report · {} · {}</span></header>"#,
        report.date, report.date, report.updated
    );
    if !report.unknown.is_empty() {
        write!(out, r#"<p class="warn">{}</p>"#, escape(&report.unknown)).unwrap();
    }
    out.push_str(r#"<div class="metrics">"#);
    for metric in report.metrics.iter() {
        let trend = curve(metric.trend.iter(), "spark");
        let arrow = match metric.direction.cmp(&0) {
            std::cmp::Ordering::Greater => "↗",
            std::cmp::Ordering::Less => "↘",
            std::cmp::Ordering::Equal => "",
        };
        write!(out, r#"<section><h2>{}</h2>{trend}<strong>{}</strong><small><i>{arrow} {}</i> {}</small></section>"#,
               metric.title, metric.value, metric.delta, metric.note).unwrap();
    }
    out.push_str(
        r#"</div><div class="activity"><section class="chart"><header><h2>Daily spend</h2>
        <div class="controls"><label><input type="radio" name="mode" checked>Bars</label>
        <label><input type="radio" name="mode" id="area">Area</label></div>
        <div class="controls"><label><input type="radio" name="days" id="d7">7d</label>
        <label><input type="radio" name="days" id="d14" checked>14d</label>
        <label><input type="radio" name="days" id="d30">30d</label></div></header>"#,
    );
    for days in [7, 14, 30] {
        chart(&mut out, &report, data, days);
    }
    out.push_str(r#"</section><section class="budgets"><h2>Daily budgets</h2>"#);
    for b in report.budgets.iter() {
        let color = if b.used >= 1. {
            "danger"
        } else if b.warning {
            "warn"
        } else if b.source == "Claude" {
            "claude"
        } else {
            "agy"
        };
        write!(out, r#"<div class="{color}"><b>{}</b><i>{}</i>
            <div class="track"><div style="width:{:.2}%"></div></div><small><span>{}</span><span>{}</span></small></div>"#,
            b.source, b.percent, b.used.clamp(0., 1.) * 100., b.amount, b.balance).unwrap();
    }
    out.push_str("</section></div>");
    monthly(&mut out, &report);
    tables(&mut out, &report, data);
    out.push_str(
        "<footer>Estimated costs in USD · Private offline report</footer></main></body></html>",
    );
    out
}
