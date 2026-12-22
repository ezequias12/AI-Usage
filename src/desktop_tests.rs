use super::*;
use slint::{
    LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::mpsc::{self, Receiver},
};

fn query(rx: &Receiver<Request>) -> (u64, Query) {
    match rx.try_recv().unwrap() {
        Request::Report(id, q) => (id, q),
        _ => panic!("Expected a dashboard request"),
    }
}

fn click(ui: &Dashboard, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerMoved { position },
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        ui.window().dispatch_event(event);
    }
}

fn init() -> (tempfile::TempDir, Dashboard, Receiver<Request>) {
    i_slint_backend_testing::init_no_event_loop();
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut app = App::new(dir.path().join("config.json"), tx);
    app.show(false).unwrap();
    let ui = app.window.as_ref().unwrap().clone_strong();
    ui.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(1280., 880.),
    });
    APP.set(Some(app));
    (dir, ui, rx)
}

#[test]
fn native_toolbar_dispatches_clicks_and_switches_chart_without_fetching() {
    let (_dir, ui, rx) = init();
    let (id, q) = query(&rx);
    on_ui(|app| {
        app.render(
            id,
            q.load(
                &mut Index::new(_dir.path()),
                &Settings::load(&app.config).unwrap(),
            ),
        )
    });
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    ui.on_action(move |action| sink.borrow_mut().push(action.to_string()));
    for x in [948., 1016., 1101., 1159., 1195., 1230.] {
        click(&ui, x, 38.);
    }
    assert_eq!(
        *seen.borrow(),
        [
            "refresh", "settings", "compact", "minimize", "maximize", "close"
        ]
    );
    click(&ui, 645., 265.);
    assert!(ui.get_area());
    assert!(rx.try_recv().is_err());
    click(&ui, 794., 265.);
    assert_eq!(query(&rx).1.days, 30);
    click(&ui, 590., 38.);
    assert_eq!(query(&rx).1.source, Some(Source::Claude));
    APP.set(None);
}

