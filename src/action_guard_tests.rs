//! Exercise universal completion/loop protection through the actual agent and executor queue.
use super::*;

fn working(name: &str, words: &str) -> Rig {
    let mut r = rig(name);
    r.a.cfg.model.quick = false;
    r.hear(words, 0.99, 0.99);
    r
}
fn step(r: &mut Rig, action: Action, changed: bool) {
    let id = r.flight();
    r.reply(id, action);
    r.done(changed);
}

#[tokio::test]
async fn repeated_clicks_pause_before_another_job_is_sent() {
    let mut r = working("generic-click", "点一下确定");
    for _ in 0..3 { step(&mut r, Action::Click { x: 100, y: 100 }, false); }
    let id = r.flight();
    r.reply(id, Action::Click { x: 100, y: 100 });
    assert_eq!(r.presses().len(), 3);
    assert!(r.a.task.repeat_blocked && r.a.paused.is_some() && r.a.flights.is_empty());
    assert!(r.a.task.finished.is_none());
    r.a.hands_off(Duration::from_secs(20));
    assert!(r.a.task.repeat_blocked && r.a.flights.is_empty());
}

#[tokio::test]
async fn alternating_actions_cannot_form_an_endless_cycle() {
    let mut r = working("generic-cycle", "找到设置页面");
    for _ in 0..3 {
        for x in [100, 200] { step(&mut r, Action::Click { x, y: 100 }, false); }
    }
    let id = r.flight();
    r.reply(id, Action::Click { x: 100, y: 100 });
    assert_eq!(r.presses().len(), 6);
    assert!(r.a.task.repeat_blocked);
}

#[tokio::test]
async fn an_application_is_not_opened_over_and_over() {
    let mut r = working("generic-app", "请进入记事本");
    for _ in 0..2 { step(&mut r, Action::OpenApp { name: "记事本".into() }, true); }
    let id = r.flight();
    r.reply(id, Action::OpenApp { name: "记事本".into() });
    assert_eq!(r.presses().len(), 2);
    assert!(r.a.task.repeat_blocked);
}

#[tokio::test]
async fn real_scrolling_progress_continues_but_scrolling_at_the_end_stops() {
    let mut r = working("generic-scroll", "查找文档的结尾");
    let scroll = Action::Scroll { x: 100, y: 100, down: true, notches: 3 };
    for _ in 0..20 { step(&mut r, scroll.clone(), true); }
    assert!(!r.a.task.repeat_blocked);
    for _ in 0..3 { step(&mut r, scroll.clone(), false); }
    let id = r.flight();
    r.reply(id, scroll);
    assert_eq!(r.presses().len(), 23);
    assert!(r.a.task.repeat_blocked);
}

#[tokio::test]
async fn an_explicit_click_count_is_allowed_even_within_one_streamed_answer() {
    let mut r = working("generic-count", "请点击五次");
    let id = r.flight();
    for _ in 0..6 { r.reply(id, Action::Click { x: 100, y: 100 }); }
    r.end(id);
    while r.a.acting.as_ref().is_some_and(|a| a.running.is_some()) { r.hands_done(false); }
    assert_eq!(r.presses().len(), 5);
    assert!(r.a.task.repeat_blocked);
}

#[tokio::test]
async fn every_completed_action_batch_gets_a_goal_check_without_an_extra_request() {
    let mut r = working("generic-checkpoint", "保存当前文档");
    step(&mut r, Action::Hotkey { keys: "ctrl+s".into() }, false);
    assert!(r.a.notes("next step", false, false).contains("Completion checkpoint:"));
    assert_eq!(r.asked(), Some("next step"));
    let id = r.flight();
    r.answers(id, vec![Action::Done]);
    assert!(r.a.task.finished.is_some());
    assert_eq!(r.presses(), ["hotkey(ctrl+s)"]);
    assert!(r.a.flights.is_empty());
}

#[tokio::test]
async fn completion_is_terminal_even_if_the_same_response_contains_more_actions() {
    let mut r = working("generic-terminal", "打开设置");
    let id = r.flight();
    r.answers(id, vec![Action::Done, Action::Click { x: 100, y: 100 }, Action::Hotkey { keys: "enter".into() }, Action::OpenApp { name: "记事本".into() }]);
    assert!(r.a.task.finished.is_some());
    assert!(r.presses().is_empty());
    assert!(r.a.acting.is_none());
}

#[tokio::test]
async fn queued_physical_actions_are_discarded_after_completion() {
    let mut r = working("generic-queued-terminal", "打开设置");
    let id = r.flight();
    r.reply(id, Action::Click { x: 100, y: 100 });
    r.reply(id, Action::Hotkey { keys: "enter".into() });
    // Completion may also come from another program-controlled task-ending path.
    r.a.finish();
    r.hands_done(false);
    assert_eq!(r.presses(), ["click(100, 100)"]);
    assert!(r.a.acting.is_none());
}
