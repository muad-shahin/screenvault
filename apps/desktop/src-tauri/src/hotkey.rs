//! Global-hotkey parsing: settings store a human string like
//! `Ctrl+Shift+R`; this converts it to a `tauri-plugin-global-shortcut`
//! `Shortcut`. The settings recorder in the UI produces the same format.

use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

/// Parse `Ctrl+Shift+R` (also `Control`, `Alt`, `Super`/`Meta`/`Cmd`,
/// letters, digits, F1–F12, Space, and a few named keys). Returns a
/// human-readable error for the Settings badge instead of panicking.
pub fn parse_hotkey(input: &str) -> Result<Shortcut, String> {
    let mut modifiers = Modifiers::empty();
    let mut code: Option<Code> = None;
    for part in input.split('+') {
        let part = part.trim();
        if part.is_empty() {
            return Err(format!("invalid hotkey '{input}'"));
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "alt" | "option" => modifiers |= Modifiers::ALT,
            "shift" => modifiers |= Modifiers::SHIFT,
            "super" | "meta" | "cmd" | "command" | "win" => modifiers |= Modifiers::SUPER,
            key => {
                if code.is_some() {
                    return Err(format!("hotkey '{input}' has more than one key"));
                }
                code = Some(key_code(key).ok_or_else(|| format!("unknown key '{part}'"))?);
            }
        }
    }
    let code = code.ok_or_else(|| format!("hotkey '{input}' has no key"))?;
    Ok(Shortcut::new(
        if modifiers.is_empty() {
            None
        } else {
            Some(modifiers)
        },
        code,
    ))
}

fn key_code(key: &str) -> Option<Code> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some(match c {
            'a' => Code::KeyA,
            'b' => Code::KeyB,
            'c' => Code::KeyC,
            'd' => Code::KeyD,
            'e' => Code::KeyE,
            'f' => Code::KeyF,
            'g' => Code::KeyG,
            'h' => Code::KeyH,
            'i' => Code::KeyI,
            'j' => Code::KeyJ,
            'k' => Code::KeyK,
            'l' => Code::KeyL,
            'm' => Code::KeyM,
            'n' => Code::KeyN,
            'o' => Code::KeyO,
            'p' => Code::KeyP,
            'q' => Code::KeyQ,
            'r' => Code::KeyR,
            's' => Code::KeyS,
            't' => Code::KeyT,
            'u' => Code::KeyU,
            'v' => Code::KeyV,
            'w' => Code::KeyW,
            'x' => Code::KeyX,
            'y' => Code::KeyY,
            _ => Code::KeyZ,
        }),
        (Some(c), None) if c.is_ascii_digit() => Some(match c {
            '0' => Code::Digit0,
            '1' => Code::Digit1,
            '2' => Code::Digit2,
            '3' => Code::Digit3,
            '4' => Code::Digit4,
            '5' => Code::Digit5,
            '6' => Code::Digit6,
            '7' => Code::Digit7,
            '8' => Code::Digit8,
            _ => Code::Digit9,
        }),
        _ => match key {
            "space" => Some(Code::Space),
            "enter" | "return" => Some(Code::Enter),
            "tab" => Some(Code::Tab),
            "escape" | "esc" => Some(Code::Escape),
            "backspace" => Some(Code::Backspace),
            "delete" | "del" => Some(Code::Delete),
            "home" => Some(Code::Home),
            "end" => Some(Code::End),
            "pageup" => Some(Code::PageUp),
            "pagedown" => Some(Code::PageDown),
            "arrowup" | "up" => Some(Code::ArrowUp),
            "arrowdown" | "down" => Some(Code::ArrowDown),
            "arrowleft" | "left" => Some(Code::ArrowLeft),
            "arrowright" | "right" => Some(Code::ArrowRight),
            "comma" => Some(Code::Comma),
            "period" => Some(Code::Period),
            "slash" => Some(Code::Slash),
            "backslash" => Some(Code::Backslash),
            "semicolon" => Some(Code::Semicolon),
            "quote" => Some(Code::Quote),
            "bracketleft" => Some(Code::BracketLeft),
            "bracketright" => Some(Code::BracketRight),
            "minus" => Some(Code::Minus),
            "equal" => Some(Code::Equal),
            "backquote" => Some(Code::Backquote),
            _ => {
                // F1..F12
                let n: u32 = key.strip_prefix('f')?.parse().ok()?;
                Some(match n {
                    1 => Code::F1,
                    2 => Code::F2,
                    3 => Code::F3,
                    4 => Code::F4,
                    5 => Code::F5,
                    6 => Code::F6,
                    7 => Code::F7,
                    8 => Code::F8,
                    9 => Code::F9,
                    10 => Code::F10,
                    11 => Code::F11,
                    12 => Code::F12,
                    _ => return None,
                })
            }
        },
    }
}

/// Fallback chord tried when the configured hotkey is refused by the OS
/// (another app owns it). The Settings badge shows when this is active;
/// stored settings are never rewritten.
pub const FALLBACK_HOTKEY: &str = "Ctrl+Shift+V";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_and_fallback() {
        assert!(parse_hotkey("Ctrl+Shift+R").is_ok());
        assert!(parse_hotkey(FALLBACK_HOTKEY).is_ok());
        assert!(parse_hotkey("alt+f9").is_ok());
        assert!(parse_hotkey("Ctrl+Alt+Space").is_ok());
        assert!(parse_hotkey("Super+Shift+1").is_ok());
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_hotkey("").is_err());
        assert!(parse_hotkey("Ctrl+Shift").is_err());
        assert!(parse_hotkey("Ctrl+R+V").is_err());
        assert!(parse_hotkey("Ctrl+Banana").is_err());
        assert!(parse_hotkey("Ctrl++R").is_err());
    }
}
