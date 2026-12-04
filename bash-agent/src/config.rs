pub const PROVIDER_VAR: &str = "LLM_PROVIDER";
pub const ANTHROPIC_API_KEY_VAR: &str = "ANTHROPIC_API_KEY";
pub const ANTHROPIC_MODEL_VAR: &str = "ANTHROPIC_MODEL";
pub const ANTHROPIC_BASE_URL_VAR: &str = "ANTHROPIC_BASE_URL";
pub const OPENAI_API_KEY_VAR: &str = "OPENAI_API_KEY";
pub const OPENAI_MODEL_VAR: &str = "OPENAI_MODEL";
pub const OPENAI_BASE_URL_VAR: &str = "OPENAI_BASE_URL";
pub const DEBUG_VAR: &str = "BASH_AGENT_DEBUG";
pub const DEFAULT_ANTHROPIC_BASE_URL: &str = "https://api.anthropic.com";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4o";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
}

impl Provider {
    fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "anthropic" => Ok(Self::Anthropic),
            "openai" => Ok(Self::OpenAi),
            other => Err(format!(
                "unsupported {PROVIDER_VAR} `{other}`, expected `anthropic` or `openai`"
            )),
        }
    }
}

/// Environment variable names and defaults for one provider.
struct ProviderEnv {
    api_key: &'static str,
    model: &'static str,
    base_url: &'static str,
    default_model: &'static str,
    default_base_url: &'static str,
}

fn provider_env(provider: Provider) -> ProviderEnv {
    match provider {
        Provider::Anthropic => ProviderEnv {
            api_key: ANTHROPIC_API_KEY_VAR,
            model: ANTHROPIC_MODEL_VAR,
            base_url: ANTHROPIC_BASE_URL_VAR,
            default_model: DEFAULT_ANTHROPIC_MODEL,
            default_base_url: DEFAULT_ANTHROPIC_BASE_URL,
        },
        Provider::OpenAi => ProviderEnv {
            api_key: OPENAI_API_KEY_VAR,
            model: OPENAI_MODEL_VAR,
            base_url: OPENAI_BASE_URL_VAR,
            default_model: DEFAULT_OPENAI_MODEL,
            default_base_url: DEFAULT_OPENAI_BASE_URL,
        },
    }
}

#[derive(Debug, PartialEq)]
pub struct Config {
    pub provider: Provider,
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub debug: bool,
}

impl Config {
    /// The provider is taken from `LLM_PROVIDER` when set; otherwise it is
    /// auto-detected: OpenAI when `OPENAI_API_KEY` is set, Anthropic otherwise.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let non_empty = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());

        let provider = match non_empty(PROVIDER_VAR) {
            Some(value) => Provider::parse(&value)?,
            None if non_empty(OPENAI_API_KEY_VAR).is_some() => Provider::OpenAi,
            _ => Provider::Anthropic,
        };
        let env = provider_env(provider);

