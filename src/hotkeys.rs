use std::collections::HashMap;

use anyhow::{anyhow, Context, Result};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::GlobalHotKeyManager;

use crate::config::HotkeyConfig;
use crate::events::HotkeyAction;

pub struct HotkeyManager {
    manager: GlobalHotKeyManager,
    registered: Vec<HotKey>,
    id_to_action: HashMap<u32, HotkeyAction>,
}

impl HotkeyManager {
    pub fn new() -> Result<Self> {
        let manager =
            GlobalHotKeyManager::new().context("Failed to initialize GlobalHotKeyManager")?;
        Ok(Self {
            manager,
            registered: Vec::new(),
            id_to_action: HashMap::new(),
        })
    }

    pub fn lookup_action(&self, id: u32) -> Option<HotkeyAction> {
        self.id_to_action.get(&id).copied()
    }

    /// Unregisters existing hotkeys and registers the full `HotkeyConfig`.
    /// Returns a list of human-readable conflict warnings (if any individual shortcut failed).
    pub fn apply_config(&mut self, cfg: &HotkeyConfig) -> Vec<String> {
        self.unregister_all();
        let bindings = [
            (HotkeyAction::Fullscreen, &cfg.fullscreen),
            (HotkeyAction::Region, &cfg.region),
            (HotkeyAction::RecordToggle, &cfg.record_toggle),
            (HotkeyAction::RecordRegion, &cfg.record_region),
            (HotkeyAction::OcrRegion, &cfg.ocr_region),
            (HotkeyAction::ActiveWindow, &cfg.active_window),
            (HotkeyAction::DelayedRegion, &cfg.delayed_region),
            (HotkeyAction::SaveReplay, &cfg.save_replay),
        ];

        let mut warnings = Vec::new();
        for (action, raw) in bindings {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            match parse_hotkey(trimmed) {
                Ok(hk) => {
                    if let Err(err) = self.manager.register(hk) {
                        let msg = format!(
                            "{} ({trimmed}) could not be registered: {err}",
                            action.label()
                        );
                        tracing::warn!("{msg}");
                        warnings.push(msg);
                    } else {
                        self.id_to_action.insert(hk.id(), action);
                        self.registered.push(hk);
                    }
                }
                Err(err) => {
                    let msg = format!("Invalid hotkey for {} ('{trimmed}'): {err}", action.label());
                    tracing::warn!("{msg}");
                    warnings.push(msg);
                }
            }
        }
        warnings
    }

    pub fn unregister_all(&mut self) {
        for hk in self.registered.drain(..) {
            if let Err(err) = self.manager.unregister(hk) {
                tracing::debug!("Failed to unregister hotkey {:?}: {err}", hk);
            }
        }
        self.id_to_action.clear();
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.unregister_all();
    }
}

/// Parses a human-readable hotkey string such as `"Ctrl+Shift+1"` or `"Alt+PrintScreen"`.
pub fn parse_hotkey(input: &str) -> Result<HotKey> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Hotkey string cannot be empty"));
    }

    let mut modifiers = Modifiers::empty();
    let mut key_code: Option<Code> = None;

    for raw_part in trimmed.split('+') {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            return Err(anyhow!("Empty token in hotkey '{trimmed}'"));
        }
        match part.as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "shift" => modifiers |= Modifiers::SHIFT,
            "alt" | "option" => modifiers |= Modifiers::ALT,
            "win" | "super" | "meta" | "cmd" => modifiers |= Modifiers::SUPER,
            other => {
                if key_code.is_some() {
                    return Err(anyhow!(
                        "Multiple primary keys specified in hotkey '{trimmed}'"
                    ));
                }
                key_code = Some(parse_key_code(other)?);
            }
        }
    }

    let code = key_code.ok_or_else(|| anyhow!("No primary key found in hotkey '{trimmed}'"))?;
    let mods = if modifiers.is_empty() {
        None
    } else {
        Some(modifiers)
    };
    Ok(HotKey::new(mods, code))
}

