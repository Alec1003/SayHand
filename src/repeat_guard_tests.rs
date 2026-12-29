//! A successful text+Enter submission must not be replayed indefinitely by successive model answers.
use super::*;

fn search(name: &str) -> Rig {
    let mut r = rig(name);
    r.a.cfg.model.quick = false;
    r.hear("在腾讯视频里搜索斗罗大陆", 0.99, 0.99);
    r
}

fn plan(r: &mut Rig, value: &str) {
    let id = r.flight();
    r.reply(id, Action::Click { x: 480, y: 30 });
    r.reply(id, Action::Hotkey { keys: "ctrl+a".into() });
    r.reply(id, Action::Type { text: value.into() });
    r.reply(id, Action::Hotkey { keys: "enter".into() });
    r.reply(id, Action::Wait { on: WaitFor::Screen });
    r.end(id);
    while r.a.acting.as_ref().is_some_and(|a| a.running.is_some()) { r.hands_done(false); }
}

#[tokio::test]
async fn repeated_search_input_is_blocked_before_it_is_typed_again() {
    let mut r = search("repeat-search");
    plan(&mut r, "斗罗大陆");
    assert!(!r.a.task.repeat_blocked);
    assert!(r.a.notes("next step", false, false).contains("already typed and submitted"));
    plan(&mut r, "斗罗大陆");
    let actions = r.presses();
    assert_eq!(actions.iter().filter(|s| s.starts_with("type_text(")).count(), 1, "{actions:?}");
    assert_eq!(actions.iter().filter(|s| *s == "hotkey(enter)").count(), 1, "{actions:?}");
    assert!(r.a.task.repeat_blocked && r.a.paused.is_some() && r.a.flights.is_empty());
    assert!(r.a.task.finished.is_none(), "detecting a loop is not proof that the task succeeded");
}

#[tokio::test]
async fn a_repeat_pause_cannot_automatically_resume_when_the_user_is_idle() {
    let mut r = search("repeat-idle");
    plan(&mut r, "斗罗大陆");
    plan(&mut r, "斗罗大陆");
    r.a.paused.as_mut().unwrap().0 -= Duration::from_secs(20);
    r.a.touch -= Duration::from_secs(20);
    r.a.hands_off(Duration::from_secs(20));
    r.a.ask("next step");
    r.a.on_tick();
    assert!(r.a.task.repeat_blocked && r.a.paused.is_some() && r.a.flights.is_empty());
    r.a.try_again();
    assert!(!r.a.task.repeat_blocked && r.a.paused.is_none());
    assert_eq!(r.asked(), Some("retry"), "an explicit retry is allowed");
}

#[tokio::test]
async fn a_new_user_instruction_can_intentionally_repeat_a_search() {
    let mut r = search("repeat-new-command");
    plan(&mut r, "斗罗大陆");
    plan(&mut r, "斗罗大陆");
    r.hear("再搜索一次", 0.99, 0.99);
    assert!(!r.a.task.repeat_blocked);
    plan(&mut r, "斗罗大陆");
    let actions = r.presses();
    assert_eq!(actions.iter().filter(|s| *s == "hotkey(enter)").count(), 2, "{actions:?}");
}

#[tokio::test]
async fn loading_screen_changes_still_allow_only_one_successful_resubmission() {
    let mut r = search("repeat-loading");
    plan(&mut r, "斗罗大陆");
    r.a.store.push(flat(1920, 1080, 40));
    plan(&mut r, "斗罗大陆");
    assert!(!r.a.task.repeat_blocked);
    r.a.store.push(flat(1920, 1080, 100));
    plan(&mut r, "斗罗大陆");
    assert!(r.a.task.repeat_blocked);
    let actions = r.presses();
    assert_eq!(actions.iter().filter(|s| *s == "hotkey(enter)").count(), 2, "{actions:?}");
}

#[tokio::test]
async fn a_failed_submission_does_not_count_as_a_successful_search() {
    let mut r = search("repeat-failed");
    let id = r.flight();
    r.reply(id, Action::Type { text: "斗罗大陆".into() });
    r.reply(id, Action::Hotkey { keys: "enter".into() });
    r.end(id);
    r.hands_done(false);
    let step = r.a.acting.as_ref().unwrap().running.unwrap();
    r.a.on_executed(Outcome { step, kind: Kind::Failed(("test input failure", "输入失败")), hurried: false, rested: false, drifted: false, started: None, acted: Instant::now() });
    plan(&mut r, "斗罗大陆");
    assert!(!r.a.task.repeat_blocked);
}

#[tokio::test]
async fn newer_instructions_are_kept_when_an_older_search_plan_repeats() {
    let mut r = search("repeat-newer-words");
    r.a.cfg.live.open_task = true;
    plan(&mut r, "斗罗大陆");
    let id = r.flight();
    r.reply(id, Action::Click { x: 480, y: 30 });
    r.reply(id, Action::Hotkey { keys: "ctrl+a".into() });
    r.reply(id, Action::Type { text: "斗罗大陆".into() });
    r.reply(id, Action::Hotkey { keys: "enter".into() });
    r.end(id);
    r.a.on_heard("还要搜索三体", 0);
    r.hands_done(false);
    r.hands_done(false);
    assert!(!r.a.task.repeat_blocked && r.a.paused.is_none());
    assert!(r.a.task.heard.contains("还要搜索三体"));
    assert_eq!(r.asked(), Some("new words"));
    assert_eq!(r.a.flights[&r.flight()].known.heard, r.a.task.heard.len());
    let actions = r.presses();
    assert_eq!(actions.iter().filter(|s| s.starts_with("type_text(")).count(), 1, "{actions:?}");
}
