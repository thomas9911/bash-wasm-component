use crate::anthropic::{BASH_TOOL_NAME, ContentBlock, Message, Request, Response};

pub const MAX_TURNS: usize = 25;
const MAX_LOGGED_CHARS: usize = 1000;

pub struct ShellOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub trait Shell {
    fn execute(&self, script: &str) -> Result<ShellOutput, String>;
}

pub trait Llm {
    fn complete(&self, request: &Request) -> Result<Response, String>;
}

pub fn system_prompt(files: &[String], skipped: &[String], commands: &[String]) -> String {
    let mut prompt = format!(
        "You work inside a sandboxed bash context. Use the `{BASH_TOOL_NAME}` tool to inspect and \
         process the files it contains.\n\nFiles in the current working directory (paths are relative to it):\n{}",
        files.join("\n")
    );
    prompt.push_str(&format!(
        "\n\nAvailable commands:\n{}\nOther commands are not installed.",
        commands.join(" ")
    ));
    if !skipped.is_empty() {
        prompt.push_str(&format!(
            "\n\nBinary files that could not be loaded:\n{}",
            skipped.join("\n")
        ));
    }
    prompt
}

pub struct Task<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub prompt: &'a str,
    pub log: &'a dyn Fn(&str),
}

pub fn run(llm: &impl Llm, shell: &impl Shell, task: &Task) -> Result<String, String> {
    let mut messages = vec![Message::user_text(task.prompt)];

    for turn in 1..=MAX_TURNS {
        (task.log)(&format!("turn {turn}: calling {}", task.model));
        let response = llm.complete(&Request::new(task.model, task.system, &messages))?;
        (task.log)(&format!(
            "turn {turn}: stop_reason={}",
            response.stop_reason.as_deref().unwrap_or("none")
        ));
        let results = tool_results(&response, shell, task.log);
        if results.is_empty() {
            return Ok(response.text());
        }
        messages.push(Message::assistant(response.content));
        messages.push(Message::user(results));
    }
    Err(format!("agent did not finish within {MAX_TURNS} turns"))
}

fn tool_results(response: &Response, shell: &impl Shell, log: &dyn Fn(&str)) -> Vec<ContentBlock> {
    response
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ToolUse { id, name, input } => {
                Some(run_tool(shell, log, id, name, input))
            }
            _ => None,
        })
        .collect()
}

fn run_tool(
    shell: &impl Shell,
    log: &dyn Fn(&str),
    id: &str,
    name: &str,
    input: &serde_json::Value,
) -> ContentBlock {
    log(&format!(
        "tool call {id}: {name} {}",
        truncate(&input.to_string())
    ));
    let outcome = if name != BASH_TOOL_NAME {
        Err(format!("unknown tool: {name}"))
    } else {
        input["script"]
            .as_str()
            .ok_or_else(|| "missing string field `script`".to_string())
            .and_then(|script| shell.execute(script))
            .map(format_output)
    };
    let (content, is_error) = match outcome {
        Ok(content) => (content, false),
        Err(message) => (message, true),
    };
    log(&format!(
        "tool result {id} (error={is_error}): {}",
        truncate(&content)
    ));
    ContentBlock::ToolResult {
        tool_use_id: id.to_string(),
        content,
        is_error,
    }
}

fn truncate(text: &str) -> String {
    match text.char_indices().nth(MAX_LOGGED_CHARS) {
        Some((end, _)) => format!("{}... [truncated]", &text[..end]),
        None => text.to_string(),
    }
}

