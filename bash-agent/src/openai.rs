use serde_json::{Value, json};

use crate::llm::{ContentBlock, MAX_TOKENS, Message, Request, Response};

pub const CHAT_COMPLETIONS_PATH: &str = "/v1/chat/completions";

/// Serialize a provider-neutral request into the OpenAI chat completions wire
/// format. Works with any OpenAI-compatible server (OpenAI, OpenRouter,
/// vLLM, Ollama, LM Studio, ...).
pub fn request_json(request: &Request) -> Value {
    let mut messages = Vec::new();
    if !request.system.trim().is_empty() {
        messages.push(json!({"role": "system", "content": request.system}));
    }
    for message in request.messages {
        messages.extend(openai_messages(message));
    }
    json!({
        "model": request.model,
        "max_tokens": MAX_TOKENS,
        "tools": request
            .tools
            .iter()
            .map(|tool| json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": tool.description,
                    "parameters": tool.parameters,
                },
            }))
            .collect::<Vec<_>>(),
        "messages": messages,
    })
}

/// Convert one neutral message into one or more OpenAI messages: tool results
/// become `role: "tool"` messages and assistant tool calls become
/// `tool_calls` entries.
fn openai_messages(message: &Message) -> Vec<Value> {
    let text = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");

    if message.role == "assistant" {
        let tool_calls = message
            .content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::ToolUse { id, name, input } => Some(json!({
                    "id": id,
                    "type": "function",
                    "function": {
                        "name": name,
                        "arguments": input.to_string(),
                    },
                })),
                _ => None,
            })
            .collect::<Vec<_>>();
        if tool_calls.is_empty() {
            return vec![json!({"role": "assistant", "content": text})];
        }
        return vec![json!({
            "role": "assistant",
            "content": if text.is_empty() { Value::Null } else { Value::String(text) },
            "tool_calls": tool_calls,
        })];
    }

    let mut messages = Vec::new();
    let mut pending_text = false;
    for block in &message.content {
        match block {
            ContentBlock::Text { .. } => pending_text = true,
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                ..
            } => {
                if pending_text {
                    messages.push(json!({"role": message.role, "content": text}));
                    pending_text = false;
                }
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": tool_use_id,
                    "content": content,
                }));
            }
            // ToolUse blocks in a user message aren't meaningful; ignore them.
            _ => {}
        }
    }
    if pending_text {
        messages.push(json!({"role": message.role, "content": text}));
    }
    messages
}

