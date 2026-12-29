//! Strict, local parsing of complete desktop commands. Uncertain language stays with the model.
use crate::action::Action;
use crate::keys::Combo;

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Actions(Vec<Action>),
    Open(String),
    Scroll { down: bool, notches: i32 },
    Pointer { kind: u8 },
    Button(String),
}

#[derive(Clone, Debug)]
pub struct Prepared {
    pub actions: Vec<Action>,
    pub confirm: Option<String>,
}

fn polite(mut s: &str) -> &str {
    s = s.trim();
    for _ in 0..3 {
        if let Some(rest) = ["麻烦你", "麻烦", "请你", "请", "帮我", "替我", "给我"].iter().find_map(|p| s.strip_prefix(p)) {
            s = rest.trim_start_matches(['，', ',', ' ']);
        } else { break; }
    }
    s
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect()
}

fn number(s: &str) -> Option<i32> {
    if let Ok(n) = s.parse::<i32>() {
        return (1..=30).contains(&n).then_some(n);
    }
    let digit = |s| match s { "一" => Some(1), "二" | "两" => Some(2), "三" => Some(3), "四" => Some(4), "五" => Some(5), "六" => Some(6), "七" => Some(7), "八" => Some(8), "九" => Some(9), _ => None };
    if let Some((tens, ones)) = s.split_once('十') {
        let n = if tens.is_empty() { 1 } else { digit(tens)? } * 10 + if ones.is_empty() { 0 } else { digit(ones)? };
        return (1..=30).contains(&n).then_some(n);
    }
    digit(s)
}

fn key(keys: &str) -> Command {
    Command::Actions(vec![Action::Hotkey { keys: keys.into() }])
}

fn text(s: &str) -> Option<Command> {
    let value = ["输入文字", "输入文本", "键入", "输入", "type "].iter().find_map(|p| s.strip_prefix(p))?;
    if value.starts_with(['法', '框']) || ["不了", "的时候", "什么", "怎么", "是否", "不要"].iter().any(|p| value.starts_with(p)) {
        return None;
    }
    let value = value.trim_start_matches(['：', ':', ' ']);
    let value = [('“', '”'), ('「', '」'), ('"', '"')].iter().find_map(|(a, b)| value.strip_prefix(*a)?.strip_suffix(*b)).unwrap_or(value);
    (!value.is_empty() && value.chars().count() <= 500 && !value.contains(['\n', '\r', '\t'])).then(|| Command::Actions(vec![Action::Type { text: value.into() }]))
}