fn parse_key_code(token: &str) -> Result<Code> {
    let code = match token {
        "0" | "digit0" => Code::Digit0,
        "1" | "digit1" => Code::Digit1,
        "2" | "digit2" => Code::Digit2,
        "3" | "digit3" => Code::Digit3,
        "4" | "digit4" => Code::Digit4,
        "5" | "digit5" => Code::Digit5,
        "6" | "digit6" => Code::Digit6,
        "7" | "digit7" => Code::Digit7,
        "8" | "digit8" => Code::Digit8,
        "9" | "digit9" => Code::Digit9,
        "a" => Code::KeyA,
        "b" => Code::KeyB,
        "c" => Code::KeyC,
        "d" => Code::KeyD,
        "e" => Code::KeyE,
        "f" => Code::KeyF,
        "g" => Code::KeyG,
        "h" => Code::KeyH,
        "i" => Code::KeyI,
        "j" => Code::KeyJ,
        "k" => Code::KeyK,
        "l" => Code::KeyL,
        "m" => Code::KeyM,
        "n" => Code::KeyN,
        "o" => Code::KeyO,
        "p" => Code::KeyP,
        "q" => Code::KeyQ,
        "r" => Code::KeyR,
        "s" => Code::KeyS,
        "t" => Code::KeyT,
        "u" => Code::KeyU,
        "v" => Code::KeyV,
        "w" => Code::KeyW,
        "x" => Code::KeyX,
        "y" => Code::KeyY,
        "z" => Code::KeyZ,
        "f1" => Code::F1,
        "f2" => Code::F2,
        "f3" => Code::F3,
        "f4" => Code::F4,
        "f5" => Code::F5,
        "f6" => Code::F6,
        "f7" => Code::F7,
        "f8" => Code::F8,
        "f9" => Code::F9,
        "f10" => Code::F10,
        "f11" => Code::F11,
        "f12" => Code::F12,
        "f13" => Code::F13,
        "f14" => Code::F14,
        "f15" => Code::F15,
        "f16" => Code::F16,
        "f17" => Code::F17,
        "f18" => Code::F18,
        "f19" => Code::F19,
        "f20" => Code::F20,
        "printscreen" | "prtsc" | "prntscrn" | "snapshot" => Code::PrintScreen,
        "insert" | "ins" => Code::Insert,
        "delete" | "del" => Code::Delete,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" | "pgup" => Code::PageUp,
        "pagedown" | "pgdn" => Code::PageDown,
        "space" => Code::Space,
        "enter" | "return" => Code::Enter,
        "escape" | "esc" => Code::Escape,
        "backspace" => Code::Backspace,
        "tab" => Code::Tab,
        "up" | "arrowup" => Code::ArrowUp,
        "down" | "arrowdown" => Code::ArrowDown,
        "left" | "arrowleft" => Code::ArrowLeft,
        "right" | "arrowright" => Code::ArrowRight,
        "-" | "minus" => Code::Minus,
        "=" | "equal" => Code::Equal,
        "[" | "bracketleft" => Code::BracketLeft,
        "]" | "bracketright" => Code::BracketRight,
        "\\" | "backslash" => Code::Backslash,
        ";" | "semicolon" => Code::Semicolon,
        "'" | "quote" => Code::Quote,
        "," | "comma" => Code::Comma,
        "." | "period" => Code::Period,
        "/" | "slash" => Code::Slash,
        "`" | "backquote" | "grave" => Code::Backquote,
        _ => return Err(anyhow!("Unsupported key token '{token}'")),
    };
    Ok(code)
}

