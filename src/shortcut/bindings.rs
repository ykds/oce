use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
pub(crate) enum Command {
    Global,
    Run,
    QuickRun,
    Save,
    SaveAs,
    Find,
    History,
    Reopen,
    Complete,
    Cancel,
}

use Command::*;
const PRIMARY: u8 = if cfg!(target_os = "windows") {
    CTRL
} else {
    CMD
};
pub(super) const ACTIONS: [Command; 10] = [
    Global, QuickRun, Run, Save, SaveAs, Find, History, Reopen, Complete, Cancel,
];

impl Command {
    pub(super) fn title(self) -> &'static str {
        match self {
            Global => "唤起快捷查询",
            QuickRun => "快捷窗口执行查询",
            Run => "工作台执行查询",
            Save => "保存收藏",
            SaveAs => "另存为收藏",
            Find => "搜索收藏",
            History => "查询历史",
            Reopen => "恢复最近关闭的查询",
            Complete => "接受 SQL 补全",
            Cancel => "取消操作",
        }
    }

    pub(super) fn initial(self) -> Shortcut {
        let (key, modifiers) = match self {
            Global => return Shortcut::default(),
            QuickRun => ('\r', 0),
            Run => ('\r', PRIMARY),
            Save => ('S', PRIMARY),
            SaveAs => ('S', PRIMARY | SHIFT),
            Find => ('P', PRIMARY),
            History => ('Y', PRIMARY),
            Reopen => ('T', PRIMARY | SHIFT),
            Complete => ('\t', 0),
            Cancel => ('\x1b', 0),
        };
        Shortcut { key, modifiers }
    }

    pub(crate) fn binding(self, c: &Context) -> Shortcut {
        c.data(|d| d.get_temp(Id::new(("binding", self))))
            .unwrap_or_else(|| self.initial())
    }

    pub(crate) fn label(self, c: &Context) -> String {
        self.binding(c).label()
    }

    pub(crate) fn consume(self, c: &Context) -> bool {
        let shortcut = self.binding(c);
        c.input_mut(|i| shortcut.consume(i))
    }
}

impl Shortcut {
    pub(super) fn from_key(key: Key, m: Modifiers) -> Option<Self> {
        let key = match key {
            Key::Enter => '\r',
            Key::Tab => '\t',
            Key::Escape => '\x1b',
            _ if key.name().len() == 1 => key.name().chars().next()?,
            _ => return None,
        };
        // egui reports both command and ctrl for one physical Ctrl on Windows.
        let primary = if cfg!(target_os = "windows") {
            ((m.ctrl || m.command) as u8) * CTRL
        } else {
            (m.ctrl as u8) * CTRL | ((m.mac_cmd || m.command) as u8) * CMD
        };
        Some(Self {
            key,
            modifiers: primary | (m.alt as u8) * OPT | (m.shift as u8) * SHIFT,
        })
    }

    fn valid_for(self, action: Command) -> bool {
        if action == Global {
            return self.valid();
        }
        if self == action.initial() {
            return true;
        }
        let m = self.modifiers;
        if cfg!(target_os = "windows") && (m & CMD != 0 || m == CTRL && "ACVXZ".contains(self.key))
        {
            return false;
        }
        m < 16
            && m & (CMD | CTRL) != 0
            && (self.key.is_ascii_uppercase() || self.key.is_ascii_digit() || self.key == '\r')
            && !(m & CMD != 0 && m & (CTRL | OPT) == 0 && "ACVXZQWHM".contains(self.key))
    }

    pub(crate) fn label(self) -> String {
        let mut out = String::new();
        let symbols = if cfg!(target_os = "windows") {
            [
                (CTRL, "Ctrl+"),
                (OPT, "Alt+"),
                (SHIFT, "Shift+"),
                (CMD, "Win+"),
            ]
        } else {
            [(CTRL, "⌃"), (OPT, "⌥"), (SHIFT, "⇧"), (CMD, "⌘")]
        };
        for (bit, symbol) in symbols {
            if self.modifiers & bit != 0 {
                out.push_str(symbol);
            }
        }
        match self.key {
            '\r' => out.push_str("Enter"),
            '\t' => out.push_str("Tab"),
            '\x1b' => out.push_str("Esc"),
            k => out.push(k),
        }
        out
    }

    fn matches(self, event: &Event) -> bool {
        matches!(event, Event::Key{key,physical_key,modifiers,..}
            if Self::from_key(physical_key.unwrap_or(*key), *modifiers) == Some(self))
    }

    pub(crate) fn consume(self, input: &mut InputState) -> bool {
        let mut pressed = false;
        input.events.retain(|e| {
            if self.matches(e)
                && let Event::Key {
                    pressed: true,
                    repeat,
                    ..
                } = e
            {
                pressed |= !repeat;
                return false;
            }
            true
        });
        pressed
    }
}

// Retain the original top-level global shortcut fields for older installations.
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Bindings {
    #[serde(flatten)]
    pub(super) global: Shortcut,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    overrides: BTreeMap<Command, Shortcut>,
}

