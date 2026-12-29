//! What the tray notification says when a request ends, from the lines the
//! shared runner prints (`say: ...`, `<cmd> ok=... `, `log: ...`).

/// Windows cuts notification text at 255 characters.
pub const BODY_CHARS: usize = 250;

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub error: bool,
}

pub fn notice(lines: &[String], outcome: &Result<(), String>) -> Notice {
    let said: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("say: ")).collect();
    let stopped = lines.iter().any(|l| l.starts_with("stopped: "));
    let steps = lines.iter().filter(|l| l.contains(" ok=")).count();
    let failed = lines.iter().filter(|l| l.contains(" ok=false")).count();
    let (title, mut body, error) = match outcome {
        _ if stopped => (
            "Freefall stopped".to_string(),
            "You pressed Esc twice.".to_string(),
            false,
        ),
        // The user said no, or did not answer: their choice, not an error.
        Err(e) if e == "task stopped" && lines.iter().any(|l| l.contains("confirm answered: false")) => (
            "Freefall stopped".to_string(),
            "It needed your OK for a step and did not get it, so it did not do it.".to_string(),
            false,
        ),
        Err(e) => {
            let first = e.lines().next().unwrap_or_default().to_string();
            ("Freefall could not finish".to_string(), first, true)
        }
        Ok(()) if !said.is_empty() => ("Freefall".to_string(), said.join(" "), false),
        Ok(()) if steps > 0 => {
            let ok = steps - failed;
            (
                "Freefall done".to_string(),
                format!("{ok} of {steps} steps went through."),
                failed > 0,
            )
        }
        Ok(()) => ("Freefall done".to_string(), "Nothing to do.".to_string(), false),
    };
    if body.trim().is_empty() {
        body = "See the log for details.".into();
    }
    Notice {
        title,
        body: clip(&body, BODY_CHARS),
        error,
    }
}

/// At most `n` characters, never cutting one in half.
pub fn clip(text: &str, n: usize) -> String {
    if text.chars().count() <= n {
        return text.to_string();
    }
    let mut out: String = text.chars().take(n.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn replies_win() {
        let n = notice(
            &l(&["session s with b", "say: The button is top right.", "c1 ok=true "]),
            &Ok(()),
        );
        assert_eq!(n.title, "Freefall");
        assert_eq!(n.body, "The button is top right.");
        assert!(!n.error);
    }

    #[test]
    fn steps_are_counted() {
        let n = notice(&l(&["c1 ok=true ", "c2 ok=false refused"]), &Ok(()));
        assert_eq!(n.body, "1 of 2 steps went through.");
        assert!(n.error);
        assert_eq!(notice(&[], &Ok(())).body, "Nothing to do.");
    }

    #[test]
    fn errors_and_stops_say_so() {
        let n = notice(&l(&["say: half"]), &Err("timed out before the task ended\nmore".into()));
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("Freefall could not finish", "timed out before the task ended")
        );
        assert!(n.error);
        let s = notice(&l(&["stopped: Esc pressed twice"]), &Ok(()));
        assert_eq!(s.title, "Freefall stopped");
        assert_eq!(notice(&[], &Err(String::new())).body, "See the log for details.");
    }

    #[test]
    fn a_declined_step_is_no_error() {
        let n = notice(&l(&["log: confirm answered: false"]), &Err("task stopped".into()));
        assert_eq!((n.title.as_str(), n.error), ("Freefall stopped", false));
        // What went wrong later is still an error.
        let n = notice(
            &l(&["log: confirm answered: false"]),
            &Err("brain closed the session".into()),
        );
        assert!(n.error);
    }

    #[test]
    fn long_replies_are_clipped_on_a_character() {
        let long = format!("say: {}", "ä".repeat(400));
        let n = notice(&[long], &Ok(()));
        assert_eq!(n.body.chars().count(), BODY_CHARS);
        assert!(n.body.ends_with('…'));
        assert_eq!(clip("abc", 3), "abc");
    }
}
