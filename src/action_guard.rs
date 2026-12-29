//! Conservative guards for model-driven action loops. A pause is never evidence of task completion.
use crate::action::Action;
use crate::keys::Combo;
use crate::repeat_guard::Context;
use regex::Regex;
use std::collections::VecDeque;
use std::sync::OnceLock;

const MEMORY: usize = 24;

#[derive(Clone, Copy)]
pub struct Policy {
    pub repetitions: Option<usize>,
    pub ongoing: bool,
}

impl Policy {
    pub fn from_words(words: &str, lasting: bool) -> Self {
        static COUNT: OnceLock<Regex> = OnceLock::new();
        static ONGOING: OnceLock<Regex> = OnceLock::new();
        let count = COUNT.get_or_init(|| Regex::new(r"(?:点击|点|按|滚动|刷新|搜索|输入|重复|click|press|scroll|refresh|search|repeat)[^，。；,;\n]{0,24}?([0-9一二两三四五六七八九十百]+)\s*(?:次|下|遍|times)").unwrap());
        let ongoing = ONGOING.get_or_init(|| Regex::new(r"(?:一直|持续|不停|循环)(?:地|帮我)?(?:点击|点|按|滚动|刷新|搜索)|每(?:隔)?[0-9一二两三四五六七八九十百]+\s*(?:秒|分钟).{0,12}(?:刷新|点击|按)|(?:keep|continuously)\s+(?:clicking|pressing|scrolling|refreshing)").unwrap());
        let mut policy = Self { repetitions: None, ongoing: false };
        for clause in words.split(['，', '。', '；', ',', ';', '\n']) {
            // A complaint about repetition or a request to stop it must never grant an exception.
            if ["不要", "不再", "别再", "别一直", "别重复", "别点", "别按", "不用再", "为什么", "为何", "怎么又", "怎么还", "停止", "禁止", "don't", "do not", "stop"].iter().any(|s| clause.contains(s)) { policy.repetitions = None; policy.ongoing = false; continue; }
            for captures in count.captures_iter(clause) {
                if let Some(n) = number(&captures[1]).filter(|n| *n > 1) { policy.repetitions = Some(policy.repetitions.map_or(n, |old| old.max(n))); }
            }
            policy.ongoing |= lasting && ongoing.is_match(clause);
        }
        policy
    }

    fn cycles(self) -> usize { self.repetitions.unwrap_or(3) }
    fn stalled(self) -> usize { self.repetitions.map_or(8, |n| n.max(8)) }
}

fn number(s: &str) -> Option<usize> {
    if let Ok(n) = s.parse::<usize>() { return (n <= 10_000).then_some(n); }
    let digit = |s| match s { "一" => Some(1), "二" | "两" => Some(2), "三" => Some(3), "四" => Some(4), "五" => Some(5), "六" => Some(6), "七" => Some(7), "八" => Some(8), "九" => Some(9), _ => None };
    if s == "一百" { return Some(100); }
    if let Some((tens, ones)) = s.split_once('十') {
        return Some(if tens.is_empty() { 1 } else { digit(tens)? } * 10 + if ones.is_empty() { 0 } else { digit(ones)? });
    }
    digit(s)
}

fn active(action: &Action) -> bool {
    matches!(action, Action::Click { .. } | Action::DoubleClick { .. } | Action::RightClick { .. } | Action::Drag { .. } | Action::Scroll { .. } | Action::Type { .. } | Action::Hotkey { .. } | Action::OpenApp { .. })
}

fn equivalent(a: &Action, b: &Action) -> bool {
    let close = |x: i32, y: i32, u: i32, v: i32| x.abs_diff(u) <= 16 && y.abs_diff(v) <= 16;
    match (a, b) {
        (Action::Click { x, y }, Action::Click { x: u, y: v }) |
        (Action::DoubleClick { x, y }, Action::DoubleClick { x: u, y: v }) |
        (Action::RightClick { x, y }, Action::RightClick { x: u, y: v }) => close(*x, *y, *u, *v),
        (Action::Scroll { x, y, down, .. }, Action::Scroll { x: u, y: v, down: other, .. }) => down == other && close(*x, *y, *u, *v),
        (Action::Hotkey { keys }, Action::Hotkey { keys: other }) => Combo::parse(keys).ok().zip(Combo::parse(other).ok()).is_some_and(|(a, b)| a.same(&b)),
        (Action::OpenApp { name }, Action::OpenApp { name: other }) => name.trim().eq_ignore_ascii_case(other.trim()),
        _ => a == b,
    }
}

struct Completed {
    action: Action,
    context: Context,
}

#[derive(Default)]
pub struct Guard {
    unchanged: VecDeque<Completed>,
    stalled: usize,
    opening: Option<(String, usize, usize)>,
}

impl Guard {
    pub fn clear(&mut self) { *self = Self::default(); }