impl Bindings {
    pub(super) fn get(&self, action: Command) -> Shortcut {
        if action == Global {
            self.global
        } else {
            self.overrides
                .get(&action)
                .copied()
                .unwrap_or_else(|| action.initial())
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.overrides.contains_key(&Global) {
            return Err("无效的全局快捷键配置".into());
        }
        for (index, action) in ACTIONS.iter().copied().enumerate() {
            let binding = self.get(action);
            if !binding.valid_for(action) {
                return Err(if action == Global {
                    "请按至少两个修饰键和一个字母或数字"
                } else if cfg!(target_os = "windows") {
                    "请用 Ctrl 搭配字母、数字或回车，避开系统编辑键"
                } else {
                    "请用 ⌘ 或 ⌃ 搭配字母、数字或回车，避开系统编辑键"
                }
                .into());
            }
            // The two editors never handle the same input event.
            if let Some(other) = ACTIONS[..index].iter().find(|&&k| {
                let separate =
                    k == QuickRun && matches!(action, Run | Save | SaveAs | History | Reopen);
                !separate && self.get(k) == binding
            }) {
                return Err(format!(
                    "「{}」与「{}」的快捷键重复",
                    other.title(),
                    action.title()
                ));
            }
        }
        Ok(())
    }

    pub(super) fn changed(&self, action: Command, value: Shortcut) -> Result<Self, String> {
        let mut next = self.clone();
        if action == Global {
            next.global = value;
        } else if value == action.initial() {
            next.overrides.remove(&action);
        } else {
            next.overrides.insert(action, value);
        }
        next.validate()?;
        Ok(next)
    }

    pub(super) fn publish(&self, c: &Context) {
        c.data_mut(|d| {
            for action in ACTIONS {
                d.insert_temp(Id::new(("binding", action)), self.get(action));
            }
        });
    }
}

// egui modals handle Escape internally. Translate the configured cancel key once
// per viewport before widgets see it, keeping native Escape for IME composition.
pub(crate) fn map_cancel(c: &Context) {
    let cancel = Cancel.binding(c);
    if cancel == Cancel.initial() {
        return;
    }
    c.input_mut(|input| {
        if input.events.iter().any(|e| matches!(e, Event::Ime(_))) {
            return;
        }
        input.events.retain_mut(|event| {
            if cancel.matches(event) {
                if let Event::Key {
                    key,
                    physical_key,
                    modifiers,
                    ..
                } = event
                {
                    *key = Key::Escape;
                    *physical_key = Some(Key::Escape);
                    *modifiers = Modifiers::NONE;
                }
            } else if Cancel.initial().matches(event) {
                return false;
            }
            true
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn windows_ctrl_is_one_modifier() {
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        assert_eq!(Shortcut::from_key(Key::Enter, ctrl), Some(Run.initial()));
        assert_eq!(
            Shortcut::from_key(Key::J, ctrl | Modifiers::ALT),
            Some(Global.initial())
        );
        assert!(Shortcut::capture(Key::J, ctrl).is_none());
        assert_eq!(History.initial().label(), "Ctrl+Y");
        assert_eq!(Reopen.initial().label(), "Ctrl+Shift+T");
        assert_eq!(Global.initial().label(), "Ctrl+Alt+J");
    }

    #[test]
    fn legacy_global_survives_customizing_and_resetting_every_local_action() {
        let legacy = serde_json::json!({"key":"K","modifiers":11});
        let original: Bindings = serde_json::from_value(legacy.clone()).unwrap();
        original.validate().unwrap();
        for action in ACTIONS.into_iter().filter(|&a| a != Global) {
            let chord = Shortcut::from_key(Key::L, Modifiers::COMMAND).unwrap();
            let edited = original.changed(action, chord).unwrap();
            let saved = serde_json::to_vec(&edited).unwrap();
            let loaded: Bindings = serde_json::from_slice(&saved).unwrap();
            let c = Context::default();
            loaded.publish(&c);
            assert_eq!(
                action.label(&c),
                if cfg!(target_os = "windows") {
                    "Ctrl+L"
                } else {
                    "⌘L"
                }
            );
            let mut input = InputState::default();
            input.events = vec![event(Key::L, Modifiers::COMMAND)];
            assert!(action.binding(&c).consume(&mut input));
            assert!(!action.binding(&c).consume(&mut input));
            let reset = loaded.changed(action, action.initial()).unwrap();
            assert_eq!(serde_json::to_value(reset).unwrap(), legacy);
        }
    }

    #[test]
    fn rejects_collisions_and_plain_typing_but_allows_shared_execute() {
        let b = Bindings::default();
        assert!(b.changed(QuickRun, Run.initial()).is_ok());
        for key in [
            Save.initial(),
            Global.initial(),
            Shortcut::from_key(Key::A, Modifiers::NONE).unwrap(),
            Shortcut::from_key(Key::V, Modifiers::COMMAND).unwrap(),
        ] {
            assert!(b.changed(Find, key).is_err());
        }
        assert_eq!(b.get(Find), Find.initial());
    }

    #[test]
    fn remapping_replaces_previous_history_and_cancel_chords() {
        let c = Context::default();
        let mut app = App::new(&c);
        let b = Bindings::default()
            .changed(
                History,
                Shortcut::from_key(Key::L, Modifiers::COMMAND).unwrap(),
            )
            .unwrap()
            .changed(
                Cancel,
                Shortcut::from_key(Key::G, Modifiers::COMMAND).unwrap(),
            )
            .unwrap();
        b.publish(&c);
        for (key, modifiers, open) in [
            (Key::Y, Modifiers::COMMAND, false),
            (Key::L, Modifiers::COMMAND, true),
            (Key::Escape, Modifiers::NONE, true),
            (Key::G, Modifiers::COMMAND, false),
        ] {
            let input = RawInput {
                events: vec![event(key, modifiers)],
                ..Default::default()
            };
            let _ = c.run(input, |ctx| {
                map_cancel(ctx);
                app.history_keys(ctx);
                app.activity_dialog(ctx);
            });
            assert_eq!(app.activity.open.is_some(), open, "{key:?}");
        }
    }
}
