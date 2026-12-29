//! Dispatch explicit commands locally, then finish without a model verification request.
use super::*;
use crate::local_commands::{self, Command, Prepared};
use std::sync::OnceLock;

pub(super) struct Buffer {
    pub text: String,
    pub began: Instant,
    pub ended: Instant,
}

pub(super) struct Pending {
    pub task: u64,
    pub generation: u64,
    pub window: u64,
    pub frame: Arc<Frame>,
    pub command: Command,
    pub approved: bool,
}

pub struct Resolved {
    pub(super) task: u64,
    pub(super) generation: u64,
    pub(super) result: Result<Prepared, String>,
}

/// Scroll in the active window even when the pointer was left over a different app.
fn scroll_point(window: u64, pointer: (i32, i32), frame: &Frame) -> Option<(i32, i32)> {
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetWindowRect, WindowFromPoint};
    unsafe {
        let front = HWND(window as *mut _);
        let under = GetAncestor(WindowFromPoint(POINT { x: pointer.0, y: pointer.1 }), GA_ROOT);
        if under == front { return Some(pointer); }
        let mut rect = RECT::default();
        GetWindowRect(front, &mut rect).ok()?;
        let (left, top) = (rect.left.max(frame.x), rect.top.max(frame.y));
        let (right, bottom) = (rect.right.min(frame.x + frame.w as i32), rect.bottom.min(frame.y + frame.h as i32));
        (right > left && bottom > top).then_some((left + (right - left) / 2, top + (bottom - top) / 2))
    }
}

impl Agent {
    /// This path only accepts a whole command. Existing confirmation questions always get first refusal.
    pub(super) fn try_local(&mut self, words: &str, began: Instant, ended: Instant) -> bool {
        if !self.cfg.model.local_commands || !self.session.as_ref().is_some_and(|s| s.up) {
            if self.task.local && self.confirm.is_none() { self.stop_task("新的指令"); }
            return false;
        }
        if self.local_confirmation.is_some() && (phrases::is_confirm(words) || phrases::is_refusal(words)) {
            self.log.ev("heard", json!({"text": self.log.private(words), "local_confirmation": true}));
            self.answer(phrases::is_confirm(words), "the user answered the local confirmation");
            return true;
        }
        if self.confirm.is_some() { return false; }
        let command = local_commands::parse(words);
        // New words must not inherit the previous local command's no-model state.
        if self.task.local {
            self.stop_task("新的指令");
        }
        let Some(command) = command else { return false };
        let Some(_) = self.picture() else { return false };
        self.stop_task("本地快捷指令");
        self.task.local = true;
        self.monitor.heard(words, Instant::now());
        self.take_down(words, began, ended, ended.elapsed().as_millis() as u64);
        if self.open_mic() { self.log_line(words, began, ended); }
        self.task.open = false;
        self.task.engaged = true;
        self.task.addressed = 1.0;
        self.task.judged = self.task.heard.len();
        self.task.spoken_to();
        self.task.phrase_checked = true;
        self.task.begun = Some((Instant::now(), self.ledger.model()));
        self.monitor.for_us = Some(true);
        self.last_voice = Instant::now();
        self.stopped = false;
        self.halted = false;
        self.resolve_local(command, false);
        true
    }

