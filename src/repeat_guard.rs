//! Coordinate repeated text submissions and general action-loop protection. Never infer task success.
use crate::action::Action;
use crate::frame::Frame;
use crate::keys::Combo;
use std::collections::VecDeque;

const COLS: usize = 64;
const ROWS: usize = 36;
const HISTORY: usize = 4;

#[derive(Clone)]
struct View {
    place: (u32, u32, i32, i32, usize),
    samples: Vec<[u8; 3]>,
}

impl View {
    fn of(frame: &Frame) -> Self {
        let mut samples = Vec::with_capacity(COLS * ROWS);
        if frame.w > 0 && frame.h > 0 {
            for row in 0..ROWS {
                let y = ((2 * row + 1) * frame.h as usize / (2 * ROWS)).min(frame.h as usize - 1);
                for col in 0..COLS {
                    let x = ((2 * col + 1) * frame.w as usize / (2 * COLS)).min(frame.w as usize - 1);
                    let at = (y * frame.w as usize + x) * 4;
                    if let Some(pixel) = frame.bgra.get(at..at + 3) { samples.push([pixel[0], pixel[1], pixel[2]]); }
                }
            }
        }
        Self { place: (frame.w, frame.h, frame.x, frame.y, frame.display), samples }
    }

    fn similar(&self, other: &Self) -> bool {
        if self.place != other.place || self.samples.is_empty() || self.samples.len() != other.samples.len() { return false; }
        let changed = self.samples.iter().zip(&other.samples).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 32)).count();
        changed * 100 <= self.samples.len() * 12
    }
}

#[derive(Clone)]
pub struct Context {
    pub(crate) heard: usize,
    pub(crate) window: u64,
    focus: Option<(i32, i32)>,
    view: View,
}

impl Context {
    pub fn new(heard: usize, window: u64, focus: Option<(i32, i32)>, frame: &Frame) -> Self {
        Self { heard, window, focus, view: View::of(frame) }
    }

    pub(crate) fn same_instruction(&self, other: &Self) -> bool {
        self.heard == other.heard && self.window == other.window
    }

    pub(crate) fn same_screen(&self, other: &Self) -> bool {
        if self.view.place != other.view.place || self.view.samples.is_empty() || self.view.samples.len() != other.view.samples.len() { return false; }
        let changed = self.view.samples.iter().zip(&other.view.samples).filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 32)).count();
        changed * 1000 <= self.view.samples.len() * 2
    }

    fn same_target(&self, other: &Self) -> bool {
        if self.heard != other.heard || self.window != other.window { return false; }
        match (self.focus, other.focus) {
            (Some(a), Some(b)) => a.0.abs_diff(b.0) <= (self.view.place.0 / 8).max(32) && a.1.abs_diff(b.1) <= (self.view.place.1 / 40).max(16),
            _ => true,
        }
    }
}

struct Typed {
    text: String,
    context: Context,
}

#[derive(Default)]
pub struct Guard {
    typed: Option<Typed>,
    submitted: VecDeque<Typed>,
    actions: crate::action_guard::Guard,
}

fn key_is(keys: &str, wanted: &str) -> bool {
    Combo::parse(keys).ok().zip(Combo::parse(wanted).ok()).is_some_and(|(a, b)| a.same(&b))
}

impl Guard {
    pub fn clear(&mut self) {
        self.clear_submissions();
        self.actions.clear();
    }

    fn clear_submissions(&mut self) {
        self.typed = None;
        self.submitted.clear();
    }

