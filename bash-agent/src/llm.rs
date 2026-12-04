use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const BASH_TOOL_NAME: &str = "bash";
pub const MAX_TOKENS: u32 = 4096;

/// A tool the LLM may call, in a provider-neutral shape. Each provider module
/// serializes this into its own wire format.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON Schema for the tool arguments.
    pub parameters: Value,
}

pub fn bash_tool() -> ToolSpec {
    ToolSpec {
        name: BASH_TOOL_NAME,
        description: "Run a bash script in a persistent sandboxed shell whose filesystem holds the project files. Returns the exit code, stdout and stderr.",
        parameters: json!({
            "type": "object",
            "properties": {
                "script": { "type": "string", "description": "The bash script to run." }
            },
            "required": ["script"]
        }),
    }
}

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

/// Provider-neutral chat request. Providers convert this into their wire format.
pub struct Request<'a> {
    pub model: &'a str,
    pub system: &'a str,
    pub tools: Vec<ToolSpec>,
    pub messages: &'a [Message],
}

impl<'a> Request<'a> {
    pub fn new(model: &'a str, system: &'a str, messages: &'a [Message]) -> Self {
        Self {
            model,
            system,
            tools: vec![bash_tool()],
            messages,
        }
    }
}

/// Provider-neutral chat response.
#[derive(Debug, PartialEq)]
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