/// Only a complete, explicit command is accepted. Dictation is literal; other multi-step requests are not shortened.
pub fn parse(words: &str) -> Option<Command> {
    let raw = polite(words);
    if let Some(t) = text(raw) {
        return Some(t);
    }
    if raw.contains(['\n', '\r', '?', '？', ';', '；']) {
        return None;
    }
    let raw = raw.trim_end_matches(['。', '.', '！', '!', ' ', '吧', '呀', '啊']);
    if raw.is_empty() || raw.chars().count() > 100 || ["然后", "接着", "并且", "之后", "再打开", "并打开", "如果", "不要", "先别", "能否", "能不能", "怎么", "如何", "吗", "是否", "或者", "或是", "等到"].iter().any(|p| raw.contains(p)) {
        return None;
    }
    let s = clean(raw);
    if matches!(s.as_str(), "最小化窗口" | "最小化当前窗口") {
        return Some(Command::Actions(vec![Action::Hotkey { keys: "alt+space".into() }, Action::Hotkey { keys: "n".into() }]));
    }
    let keys = match s.as_str() {
        "复制" | "复制一下" | "复制选中内容" | "copy" => "ctrl+c",
        "粘贴" | "粘贴一下" | "粘贴内容" | "paste" => "ctrl+v",
        "剪切" | "剪切选中内容" | "cut" => "ctrl+x",
        "全选" | "全部选中" | "selectall" => "ctrl+a",
        "撤销" | "撤销上一步" | "undo" => "ctrl+z",
        "重做" | "恢复上一步" | "redo" => "ctrl+y",
        "保存" | "保存一下" | "保存文件" | "保存文档" | "save" => "ctrl+s",
        "另存为" => "ctrl+shift+s",
        "查找" | "打开查找" => "ctrl+f",
        "刷新" | "刷新页面" | "刷新一下" | "refresh" => "f5",
        "强制刷新" => "ctrl+f5",
        "新建标签页" | "打开新标签页" | "newtab" => "ctrl+t",
        "关闭标签页" | "关闭当前标签页" | "closetab" => "ctrl+w",
        "恢复关闭的标签页" | "重新打开关闭的标签页" => "ctrl+shift+t",
        "下一个标签页" | "切换到下一个标签页" => "ctrl+tab",
        "上一个标签页" | "切换到上一个标签页" => "ctrl+shift+tab",
        "后退" | "返回上一页" | "浏览器后退" => "alt+left",
        "前进" | "浏览器前进" => "alt+right",
        "选中地址栏" | "定位地址栏" | "打开地址栏" => "ctrl+l",
        "放大页面" | "页面放大" => "ctrl++",
        "缩小页面" | "页面缩小" => "ctrl+-",
        "恢复页面缩放" | "重置缩放" => "ctrl+0",
        "全屏" | "切换全屏" => "f11",
        "打开设置" | "打开系统设置" | "打开windows设置" => "win+i",
        "打开开始菜单" | "显示开始菜单" => "win",
        "打开系统搜索" => "win+s",
        "打开截图工具" => "win+shift+s",
        "显示桌面" | "回到桌面" => "win+d",
        "最小化所有窗口" => "win+m",
        "最大化窗口" | "最大化当前窗口" => "win+up",
        "窗口靠左" | "窗口放到左边" => "win+left",
        "窗口靠右" | "窗口放到右边" => "win+right",
        "关闭窗口" | "关闭当前窗口" | "关闭这个窗口" | "退出当前程序" => "alt+f4",
        "切换窗口" | "下一个窗口" => "alt+tab",
        "上一个窗口" => "alt+shift+tab",
        "切换输入法" => "win+space",
        "向下翻页" | "往下翻页" | "向下翻一页" | "往下翻一页" | "下翻一页" | "下一屏" | "pagedown" => "pagedown",
        "向上翻页" | "往上翻页" | "向上翻一页" | "往上翻一页" | "上翻一页" | "上一屏" | "pageup" => "pageup",
        "回到顶部" | "滚到顶部" | "滚动到顶部" | "滚到最上面" | "翻到顶部" => "ctrl+home",
        "滚到底部" | "滚动到底部" | "滚到最下面" | "翻到底部" => "ctrl+end",
        "按回车" | "按一下回车" | "回车" | "按下回车键" => "enter",
        "按空格" | "按一下空格" | "按空格键" => "space",
        "按退出键" | "按esc" => "esc",
        _ => "",
    };
    if !keys.is_empty() {
        return Some(key(keys));
    }
    let directions = [("向下滚动", true), ("往下滚动", true), ("向下滚", true), ("往下滚", true), ("下滑", true), ("向下滑动", true), ("往下滑动", true), ("向下滑", true), ("往下滑", true), ("向上滚动", false), ("往上滚动", false), ("向上滚", false), ("往上滚", false), ("上滑", false), ("向上滑动", false), ("往上滑动", false), ("向上滑", false), ("往上滑", false), ("scrolldown", true), ("scrollup", false)];
    let scroll = s.strip_prefix('再').unwrap_or(&s);
    for (prefix, down) in directions {
        if let Some(rest) = scroll.strip_prefix(prefix) {
            let notches = match rest {
                "" => 3,
                "一下" | "一点" | "一点点" | "点" | "一小段" => 1,
                "一大段" | "多一点" => 6,
                _ => number(rest.strip_suffix('格').or_else(|| rest.strip_suffix('下')).or_else(|| rest.strip_suffix('次')).unwrap_or(rest))?,
            };
            return Some(Command::Scroll { down, notches });
        }
    }
    match s.as_str() {
        "单击" | "单击鼠标" | "点击当前位置" | "点击鼠标当前位置" | "鼠标左键" => return Some(Command::Pointer { kind: 1 }),
        "双击" | "双击鼠标" | "双击当前位置" => return Some(Command::Pointer { kind: 2 }),
        "右键" | "点击右键" | "鼠标右键" | "右键单击" => return Some(Command::Pointer { kind: 3 }),
        _ => {}
    }
    if let Some(name) = ["打开应用", "启动应用", "打开程序", "启动程序", "打开", "启动", "open ", "launch "].iter().find_map(|p| raw.strip_prefix(p)) {
        let name = name.trim().trim_matches(['“', '”', '"', '「', '」']);
        // Names only, never commands, paths, URLs, questions or a list of tasks.
        if !name.is_empty() && name.chars().count() <= 60 && !name.contains(['，', ',', '、', '&', '|', ';', '；', '/', '\\', ':', '=', '\n', '\r']) {
            return Some(Command::Open(name.into()));
        }
        return None;
    }
    if let Some(rest) = ["按快捷键", "按下", "按一下", "按", "press "].iter().find_map(|p| raw.strip_prefix(p)) {
        let rest = rest.trim().trim_end_matches('键');
        let aliases = [("回车", "enter"), ("空格", "space"), ("退格", "backspace"), ("删除", "delete"), ("制表", "tab"), ("上方向", "up"), ("下方向", "down"), ("左方向", "left"), ("右方向", "right"), ("控制", "ctrl"), ("加号", "+"), ("加", "+"), ("＋", "+")];
        let mut combo = rest.to_lowercase();
        for (a, b) in aliases { combo = combo.replace(a, b); }
        combo.retain(|c| !c.is_whitespace());
        if let Ok(c) = Combo::parse(&combo) && c.main().is_some() {
            return Some(key(&combo));
        }
    }
    if let Some(label) = ["点击一下", "点击下", "点一下", "点击", "点按", "点"].iter().find_map(|p| raw.strip_prefix(p)) {
        let label = label.trim().trim_end_matches("按钮").trim().trim_matches(['“', '”', '"', '「', '」']);
        if !label.is_empty() && label.chars().count() <= 30 && !["这个", "那个", "这里", "那里", "上面", "下面", "左边", "右边", "红色", "绿色", "旁边"].iter().any(|p| label.contains(p)) && !label.contains(['，', ',', '、']) {
            return Some(Command::Button(label.into()));
        }
    }
    None
}

