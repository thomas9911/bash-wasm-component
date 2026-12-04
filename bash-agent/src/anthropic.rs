use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const MESSAGES_PATH: &str = "/v1/messages";
pub const API_VERSION: &str = "2023-06-01";
pub const BASH_TOOL_NAME: &str = "bash";
const MAX_TOKENS: u32 = 4096;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_error: bool,
    },
    /// Block types we don't interpret (e.g. thinking); kept verbatim so they round-trip.
    #[serde(untagged)]
    Unknown(Value),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Message {
    pub role: &'static str,
    pub content: Vec<ContentBlock>,
}

impl Message {
    pub fn user_text(text: &str) -> Self {
        Self::user(vec![ContentBlock::Text { text: text.into() }])
    }

    pub fn user(content: Vec<ContentBlock>) -> Self {
        Self {
            role: "user",
            content,
        }
    }

    pub fn assistant(content: Vec<ContentBlock>) -> Self {
        Self {
            role: "assistant",
            content,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Request<'a> {
    pub model: &'a str,
    pub max_tokens: u32,
    pub system: &'a str,
    pub tools: Vec<Value>,
    pub messages: &'a [Message],
}

impl<'a> Request<'a> {
    pub fn new(model: &'a str, system: &'a str, messages: &'a [Message]) -> Self {
        Self {
            model,
            max_tokens: MAX_TOKENS,
            system,
            tools: vec![bash_tool()],
            messages,
        }
    }
}

#[derive(Debug, PartialEq, Deserialize)]
pub struct Response {
    pub content: Vec<ContentBlock>,
    pub stop_reason: Option<String>,
}

impl Response {
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter_map(|block| match block {
                ContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn bash_tool() -> Value {
    json!({
        "name": BASH_TOOL_NAME,
        "description": "Run a bash script in a persistent sandboxed shell whose filesystem holds the project files. Returns the exit code, stdout and stderr.",
        "input_schema": {
            "type": "object",
            "properties": {
                "script": { "type": "string", "description": "The bash script to run." }
            },
            "required": ["script"]
        }
    })
}

pub fn parse_response(status: u16, body: &[u8]) -> Result<Response, String> {
    if (200..300).contains(&status) {
        return serde_json::from_slice(body)
            .map_err(|e| format!("invalid Anthropic response: {e}"));
    }
    let detail = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(body).into_owned());
    Err(format!("Anthropic API error ({status}): {detail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_has_bash_tool_and_messages() {
        let messages = [Message::user_text("hi")];
        let value = serde_json::to_value(Request::new("m", "sys", &messages)).unwrap();

        assert_eq!(value["model"], "m");
        assert_eq!(value["system"], "sys");
        assert_eq!(value["tools"][0]["name"], "bash");
        assert_eq!(value["tools"][0]["input_schema"]["required"][0], "script");
        assert_eq!(
            value["messages"][0],
            json!({"role": "user", "content": [{"type": "text", "text": "hi"}]})
        );
    }

    #[test]
    fn tool_result_serializes_is_error_only_when_true() {
        let ok = serde_json::to_value(ContentBlock::ToolResult {
            tool_use_id: "t1".into(),
            content: "out".into(),
            is_error: false,
        })
        .unwrap();
        let err = serde_json::to_value(ContentBlock::ToolResult {
            tool_use_id: "t1".into(),
            content: "boom".into(),
            is_error: true,
        })
        .unwrap();

        assert_eq!(
            ok,
            json!({"type": "tool_result", "tool_use_id": "t1", "content": "out"})
        );
        assert_eq!(err["is_error"], true);
    }

    #[test]
    fn parses_text_and_tool_use_and_ignores_unknown_blocks() {
        let body = json!({
            "stop_reason": "tool_use",
            "content": [
                {"type": "thinking", "thinking": "..."},
                {"type": "text", "text": "running"},
                {"type": "tool_use", "id": "t1", "name": "bash", "input": {"script": "ls"}}
            ]
        });

        let response = parse_response(200, body.to_string().as_bytes()).unwrap();

        assert_eq!(response.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(
            response.content[0],
            ContentBlock::Unknown(json!({"type": "thinking", "thinking": "..."}))
        );
        assert_eq!(
            serde_json::to_value(&response.content[0]).unwrap(),
            json!({"type": "thinking", "thinking": "..."})
        );
        assert_eq!(response.text(), "running");
        assert_eq!(
            response.content[2],
            ContentBlock::ToolUse {
                id: "t1".into(),
                name: "bash".into(),
                input: json!({"script": "ls"}),
            }
        );
    }

    #[test]
    fn api_error_body_becomes_message() {
        let body = json!({"type": "error", "error": {"type": "authentication_error", "message": "bad key"}});

        let err = parse_response(401, body.to_string().as_bytes()).unwrap_err();

        assert_eq!(err, "Anthropic API error (401): bad key");
    }

    #[test]
    fn non_json_error_body_is_passed_through() {
        let err = parse_response(502, b"bad gateway").unwrap_err();
        assert_eq!(err, "Anthropic API error (502): bad gateway");
    }

    #[test]
    fn malformed_success_body_is_an_error() {
        assert!(
            parse_response(200, b"{")
                .unwrap_err()
                .contains("invalid Anthropic response")
        );
    }
}