#[test]
fn double_selection_is_idempotent_and_out_of_order_results_are_discarded() {
    let (dir, ui, rx) = init();
    let _ = query(&rx);
    let project = dir.path().join(".claude/projects/P");
    std::fs::create_dir_all(&project).unwrap();
    let log = serde_json::json!({"type":"assistant","timestamp":Local::now().to_rfc3339(),
        "sessionId":"second","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5000}}});
    std::fs::write(project.join("log.jsonl"), log.to_string()).unwrap();
    let mut index = Index::new(dir.path());
    let settings = Settings::load(&dir.path().join("config.json")).unwrap();
    ui.invoke_session("Claude".into(), "first".into());
    let (stale, _) = query(&rx);
    for _ in 0..2 {
        ui.invoke_session("Claude".into(), "second".into());
    }
    let (current, q) = query(&rx);
    assert!(rx.try_recv().is_err());
    on_ui(|app| {
        app.render(current, q.load(&mut index, &settings));
        app.render(stale, Err("stale".into()));
        app.load();
    });
    assert_eq!(ui.get_selection(), "Claude/second");
    assert_eq!(ui.get_detail_rows().row_count(), 1);
    assert!(ui.get_error().is_empty());
    assert_eq!(query(&rx).1, q);
    let day = Local::now().date_naive().pred_opt().unwrap();
    ui.invoke_choose_date(day.to_string().into());
    let (_, q) = query(&rx);
    assert_eq!(q.date, Some(day));
    assert!(q.session.is_none());
    assert!(ui.get_selection().is_empty());
    APP.set(None);
}

#[test]
fn compact_temporarily_shows_unfiltered_today_and_close_drops_the_window() {
    let (_dir, ui, rx) = init();
    let _ = query(&rx);
    ui.invoke_choose_source("antigravity".into());
    let (_, original) = query(&rx);
    on_ui(|app| app.show(true).unwrap());
    assert_eq!(query(&rx).1, Query::default());
    assert!(ui.get_compact());
    on_ui(|app| app.show(false).unwrap());
    assert_eq!(query(&rx).1, original);
    assert!(!ui.get_compact());
    on_ui(|app| {
        app.close();
        assert!(app.window.is_none());
    });
    assert!(matches!(rx.try_recv(), Ok(Request::Closed)));
    APP.set(None);
}

#[test]
fn refresh_preference_and_muted_alerts_survive_reopening_without_changing_startup() {
    let (dir, ui, _rx) = init();
    let path = dir.path().join("config.json");
    ui.invoke_auto(15);
    let prefs = view::preferences(&Settings::load(&path).unwrap(), false);
    ui.set_prefs(prefs.clone());
    ui.set_settings_open(true);
    ui.invoke_save(Preferences {
        thresholds: "bad".into(),
        ..prefs.clone()
    });
    assert!(ui.get_settings_open());
    assert!(!ui.get_settings_error().is_empty());
    ui.invoke_save(Preferences {
        notify: false,
        thresholds: "90, 100".into(),
        monthly_claude: "12.5".into(),
        claude: "".into(),
        ..prefs
    });
    assert!(ui.get_settings_open() && ui.get_settings_error().is_empty());
    let saved = Settings::load(&path).unwrap();
    assert!(!saved.daily_notifications);
    assert_eq!(saved.alert_thresholds, [0.9, 1.]);
    assert_eq!(saved.monthly_budgets.claude, 12.5);
    assert_eq!(saved.budgets.claude, 0.);
    assert!(view::preferences(&saved, false).claude.is_empty());
    assert_eq!(settings::refresh_seconds(&path), 15);
    APP.set(None);
}

#[test]
fn theme_and_language_apply_and_persist_without_saving_the_form() {
    let (dir, ui, rx) = init();
    let _ = query(&rx);
    let path = dir.path().join("config.json");
    on_ui(|app| app.action("settings"));
    let theme = ui.global::<crate::Theme>();
    let lang = ui.global::<crate::Lang>();
    assert!(!theme.get_dark() && !lang.get_english());
    theme.set_dark(true);
    lang.set_english(true);
    on_ui(|app| app.action("appearance"));
    let saved = Settings::load(&path).unwrap();
    assert_eq!((saved.theme, saved.language), (Theme::Dark, Language::En));
    assert!(ui.get_settings_open());
    assert!(lang::english());
    assert!(matches!(rx.try_recv(), Ok(Request::RefreshTray)));
    let _ = query(&rx);
    // Saving the form later leaves them alone.
    ui.invoke_save(ui.get_prefs());
    assert_eq!(Settings::load(&path).unwrap(), saved);
    on_ui(|app| {
        app.close();
        app.show(false).unwrap();
        let ui = app.window.as_ref().unwrap();
        assert!(ui.global::<crate::Theme>().get_dark());
        assert!(ui.global::<crate::Lang>().get_english());
    });
    APP.set(None);
}

#[test]
fn turning_off_a_provider_drops_its_filter_and_both_cannot_be_off() {
    let (dir, ui, rx) = init();
    let _ = query(&rx);
    ui.invoke_choose_source("antigravity".into());
    let _ = query(&rx);
    on_ui(|app| app.action("settings"));
    let prefs = ui.get_prefs();
    ui.invoke_save(Preferences {
        agy_on: false,
        claude_on: false,
        ..prefs.clone()
    });
    assert!(ui.get_settings_open() && !ui.get_settings_error().is_empty());
    ui.invoke_save(Preferences {
        agy_on: false,
        ..prefs
    });
    assert!(ui.get_settings_open() && ui.get_settings_error().is_empty());
    assert_eq!(ui.get_only(), "claude");
    let _ = rx.try_recv();
    assert_eq!(query(&rx).1.source, None);
    let saved = Settings::load(&dir.path().join("config.json")).unwrap();
    assert_eq!(saved.only(), Some(Source::Claude));
    APP.set(None);
}

#[test]
fn settings_save_themselves_while_typing_switching_and_closing() {
    let (dir, ui, _rx) = init();
    let path = dir.path().join("config.json");
    let load = || Settings::load(&path).unwrap();
    let type_text = |text: &str| {
        for c in text.chars() {
            let text = slint::SharedString::from(c);
            ui.window()
                .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
            ui.window()
                .dispatch_event(WindowEvent::KeyReleased { text });
        }
    };
    let backspace = char::from(slint::platform::Key::Backspace).to_string();
    // Small windows are covered whole, with a single column.
    ui.window().dispatch_event(WindowEvent::Resized {
        size: LogicalSize::new(400., 1000.),
    });
    on_ui(|app| app.action("settings"));
    // The first switch turns Antigravity off and on again.
    click(&ui, 350., 112.);
    assert_eq!(load().only(), Some(Source::Claude));
    click(&ui, 350., 112.);
    assert_eq!(load().only(), None);
    // Its daily budget is saved after a pause, not with each key.
    click(&ui, 150., 175.);
    type_text(&backspace.repeat(5));
    type_text("25");
    assert_eq!(ui.get_settings_pending(), "agy");
    assert_eq!(load().budgets.antigravity, 10.);
    i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(1100));
    assert_eq!(load().budgets.antigravity, 25.);
    // Closing does not wait for the pause.
    type_text("0");
    ui.invoke_dismiss();
    assert!(!ui.get_settings_open());
    assert_eq!(load().budgets.antigravity, 250.);
    on_ui(|app| app.action("settings"));
    click(&ui, 150., 175.);
    type_text("x");
    ui.invoke_dismiss();
    assert_eq!(load().budgets.antigravity, 250.);
    on_ui(|app| app.action("settings"));
    click(&ui, 150., 175.);
    type_text(&backspace.repeat(5));
    on_ui(|app| app.close());
    assert_eq!(load().budgets.antigravity, 0.);
    APP.set(None);
}

#[test]
fn popup_summarizes_today_and_the_week() {
    use crate::{
        Popup,
        model::Providers,
        monitor::{Reading, Status},
    };
    lang::set(Language::En);
    i_slint_backend_testing::init_no_event_loop();
    let ui = Popup::new().unwrap();
    view::popup(&ui, &Reading::default());
    assert_eq!(ui.get_message(), "Reading local usage…");
    let spend = |antigravity, claude| Providers {
        antigravity,
        claude,
    };
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
    let mut reading = Reading {
        status: Status::Warn,
        updated: "10:30".into(),
        spent: spend(1., 9.),
        caps: spend(0., 10.),
        warn: 0.8,
        days: vec![
            (today.pred_opt().unwrap(), spend(5., 15.)),
            (today, spend(1., 9.)),
        ],
        ..Default::default()
    };
    view::popup(&ui, &reading);
    assert!(ui.get_message().is_empty());
    assert_eq!(ui.get_total(), "$10.00");
    assert_eq!(ui.get_week(), "$30.00");
    assert_eq!(
        (ui.get_state().as_str(), ui.get_level()),
        ("Near the limit", 1)
    );
    let budgets: Vec<_> = ui.get_budgets().iter().collect();
    assert_eq!(budgets[0].balance, "Unlimited");
    assert_eq!(budgets[1].percent, "90%");
    assert!(budgets[1].warning);
    let days: Vec<_> = ui.get_days().iter().collect();
    assert_eq!(days[0].agy + days[0].claude, 1.);
    assert_eq!((days[1].label.as_str(), days[1].selected), ("Mon", true));
    assert_eq!(days[1].claude, 0.45);
    reading.caps = spend(0., 0.);
    view::popup(&ui, &reading);
    assert!(ui.get_state().is_empty());
    lang::set(Language::Es);
    reading.only = Some(Source::Claude);
    view::popup(&ui, &reading);
    assert_eq!(ui.get_budgets().row_count(), 1);
    assert_eq!(ui.get_budgets().row_data(0).unwrap().balance, "Sin límite");
    assert_eq!(ui.get_days().row_data(1).unwrap().label, "lun");
}