/// Keep a possible local command out of speculative model calls until the utterance is complete.
pub fn candidate(words: &str) -> bool {
    if parse(words).is_some() { return true; }
    let s = polite(words).trim().to_lowercase();
    if s.is_empty() && !words.trim().is_empty() { return true; }
    ["打开", "启动", "输入", "键入", "按", "按下", "点击", "点一下", "往下", "往上", "向下", "向上", "open", "launch", "type", "press", "scroll"].iter().any(|prefix| prefix.starts_with(&s)) && !s.is_empty()
}

pub fn installed_apps() -> &'static [String] {
    static APPS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    APPS.get_or_init(|| crate::start_menu::all_programs().unwrap_or_default())
}

/// Exact names (ignoring case and spacing), with only known, deterministic aliases.
pub fn app_name(wanted: &str, installed: &[String]) -> Option<String> {
    let wanted = clean(wanted);
    let aliases: &[&str] = match wanted.as_str() {
        "记事本" | "notepad" => &["记事本", "notepad", "windows notepad"],
        "计算器" | "calculator" => &["计算器", "calculator", "windows calculator"],
        "文件管理器" | "资源管理器" | "文件资源管理器" | "explorer" => return Some("文件资源管理器".into()),
        "任务管理器" | "taskmanager" => return Some("任务管理器".into()),
        "谷歌浏览器" | "chrome" | "googlechrome" => &["Google Chrome"],
        "edge" | "微软浏览器" | "microsoftedge" => &["Microsoft Edge"],
        "火狐浏览器" | "firefox" => &["Mozilla Firefox", "Firefox"],
        "微信" | "wechat" | "weixin" => &["微信", "WeChat", "Weixin"],
        "vscode" | "visualstudiocode" => &["Visual Studio Code"],
        _ => &[],
    };
    let mut matches = installed.iter().filter(|name| clean(name) == wanted || aliases.iter().any(|a| clean(name) == clean(a)));
    let name = matches.next()?.clone();
    matches.next().is_none().then_some(name)
}

pub fn key_needs_confirmation(keys: &str) -> bool {
    let Ok(combo) = Combo::parse(keys) else { return true };
    ["shift+delete", "ctrl+enter", "ctrl+shift+enter"].iter().any(|key| Combo::parse(key).is_ok_and(|other| combo.same(&other)))
}

pub fn sensitive(context: &str) -> bool {
    let s = clean(context);
    ["删除", "清空", "覆盖", "替换文件", "付款", "支付", "购买", "转账", "发送", "提交", "授权", "权限", "管理员", "密码", "格式化", "卸载", "安装", "运行此", "执行命令", "delete", "erase", "payment", "purchase", "transfer", "send", "submit", "permission", "administrator", "password", "uninstall"].iter().any(|word| s.contains(word))
}

