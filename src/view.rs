//! Convert the same report used by --once and the snapshot into Slint models.
//! Models stay on the event loop. No UI handles are sent to the scanner.
use crate::{
    Budget, Dashboard, Day, Metric, MonthRow, Preferences, Report, Summary, UsageRow,
    model::{Providers, SOURCES, Source},
    settings::{Changes, Settings},
};
use chrono::NaiveDate;
use serde_json::Value;
use slint::{ModelRc, SharedString as Text, VecModel};

fn list<T: Clone + 'static>(items: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.into_iter().collect::<Vec<_>>()))
}
fn rows(data: &Value) -> &[Value] {
    data.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_default()
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn usd(n: f64) -> String {
    format!("${n:.2}")
}
fn tokens(v: &Value) -> String {
    let n = num(v);
    if n >= 1_000_000. {
        format!("{:.2}M", n / 1_000_000.)
    } else if n >= 1_000. {
        format!("{:.1}K", n / 1_000.)
    } else {
        format!("{n:.0}")
    }
}
fn count(v: &Value) -> String {
    let digits = v.as_u64().unwrap_or_default().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn quantity(v: &Value, unit: &str) -> String {
    format!("{} {unit}{}", count(v), if v == 1 { "" } else { "s" })
}

fn metrics(data: &Value) -> ModelRc<Metric> {
    let day = &data["target_day"];
    let history: Vec<_> = rows(&data["daily_trend"])
        .iter()
        .take_while(|d| string(&d["date"]) <= string(&data["target_date"]))
        .collect();
    let cache = num(&day["cache_read_tokens"]);
    let hit = (cache * 100. / (cache + num(&day["input_tokens"])).max(1.)).round();
    let mut output = vec![];
    for (key, unit) in [
        ("thinking_tokens", "thinking"),
        ("cache_write_tokens", "cache writes"),
    ] {
        if num(&day[key]) > 0. {
            output.push(format!("{} {unit}", tokens(&day[key])));
        }
    }
    let date = label_date(string(&day["date"]));
    let date = if is_today(data) {
        format!("Today · {date}")
    } else {
        date
    };
    let fields = [
        ("Estimated cost", "est_usd", usd(num(&day["est_usd"])), date),
        (
            "API calls",
            "calls",
            count(&day["calls"]),
            quantity(&day["conversations"], "session"),
        ),
        (
            "Input tokens",
            "input_tokens",
            tokens(&day["input_tokens"]),
            format!("{} cached · {hit}% hit", tokens(&day["cache_read_tokens"])),
        ),
        (
            "Output tokens",
            "output_tokens",
            tokens(&day["output_tokens"]),
            if output.is_empty() {
                "Generated tokens".into()
            } else {
                output.join(" · ")
            },
        ),
    ];
    list(fields.into_iter().map(|(title, key, value, note)| {
        let peak = history.iter().map(|r| num(&r[key])).fold(0., f64::max);
        let mut metric = Metric {
            title: title.into(),
            value: value.into(),
            note: note.into(),
            trend: list(history.iter().map(|r| {
                if peak > 0. {
                    (num(&r[key]) / peak) as f32
                } else {
                    0.
                }
            })),
            ..Default::default()
        };
        if let Some(prev) = history.iter().rev().nth(1) {
            let old = num(&prev[key]);
            let diff = num(&day[key]) - old;
            metric.direction = if diff > 0. {
                1
            } else if diff < 0. {
                -1
            } else {
                0
            };
            metric.delta = if old > 0. {
                format!("{}%", (100. * diff.abs() / old).round()).into()
            } else if diff > 0. {
                "New".into()
            } else {
                "0%".into()
            };
        }
        metric
    }))
}

fn budgets(data: &Value, sources: &[Source]) -> ModelRc<Budget> {
    let warn = rows(&data["alert_thresholds"])
        .iter()
        .map(num)
        .filter(|&x| x < 1.)
        .fold(0., f64::max);
    list(sources.iter().map(|p| {
        let cap = num(&data["budgets"][p.key()]);
        let spent = num(&data["target_sources"][p.key()]["est_usd"]);
        if cap <= 0. {
            return Budget {
                source: p.label().into(),
                amount: format!("{} spent", usd(spent)).into(),
                balance: "Unlimited".into(),
                percent: "".into(),
                used: 0.,
                warning: false,
            };
        }
        let ratio = spent / cap;
        Budget {
            source: p.label().into(),
            amount: format!("{} of {}", usd(spent), usd(cap)).into(),
            balance: format!(
                "{} {}",
                usd((cap - spent).abs()),
                if spent > cap { "over" } else { "left" }
            )
            .into(),
            percent: format!("{}%", (100. * ratio + 1e-9).floor()).into(),
            used: ratio as f32,
            warning: warn > 0. && ratio >= warn,
        }
    }))
}

fn month_name(month: &Value, fmt: &str) -> Text {
    NaiveDate::parse_from_str(&format!("{}-01", string(&month["month"])), "%Y-%m-%d")
        .map(|d| d.format(fmt).to_string().into())
        .unwrap_or_default()
}

fn months(report: &mut Report, months: &[Value], sources: &[Source]) {
    let Some(month) = months.first() else { return };
    let mut keys: Vec<_> = sources.iter().map(|p| (p.key(), p.label())).collect();
    if sources.len() > 1 {
        keys.push(("total", "Total"));
    }
    report.month = month_name(month, "%B %Y");
    report.month_headings = list(keys.iter().map(|(_, label)| Text::from(*label)));
    let caps = sources
        .iter()
        .map(|p| num(&month["budget"][p.key()]))
        .collect::<Vec<_>>();
    let partial = caps.iter().any(|&c| c > 0.);
    let limit = if caps.iter().all(|&c| c > 0.) {
        caps.iter().sum()
    } else {
        0.
    };
    let key = keys.last().unwrap().0;
    let spent = num(&month["spent"][key]);
    let forecast = num(&month["projected"][key]);
    let live = month["in_progress"] == true;
    let over = live && limit > 0. && forecast > limit;
    let days = num(&month["days_in_month"]);
    let elapsed = num(&month["days_elapsed"]);
    let left = (days - elapsed) as u32;
    let exceeded = limit > 0. && spent > limit;
    report.summary = list([
        Summary {
            title: if live { "Current spend" } else { "Month total" }.into(),
            value: usd(spent).into(),
            danger: false,
            note: if !live {
                "Final spend".into()
            } else {
                match left {
                    0 => "Last day".into(),
                    1 => "1 day left".into(),
                    n => format!("{n} days left").into(),
                }
            },
        },
        Summary {
            title: "Projected spend".into(),
            danger: over,
            value: if live {
                usd(forecast).into()
            } else {
                "—".into()
            },
            note: if over {
                format!("{} over budget", usd(forecast - limit)).into()
            } else if live {
                "At current pace".into()
            } else {
                "No forecast".into()
            },
        },
        Summary {
            title: if exceeded {
                "Over budget"
            } else {
                "Remaining budget"
            }
            .into(),
            danger: exceeded,
            value: if limit > 0. {
                usd((limit - spent).abs()).into()
            } else if partial {
                "No total limit".into()
            } else {
                "No limit".into()
            },
            note: if limit > 0. {
                format!("of {}", usd(limit)).into()
            } else if partial {
                "Some providers uncapped".into()
            } else {
                "No monthly cap set".into()
            },
        },
    ]);
    if limit > 0. {
        report.used = (spent / limit) as f32;
        report.pace = format!("{}% used", (100. * spent / limit).floor()).into();
        report.elapsed = if live { (elapsed / days) as f32 } else { -1. };
    }
    report.history = list(
        months
            .iter()
            .filter(|m| m["in_progress"] == true || num(&m["spent"]["total"]) > 0.)
            .map(|m| {
                let mut notes = vec![];
                let mut warnings = vec![];
                for &(key, _) in &keys {
                    let cap = if key == "total" {
                        limit
                    } else {
                        num(&m["budget"][key])
                    };
                    let projected = num(&m["projected"][key]);
                    warnings.push(cap > 0. && projected > cap);
                    let suffix = if cap > 0. {
                        format!(" / {}", usd(cap))
                    } else {
                        String::new()
                    };
                    notes.push(if m["in_progress"] == true {
                        Text::from(format!("Projected {}{suffix}", usd(projected)))
                    } else {
                        Text::default()
                    });
                }
                MonthRow {
                    title: month_name(m, "%b %Y"),
                    notes: list(notes),
                    warnings: list(warnings),
                    amounts: list(
                        keys.iter()
                            .map(|&(k, _)| Text::from(usd(num(&m["spent"][k])))),
                    ),
                }
            }),
    );
}

fn label_date(date: &str) -> String {
    date.parse::<NaiveDate>()
        .map(|d| d.format("%b %-d, %Y").to_string())
        .unwrap_or_default()
}
fn is_today(data: &Value) -> bool {
    string(&data["generated_at"]).starts_with(string(&data["target_date"]))
}

fn table(records: &[Value], sessions: bool) -> ModelRc<UsageRow> {
    list(records.iter().map(|r| {
        let source = if r["source"] == "claude" {
            Source::Claude
        } else {
            Source::Antigravity
        };
        let unknown = r["known_rate"] == false;
        let name = if sessions {
            string(&r["label"]).to_owned()
        } else {
            format!(
                "{}{}",
                string(&r["model"]),
                if unknown { " · no rate" } else { "" }
            )
        };
        UsageRow {
            source: source.label().into(),
            id: string(&r["conversation_id"]).into(),
            name: name.into(),
            time: string(&r["last_activity"]).into(),
            unknown,
            calls: count(&r["calls"]).into(),
            input: tokens(&r["input_tokens"]).into(),
            cache: tokens(&r["cache_read_tokens"]).into(),
            output: tokens(&r["output_tokens"]).into(),
            cost: usd(num(&r["est_usd"])).into(),
            ..Default::default()
        }
    }))
}

pub fn report(data: &Value) -> Report {
    let day = &data["target_day"];
    let trend = rows(&data["daily_trend"]);
    let sources: Vec<_> = SOURCES
        .into_iter()
        .filter(|p| data["source_filter"] == "all" || data["source_filter"] == p.key())
        .collect();
    let peak = trend.iter().map(|r| num(&r["est_usd"])).fold(0., f64::max);
    let step = if peak >= 3. {
        (peak / 3.).ceil()
    } else {
        (peak * 100. / 3.).ceil() / 100.
    };
    let max = if step > 0. { step * 3. } else { 1. };
    let mut result = Report {
        date: label_date(string(&data["target_date"])).into(),
        today: is_today(data),
        updated: string(&data["generated_at"])
            .get(11..16)
            .unwrap_or_default()
            .into(),
        metrics: metrics(data),
        budgets: budgets(data, &sources),
        compact_counts: format!(
            "{} · {} output tokens",
            quantity(&day["calls"], "call"),
            tokens(&day["output_tokens"])
        )
        .into(),
        models: table(rows(&data["by_model"]), false),
        sessions: table(rows(&data["top_conversations"]), true),
        period: format!(
            "{} over {} days",
            usd(num(&data["period_totals"]["est_usd"])),
            trend.len()
        )
        .into(),
        empty_chart: !trend.iter().any(|r| num(&r["calls"]) > 0.),
        scale: list((0..4).rev().map(|n| {
            let val = step * n as f64;
            if step == 0. {
                Text::default()
            } else if step < 1. {
                usd(val).into()
            } else {
                format!("${val:.0}").into()
            }
        })),
        days: list(trend.iter().map(|r| {
            let date = string(&r["date"]);
            let parts = sources
                .iter()
                .map(|p| format!("{} {}", p.label(), usd(num(&r[format!("{}_usd", p.key())]))))
                .collect::<Vec<_>>();
            let total = num(&r["est_usd"]);
            let agy = num(&r["antigravity_usd"]).min(total);
            Day {
                date: date.into(),
                label: date.get(5..).unwrap_or_default().into(),
                tip: format!(
                    "{} · {} · {}\n{}",
                    label_date(date),
                    usd(total),
                    quantity(&r["calls"], "call"),
                    parts.join(" · ")
                )
                .into(),
                agy: (agy / max) as f32,
                claude: ((total - agy) / max) as f32,
                selected: date == string(&data["target_date"]),
            }
        })),
        ..Default::default()
    };
    if day["calls"] == 0 {
        let name = if sources.len() == 1 {
            format!("{} ", sources[0].label())
        } else {
            String::new()
        };
        result.empty = format!("No {name}calls recorded for {}.", result.date).into();
    }
    let unknown = rows(&data["unknown_rate_models"]);
    if !unknown.is_empty() {
        result.unknown = format!(
            "Using default rates for {}",
            unknown.iter().map(string).collect::<Vec<_>>().join(", ")
        )
        .into();
    }
    months(&mut result, rows(&data["months"]), &sources);
    result
}

pub fn render(ui: &Dashboard, data: &Value, detail: Option<(&str, &Value)>) {
    use slint::Model;
    let result = report(data);
    ui.set_agy_series(list(result.days.iter().map(|d| d.agy)));
    ui.set_claude_series(list(result.days.iter().map(|d| d.claude)));
    ui.set_report(result);
    if let Some((name, info)) = detail {
        ui.set_detail_title(
            format!(
                "{name} · {} · {}",
                quantity(&info["calls"], "call"),
                usd(num(&info["total_usd"]))
            )
            .into(),
        );
        ui.set_detail_rows(list(rows(&info["rows"]).iter().map(|r| UsageRow {
            name: string(&r["model"]).into(),
            time: string(&r["hour"]).into(),
            calls: count(&r["calls"]).into(),
            input: tokens(&r["in_tok"]).into(),
            cache: tokens(&r["cache_read_tok"]).into(),
            output: tokens(&r["out_tok"]).into(),
            writes: tokens(&r["cache_write_tok"]).into(),
            thinking: tokens(&r["think_tok"]).into(),
            cost: usd(num(&r["usd"])).into(),
            ..Default::default()
        })));
    }
}

pub fn preferences(settings: &Settings, startup: bool) -> Preferences {
    // Zero means unlimited, so it is shown as an empty field.
    let limit = |n: f64| {
        if n > 0. {
            Text::from(n.to_string())
        } else {
            Text::default()
        }
    };
    Preferences {
        agy: limit(settings.budgets.antigravity),
        claude: limit(settings.budgets.claude),
        monthly_agy: limit(settings.monthly_budgets.antigravity),
        monthly_claude: limit(settings.monthly_budgets.claude),
        thresholds: settings
            .alert_thresholds
            .iter()
            .map(|t| ((t * 1000000.).round() / 10000.).to_string())
            .collect::<Vec<_>>()
            .join(", ")
            .into(),
        notify: settings.daily_notifications,
        startup,
    }
}

pub fn changes(p: Preferences, was_enabled: bool) -> Result<Changes, String> {
    let amount = |s: &str| {
        s.trim()
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| "Enter a valid budget.".to_string())
    };
    // Blank means no limit for both daily and monthly budgets.
    let limit = |s: &str| {
        if s.trim().is_empty() {
            Ok(0.)
        } else {
            amount(s)
        }
    };
    let thresholds = if p.thresholds.trim().is_empty() {
        None
    } else {
        let values: Vec<_> = p
            .thresholds
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<f64>().unwrap_or(f64::NAN) / 100.)
            .collect();
        if values.is_empty() || values.len() > 10 || values.iter().any(|&v| !(v > 0. && v <= 10.)) {
            return Err("Use percentages between 0 and 1000, e.g. 80, 100.".into());
        }
        Some(values)
    };
    Ok(Changes {
        budgets: Providers {
            antigravity: limit(&p.agy)?,
            claude: limit(&p.claude)?,
        },
        monthly_budgets: Providers {
            antigravity: limit(&p.monthly_agy)?,
            claude: limit(&p.monthly_claude)?,
        },
        daily_notifications: p.notify,
        alert_thresholds: thresholds,
        autostart: (p.startup != was_enabled).then_some(p.startup),
    })
}

