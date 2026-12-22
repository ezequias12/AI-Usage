//! Exercise the same paths and JSON shapes the desktop reads, in a fresh user profile.
use crate::{
    lang,
    model::Source,
    monitor,
    report::{self, Range},
    scanner::Index,
    settings::{Language, Settings},
    snapshot,
};
use chrono::{Days, Local, TimeZone};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

fn row(id: &str, out: u64) -> Value {
    let today = Local::now().date_naive();
    let local = Local
        .from_local_datetime(&today.and_hms_opt(12, 15, 0).unwrap())
        .single()
        .unwrap();
    json!({
        "type":"assistant","timestamp":local.to_rfc3339(),"sessionId":"session123","requestId":id,
        "effort":"high","message":{"model":"claude-opus-5-5","usage":{
            "input_tokens":10,"output_tokens":out,"cache_creation_input_tokens":120,
            "cache_creation":{"ephemeral_1h_input_tokens":30},"cache_read_input_tokens":200,
            "output_tokens_details":{"thinking_tokens":43}
        }}
    })
}

fn write(path: &Path, data: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn streamed_chunks_resumes_and_new_requests() {
    let tmp = tempfile::tempdir().unwrap();
    let mut index = Index::new(tmp.path());
    let day = Local::now().date_naive();
    let projects = tmp.path().join(".claude/projects");
    let file = projects.join("C-test-Usage/s/subagents/agent.jsonl");
    write(&file, &format!("{}\n", row("abc", 1)));
    write(
        &projects.join("Z-copy/other.jsonl"),
        &format!("{}\n", row("abc", 2)),
    );
    let first = index.scan(day, day, None).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].tokens.output, 1);
    let mut log = fs::OpenOptions::new().append(true).open(&file).unwrap();
    writeln!(log, "{}\n{}", row("abc", 20), row("xyz", 30)).unwrap();
    for _ in 0..2 {
        let events = index.scan(day, day, None).unwrap();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].tokens.output, 20);
        assert_eq!(events[0].tokens.write_hour, 30);
        assert_eq!(events[0].label, "Usage:sessio");
        let detail = report::session(&events, day, Source::Claude, "session123");
        assert_eq!(detail["calls"], 2);
        assert_eq!(detail["rows"][0]["model"], "claude-opus-5-5 (high)");
        assert_eq!(detail["rows"][0]["out_tok"], 50);
        assert_eq!(detail["rows"][0]["hour"], "12:00");
        assert_eq!(detail["rows"][0]["think_tok"], 86);
    }
}

#[test]
fn partial_lines_rewrites_deletes_and_fallback_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let mut index = Index::new(tmp.path());
    let day = Local::now().date_naive();
    let file = tmp.path().join(".claude/projects/project/session.jsonl");
    let data = row("", 123).to_string();
    write(&file, &format!("bad\n{}\n{}", data, &data[..25]));
    assert_eq!(index.scan(day, day, None).unwrap().len(), 1);
    let mut log = fs::OpenOptions::new().append(true).open(&file).unwrap();
    writeln!(log, "{}", &data[25..]).unwrap();
    drop(log);
    assert_eq!(index.scan(day, day, None).unwrap().len(), 2);
    write(&file, &row("replacement", 5).to_string());
    let events = index.scan(day, day, None).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tokens.output, 5);
    fs::remove_file(file).unwrap();
    assert!(index.scan(day, day, None).unwrap().is_empty());
}

