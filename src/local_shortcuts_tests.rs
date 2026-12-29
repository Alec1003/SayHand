//! Local commands use the ordinary executor queue, but never launch a model for a successful match.
use super::*;
use crate::local_commands::{Command, Prepared};
use crate::agent::local_shortcuts::Resolved;

fn local(name: &str) -> Rig {
    let mut r = rig(name);
    r.a.cfg.model.local_commands = true;
    r.a.cfg.provider.ahead = true;
    r.a.hearing = Hearing::Open(Arc::new(crate::transcriber::Transcriber::new(
        crate::transcriber::tests::to(crate::config::Api::DeepSeek, "http://127.0.0.1:9/"), Key::fake("k")).unwrap()));
    r.a.deaf_until -= Duration::from_secs(60);
    r
}

fn said(r: &mut Rig, text: &str, more: bool) {
    let ended = Instant::now() - Duration::from_millis(100);
    r.a.on_words(text, ended - Duration::from_millis(500), ended, more);
}

fn resolve(r: &mut Rig, result: Result<Prepared, String>) {
    let pending = r.a.local_pending.as_ref().expect("a local lookup is pending");
    let event = Resolved { task: pending.task, generation: pending.generation, result };
    r.a.on_local_resolved(event);
}

#[tokio::test]
async fn local_keys_and_scrolling_finish_without_model_requests() {
    for (index, words, expected) in [(0, "复制", "hotkey(ctrl+c)"), (1, "按回车", "hotkey(enter)"), (2, "往下滚动三格", "scroll(960, 540, down, 3)"), (3, "输入“你好”", "type_text(\"你好\")")] {
        let mut r = local(&format!("local-basic-{index}"));
        said(&mut r, words, false);
        assert_eq!(r.presses(), [expected]);
        assert!(r.a.flights.is_empty() && r.a.task.local);
        r.done(false);
        for _ in 0..5 { r.a.on_tick(); }
        assert!(r.a.task.finished.is_some() && r.a.flights.is_empty());
        assert_eq!(r.a.ledger.model(), 0.0);
    }
}

#[tokio::test]
async fn local_sequences_use_the_existing_queue_and_stop() {
    let mut r = local("local-sequence");
    said(&mut r, "最小化窗口", false);
    assert_eq!(r.presses(), ["hotkey(alt+space)"]);
    r.done(false);
    assert_eq!(r.presses(), ["hotkey(n)"]);
    r.a.on_guard(GuardEv::Stop);
    assert!(r.a.acting.is_none() && r.a.flights.is_empty());
    assert!(r.presses().is_empty());
}

#[tokio::test]
async fn a_fragmented_local_command_waits_until_all_words_are_here() {
    let mut r = local("local-fragments");
    said(&mut r, "请", true);
    assert!(r.a.flights.is_empty());
    said(&mut r, "打开", true);
    assert!(r.a.local_buffer.is_some() && r.a.flights.is_empty() && r.presses().is_empty());
    said(&mut r, "记事本", false);
    assert_eq!(r.a.task.heard, "请打开记事本");
    assert!(matches!(&r.a.local_pending.as_ref().unwrap().command, Command::Open(name) if name == "记事本"));
    resolve(&mut r, Ok(Prepared { actions: vec![Action::OpenApp { name: "记事本".into() }], confirm: None }));
    assert_eq!(r.presses(), ["open_app(\"记事本\")"]);
    r.done(true);
    assert!(r.a.task.finished.is_some() && r.a.flights.is_empty());
}

#[tokio::test]
async fn the_end_of_speech_flushes_a_buffered_local_command() {
    let mut r = local("local-end");
    said(&mut r, "往上滚一点", true);
    assert!(r.presses().is_empty());
    r.a.on_coming(false);
    assert_eq!(r.presses(), ["scroll(960, 540, up, 1)"]);
    assert!(r.a.flights.is_empty());
}

#[tokio::test]
async fn a_compound_request_is_never_executed_as_only_its_first_command() {
    let mut r = local("local-compound");
    said(&mut r, "打开记事本", true);
    said(&mut r, "然后输入你好", false);
    assert!(!r.a.task.local && r.a.local_pending.is_none());
    assert_eq!(r.a.task.heard, "打开记事本然后输入你好");
    assert!(r.presses().is_empty());
    assert!(r.a.flights.values().any(|f| f.why == "ahead"));
}