    fn resolve_local(&mut self, command: Command, approved: bool) {
        let window = self.foreground();
        let Some(frame) = self.picture() else { return self.finish_local(false) };
        // Tests and simulated desktops must never inspect the user's real pointer or windows.
        let point = if self.opts.sim.is_some() || cfg!(test) {
            (frame.x + frame.w as i32 / 2, frame.y + frame.h as i32 / 2)
        } else {
            crate::input::real_pointer().0
        };
        let point = if point.0 >= frame.x && point.0 < frame.x + frame.w as i32 && point.1 >= frame.y && point.1 < frame.y + frame.h as i32 {
            point
        } else if matches!(command, Command::Pointer { .. }) {
            return self.fallback_local("鼠标当前位置不在当前画面内");
        } else { (frame.x + frame.w as i32 / 2, frame.y + frame.h as i32 / 2) };
        let point = if matches!(command, Command::Scroll { .. }) && self.opts.sim.is_none() && !cfg!(test) {
            match scroll_point(window, point, &frame) {
                Some(point) => point,
                None => return self.fallback_local("当前画面中没有可定位的前台窗口"),
            }
        } else { point };
        let pending = Pending { task: self.task.id, generation: self.generation.load(Ordering::Relaxed), window, frame: frame.clone(), command: command.clone(), approved };
        let (task, generation) = (pending.task, pending.generation);
        self.local_pending = Some(pending);
        let immediate = match &command {
            Command::Actions(actions) => {
                let risky = actions.iter().any(|a| matches!(a, Action::Hotkey { keys } if local_commands::key_needs_confirmation(keys)));
                Some(Prepared { actions: actions.clone(), confirm: risky.then(|| "执行该快捷键（可能发送、永久删除或提升权限）".into()) })
            }
            Command::Open(name) => local_commands::app_name(name, &[]).map(|name| Prepared {
                actions: vec![Action::Hotkey { keys: if name == "文件资源管理器" { "win+e" } else { "ctrl+shift+esc" }.into() }], confirm: None,
            }),
            Command::Scroll { down, notches } => Some(Prepared { actions: vec![Action::Scroll { x: point.0, y: point.1, down: *down, notches: *notches }], confirm: None }),
            Command::Pointer { kind } => Some(Prepared { actions: vec![match kind {
                2 => Action::DoubleClick { x: point.0, y: point.1 },
                3 => Action::RightClick { x: point.0, y: point.1 },
                _ => Action::Click { x: point.0, y: point.1 },
            }], confirm: None }),
            _ => None,
        };
        if let Some(prepared) = immediate {
            return self.on_local_resolved(Resolved { task, generation, result: Ok(prepared) });
        }
        let (tx, simulated) = (self.tx.clone(), self.opts.sim.is_some() || cfg!(test));
        tokio::spawn(async move {
            // A hung accessibility provider must not accumulate an unbounded number of worker threads.
            static WORKER: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
            let permit = WORKER.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(1))).clone().try_acquire_owned();
            let result = match permit {
                Err(_) => Err("本地控件查询忙，交给普通流程处理".into()),
                Ok(permit) => {
                    let job = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        if simulated { return Err("模拟模式不查询真实应用或控件".into()); }
                        match command {
                            Command::Open(name) => {
                                let apps = local_commands::installed_apps();
                                local_commands::app_name(&name, apps).map(|name| Prepared { actions: vec![Action::OpenApp { name }], confirm: None })
                                    .ok_or_else(|| "没有找到唯一对应的已安装应用".into())
                            }
                            Command::Button(label) => crate::local_accessibility::button(window, &label).map_err(|e| format!("{e:#}")),
                            _ => unreachable!("resolved above"),
                        }
                    });
                    match tokio::time::timeout(Duration::from_millis(1200), job).await {
                        Ok(Ok(result)) => result,
                        Ok(Err(_)) => Err("本地查询未完成".into()),
                        Err(_) => Err("本地查询超时，交给普通流程处理".into()),
                    }
                }
            };
            let _ = tx.send(Ev::LocalResolved(Resolved { task, generation, result }));
        });
    }

    pub(super) fn on_local_resolved(&mut self, result: Resolved) {
        let Some(pending) = self.local_pending.take_if(|p| p.task == result.task && p.generation == result.generation) else { return };
        if self.task.id != pending.task || self.generation.load(Ordering::Relaxed) != pending.generation || self.session.is_none() {
            return;
        }
        if self.foreground() != pending.window {
            self.log.ev("local_cancelled", json!({"why": "foreground changed"}));
            ui::note("前台窗口已切换，本地指令未执行");
            return self.finish_local(false);
        }
        let prepared = match result.result {
            Ok(prepared) => prepared,
            Err(why) => return self.fallback_local(&why),
        };
        if let Some(what) = prepared.confirm.filter(|_| !pending.approved) {
            let id = self.next_id();
            self.start_confirm(id, String::new(), what);
            self.local_confirmation = Some(pending);
            return;
        }
        self.run_local(prepared.actions, pending.frame);
    }

    fn fallback_local(&mut self, why: &str) {
        self.local_pending = None;
        self.log.ev("local_fallback", json!({"why": why}));
        self.task.local = false;
        self.ask("speech");
    }

    pub(super) fn confirm_local(&mut self, pending: Pending) {
        if self.foreground() != pending.window {
            ui::note("前台窗口已切换，请重新下达指令");
            return self.finish_local(false);
        }
        // Resolve the button again after confirmation; never reuse old coordinates.
        self.resolve_local(pending.command, true);
    }

    fn run_local(&mut self, actions: Vec<Action>, frame: Arc<Frame>) {
        let mut actions = actions.into_iter();
        let Some(first) = actions.next() else { return self.finish_local(false) };
        let id = self.next_id();
        let basis = Basis { frame, foreground: self.foreground(), marks: self.ink.watch.rev(), insist: false };
        let queue = actions.map(|action| Queued { action, call: String::new(), target: None }).collect();
        self.acting = Some(Acting { flight: id, heard: self.task.heard.len(), generation: self.generation.load(Ordering::Relaxed), seen: basis.clone(), front: basis.foreground,
            basis, running: None, queue, closed: true, idle: None, pressed: vec![], insist: false });
        self.task.unseen = None;
        self.task.again = None;
        self.task.wait_anew();
        self.log.ev("local_command", json!({"id": id, "action": first.name(), "ms": self.task.last_heard.elapsed().as_millis() as u64, "model_requests": 0}));
        self.announce();
        self.begin(first, String::new(), None, false);
    }

    pub(super) fn finish_local(&mut self, success: bool) {
        self.local_pending = None;
        self.local_confirmation = None;
        self.task.resting = true;
        self.task.silence_looks = SILENCE_LOOKS;
        self.task.unseen = None;
        self.task.again = None;
        self.log.ev("local_done", json!({"success": success}));
        if success { self.finish(); } else { self.task.finished = Some(Instant::now()); }
    }
}