#[test]
fn reporting_matches_dashboard_contract_and_daily_tray() {
    let tmp = tempfile::tempdir().unwrap();
    let mut index = Index::new(tmp.path());
    let now = Local::now();
    let day = now.date_naive();
    let file = tmp
        .path()
        .join(".gemini/antigravity/brain/abcdefgh-123/.system_generated/logs/transcript.jsonl");
    let agy = json!({"type":"PLANNER_RESPONSE","created_at":now.to_rfc3339(),"input_tokens":1_000_000,
        "model":"gemini-hydrogen","thinking":"é你好足🚀五六七"});
    write(&file, &agy.to_string());
    let claude = tmp.path().join(".claude/projects/P/session.jsonl");
    let mut other = row("other", 1_000_000);
    other["message"]["model"] = json!("unknown");
    let mut historical = row("earlier", 1_000_000);
    historical["timestamp"] = json!((now - Days::new(15)).to_rfc3339());
    write(&claude, &format!("{other}\n{historical}\n"));
    let mut settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    settings.monthly_budgets.claude = 100.;
    let range = Range::new(now, 14, None, None).unwrap();
    let events = index.scan(range.scan_start, day, None).unwrap();
    let data = range.usage(&events, &settings);
    assert_eq!(data["target_day"]["calls"], 2);
    assert_eq!(data["target_day"]["est_usd"], 21.5);
    assert_eq!(data["period_totals"]["calls"], 2);
    assert_eq!(data["target_sources"]["antigravity"]["thinking_tokens"], 2);
    assert_eq!(data["daily_trend"].as_array().unwrap().len(), 14);
    assert_eq!(data["by_model"][0]["known_rate"], false);
    assert_eq!(
        data["unknown_rate_models"],
        json!(["claude:unknown (high)"])
    );
    assert_eq!(data["top_conversations"][1]["label"], "abcdefgh");
    assert_eq!(data["months"][0]["budget"]["claude"], 100.);
    assert_eq!(data["months"][0]["in_progress"], true);
    assert_eq!(data["months"][1]["in_progress"], false);
    let total: f64 = data["months"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["spent"]["total"].as_f64().unwrap())
        .sum();
    assert_eq!(total, 41.5);
    let filtered = index.scan(day, day, Some(Source::Antigravity)).unwrap();
    assert_eq!(filtered.len(), 1);
    let (reading, messages) =
        monitor::poll(&mut index, &settings, &mut monitor::Alerts::default()).unwrap();
    assert_eq!(reading.status, monitor::Status::Over);
    assert_eq!(messages.len(), 2);
    assert_eq!(
        (reading.spent.antigravity, reading.spent.claude),
        (1.5, 20.)
    );
    assert_eq!(reading.used(), Some(2.));
    assert_eq!(reading.days.len(), 7);
    assert_eq!(reading.days[6], (day, reading.spent.clone()));
}

#[test]
fn month_boundary_and_leap_year() {
    let local = Local.with_ymd_and_hms(2024, 2, 10, 12, 0, 0).unwrap();
    let range = Range::new(local, 7, None, None).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    let data = range.usage(&[], &settings);
    assert_eq!(data["months"][0]["days_in_month"], 29);
    assert_eq!(data["months"][0]["days_elapsed"], 10);
    assert_eq!(data["months"][2]["month"], "2023-12");
    assert_eq!(data["daily_trend"].as_array().unwrap().len(), 7);
    assert_eq!(data["target_day"]["calls"], 0);
}

#[test]
fn offline_export_is_inert_and_omits_private_fields() {
    let tmp = tempfile::tempdir().unwrap();
    let day = Local::now();
    let range = Range::new(day, 30, None, None).unwrap();
    let mut event = row("private-request", 123);
    event["message"]["model"] = json!("opus </script><script>bad()</script>");
    event["message"]["content"] = json!("private-prompt");
    event["sessionId"] = json!("session-private-suffix");
    write(
        &tmp.path().join(".claude/projects/P/log.jsonl"),
        &event.to_string(),
    );
    let mut index = Index::new(tmp.path());
    let events = index.scan(range.scan_start, range.end, None).unwrap();
    let settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    let html = snapshot(&range.usage(&events, &settings), settings.theme);
    assert!(html.contains("default-src 'none'"));
    assert!(html.contains("&lt;script&gt;bad()&lt;/script&gt;"));
    for secret in [
        "<script",
        "private-request",
        "private-prompt",
        "private-suffix",
    ] {
        assert!(!html.contains(secret), "{secret}");
    }
}

#[test]
fn oversized_records_are_skipped_without_losing_the_next_line() {
    let tmp = tempfile::tempdir().unwrap();
    let day = Local::now().date_naive();
    let mut index = Index::new(tmp.path());
    let mut huge = row("huge", 99);
    huge["extra"] = json!("x".repeat(8 * 1024 * 1024));
    write(
        &tmp.path().join(".claude/projects/P/log.jsonl"),
        &format!("{huge}\n{}\n", row("ok", 123)),
    );
    let events = index.scan(day, day, None).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].tokens.output, 123);
}