        Ok(Self {
            provider,
            api_key: non_empty(env.api_key)
                .ok_or_else(|| format!("{} is not set", env.api_key))?,
            model: non_empty(env.model)
                .unwrap_or_else(|| env.default_model.to_string()),
            base_url: non_empty(env.base_url)
                .map(|url| url.trim_end_matches('/').to_string())
                .unwrap_or_else(|| env.default_base_url.to_string()),
            debug: non_empty(DEBUG_VAR).is_some_and(|v| !matches!(v.trim(), "0" | "false")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    }

    #[test]
    fn missing_key_is_an_error() {
        assert_eq!(
            Config::from_lookup(lookup(&[])),
            Err("ANTHROPIC_API_KEY is not set".to_string())
        );
    }

    #[test]
    fn blank_key_is_an_error() {
        assert!(Config::from_lookup(lookup(&[("ANTHROPIC_API_KEY", "  ")])).is_err());
    }

    #[test]
    fn anthropic_is_the_default_provider() {
        let config = Config::from_lookup(lookup(&[("ANTHROPIC_API_KEY", "k")])).unwrap();
        assert_eq!(
            config,
            Config {
                provider: Provider::Anthropic,
                api_key: "k".into(),
                model: DEFAULT_ANTHROPIC_MODEL.into(),
                base_url: DEFAULT_ANTHROPIC_BASE_URL.into(),
                debug: false
            }
        );
    }

    #[test]
    fn openai_is_detected_from_its_api_key() {
        let config = Config::from_lookup(lookup(&[("OPENAI_API_KEY", "k")])).unwrap();
        assert_eq!(
            config,
            Config {
                provider: Provider::OpenAi,
                api_key: "k".into(),
                model: DEFAULT_OPENAI_MODEL.into(),
                base_url: DEFAULT_OPENAI_BASE_URL.into(),
                debug: false
            }
        );
    }

    #[test]
    fn provider_var_overrides_auto_detection() {
        let config = Config::from_lookup(lookup(&[
            ("OPENAI_API_KEY", "k"),
            ("LLM_PROVIDER", "anthropic"),
            ("ANTHROPIC_API_KEY", "a"),
        ]))
        .unwrap();
        assert_eq!(config.provider, Provider::Anthropic);
        assert_eq!(config.api_key, "a");
    }

    #[test]
    fn provider_var_is_case_insensitive() {
        let config =
            Config::from_lookup(lookup(&[("LLM_PROVIDER", " OpenAI "), ("OPENAI_API_KEY", "k")]))
                .unwrap();
        assert_eq!(config.provider, Provider::OpenAi);
    }

    #[test]
    fn invalid_provider_is_an_error() {
        let err = Config::from_lookup(lookup(&[("LLM_PROVIDER", "gemini")])).unwrap_err();
        assert!(err.contains("unsupported LLM_PROVIDER"), "{err}");
    }

    #[test]
    fn openai_env_vars_are_used_for_openai_provider() {
        let config = Config::from_lookup(lookup(&[
            ("LLM_PROVIDER", "openai"),
            ("OPENAI_API_KEY", "k"),
            ("OPENAI_MODEL", "llama3"),
            ("OPENAI_BASE_URL", "http://localhost:11434/v1/"),
        ]))
        .unwrap();
        assert_eq!(config.model, "llama3");
        assert_eq!(config.base_url, "http://localhost:11434/v1");
    }

    #[test]
    fn anthropic_env_vars_are_ignored_for_openai_provider() {
        let config = Config::from_lookup(lookup(&[
            ("LLM_PROVIDER", "openai"),
            ("OPENAI_API_KEY", "k"),
            ("ANTHROPIC_MODEL", "ignored"),
        ]))
        .unwrap();
        assert_eq!(config.model, DEFAULT_OPENAI_MODEL);
    }

    #[test]
    fn model_can_be_overridden() {
        let config = Config::from_lookup(lookup(&[
            ("ANTHROPIC_API_KEY", "k"),
            ("ANTHROPIC_MODEL", "x"),
        ]))
        .unwrap();
        assert_eq!(config.model, "x");
    }

    #[test]
    fn debug_is_enabled_by_any_value_except_off_values() {
        let debug = |value| {
            Config::from_lookup(lookup(&[
                ("ANTHROPIC_API_KEY", "k"),
                ("BASH_AGENT_DEBUG", value),
            ]))
            .unwrap()
            .debug
        };
        assert!(debug("1"));
        assert!(debug("true"));
        assert!(!debug("0"));
        assert!(!debug("false"));
        assert!(!debug(""));
    }

    #[test]
    fn base_url_can_be_overridden_without_trailing_slash() {
        let config = Config::from_lookup(lookup(&[
            ("ANTHROPIC_API_KEY", "k"),
            ("ANTHROPIC_BASE_URL", "http://localhost:9/"),
        ]))
        .unwrap();
        assert_eq!(config.base_url, "http://localhost:9");
    }
}