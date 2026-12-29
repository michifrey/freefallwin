//! How the app starts its brain: the bundled Python of the install
//! (`freefall_windows::brain`), with the model choices as flags and the saved
//! keys as that one process's environment.

use std::net::SocketAddr;
use std::path::Path;
use std::process::Command;

use crate::providers;
use crate::settings::Settings;

/// `--provider`, `--decider`, `--stt` and `--stt-language` for the settings
/// that are set; the brain uses its own defaults for the rest.
pub fn brain_flags(s: &Settings) -> Vec<String> {
    let mut flags = Vec::new();
    for (flag, value) in [
        ("--provider", &s.provider),
        ("--decider", &s.decider),
        ("--stt", &s.stt),
        ("--stt-language", &s.stt_language),
    ] {
        let value = value.trim();
        if !value.is_empty() {
            flags.push(flag.to_string());
            flags.push(value.to_string());
        }
    }
    flags
}

/// The brain's environment changes: every key variable the app manages is
/// cleared first (a key exported in the user's own environment must not
/// win over, or stand in for, the one saved in the app), then the saved
/// keys are set, and `FREEFALL_APP_KEYS` names them (the brain's notes
/// say where a key came from).
pub fn brain_env(saved: &[(String, String)]) -> (Vec<&'static str>, Vec<(String, String)>) {
    let remove = providers::key_envs();
    let mut set: Vec<(String, String)> = saved
        .iter()
        .filter(|(k, v)| remove.contains(&k.as_str()) && !v.is_empty())
        .cloned()
        .collect();
    set.sort();
    let names: Vec<&str> = set.iter().map(|(k, _)| k.as_str()).collect();
    let names = names.join(",");
    set.push(("FREEFALL_APP_KEYS".into(), names));
    set.push(("PYTHONUNBUFFERED".into(), "1".into()));
    (remove, set)
}

/// The full brain command for `python` on `addr`. The brain then serves only
/// the app that holds `token`.
pub fn command(python: &Path, addr: SocketAddr, s: &Settings, saved: &[(String, String)], token: &str) -> Command {
    let mut cmd = freefall_windows::brain::command(python, addr);
    cmd.args(brain_flags(s));
    let (remove, set) = brain_env(saved);
    for k in remove {
        cmd.env_remove(k);
    }
    // ANTHROPIC_API_KEY has an older alias the brain also reads.
    cmd.env_remove("CLAUDE_API_KEY").env_remove("GOOGLE_API_KEY");
    cmd.envs(set);
    cmd.env(freefall_client_core::owner::TOKEN_ENV, token);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Whether a missing key will stop the chosen model, as a note for the user.
pub fn missing_key(s: &Settings, saved: &[(String, String)]) -> Option<String> {
    let spec = if s.provider.trim().is_empty() {
        providers::PROVIDERS[0].example
    } else {
        s.provider.trim()
    };
    let p = providers::for_spec(spec)?;
    let env = p.key_env?;
    let have = saved.iter().any(|(k, v)| k == env && !v.is_empty());
    (!have).then(|| format!("No {} key saved yet: open Settings and paste it.", p.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn only_set_choices_become_flags() {
        assert!(brain_flags(&Settings::default()).is_empty());
        let s = Settings {
            provider: " openai:gpt-6-luna ".into(),
            stt_language: "de".into(),
            ..Settings::default()
        };
        assert_eq!(
            brain_flags(&s),
            ["--provider", "openai:gpt-6-luna", "--stt-language", "de"]
        );
    }

    #[test]
    fn only_known_non_empty_keys_reach_the_brain() {
        let (remove, set) = brain_env(&pairs(&[
            ("OPENAI_API_KEY", "sk-1"),
            ("OPENROUTER_API_KEY", ""),
            ("PATH", "C:\\evil"),
        ]));
        assert!(remove.contains(&"OPENAI_API_KEY") && remove.contains(&"OPENROUTER_API_KEY"));
        assert_eq!(
            set,
            pairs(&[
                ("OPENAI_API_KEY", "sk-1"),
                ("FREEFALL_APP_KEYS", "OPENAI_API_KEY"),
                ("PYTHONUNBUFFERED", "1"),
            ])
        );
    }

    #[test]
    fn the_command_runs_the_brain_with_flags_and_keys() {
        let addr: SocketAddr = "127.0.0.1:8765".parse().unwrap();
        let s = Settings {
            provider: "anthropic:claude-haiku-5-5".into(),
            ..Settings::default()
        };
        let cmd = command(
            Path::new("python.exe"),
            addr,
            &s,
            &pairs(&[("ANTHROPIC_API_KEY", "k")]),
            "tok",
        );
        let args: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(&args[..5], ["-I", "-B", "-m", "freefall.cli", "serve"]);
        assert!(args.ends_with(&["--provider".into(), "anthropic:claude-haiku-5-5".into()]));
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(envs.contains(&("ANTHROPIC_API_KEY".as_ref(), Some("k".as_ref()))));
        assert!(envs.contains(&("CLAUDE_API_KEY".as_ref(), None)));
        assert!(envs.contains(&("FREEFALL_EXIT_WITH_APP".as_ref(), Some("1".as_ref()))));
    }

    #[test]
    fn a_missing_key_is_named() {
        let s = Settings::default();
        assert!(missing_key(&s, &[]).unwrap().contains("OpenRouter"));
        assert_eq!(missing_key(&s, &pairs(&[("OPENROUTER_API_KEY", "k")])), None);
        let local = Settings {
            provider: "ollama:llama".into(),
            ..Settings::default()
        };
        assert_eq!(missing_key(&local, &[]), None, "local models need no key");
    }
}