#[test]
fn oversized_settings_are_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("config.json");
    let data = format!("{}{{}}", " ".repeat(256 * 1024));
    write(&path, &data);
    assert!(Settings::load(&path).is_err());
    assert!(crate::settings::set_refresh_seconds(&path, 5).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), data);
}

#[test]
fn native_cards_keep_cache_and_output_separate_and_flag_uncapped_totals() {
    use slint::Model;
    lang::set(Language::En);
    let tmp = tempfile::tempdir().unwrap();
    let mut settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    settings.monthly_budgets.claude = 12.;
    settings.budgets.claude = 4.5;
    let mut today = row("a", 100_000);
    today["message"]["usage"]["cache_read_input_tokens"] = json!(15_000_000);
    let mut yesterday = row("b", 50_000);
    yesterday["timestamp"] = json!((Local::now() - Days::new(1)).to_rfc3339());
    write(
        &tmp.path().join(".claude/projects/P/session.jsonl"),
        &format!("{today}\n{yesterday}\n"),
    );
    let mut index = Index::new(tmp.path());
    let mut query = crate::worker::Query::default();
    let report = crate::view::report(&query.load(&mut index, &settings).unwrap().report);
    let cards: Vec<_> = report.metrics.iter().collect();
    assert_eq!(cards.len(), 4);
    assert_eq!(cards[1].value, "1");
    assert_eq!(cards[2].value, "10");
    assert_eq!(cards[2].note, "15.00M cached · 100% hit");
    assert_eq!(cards[3].value, "100.0K");
    assert_eq!(cards[3].delta, "100%");
    assert_eq!(report.summary.row_data(2).unwrap().value, "No total limit");
    assert!(report.pace.is_empty());
    assert!(report.budgets.row_data(1).unwrap().used > 1.);
    query.source = Some(Source::Claude);
    let claude = crate::view::report(&query.load(&mut index, &settings).unwrap().report);
    assert_eq!(claude.budgets.row_count(), 1);
    assert_eq!(claude.summary.row_data(2).unwrap().note, "of $12.00");
    assert!(!claude.pace.is_empty());
    query.source = Some(Source::Antigravity);
    query.days = 7;
    let empty = crate::view::report(&query.load(&mut index, &settings).unwrap().report);
    assert!(empty.empty_chart);
    assert!(empty.empty.starts_with("No Antigravity calls"));
    assert_eq!(empty.days.row_count(), 7);
    assert_eq!(empty.sessions.row_count(), 0);
}

#[test]
fn native_monthly_projections_use_current_pace_and_finished_months_have_no_forecast() {
    use slint::Model;
    lang::set(Language::En);
    let tmp = tempfile::tempdir().unwrap();
    let settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    let now = Local.with_ymd_and_hms(2026, 4, 15, 12, 0, 0).unwrap();
    let range = Range::new(now, 30, None, None).unwrap();
    let mut data = range.usage(&[], &settings);
    let month = &mut data["months"][0];
    month["spent"]["total"] = json!(100);
    month["budget"] = json!({"antigravity":60,"claude":120});
    month["projected"]["total"] = json!(200);
    let report = crate::view::report(&data);
    assert_eq!(report.elapsed, 0.5);
    assert_eq!(report.summary.row_data(1).unwrap().value, "$200.00");
    assert!(report.summary.row_data(1).unwrap().danger);
    assert_eq!(report.summary.row_data(2).unwrap().value, "$80.00");
    data["months"][0]["in_progress"] = json!(false);
    let finished = crate::view::report(&data);
    assert_eq!(finished.summary.row_data(1).unwrap().note, "No forecast");
    assert_eq!(finished.elapsed, -1.);
}

