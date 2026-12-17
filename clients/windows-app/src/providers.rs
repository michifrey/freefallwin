//! The model providers the settings offer, and where each one's key lives.
//!
//! Key names match the brain's (`src/freefall/config.py`, DEFAULT_KEY_ENVS)
//! and the macOS app's Keychain accounts.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// The vendor in `vendor:model`.
    pub vendor: &'static str,
    pub name: &'static str,
    /// The environment variable the brain reads the key from; None for a
    /// model on this computer.
    pub key_env: Option<&'static str>,
    /// Filled into the model field when the provider is picked.
    pub example: &'static str,
}

pub const PROVIDERS: [Provider; 8] = [
    Provider {
        vendor: "openrouter",
        name: "OpenRouter (one key, many models)",
        key_env: Some("OPENROUTER_API_KEY"),
        example: "openrouter:google/gemini-3.1-flash-lite",
    },
    Provider {
        vendor: "openai",
        name: "OpenAI",
        key_env: Some("OPENAI_API_KEY"),
        example: "openai:gpt-6-luna",
    },
    Provider {
        vendor: "anthropic",
        name: "Anthropic",
        key_env: Some("ANTHROPIC_API_KEY"),
        example: "anthropic:claude-haiku-5-5",
    },
    Provider {
        vendor: "gemini",
        name: "Google Gemini",
        key_env: Some("GEMINI_API_KEY"),
        example: "gemini:gemini-3.1-flash-lite",
    },
    Provider {
        vendor: "deepseek",
        name: "DeepSeek",
        key_env: Some("DEEPSEEK_API_KEY"),
        example: "deepseek:deepseek-flash",
    },
    Provider {
        vendor: "vercel",
        name: "Vercel AI Gateway",
        key_env: Some("AI_GATEWAY_API_KEY"),
        example: "vercel:google/gemini-3.1-flash-lite",
    },
    Provider {
        vendor: "ollama",
        name: "Ollama (on this computer, no key)",
        key_env: None,
        example: "ollama:",
    },
    Provider {
        vendor: "lmstudio",
        name: "LM Studio (on this computer, no key)",
        key_env: None,
        example: "lmstudio:",
    },
];

/// Every key the app may hold, each once.
pub fn key_envs() -> Vec<&'static str> {
    let mut envs: Vec<&'static str> = PROVIDERS.iter().filter_map(|p| p.key_env).collect();
    envs.dedup();
    envs
}

/// The vendor of `vendor:model`.
pub fn vendor(spec: &str) -> &str {
    spec.split_once(':').map_or(spec, |(v, _)| v).trim()
}

pub fn for_spec(spec: &str) -> Option<&'static Provider> {
    let v = vendor(spec).to_ascii_lowercase();
    PROVIDERS.iter().find(|p| p.vendor == v)
}

/// The provider the settings dialog shows for a model spec. Empty (the
/// brain's default model) is OpenRouter, the brain's default vendor.
pub fn index_for(spec: &str) -> usize {
    if spec.trim().is_empty() {
        return 0;
    }
    PROVIDERS.iter().position(|p| Some(p) == for_spec(spec)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_map_to_their_key() {
        assert_eq!(for_spec("openai:gpt-6-luna").unwrap().key_env, Some("OPENAI_API_KEY"));
        assert_eq!(
            for_spec("OpenRouter:anthropic/claude-haiku-5.5").unwrap().key_env,
            Some("OPENROUTER_API_KEY")
        );
        assert_eq!(for_spec("ollama:llama").unwrap().key_env, None);
        assert_eq!(for_spec("nobody:x"), None);
        assert_eq!(vendor("gemini:gemini-3.1-flash-lite"), "gemini");
    }

    #[test]
    fn every_example_names_its_own_vendor() {
        for p in PROVIDERS {
            assert_eq!(vendor(p.example), p.vendor);
            assert_eq!(index_for(p.example), PROVIDERS.iter().position(|q| q == &p).unwrap());
        }
        assert_eq!(index_for(""), 0);
        assert_eq!(key_envs().len(), 6);
    }
}