// Draw each curve as one continuous stroke at its actual logical size. Each
// coordinate comes from a numeric report field, never from a user label.
pub fn curve(
    values: ModelRc<f32>,
    tint: slint::Color,
    width: f32,
    height: f32,
    inset: f32,
) -> slint::Image {
    use slint::Model;
    use std::fmt::Write;
    let n = values.row_count();
    if n < 2 || width <= 2. * inset || height <= 2. {
        return slint::Image::default();
    }
    let right = width - inset;
    let ink = format!("#{:02x}{:02x}{:02x}", tint.red(), tint.green(), tint.blue());
    let mut points = String::new();
    for (i, v) in values.iter().enumerate() {
        let x = inset + (width - 2. * inset) * i as f32 / (n - 1) as f32;
        let y = 1. + (height - 2.) * (1. - v.clamp(0., 1.));
        let _ = write!(points, "{x:.2},{y:.2} ");
    }
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
        <defs><linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">
        <stop stop-color="{ink}" stop-opacity=".28"/><stop offset="1" stop-color="{ink}" stop-opacity="0"/>
        </linearGradient></defs>
        <polygon points="{inset},{height} {points}{right},{height}" fill="url(#fade)"/>
        <polyline points="{points}" stroke="{ink}" stroke-width="1.8" stroke-linejoin="round" fill="none"/>
    </svg>"##
    );
    slint::Image::load_from_svg_data(svg.as_bytes()).unwrap_or_default()
}