    pub fn blocked(&self, action: &Action, context: &Context, policy: Policy) -> Option<&'static str> {
        if !active(action) || policy.ongoing { return None; }
        if let Action::OpenApp { name } = action && let Some((previous, heard, n)) = &self.opening {
            if *heard == context.heard && previous.trim().eq_ignore_ascii_case(name.trim()) && *n >= policy.repetitions.unwrap_or(2) {
                return Some("reopening_app");
            }
        }
        let last = self.unchanged.back()?;
        if !last.context.same_instruction(context) || !last.context.same_screen(context) { return None; }
        if self.stalled >= policy.stalled() { return Some("no_progress"); }
        // Detect one repeated action and short A/B or A/B/C cycles, even with waits between them.
        let n = self.unchanged.len();
        let repeats = policy.cycles();
        for period in 1..=4 {
            if n < period * repeats { continue; }
            let start = n - period * repeats;
            if !equivalent(action, &self.unchanged[start].action) { continue; }
            if (0..period * repeats).all(|i| equivalent(&self.unchanged[start + i].action, &self.unchanged[start + i % period].action)) {
                return Some("action_cycle");
            }
        }
        None
    }

    pub fn completed(&mut self, action: &Action, context: Context, changed: bool) {
        if !active(action) { return; }
        if let Action::OpenApp { name } = action {
            let n = self.opening.as_ref().filter(|(old, heard, _)| *heard == context.heard && old.trim().eq_ignore_ascii_case(name.trim())).map_or(1, |(_, _, n)| n + 1);
            self.opening = Some((name.clone(), context.heard, n));
        } else { self.opening = None; }
        let new_context = self.unchanged.back().is_some_and(|last| !last.context.same_instruction(&context) || !last.context.same_screen(&context));
        if changed || new_context {
            self.unchanged.clear();
            self.stalled = 0;
        }
        if !changed {
            self.stalled += 1;
            self.unchanged.push_back(Completed { action: action.clone(), context });
            while self.unchanged.len() > MEMORY { self.unchanged.pop_front(); }
        }
    }

    pub fn note(&self, heard: usize, window: u64) -> String {
        if self.stalled < 2 || self.unchanged.back().is_none_or(|last| last.context.heard != heard || last.context.window != window) { return String::new(); }
        format!("\nThe last {} completed input actions produced no detected screen change. Check the user's actual goal against the current screen before acting again. If the goal is already achieved, finish. Otherwise change strategy or report the blocker; do not keep repeating ineffective actions. No detected screen change alone does not prove success or failure.", self.stalled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::tests::flat;
    fn context(heard: usize, window: u64, color: u8) -> Context { Context::new(heard, window, None, &flat(640, 360, color)) }
    fn click(x: i32) -> Action { Action::Click { x, y: 100 } }
    fn policy() -> Policy { Policy::from_words("完成这项操作", false) }

    #[test]
    fn repeated_clicks_and_short_cycles_stop_without_claiming_completion() {
        let mut guard = Guard::default();
        for _ in 0..3 { guard.completed(&click(100), context(1, 1, 30), false); }
        assert_eq!(guard.blocked(&click(100), &context(1, 1, 30), policy()), Some("action_cycle"));
        guard.clear();
        for _ in 0..3 { for x in [100, 200] { guard.completed(&click(x), context(1, 1, 30), false); } }
        assert_eq!(guard.blocked(&click(100), &context(1, 1, 30), policy()), Some("action_cycle"));
    }

    #[test]
    fn unproductive_exploration_has_a_budget_but_new_progress_and_words_reset_it() {
        let mut guard = Guard::default();
        for n in 0..8 { guard.completed(&click(n * 40), context(1, 1, 30), false); }
        assert_eq!(guard.blocked(&click(500), &context(1, 1, 30), policy()), Some("no_progress"));
        assert_eq!(guard.blocked(&click(500), &context(2, 1, 30), policy()), None);
        assert_eq!(guard.blocked(&click(500), &context(1, 2, 30), policy()), None);
        assert_eq!(guard.blocked(&click(500), &context(1, 1, 100), policy()), None);
        guard.completed(&click(500), context(1, 1, 100), true);
        assert_eq!(guard.blocked(&click(500), &context(1, 1, 100), policy()), None);
    }

    #[test]
    fn repeated_opening_is_bounded_even_when_each_attempt_opens_another_window() {
        let mut guard = Guard::default();
        let action = Action::OpenApp { name: "记事本".into() };
        guard.completed(&action, context(1, 1, 30), true);
        guard.completed(&action, context(1, 2, 100), true);
        assert_eq!(guard.blocked(&action, &context(1, 3, 150), policy()), Some("reopening_app"));
    }

    #[test]
    fn scrolling_with_real_changes_and_passive_monitoring_are_not_loops() {
        let mut guard = Guard::default();
        let scroll = Action::Scroll { x: 100, y: 100, down: true, notches: 3 };
        for _ in 0..20 {
            assert_eq!(guard.blocked(&scroll, &context(1, 1, 30), policy()), None);
            guard.completed(&scroll, context(1, 1, 30), true);
        }
        for _ in 0..20 { guard.completed(&Action::Wait { on: crate::action::WaitFor::Screen }, context(1, 1, 30), false); }
        assert_eq!(guard.stalled, 0);
    }

    #[test]
    fn explicit_repetition_is_distinguished_from_complaints_and_ordinary_lasting_tasks() {
        assert_eq!(Policy::from_words("请连续点击10次", false).repetitions, Some(10));
        assert_eq!(Policy::from_words("请点五下", false).repetitions, Some(5));
        assert!(Policy::from_words("每隔10秒刷新一次", true).ongoing);
        assert!(!Policy::from_words("监控页面", true).ongoing);
        assert!(!Policy::from_words("不要一直点击", true).ongoing);
        assert_eq!(Policy::from_words("不要再点击10次了", false).repetitions, None);
        let mut guard = Guard::default();
        let repeat = Policy::from_words("点十下", false);
        for _ in 0..10 { assert_eq!(guard.blocked(&click(100), &context(1, 1, 30), repeat), None); guard.completed(&click(100), context(1, 1, 30), false); }
        assert!(guard.blocked(&click(100), &context(1, 1, 30), repeat).is_some());
    }
}