pub fn parse_response(status: u16, body: &[u8]) -> Result<Response, String> {
    if (200..300).contains(&status) {
        let value: Value =
            serde_json::from_slice(body).map_err(|e| format!("invalid OpenAI response: {e}"))?;
        let choice = value["choices"]
            .get(0)
            .ok_or_else(|| "invalid OpenAI response: missing choices".to_string())?;
        Ok(Response {
            content: choice_content(&choice["message"]),
            stop_reason: choice["finish_reason"].as_str().map(str::to_owned),
        })
    } else {
        let detail = serde_json::from_slice::<Value>(body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
        Err(format!("OpenAI API error ({status}): {detail}"))
    }
}

fn choice_content(message: &Value) -> Vec<ContentBlock> {
    let mut content = Vec::new();
    if let Some(text) = message["content"].as_str().filter(|t| !t.is_empty()) {
        content.push(ContentBlock::Text {
            text: text.to_string(),
        });
    }
    if let Some(tool_calls) = message["tool_calls"].as_array() {
        for call in tool_calls {
            content.push(ContentBlock::ToolUse {
                id: call["id"].as_str().unwrap_or_default().to_string(),
                name: call["function"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                input: parse_arguments(&call["function"]["arguments"]),
            });
        }
    }
    content
}

/// `arguments` is a JSON-encoded string per the OpenAI spec; be lenient and
/// also accept an inline object, which some compatible servers send.
fn parse_arguments(arguments: &Value) -> Value {
    match arguments {
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| json!({})),
        Value::Object(_) => arguments.clone(),
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{BASH_TOOL_NAME, Message};

    #[test]
    fn request_wraps_system_and_tools_for_openai() {
        let messages = [Message::user_text("hi")];
        let value = request_json(&Request::new("m", "sys", &messages));

        assert_eq!(value["model"], "m");
        assert_eq!(value["messages"][0], json!({"role": "system", "content": "sys"}));
        assert_eq!(value["messages"][1]["role"], "user");
        assert_eq!(value["messages"][1]["content"], "hi");
        assert_eq!(value["tools"][0]["type"], "function");
        assert_eq!(value["tools"][0]["function"]["name"], BASH_TOOL_NAME);
        assert_eq!(
            value["tools"][0]["function"]["parameters"]["required"][0],
            "script"
        );
    }

    #[test]
    fn assistant_tool_calls_serialize_as_function_calls() {
        let messages = [Message::assistant(vec![ContentBlock::ToolUse {
            id: "t1".into(),
            name: BASH_TOOL_NAME.into(),
            input: json!({"script": "ls"}),
        }])];
        let value = request_json(&Request::new("m", "", &messages));

        assert_eq!(value["messages"][0]["role"], "assistant");
        assert!(value["messages"][0]["content"].is_null());
        assert_eq!(value["messages"][0]["tool_calls"][0]["id"], "t1");
        assert_eq!(
            value["messages"][0]["tool_calls"][0]["function"]["name"],
            BASH_TOOL_NAME
        );
        assert_eq!(
            serde_json::from_str::<Value>(
                value["messages"][0]["tool_calls"][0]["function"]["arguments"]
                    .as_str()
                    .unwrap()
            )
            .unwrap(),
            json!({"script": "ls"})
        );
    }

    #[test]
    fn tool_results_become_tool_role_messages() {
        let messages = [Message::user(vec![ContentBlock::ToolResult {
            tool_use_id: "t1".into(),
            content: "exit code: 0\nstdout:\nfile\nstderr:\n".into(),
            is_error: false,
        }])];
        let value = request_json(&Request::new("m", "", &messages));

        assert_eq!(
            value["messages"][0],
            json!({"role": "tool", "tool_call_id": "t1", "content": "exit code: 0\nstdout:\nfile\nstderr:\n"})
        );
    }

    #[test]
    fn parses_text_and_tool_calls() {
        let body = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "running",
                    "tool_calls": [{
                        "id": "t1",
                        "type": "function",
                        "function": {"name": "bash", "arguments": "{\"script\": \"ls\"}"}
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        });

        let response = parse_response(200, body.to_string().as_bytes()).unwrap();

        assert_eq!(response.stop_reason.as_deref(), Some("tool_calls"));
        assert_eq!(response.text(), "running");
        assert_eq!(
            response.content[1],
            ContentBlock::ToolUse {
                id: "t1".into(),
                name: "bash".into(),
                input: json!({"script": "ls"}),
            }
        );
    }

    #[test]
    fn accepts_inline_object_arguments() {
        let body = json!({
            "choices": [{
                "message": {
                    "tool_calls": [{
                        "id": "t1",
                        "function": {"name": "bash", "arguments": {"script": "ls"}}
                    }]
                },
                "finish_reason": "tool_calls"
            }]
        });

        let response = parse_response(200, body.to_string().as_bytes()).unwrap();

        assert_eq!(
            response.content[0],
            ContentBlock::ToolUse {
                id: "t1".into(),
                name: "bash".into(),
                input: json!({"script": "ls"}),
            }
        );
    }

    #[test]
    fn plain_text_response_has_no_tool_calls() {
        let body = json!({
            "choices": [{"message": {"role": "assistant", "content": "done"}, "finish_reason": "stop"}]
        });

        let response = parse_response(200, body.to_string().as_bytes()).unwrap();

        assert_eq!(response.text(), "done");
        assert_eq!(response.stop_reason.as_deref(), Some("stop"));
    }

    #[test]
    fn api_error_body_becomes_message() {
        let body = json!({"error": {"message": "bad key"}});

        let err = parse_response(401, body.to_string().as_bytes()).unwrap_err();

        assert_eq!(err, "OpenAI API error (401): bad key");
    }

    #[test]
    fn non_json_error_body_is_passed_through() {
        let err = parse_response(502, b"bad gateway").unwrap_err();
        assert_eq!(err, "OpenAI API error (502): bad gateway");
    }

    #[test]
    fn missing_choices_is_an_error() {
        let err = parse_response(200, b"{}").unwrap_err();
        assert!(err.contains("missing choices"), "{err}");
    }
}