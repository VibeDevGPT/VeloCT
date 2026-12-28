use std::sync::{Mutex, OnceLock};

use crate::misc::start_logger;
use crate::search;
use crate::thread;
use crate::tt::TT;
use crate::types::IS_64BIT;

#[derive(Clone)]
enum OptionKind {
    Text,
    Flag,
    Action,
    Range { min: i32, max: i32 },
    Select(Vec<String>),
}

#[derive(Clone)]
struct ConfigEntry {
    name: String,
    default: String,
    value: String,
    kind: OptionKind,
    hook: Option<fn(&str)>,
}

impl ConfigEntry {
    fn text(name: &str, default: &str, hook: Option<fn(&str)>) -> Self {
        Self {
            name: name.into(),
            default: default.into(),
            value: default.into(),
            kind: OptionKind::Text,
            hook,
        }
    }

    fn flag(name: &str, default: bool, hook: Option<fn(&str)>) -> Self {
        let s = if default { "true" } else { "false" };
        Self {
            name: name.into(),
            default: s.into(),
            value: s.into(),
            kind: OptionKind::Flag,
            hook,
        }
    }

    fn action(name: &str, hook: Option<fn(&str)>) -> Self {
        Self {
            name: name.into(),
            default: String::new(),
            value: String::new(),
            kind: OptionKind::Action,
            hook,
        }
    }

    fn range(name: &str, default: i32, min: i32, max: i32, hook: Option<fn(&str)>) -> Self {
        Self {
            name: name.into(),
            default: default.to_string(),
            value: default.to_string(),
            kind: OptionKind::Range { min, max },
            hook,
        }
    }

    fn select(name: &str, default: &str, choices: &[&str], hook: Option<fn(&str)>) -> Self {
        Self {
            name: name.into(),
            default: default.into(),
            value: default.into(),
            kind: OptionKind::Select(choices.iter().map(|s| (*s).to_string()).collect()),
            hook,
        }
    }

    fn format_uci(&self) -> String {
        match &self.kind {
            OptionKind::Text => format!("\noption name {} type string default {}", self.name, self.default),
            OptionKind::Flag => format!("\noption name {} type check default {}", self.name, self.default),
            OptionKind::Action => format!("\noption name {} type button", self.name),
            OptionKind::Range { min, max } => {
                format!("\noption name {} type spin default {} min {} max {}", self.name, self.default, min, max)
            }
            OptionKind::Select(choices) => {
                let mut line = format!("\noption name {} type combo default {}", self.name, self.default);
                for c in choices {
                    line.push_str(" var ");
                    line.push_str(c);
                }
                line
            }
        }
    }
}

static CONFIG: OnceLock<Mutex<Vec<ConfigEntry>>> = OnceLock::new();

fn clear_hash_hook(_: &str) {
    search::clear();
}

fn resize_hash_hook(val: &str) {
    if let Ok(mb) = val.parse::<f64>() {
        unsafe { TT.resize(mb as usize) };
    }
}

fn logger_hook(val: &str) {
    start_logger(val);
}

fn threads_hook(val: &str) {
    if let Ok(n) = val.parse::<f64>() {
        thread::set_threads(n as usize);
    }
}

pub fn init() {
    let max_hash = if IS_64BIT { 131072 } else { 2048 };
    let entries = vec![
        ConfigEntry::text("Debug Log File", "", Some(logger_hook)),
        ConfigEntry::range("Contempt", 24, -100, 100, None),
        ConfigEntry::select("Analysis Contempt", "Both", &["Off", "White", "Black", "Both"], None),
        ConfigEntry::range("Threads", 1, 1, 512, Some(threads_hook)),
        ConfigEntry::range("Hash", 16, 1, max_hash, Some(resize_hash_hook)),
        ConfigEntry::action("Clear Hash", Some(clear_hash_hook)),
        ConfigEntry::flag("Ponder", false, None),
        ConfigEntry::range("MultiPV", 1, 1, 500, None),
        ConfigEntry::range("Skill Level", 20, 0, 20, None),
        ConfigEntry::range("Move Overhead", 30, 0, 5000, None),
        ConfigEntry::range("Minimum Thinking Time", 20, 0, 5000, None),
        ConfigEntry::range("Slow Mover", 84, 10, 1000, None),
        ConfigEntry::range("nodestime", 0, 0, 10000, None),
        ConfigEntry::flag("UCI_Chess960", false, None),
        ConfigEntry::flag("UCI_AnalyseMode", false, None),
        ConfigEntry::flag("UCI_LimitStrength", false, None),
        ConfigEntry::range("UCI_Elo", 1350, 1350, 2850, None),
        ConfigEntry::text("SyzygyPath", "<empty>", None),
        ConfigEntry::range("SyzygyProbeDepth", 1, 1, 100, None),
        ConfigEntry::flag("Syzygy50MoveRule", true, None),
        ConfigEntry::range("SyzygyProbeLimit", 7, 0, 7, None),
    ];

    let _ = CONFIG.set(Mutex::new(entries));
}

pub fn set_option(name: &str, val: &str) -> bool {
    let hook = {
        let mut list = CONFIG.get().unwrap().lock().unwrap();
        let Some(entry) = list.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) else {
            return false;
        };

        let valid = match &entry.kind {
            OptionKind::Action => true,
            OptionKind::Text => !val.is_empty(),
            OptionKind::Flag => val == "true" || val == "false",
            OptionKind::Range { min, max } => {
                val.parse::<f64>().map_or(false, |v| v >= *min as f64 && v <= *max as f64)
            }
            OptionKind::Select(choices) => choices.iter().any(|c| c.eq_ignore_ascii_case(val)),
        };

        if !valid {
            return true;
        }

        if !matches!(entry.kind, OptionKind::Action) {
            entry.value = val.to_string();
        }
        entry.hook
    };

    if let Some(cb) = hook {
        cb(val);
    }
    true
}

pub fn get_int(name: &str) -> i32 {
    let list = CONFIG.get().unwrap().lock().unwrap();
    list.iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .and_then(|e| e.value.parse::<f64>().ok())
        .map(|v| v as i32)
        .unwrap_or(0)
}

pub fn get_bool(name: &str) -> bool {
    let list = CONFIG.get().unwrap().lock().unwrap();
    list.iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .map(|e| e.value == "true")
        .unwrap_or(false)
}

pub fn get_string(name: &str) -> String {
    let list = CONFIG.get().unwrap().lock().unwrap();
    list.iter()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .map(|e| e.value.clone())
        .unwrap_or_default()
}

pub fn print_options() -> String {
    let list = CONFIG.get().unwrap().lock().unwrap();
    list.iter().map(ConfigEntry::format_uci).collect()
}