#[test]
fn unlimited_daily_budget_never_warns_and_is_labeled() {
    use slint::Model;
    lang::set(Language::En);
    let tmp = tempfile::tempdir().unwrap();
    let mut index = Index::new(tmp.path());
    let now = Local::now();
    let day = now.date_naive();
    write(
        &tmp.path().join(".claude/projects/P/session.jsonl"),
        &format!("{}\n", row("a", 1_000_000)),
    );
    let mut settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    settings.budgets.claude = 0.;
    let (reading, messages) =
        monitor::poll(&mut index, &settings, &mut monitor::Alerts::default()).unwrap();
    assert_eq!(reading.status, monitor::Status::Ok);
    assert!(messages.is_empty());
    assert_eq!(reading.used(), Some(0.));
    assert!(reading.line(Source::Claude).ends_with("· no limit"));
    let range = Range::new(now, 14, None, None).unwrap();
    let events = index.scan(range.scan_start, day, None).unwrap();
    let report = crate::view::report(&range.usage(&events, &settings));
    let claude = report.budgets.row_data(1).unwrap();
    assert_eq!(claude.balance, "Unlimited");
    assert_eq!(claude.used, 0.);
    assert!(!claude.warning);
}

#[test]
fn antigravity_scans_app_cli_and_orca_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let mut index = Index::new(tmp.path());
    let now = Local::now();
    let day = now.date_naive();
    let agy = json!({"type":"PLANNER_RESPONSE","created_at":now.to_rfc3339(),"input_tokens":1_000_000,
        "model":"gemini-4-hydrogen-medium"});
    for rel in [
        ".gemini/antigravity/brain/app-sess/.system_generated/logs/transcript.jsonl",
        ".gemini/antigravity-cli/brain/cli-sess/.system_generated/logs/transcript.jsonl",
        "AppData/Roaming/orca/agy-sessions/ws1/brain/orca-sess/.system_generated/logs/transcript.jsonl",
    ] {
        write(&tmp.path().join(rel), &agy.to_string());
    }
    let events = index.scan(day, day, Some(Source::Antigravity)).unwrap();
    assert_eq!(events.len(), 3);
    let sessions: Vec<&str> = events.iter().map(|e| e.session.as_str()).collect();
    assert!(sessions.contains(&"app-sess"));
    assert!(sessions.contains(&"cli-sess"));
    assert!(sessions.contains(&"orca-sess"));
}

#[test]
fn a_provider_that_is_off_disappears_from_totals_tray_and_export() {
    use slint::Model;
    let tmp = tempfile::tempdir().unwrap();
    let now = Local::now();
    let agy = json!({"type":"PLANNER_RESPONSE","created_at":now.to_rfc3339(),"input_tokens":1_000_000,
        "model":"gemini-hydrogen"});
    write(
        &tmp.path()
            .join(".gemini/antigravity/brain/s/.system_generated/logs/transcript.jsonl"),
        &agy.to_string(),
    );
    write(
        &tmp.path().join(".claude/projects/P/session.jsonl"),
        &row("a", 1_000_000).to_string(),
    );
    let mut index = Index::new(tmp.path());
    let mut settings = Settings::load(&tmp.path().join("config.json")).unwrap();
    let mut read = |settings: &Settings| {
        let (reading, messages) =
            monitor::poll(&mut index, settings, &mut monitor::Alerts::default()).unwrap();
        // The filter still names the provider that was just turned off.
        let query = crate::worker::Query {
            source: Some(Source::Antigravity),
            ..Default::default()
        };
        (
            reading,
            messages,
            query.load(&mut index, settings).unwrap().report,
        )
    };
    let (both, _, _) = read(&settings);
    assert!(both.spent.antigravity > 0. && both.spent.claude > 0.);
    settings.providers.antigravity = false;
    let (reading, messages, data) = read(&settings);
    assert_eq!(reading.spent.antigravity, 0.);
    assert_eq!(reading.spent.claude, both.spent.claude);
    assert_eq!(messages.len(), 2);
    assert!(messages[1].contains("Claude superó su límite diario"));
    assert_eq!(data["source_filter"], "claude");
    assert_eq!(data["daily_budget_usd"], 10.);
    let report = crate::view::report(&data);
    assert_eq!(report.budgets.row_count(), 1);
    assert_eq!(report.budgets.row_data(0).unwrap().source, "Claude");
    let html = snapshot(&data, settings.theme);
    assert!(html.contains("Costo estimado") && !html.contains("● Antigravity"));
    settings.providers.antigravity = true;
    assert_eq!(read(&settings).0.spent, both.spent);
}
