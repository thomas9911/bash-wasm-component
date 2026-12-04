wit_bindgen::generate!({ generate_all });

use self::example::bash::bash::BashRunner;
use self::exports::example::bash_agent::agent::Guest;
use crate::agent::{self, Llm, Shell, ShellOutput, Task};
use crate::anthropic;
use crate::archive;
use crate::config::{Config, Provider};
use crate::http;
use crate::llm::{Request, Response};
use crate::openai;

struct Component;

struct RunnerShell(BashRunner);

impl Shell for RunnerShell {
    fn execute(&self, script: &str) -> Result<ShellOutput, String> {
        self.0.execute_exit_response(script).map(|r| ShellOutput {
            exit_code: r.exit_code,
            stdout: r.stdout,
            stderr: r.stderr,
        })
    }
}

struct ApiLlm {
    provider: Provider,
    api_key: String,
    base_url: String,
}

impl Llm for ApiLlm {
    fn complete(&self, request: &Request) -> Result<Response, String> {
        let (url, body) = match self.provider {
            Provider::Anthropic => (
                format!("{}{}", self.base_url, anthropic::MESSAGES_PATH),
                serde_json::to_vec(&anthropic::request_json(request))
                    .map_err(|e| e.to_string())?,
            ),
            Provider::OpenAi => (
                format!("{}{}", self.base_url, openai::CHAT_COMPLETIONS_PATH),
                serde_json::to_vec(&openai::request_json(request)).map_err(|e| e.to_string())?,
            ),
        };
        let authorization = format!("Bearer {}", self.api_key);
        let headers = match self.provider {
            Provider::Anthropic => vec![
                ("x-api-key", self.api_key.as_str()),
                ("anthropic-version", anthropic::API_VERSION),
            ],
            Provider::OpenAi => vec![("authorization", authorization.as_str())],
        };
        let response = http::post_json(&url, &headers, body)?;
        match self.provider {
            Provider::Anthropic => anthropic::parse_response(response.status, &response.body),
            Provider::OpenAi => openai::parse_response(response.status, &response.body),
        }
    }
}

impl Guest for Component {
    fn run(zip_url: String, prompt: String) -> Result<String, String> {
        let config = Config::from_lookup(|name| std::env::var(name).ok())?;
        let extracted = archive::extract(&http::download(&zip_url)?)?;

        let shell = RunnerShell(BashRunner::new());
        let cwd = shell.0.execute("pwd")?;
        let mut paths = Vec::with_capacity(extracted.files.len());
        for file in extracted.files {
            shell
                .0
                .write_string(&archive::place(cwd.trim(), &file.path), &file.content)?;
            paths.push(file.path);
        }

        let system = agent::system_prompt(&paths, &extracted.skipped, &shell.0.list_commands());
        let log = |line: &str| {
            if config.debug {
                eprintln!("[bash-agent] {line}");
            }
        };
        log(&format!(
            "provider {:?}, loaded {} files, skipped {}",
            config.provider,
            paths.len(),
            extracted.skipped.len()
        ));
        agent::run(
            &ApiLlm {
                provider: config.provider,
                api_key: config.api_key,
                base_url: config.base_url,
            },
            &shell,
            &Task {
                model: &config.model,
                system: &system,
                prompt: &prompt,
                log: &log,
            },
        )
    }
}

export!(Component);