#[tokio::test]
async fn unmatched_local_targets_fall_back_once_without_repeating_intent_checks() {
    let mut r = local("local-fallback");
    said(&mut r, "点击下确认", false);
    assert!(r.a.flights.is_empty() && r.presses().is_empty());
    resolve(&mut r, Err("no unique matching button".into()));
    assert!(!r.a.task.local && r.a.local_pending.is_none());
    assert_eq!(r.a.flights.values().filter(|f| !f.quick).count(), 1);
    assert_eq!(r.asked(), Some("speech"));
    assert!(r.presses().is_empty());
}

#[tokio::test]
async fn a_stopped_local_lookup_cannot_execute_when_it_finishes_later() {
    let mut r = local("local-stale");
    said(&mut r, "点击确认", false);
    let pending = r.a.local_pending.as_ref().unwrap();
    let result = Resolved { task: pending.task, generation: pending.generation,
        result: Ok(Prepared { actions: vec![Action::Click { x: 5, y: 5 }], confirm: None }) };
    r.a.on_guard(GuardEv::Stop);
    r.a.on_local_resolved(result);
    assert!(r.presses().is_empty() && r.a.flights.is_empty() && r.a.acting.is_none());
}

#[tokio::test]
async fn risky_local_buttons_wait_for_confirmation_and_resolve_again() {
    let mut r = local("local-confirm");
    said(&mut r, "点击确认", false);
    resolve(&mut r, Ok(Prepared { actions: vec![Action::Click { x: 5, y: 5 }], confirm: Some("确认删除文件".into()) }));
    assert!(r.a.confirm.is_some() && r.presses().is_empty() && r.a.flights.is_empty());
    said(&mut r, "确认", false);
    assert!(r.a.local_pending.as_ref().unwrap().approved);
    // The original coordinate is not retained after the user answers.
    resolve(&mut r, Ok(Prepared { actions: vec![Action::Click { x: 10, y: 10 }], confirm: Some("确认删除文件".into()) }));
    assert_eq!(r.presses(), ["click(10, 10)"]);
    assert!(r.a.flights.is_empty());
}

#[tokio::test]
async fn risky_local_keys_can_be_refused_without_a_model() {
    let mut r = local("local-refuse");
    said(&mut r, "按Shift+Delete", false);
    assert!(r.a.confirm.is_some() && r.presses().is_empty());
    said(&mut r, "不确认", false);
    assert!(r.a.confirm.is_none() && r.a.task.finished.is_some() && r.a.flights.is_empty());
    assert!(r.presses().is_empty());
}

#[tokio::test]
async fn normal_requests_after_a_local_command_return_to_the_model_loop() {
    let mut r = local("local-next-model");
    said(&mut r, "复制", false);
    r.done(false);
    said(&mut r, "帮我分析一下这个页面", false);
    assert!(!r.a.task.local);
    assert_eq!(r.a.task.heard, "帮我分析一下这个页面");
    assert!(r.a.flights.values().any(|f| f.why == "ahead"));
}

#[tokio::test]
async fn a_local_session_without_quick_warmup_does_not_reserve_model_fees() {
    let mut r = local("local-no-warmup-fee");
    r.a.hearing = Hearing::Held(None);
    r.a.cfg.model.quick = false;
    r.a.cfg.model.session = false;
    r.a.opts.sim = Some(Sim::load(std::path::Path::new("testdata/sim/keypad.json"), None, r.a.store.clone(), r.a.log.clone()).unwrap());
    r.a.session = None;
    let provider = &r.a.cfg.provider;
    let cost = crate::ledger::estimate(&provider.model, &provider.price, &provider.tier, 0);
    r.a.ledger = Ledger::open(&r.dir.join("local-costs.jsonl"), Budget { daily_usd: cost * 1.5, total_usd: 0.0 }, provider.price.clone()).unwrap();
    r.a.open_session();
    // A phantom startup reservation would consume the only available request slot.
    let hold = r.a.ledger.hold(&r.a.cfg.provider.model, &r.a.cfg.provider.tier, 0).expect("no request is being warmed, so the budget must remain available");
    hold.settle(0.0, json!({"test": true}));
    assert_eq!(r.a.ledger.model(), 0.0);
    assert!(r.a.flights.is_empty());
}

#[tokio::test]
async fn typed_commands_also_use_the_local_path_and_the_switch_disables_it() {
    let mut r = local("local-typed");
    r.a.on_typed(crate::console_input::Typed::Line("复制".into()));
    assert_eq!(r.presses(), ["hotkey(ctrl+c)"]);
    assert!(r.a.flights.is_empty());
    r.done(false);
    r.a.cfg.model.local_commands = false;
    r.a.on_typed(crate::console_input::Typed::Line("复制".into()));
    assert!(r.presses().is_empty());
    assert!(!r.a.flights.is_empty());
}
