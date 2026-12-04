pub const API_KEY_VAR: &str = "ANTHROPIC_API_KEY";
pub const MODEL_VAR: &str = "ANTHROPIC_MODEL";
pub const BASE_URL_VAR: &str = "ANTHROPIC_BASE_URL";
pub const DEBUG_VAR: &str = "BASH_AGENT_DEBUG";
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

#[derive(Debug, PartialEq)]
pub struct Config {
    pub api_key: String,
    pub model: String,
    pub base_url: String,
    pub debug: bool,
}

impl Config {
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let non_empty = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
        Ok(Self {
            api_key: non_empty(API_KEY_VAR).ok_or_else(|| format!("{API_KEY_VAR} is not set"))?,
            model: non_empty(MODEL_VAR).unwrap_or_else(|| DEFAULT_MODEL.to_string()),
            base_url: non_empty(BASE_URL_VAR)
                .map(|url| url.trim_end_matches('/').to_string())
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string()),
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
    fn model_defaults() {
        let config = Config::from_lookup(lookup(&[("ANTHROPIC_API_KEY", "k")])).unwrap();
        assert_eq!(
            config,
            Config {
                api_key: "k".into(),
                model: DEFAULT_MODEL.into(),
                base_url: DEFAULT_BASE_URL.into(),
                debug: false
            }
        );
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
