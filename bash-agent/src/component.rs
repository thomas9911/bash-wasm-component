wit_bindgen::generate!({ generate_all });

use self::example::bash::bash::BashRunner;
use self::exports::example::bash_agent::agent::Guest;
use crate::agent::{self, Llm, Shell, ShellOutput, Task};
use crate::anthropic::{self, Request, Response};
use crate::archive;
use crate::config::Config;
use crate::http;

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

struct AnthropicLlm {
    api_key: String,
    messages_url: String,
}

impl Llm for AnthropicLlm {
    fn complete(&self, request: &Request) -> Result<Response, String> {
        let body = serde_json::to_vec(request).map_err(|e| e.to_string())?;
        let headers = [
            ("x-api-key", self.api_key.as_str()),
            ("anthropic-version", anthropic::API_VERSION),
        ];
        let response = http::post_json(&self.messages_url, &headers, body)?;
        anthropic::parse_response(response.status, &response.body)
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
        let llm = AnthropicLlm {
            api_key: config.api_key,
            messages_url: format!("{}{}", config.base_url, anthropic::MESSAGES_PATH),
        };
        let log = |line: &str| {
            if config.debug {
                eprintln!("[bash-agent] {line}");
            }
        };
        log(&format!(
            "loaded {} files, skipped {}",
            paths.len(),
            extracted.skipped.len()
        ));
        agent::run(
            &llm,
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
