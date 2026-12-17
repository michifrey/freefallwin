//! Global shortcuts as the settings write them: `ctrl+space`, `ctrl+shift+f9`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub win: bool,
    /// The Windows virtual-key code of the main key.
    pub vk: u16,
}

impl Hotkey {
    pub fn parse(text: &str) -> Result<Hotkey, String> {
        let mut h = Hotkey {
            ctrl: false,
            shift: false,
            alt: false,
            win: false,
            vk: 0,
        };
        let parts: Vec<String> = text.split('+').map(|p| p.trim().to_ascii_lowercase()).collect();
        let Some((key, mods)) = parts.split_last() else {
            return Err("empty shortcut".into());
        };
        for m in mods {
            let flag = match m.as_str() {
                "ctrl" | "control" | "strg" => &mut h.ctrl,
                "shift" => &mut h.shift,
                "alt" => &mut h.alt,
                "win" | "super" => &mut h.win,
                other => return Err(format!("unknown modifier {other:?} (ctrl, shift, alt, win)")),
            };
            if *flag {
                return Err(format!("{m} is named twice"));
            }
            *flag = true;
        }
        h.vk = vk(key).ok_or_else(|| format!("unknown key {key:?}"))?;
        if !(h.ctrl || h.alt || h.win) {
            // A bare key (or shift+key) would swallow ordinary typing everywhere.
            return Err("add ctrl, alt or win, so ordinary typing still works".into());
        }
        Ok(h)
    }

    /// `MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN` for `RegisterHotKey`.
    pub fn modifiers(&self) -> u32 {
        (self.alt as u32) | (self.ctrl as u32) << 1 | (self.shift as u32) << 2 | (self.win as u32) << 3
    }

    /// For menus: `Ctrl+Shift+Space`.
    pub fn display(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
            (self.win, "Win"),
        ] {
            if on {
                parts.push(name.into());
            }
        }
        parts.push(key_name(self.vk));
        parts.join("+")
    }
}

fn vk(key: &str) -> Option<u16> {
    let named = match key {
        "space" => 0x20,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "pause" => 0x13,
        _ => 0,
    };
    if named != 0 {
        return Some(named);
    }
    let bytes = key.as_bytes();
    match bytes {
        [c @ b'a'..=b'z'] => Some(c.to_ascii_uppercase() as u16),
        [c @ b'0'..=b'9'] => Some(*c as u16),
        [b'f', rest @ ..] => {
            let n: u16 = std::str::from_utf8(rest).ok()?.parse().ok()?;
            (1..=24).contains(&n).then_some(0x70 + n - 1)
        }
        _ => None,
    }
}

fn key_name(vk: u16) -> String {
    match vk {
        0x20 => "Space".into(),
        0x0D => "Enter".into(),
        0x09 => "Tab".into(),
        0x2D => "Insert".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x13 => "Pause".into(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        _ => char::from_u32(vk as u32).map(String::from).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_defaults() {
        let talk = Hotkey::parse("ctrl+space").unwrap();
        assert_eq!((talk.ctrl, talk.shift, talk.vk), (true, false, 0x20));
        assert_eq!(talk.modifiers(), 0x2);
        assert_eq!(talk.display(), "Ctrl+Space");
        let ask = Hotkey::parse(" Ctrl + Shift + Space ").unwrap();
        assert_eq!(ask.modifiers(), 0x2 | 0x4);
        assert_eq!(ask.display(), "Ctrl+Shift+Space");
    }

    #[test]
    fn letters_digits_and_function_keys() {
        assert_eq!(Hotkey::parse("alt+q").unwrap().vk, b'Q' as u16);
        assert_eq!(Hotkey::parse("win+7").unwrap().vk, b'7' as u16);
        let f9 = Hotkey::parse("strg+f9").unwrap();
        assert_eq!((f9.vk, f9.display().as_str()), (0x78, "Ctrl+F9"));
        assert_eq!(Hotkey::parse("alt+f24").unwrap().vk, 0x87);
    }

    #[test]
    fn refuses_what_would_break_typing_or_is_unknown() {
        for bad in [
            "space",
            "shift+a",
            "",
            "ctrl+",
            "ctrl+f25",
            "ctrl+ctrl+a",
            "meta+a",
            "ctrl+ä",
        ] {
            assert!(Hotkey::parse(bad).is_err(), "{bad}");
        }
    }
}