pub fn label_matches(wanted: &str, actual: &str) -> bool {
    let normalized = |s: &str| {
        let s = s.split("(&").next().unwrap_or(s);
        clean(s.trim_end_matches(['…', '.', '：', ':']))
    };
    let (a, b) = (normalized(wanted), normalized(actual));
    if a == b { return true; }
    [ &["确定", "确认", "ok"][..], &["取消", "cancel"], &["关闭", "close"], &["下一步", "next"], &["上一步", "back"], &["是", "yes"], &["否", "no"] ].iter().any(|group| group.contains(&a.as_str()) && group.contains(&b.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_commands_and_spoken_variants() {
        for (words, keys) in [("请复制一下。", "ctrl+c"), ("帮我粘贴", "ctrl+v"), ("撤销上一步", "ctrl+z"), ("保存文档", "ctrl+s"), ("按 Ctrl + Shift + S", "ctrl+shift+s"), ("按控制加A", "ctrl+a"), ("按一下回车键", "enter"), ("按F5", "f5"), ("关闭当前窗口", "alt+f4"), ("向下翻一页", "pagedown"), ("滚动到底部", "ctrl+end"), ("下一个标签页", "ctrl+tab")] {
            assert_eq!(parse(words), Some(key(keys)), "{words}");
        }
        assert_eq!(parse("打开计算器"), Some(Command::Open("计算器".into())));
        assert_eq!(parse("请启动 Visual Studio Code。"), Some(Command::Open("Visual Studio Code".into())));
        for words in ["往下滚动三格", "向下滚3下", "往下滚动3"] { assert_eq!(parse(words), Some(Command::Scroll { down: true, notches: 3 })); }
        assert_eq!(parse("再往上滚一点"), Some(Command::Scroll { down: false, notches: 1 }));
        assert_eq!(parse("往下滚动二十格"), Some(Command::Scroll { down: true, notches: 20 }));
        assert_eq!(parse("点击下确认"), Some(Command::Button("确认".into())));
        assert_eq!(parse("请点一下“取消”按钮"), Some(Command::Button("取消".into())));
        assert_eq!(parse("右键"), Some(Command::Pointer { kind: 3 }));
    }

    #[test]
    fn uncertain_and_multi_step_requests_are_not_shortened() {
        for words in ["不要打开记事本", "打开记事本然后输入你好", "打开记事本，再保存", "打开计算器吗", "如何打开计算器", "点击右边那个确认", "点击这个", "按Ctrl+C然后粘贴", "往下滚动31格", "往下滚动0格", "往下滚动-1格", "打开calc.exe /x", "打开https://example.com", "打开cmd /c del", "打开foo&bar", "输入法怎么切换", "复制这封邮件的内容并发给别人", "他说打开记事本", "请问能不能打开微信", "按住Ctrl", "按Ctrl+Alt+Delete然后确认"] {
            assert!(parse(words).is_none(), "{words}");
        }
    }

    #[test]
    fn dictation_is_literal_and_never_presses_enter() {
        for (words, text) in [("输入“你好，世界！”", "你好，世界！"), ("输入：然后打开计算器", "然后打开计算器"), ("输入hello world", "hello world"), ("type A+B", "A+B")] {
            assert_eq!(parse(words), Some(Command::Actions(vec![Action::Type { text: text.into() }])), "{words}");
        }
        assert!(parse("输入hello\nworld").is_none());
        assert!(parse("输入").is_none());
    }

    #[test]
    fn apps_need_a_unique_installed_name() {
        let apps = ["记事本", "Google Chrome", "Visual Studio Code", "微信"].map(String::from);
        assert_eq!(app_name("notepad", &apps).as_deref(), Some("记事本"));
        assert_eq!(app_name("谷歌浏览器", &apps).as_deref(), Some("Google Chrome"));
        assert_eq!(app_name("vscode", &apps).as_deref(), Some("Visual Studio Code"));
        assert!(app_name("记事", &apps).is_none());
        assert!(app_name("unknown.exe", &apps).is_none());
        assert!(app_name("微信", &["微信".into(), "WeChat".into()]).is_none());
    }

    #[test]
    fn button_names_are_exact_and_risky_dialogs_are_detected() {
        assert!(label_matches("确认", "确定(&O)"));
        assert!(label_matches("OK", "确认"));
        assert!(!label_matches("确认", "确认删除"));
        assert!(sensitive("确定要永久删除这些文件吗？"));
        assert!(sensitive("Confirm payment"));
        assert!(!sensitive("显示设置 确定 取消"));
        assert!(key_needs_confirmation("enter+shift+CTRL"));
        assert!(key_needs_confirmation("Delete+Shift"));
        assert!(!key_needs_confirmation("ctrl+s"));
    }
}