/// Formats an egui key + modifiers combination into a QuickCap hotkey string.
pub fn format_egui_hotkey(mods: egui::Modifiers, key: egui::Key) -> Option<String> {
    let key_name = match key {
        egui::Key::Num0 => "0",
        egui::Key::Num1 => "1",
        egui::Key::Num2 => "2",
        egui::Key::Num3 => "3",
        egui::Key::Num4 => "4",
        egui::Key::Num5 => "5",
        egui::Key::Num6 => "6",
        egui::Key::Num7 => "7",
        egui::Key::Num8 => "8",
        egui::Key::Num9 => "9",
        egui::Key::A => "A",
        egui::Key::B => "B",
        egui::Key::C => "C",
        egui::Key::D => "D",
        egui::Key::E => "E",
        egui::Key::F => "F",
        egui::Key::G => "G",
        egui::Key::H => "H",
        egui::Key::I => "I",
        egui::Key::J => "J",
        egui::Key::K => "K",
        egui::Key::L => "L",
        egui::Key::M => "M",
        egui::Key::N => "N",
        egui::Key::O => "O",
        egui::Key::P => "P",
        egui::Key::Q => "Q",
        egui::Key::R => "R",
        egui::Key::S => "S",
        egui::Key::T => "T",
        egui::Key::U => "U",
        egui::Key::V => "V",
        egui::Key::W => "W",
        egui::Key::X => "X",
        egui::Key::Y => "Y",
        egui::Key::Z => "Z",
        egui::Key::F1 => "F1",
        egui::Key::F2 => "F2",
        egui::Key::F3 => "F3",
        egui::Key::F4 => "F4",
        egui::Key::F5 => "F5",
        egui::Key::F6 => "F6",
        egui::Key::F7 => "F7",
        egui::Key::F8 => "F8",
        egui::Key::F9 => "F9",
        egui::Key::F10 => "F10",
        egui::Key::F11 => "F11",
        egui::Key::F12 => "F12",
        egui::Key::F13 => "F13",
        egui::Key::F14 => "F14",
        egui::Key::F15 => "F15",
        egui::Key::F16 => "F16",
        egui::Key::F17 => "F17",
        egui::Key::F18 => "F18",
        egui::Key::F19 => "F19",
        egui::Key::F20 => "F20",
        egui::Key::Insert => "Insert",
        egui::Key::Delete => "Delete",
        egui::Key::Home => "Home",
        egui::Key::End => "End",
        egui::Key::PageUp => "PageUp",
        egui::Key::PageDown => "PageDown",
        egui::Key::Space => "Space",
        egui::Key::ArrowUp => "Up",
        egui::Key::ArrowDown => "Down",
        egui::Key::ArrowLeft => "Left",
        egui::Key::ArrowRight => "Right",
        egui::Key::Minus => "-",
        egui::Key::Equals => "=",
        egui::Key::OpenBracket => "[",
        egui::Key::CloseBracket => "]",
        egui::Key::Backslash => "\\",
        egui::Key::Semicolon => ";",
        egui::Key::Quote => "'",
        egui::Key::Comma => ",",
        egui::Key::Period => ".",
        egui::Key::Slash => "/",
        egui::Key::Backtick => "`",
        _ => return None,
    };

    let mut parts = Vec::new();
    if mods.ctrl || mods.command {
        parts.push("Ctrl");
    }
    if mods.shift {
        parts.push("Shift");
    }
    if mods.alt {
        parts.push("Alt");
    }
    parts.push(key_name);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_valid_hotkeys_and_case_insensitivity() {
        let hk1 = parse_hotkey("Ctrl+Shift+1").expect("valid hotkey");
        assert_eq!(hk1.key, Code::Digit1);
        assert!(hk1.mods.contains(Modifiers::CONTROL));
        assert!(hk1.mods.contains(Modifiers::SHIFT));

        let hk2 = parse_hotkey("alt + printscreen").expect("valid alt+printscreen");
        assert_eq!(hk2.key, Code::PrintScreen);
        assert!(hk2.mods.contains(Modifiers::ALT));

        let hk3 = parse_hotkey("ctrl+alt+r").expect("valid ctrl+alt+r");
        assert_eq!(hk3.key, Code::KeyR);

        let hk4 = parse_hotkey("F9").expect("valid function key");
        assert_eq!(hk4.key, Code::F9);
        assert!(hk4.mods.is_empty());
    }

    #[test]
    fn parse_malformed_hotkeys_returns_error() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Ctrl+Shift").is_err());
        assert!(parse_hotkey("Ctrl++A").is_err());
        assert!(parse_hotkey("Ctrl+UnknownKey").is_err());
        assert!(parse_hotkey("Ctrl+A+B").is_err());
    }
}