fn format_output(out: ShellOutput) -> String {
    format!(
        "exit code: {}\nstdout:\n{}\nstderr:\n{}",
        out.exit_code, out.stdout, out.stderr
    )
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use serde_json::json;

    use super::*;

    struct FakeLlm {
        replies: RefCell<VecDeque<Result<Response, String>>>,
        seen: RefCell<Vec<Vec<Message>>>,
    }

    impl FakeLlm {
        fn new(replies: Vec<Result<Response, String>>) -> Self {
            Self {
                replies: RefCell::new(replies.into()),
                seen: RefCell::default(),
            }
        }
    }

    impl Llm for FakeLlm {
        fn complete(&self, request: &Request) -> Result<Response, String> {
            self.seen.borrow_mut().push(request.messages.to_vec());
            self.replies
                .borrow_mut()
                .pop_front()
                .expect("unexpected extra LLM call")
        }
    }

    struct FakeShell(Result<(i32, &'static str, &'static str), &'static str>);

    impl Shell for FakeShell {
        fn execute(&self, _script: &str) -> Result<ShellOutput, String> {
            self.0
                .map(|(exit_code, out, err)| ShellOutput {
                    exit_code,
                    stdout: out.into(),
                    stderr: err.into(),
                })
                .map_err(str::to_owned)
        }
    }

    fn text(text: &str) -> Response {
        Response {
            content: vec![ContentBlock::Text { text: text.into() }],
            stop_reason: Some("end_turn".into()),
        }
    }

    fn tool_use(name: &str, input: serde_json::Value) -> Response {
        Response {
            content: vec![ContentBlock::ToolUse {
                id: "t1".into(),
                name: name.into(),
                input,
            }],
            stop_reason: Some("tool_use".into()),
        }
    }

    fn task() -> Task<'static> {
        Task {
            model: "m",
            system: "sys",
            prompt: "go",
            log: &|_| {},
        }
    }

    fn last_tool_result(llm: &FakeLlm) -> ContentBlock {
        llm.seen.borrow().last().unwrap().last().unwrap().content[0].clone()
    }

    #[test]
    fn returns_text_when_no_tool_is_used() {
        let llm = FakeLlm::new(vec![Ok(text("done"))]);

        assert_eq!(
            run(&llm, &FakeShell(Ok((0, "", ""))), &task()),
            Ok("done".to_string())
        );
    }

    #[test]
    fn feeds_tool_output_back_until_finished() {
        let llm = FakeLlm::new(vec![
            Ok(tool_use("bash", json!({"script": "ls"}))),
            Ok(text("all good")),
        ]);

        let result = run(&llm, &FakeShell(Ok((3, "out", "err"))), &task());

        assert_eq!(result, Ok("all good".to_string()));
        assert_eq!(
            last_tool_result(&llm),
            ContentBlock::ToolResult {
                tool_use_id: "t1".into(),
                content: "exit code: 3\nstdout:\nout\nstderr:\nerr".into(),
                is_error: false,
            }
        );
    }

    #[test]
    fn shell_failure_becomes_error_tool_result() {
        let llm = FakeLlm::new(vec![
            Ok(tool_use("bash", json!({"script": "ls"}))),
            Ok(text("ok")),
        ]);

        run(&llm, &FakeShell(Err("boom")), &task()).unwrap();

        assert_eq!(
            last_tool_result(&llm),
            ContentBlock::ToolResult {
                tool_use_id: "t1".into(),
                content: "boom".into(),
                is_error: true
            }
        );
    }

    #[test]
    fn unknown_tool_and_bad_input_are_error_results() {
        let llm = FakeLlm::new(vec![
            Ok(tool_use("python", json!({}))),
            Ok(tool_use("bash", json!({"script": 1}))),
            Ok(text("ok")),
        ]);

        run(&llm, &FakeShell(Ok((0, "", ""))), &task()).unwrap();

        let seen = llm.seen.borrow();
        let error_of = |turn: usize| match &seen[turn].last().unwrap().content[0] {
            ContentBlock::ToolResult {
                content, is_error, ..
            } => (content.clone(), *is_error),
            other => panic!("not a tool result: {other:?}"),
        };
        assert_eq!(error_of(1), ("unknown tool: python".to_string(), true));
        assert_eq!(
            error_of(2),
            ("missing string field `script`".to_string(), true)
        );
    }

    #[test]
    fn gives_up_after_max_turns() {
        let replies = (0..MAX_TURNS)
            .map(|_| Ok(tool_use("bash", json!({"script": "ls"}))))
            .collect();
        let llm = FakeLlm::new(replies);

        let err = run(&llm, &FakeShell(Ok((0, "", ""))), &task()).unwrap_err();

        assert!(err.contains("did not finish"), "{err}");
    }

    #[test]
    fn llm_error_propagates() {
        let llm = FakeLlm::new(vec![Err("down".into())]);

        assert_eq!(
            run(&llm, &FakeShell(Ok((0, "", ""))), &task()),
            Err("down".to_string())
        );
    }

    #[test]
    fn system_prompt_lists_files_and_skipped_binaries() {
        let prompt = system_prompt(
            &["a.txt".into(), "dir/b.txt".into()],
            &["img.png".into()],
            &["ls".into(), "jq".into()],
        );

        assert!(prompt.contains("a.txt\ndir/b.txt"));
        assert!(prompt.contains("could not be loaded:\nimg.png"));
        assert!(prompt.contains("Available commands:\nls jq"));
        assert!(!system_prompt(&[], &[], &[]).contains("could not be loaded"));
    }

    #[test]
    fn logs_turns_tool_calls_and_results() {
        let llm = FakeLlm::new(vec![
            Ok(tool_use("bash", json!({"script": "ls"}))),
            Ok(text("done")),
        ]);
        let lines = RefCell::new(Vec::new());
        let log = |line: &str| lines.borrow_mut().push(line.to_string());
        let task = Task {
            log: &log,
            ..task()
        };

        run(&llm, &FakeShell(Ok((0, "out", ""))), &task).unwrap();

        assert_eq!(
            *lines.borrow(),
            vec![
                "turn 1: calling m".to_string(),
                "turn 1: stop_reason=tool_use".to_string(),
                r#"tool call t1: bash {"script":"ls"}"#.to_string(),
                "tool result t1 (error=false): exit code: 0\nstdout:\nout\nstderr:\n".to_string(),
                "turn 2: calling m".to_string(),
                "turn 2: stop_reason=end_turn".to_string(),
            ]
        );
    }

    #[test]
    fn truncates_long_log_values_on_char_boundaries() {
        let long = "é".repeat(MAX_LOGGED_CHARS + 5);

        let logged = truncate(&long);

        assert_eq!(
            logged,
            format!("{}... [truncated]", "é".repeat(MAX_LOGGED_CHARS))
        );
        assert_eq!(truncate("short"), "short");
    }
}