    pub fn blocked(&self, action: &Action, context: &Context, words: &str, lasting: bool) -> Option<&'static str> {
        let policy = crate::action_guard::Policy::from_words(words, lasting);
        if !policy.ongoing {
            let blocked_submission = if let Some(limit) = policy.repetitions {
                let text = match action {
                    Action::Type { text } => Some(text.as_str()),
                    Action::Hotkey { keys } if key_is(keys, "enter") => self.typed.as_ref().or_else(|| self.submitted.back()).map(|t| t.text.as_str()),
                    _ => None,
                };
                text.is_some_and(|text| self.submitted.iter().filter(|t| t.text == text && t.context.same_target(context)).count() >= limit)
            } else { self.repeated(action, context) };
            if blocked_submission { return Some("repeated_submission"); }
        }
        self.actions.blocked(action, context, policy)
    }

    pub fn performed(&mut self, action: &Action, context: Context, changed: bool) {
        self.actions.completed(action, context.clone(), changed);
        self.completed(action, context);
    }

    /// A successful earlier submission, same input and window, same focus area, and nearly the same screen.
    pub fn repeated(&self, action: &Action, context: &Context) -> bool {
        let text = match action {
            Action::Type { text } => text,
            Action::Hotkey { keys } if key_is(keys, "enter") => {
                match &self.typed {
                    Some(typed) if typed.context.same_target(context) => &typed.text,
                    _ => match self.submitted.back() {
                        Some(typed) if typed.context.same_target(context) => &typed.text,
                        _ => return false,
                    },
                }
            }
            _ => return false,
        };
        let mut count = 0;
        let mut unchanged = false;
        for old in &self.submitted {
            if old.text == *text && old.context.same_target(context) {
                count += 1;
                unchanged |= old.context.view.similar(&context.view);
            }
        }
        // Even animation or a loading page must not permit an endless series of successful resubmissions.
        unchanged || count >= 2
    }

    /// Only input events that actually completed are recorded, not model proposals or skipped actions.
    pub fn completed(&mut self, action: &Action, context: Context) {
        match action {
            Action::Type { text } => self.typed = Some(Typed { text: text.clone(), context }),
            Action::Hotkey { keys } if key_is(keys, "enter") => {
                let typed = self.typed.take().filter(|t| t.context.same_target(&context)).or_else(|| {
                    self.submitted.back().filter(|t| t.context.same_target(&context)).map(|t| Typed { text: t.text.clone(), context: context.clone() })
                });
                if let Some(mut typed) = typed {
                    // Compare future attempts with what the screen looked like AFTER submitting.
                    typed.context = context;
                    self.submitted.push_back(typed);
                    while self.submitted.len() > HISTORY { self.submitted.pop_front(); }
                }
            }
            Action::Hotkey { keys } if key_is(keys, "ctrl+a") || key_is(keys, "ctrl+l") => {}
            Action::Click { .. } | Action::DoubleClick { .. } | Action::RightClick { .. } => self.typed = None,
            Action::Wait { .. } | Action::Pause { .. } | Action::Move { .. } => {}
            // Tab, navigation, switching apps, etc. can intentionally move to a different form or input.
            _ => self.clear_submissions(),
        }
    }

    pub fn note(&self, heard: usize, window: u64) -> String {
        let n = self.submitted.iter().filter(|t| t.context.heard == heard && t.context.window == window).count();
        let progress = self.actions.note(heard, window);
        if n == 0 { return progress; }
        progress + &format!("\nYou have already typed and submitted input in this window {n} time(s) for the current instruction. Check the CURRENT screenshot for the outcome before entering it again. If the requested search is complete and no other requested task remains, finish now. A new screenshot alone is not a reason to restart the search. Retry only when the screen clearly shows a failure or an incorrect query.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::tests::flat;

    fn context(heard: usize, window: u64, color: u8) -> Context { Context::new(heard, window, Some((120, 30)), &flat(640, 360, color)) }
    fn typed(text: &str) -> Action { Action::Type { text: text.into() } }
    fn enter() -> Action { Action::Hotkey { keys: "enter".into() } }

    #[test]
    fn a_completed_submission_is_not_repeated_in_the_same_screen() {
        let mut guard = Guard::default();
        guard.completed(&typed("斗罗大陆"), context(21, 1, 30));
        guard.completed(&enter(), context(21, 1, 60));
        assert!(guard.repeated(&typed("斗罗大陆"), &context(21, 1, 60)));
        assert!(guard.repeated(&enter(), &context(21, 1, 60)));
        assert!(!guard.repeated(&typed("三体"), &context(21, 1, 60)));
        assert!(!guard.repeated(&typed("斗罗大陆"), &context(22, 1, 60)));
        assert!(!guard.repeated(&typed("斗罗大陆"), &context(21, 2, 60)));
        assert!(!guard.repeated(&typed("斗罗大陆"), &context(21, 1, 130)));
    }

    #[test]
    fn changing_loading_screens_cannot_allow_an_unbounded_retry_loop() {
        let mut guard = Guard::default();
        guard.completed(&typed("query"), context(1, 1, 30));
        guard.completed(&enter(), context(1, 1, 30));
        assert!(!guard.repeated(&typed("query"), &context(1, 1, 120)), "one retry on a clearly different screen is allowed");
        guard.completed(&typed("query"), context(1, 1, 120));
        guard.completed(&enter(), context(1, 1, 120));
        assert!(guard.repeated(&typed("query"), &context(1, 1, 240)));
    }

    #[test]
    fn proposals_and_typing_without_submission_do_not_count() {
        let mut guard = Guard::default();
        assert!(!guard.repeated(&typed("query"), &context(1, 1, 30)));
        guard.completed(&typed("query"), context(1, 1, 30));
        assert!(!guard.repeated(&typed("query"), &context(1, 1, 30)));
        assert!(guard.note(1, 1).is_empty());
    }

    #[test]
    fn tab_navigation_and_changed_targets_allow_new_form_entries() {
        let mut guard = Guard::default();
        guard.completed(&typed("query"), context(1, 1, 30));
        guard.completed(&enter(), context(1, 1, 30));
        let mut elsewhere = context(1, 1, 30);
        elsewhere.focus = Some((120, 200));
        assert!(!guard.repeated(&typed("query"), &elsewhere));
        guard.completed(&Action::Hotkey { keys: "tab".into() }, context(1, 1, 30));
        assert!(!guard.repeated(&typed("query"), &context(1, 1, 30)));
    }

    #[test]
    fn minor_animation_and_imprecise_click_coordinates_do_not_bypass_the_guard() {
        let mut guard = Guard::default();
        guard.completed(&typed("query"), context(1, 1, 30));
        guard.completed(&enter(), context(1, 1, 30));
        let mut frame = flat(640, 360, 30);
        crate::frame::tests::paint(&mut frame, crate::frame::Rect { x0: 580, y0: 10, x1: 630, y1: 200 }, 200);
        let current = Context::new(1, 1, Some((150, 32)), &frame);
        assert!(guard.repeated(&typed("query"), &current));
    }
}
