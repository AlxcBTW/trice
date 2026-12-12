//! Answers from a language model, streamed: Claude by default, or any
//! service that speaks OpenAI's chat format (OpenAI, Ollama, LM Studio,
//! OpenRouter).
//!
//! Configuration comes from the environment until `trice onboard` exists:
//! `ANTHROPIC_API_KEY`, or `OPENAI_API_KEY` and/or `OPENAI_BASE_URL`, and
//! `TRICE_MODEL` to pick a model.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde_json::{Value, json};

const CLAUDE_API: &str = "https://api.anthropic.com/v1";
const ANTHROPIC_VERSION: &str = "2026-10-21";
const CLAUDE_MODEL: &str = "claude-opus-5-5";
const OPENAI_URL: &str = "https://api.openai.com/v1";

/// Claude models that accept server-side refusal fallbacks.
const FALLBACK_MODELS: [&str; 5] = [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

const SYSTEM: &str = "You are Trice, a personal assistant that lives in a small panel at the top \
of the user's screen. The user opened you from another app, named in the context, and may send \
your answer there as typed text.\n\
- Answer in the language the user writes or speaks.\n\
- When the user asks you to write something (a reply, a message, a paragraph, a list), output \
only that text, ready to insert, with no preamble, no explanation and no quotes around it.\n\
- Otherwise answer directly in a few sentences.\n\
- Write plain text: no Markdown headings, bold or tables, since most apps show the characters \
literally.";

/// What the user asked, and where from.
pub struct Question<'a> {
    pub text: &'a str,
    pub app: &'a str,
    pub title: &'a str,
}

/// Why no model can be used, and how to fix it.
#[derive(Debug, PartialEq, Eq)]
pub struct Unset {
    pub text: &'static str,
    /// Markup for the Island.
    pub fix: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Provider {
    Claude {
        key: String,
        model: String,
    },
    OpenAi {
        base: String,
        key: Option<String>,
        model: String,
    },
}

impl Provider {
    /// The provider the environment configures.
    pub fn from_env() -> Result<Self, Unset> {
        Self::from_vars(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> Result<Self, Unset> {
        let model = var("TRICE_MODEL");
        if let Some(key) = var("ANTHROPIC_API_KEY") {
            return Ok(Self::Claude {
                key,
                model: model.unwrap_or_else(|| CLAUDE_MODEL.into()),
            });
        }
        let key = var("OPENAI_API_KEY");
        let base = var("OPENAI_BASE_URL");
        if key.is_none() && base.is_none() {
            return Err(Unset {
                text: "No model is connected.",
                fix: "Set <code>ANTHROPIC_API_KEY</code> or <code>OPENAI_API_KEY</code>, or point \
                      <code>OPENAI_BASE_URL</code> at a local model. Then restart Trice.",
            });
        }
        let Some(model) = model else {
            return Err(Unset {
                text: "Trice doesn't know which model to ask.",
                fix: "Set <code>TRICE_MODEL</code> to a model your service offers. Then restart \
                      Trice.",
            });
        };
        Ok(Self::OpenAi {
            base: base
                .unwrap_or_else(|| OPENAI_URL.into())
                .trim_end_matches('/')
                .into(),
            key,
            model,
        })
    }

    /// The model's name, for the Island.
    pub fn model(&self) -> &str {
        match self {
            Self::Claude { model, .. } | Self::OpenAi { model, .. } => model,
        }
    }

    /// Asks the model and streams its answer: `on_text` receives the whole
    /// answer so far after every piece. Returns the finished answer.
    pub fn answer(
        &self,
        question: &Question,
        mut on_text: impl FnMut(&str),
    ) -> Result<String, String> {
        let agent = agent();
        let user = format!(
            "<context>\nApp: {}\nWindow: {}\n</context>\n\n{}",
            question.app, question.title, question.text
        );
        let (request, body, parse): (_, Value, Parse) = match self {
            Self::Claude { key, model } => {
                let mut body = json!({
                    "model": model,
                    "max_tokens": 16000,
                    "stream": true,
                    "system": SYSTEM,
                    // Short answers in a panel: think little, reply fast.
                    "output_config": {"effort": "low"},
                    "messages": [{"role": "user", "content": user}],
                });
                let mut request = agent
                    .post(format!("{CLAUDE_API}/messages"))
                    .header("x-api-key", key)
                    .header("anthropic-version", ANTHROPIC_VERSION);
                if FALLBACK_MODELS.contains(&model.as_str()) {
                    // A declined request is re-run on a fallback model in the same call.
                    body["fallbacks"] = json!("default");
                    request = request.header("anthropic-beta", "server-side-fallback-2026-07-01");
                }
                (request, body, claude_event)
            }
            Self::OpenAi { base, key, model } => {
                let body = json!({
                    "model": model,
                    "stream": true,
                    "messages": [
                        {"role": "system", "content": SYSTEM},
                        {"role": "user", "content": user},
                    ],
                });
                let mut request = agent.post(format!("{base}/chat/completions"));
                if let Some(key) = key {
                    request = request.header("authorization", format!("Bearer {key}"));
                }
                (request, body, openai_event)
            }
        };

        let mut response = request
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(unreachable)?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            let text = response.body_mut().read_to_string().unwrap_or_default();
            return Err(api_error(status, &text));
        }

        let mut answer = String::new();
        for line in BufReader::new(response.body_mut().as_reader()).lines() {
            let line = line.map_err(|e| format!("the answer broke off: {e}"))?;
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            match parse(data.trim_start())? {
                Chunk::Text(text) => {
                    answer.push_str(&text);
                    on_text(answer.trim_start());
                }
                Chunk::Done => break,
                Chunk::Nothing => {}
            }
        }
        Ok(answer.trim().to_owned())
    }
}

impl Provider {
    /// Checks, without spending tokens, that the service answers, accepts
    /// the key and offers the model.
    pub fn check(&self) -> Result<(), String> {
        let agent = agent();
        let (request, listing) = match self {
            Self::Claude { key, model } => {
                let request = agent
                    .get(format!("{CLAUDE_API}/models/{model}"))
                    .header("x-api-key", key)
                    .header("anthropic-version", ANTHROPIC_VERSION);
                (request, false)
            }
            Self::OpenAi { base, key, .. } => {
                let mut request = agent.get(format!("{base}/models"));
                if let Some(key) = key {
                    request = request.header("authorization", format!("Bearer {key}"));
                }
                (request, true)
            }
        };
        let mut response = request.call().map_err(unreachable)?;
        let status = response.status().as_u16();
        let body = response.body_mut().read_to_string().unwrap_or_default();
        if status != 200 {
            return Err(api_error(status, &body));
        }
        if listing && !offers(&body, self.model()) {
            return Err(format!("the service does not offer {}", self.model()));
        }
        Ok(())
    }
}

/// Whether an OpenAI-style model list names `model`.
fn offers(list: &str, model: &str) -> bool {
    serde_json::from_str::<Value>(list).is_ok_and(|list| {
        list["data"]
            .as_array()
            .is_some_and(|models| models.iter().any(|m| m["id"] == model))
    })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(180)))
        .build()
        .into()
}

fn unreachable(e: ureq::Error) -> String {
    format!("the model could not be reached: {e}")
}

/// Reads one server-sent event's data.
type Parse = fn(&str) -> Result<Chunk, String>;

/// One server-sent event, as far as an answer is concerned.
#[derive(Debug, PartialEq, Eq)]
enum Chunk {
    Text(String),
    Done,
    Nothing,
}

fn claude_event(data: &str) -> Result<Chunk, String> {
    let event: Value = serde_json::from_str(data).map_err(|e| format!("unreadable event: {e}"))?;
    Ok(match event["type"].as_str() {
        Some("content_block_delta") if event["delta"]["type"] == "text_delta" => {
            Chunk::Text(event["delta"]["text"].as_str().unwrap_or_default().into())
        }
        Some("message_delta") if event["delta"]["stop_reason"] == "refusal" => {
            return Err("the model declined to answer this".into());
        }
        Some("message_stop") => Chunk::Done,
        Some("error") => return Err(error_message(&event)),
        _ => Chunk::Nothing,
    })
}

fn openai_event(data: &str) -> Result<Chunk, String> {
    if data == "[DONE]" {
        return Ok(Chunk::Done);
    }
    let event: Value = serde_json::from_str(data).map_err(|e| format!("unreadable event: {e}"))?;
    if event.get("error").is_some() {
        return Err(error_message(&event));
    }
    Ok(match event["choices"][0]["delta"]["content"].as_str() {
        Some(text) if !text.is_empty() => Chunk::Text(text.into()),
        _ => Chunk::Nothing,
    })
}

/// A failed response, in words for the user.
fn api_error(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<Value>(body)
        .map(|v| error_message(&v))
        .unwrap_or_default();
    let what = match status {
        401 | 403 => "the API key was rejected",
        404 => "the model or address was not found",
        429 => "the service is rate limiting or the account is out of credit",
        500..=599 => "the service is having trouble",
        _ => "the request was refused",
    };
    match detail.is_empty() {
        true => format!("{what} (HTTP {status})"),
        false => format!("{what} (HTTP {status}): {detail}"),
    }
}

/// The `message` of an `{"error": {...}}` object, in both services' shapes.
fn error_message(value: &Value) -> String {
    let error = &value["error"];
    error["message"]
        .as_str()
        .or_else(|| error["type"].as_str())
        .or_else(|| error.as_str())
        .unwrap_or_default()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
        }
    }

    #[test]
    fn claude_is_the_default_and_its_model_can_be_changed() {
        let claude = Provider::from_vars(vars(&[("ANTHROPIC_API_KEY", "k")])).unwrap();
        assert_eq!(claude.model(), CLAUDE_MODEL);
        let haiku = Provider::from_vars(vars(&[
            ("ANTHROPIC_API_KEY", "k"),
            ("TRICE_MODEL", "claude-haiku-5-5"),
        ]))
        .unwrap();
        assert_eq!(haiku.model(), "claude-haiku-5-5");
    }

    #[test]
    fn a_local_model_needs_an_address_and_a_name_but_no_key() {
        let local = Provider::from_vars(vars(&[
            ("OPENAI_BASE_URL", "http://localhost:11434/v1/"),
            ("TRICE_MODEL", "llama4"),
        ]))
        .unwrap();
        assert_eq!(
            local,
            Provider::OpenAi {
                base: "http://localhost:11434/v1".into(),
                key: None,
                model: "llama4".into()
            }
        );
        let unnamed = Provider::from_vars(vars(&[("OPENAI_API_KEY", "k")]));
        assert!(unnamed.unwrap_err().fix.contains("TRICE_MODEL"));
        assert!(Provider::from_vars(vars(&[])).is_err());
    }

    #[test]
    fn claude_text_arrives_in_deltas_and_ends_with_message_stop() {
        let delta = r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#;
        assert_eq!(claude_event(delta), Ok(Chunk::Text("Hello".into())));
        let thinking = r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#;
        assert_eq!(claude_event(thinking), Ok(Chunk::Nothing));
        assert_eq!(claude_event(r#"{"type":"message_stop"}"#), Ok(Chunk::Done));
    }

    #[test]
    fn claude_refusals_and_errors_fail_the_answer() {
        let refusal = r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#;
        assert!(claude_event(refusal).is_err());
        let error =
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert_eq!(claude_event(error), Err("Overloaded".into()));
    }

    #[test]
    fn openai_chunks_carry_content_and_end_with_done() {
        let chunk = r#"{"choices":[{"index":0,"delta":{"content":"Hi"},"finish_reason":null}]}"#;
        assert_eq!(openai_event(chunk), Ok(Chunk::Text("Hi".into())));
        let first = r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}"#;
        assert_eq!(openai_event(first), Ok(Chunk::Nothing));
        assert_eq!(openai_event("[DONE]"), Ok(Chunk::Done));
    }

    #[test]
    fn model_lists_are_searched_by_id() {
        let list = r#"{"object":"list","data":[{"id":"llama4","object":"model"}]}"#;
        assert!(offers(list, "llama4"));
        assert!(!offers(list, "llama3"));
        assert!(!offers("not json", "llama4"));
    }

    #[test]
    fn failed_responses_say_what_went_wrong() {
        let body = r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#;
        assert_eq!(
            api_error(401, body),
            "the API key was rejected (HTTP 401): invalid x-api-key"
        );
        assert_eq!(
            api_error(502, "<html>"),
            "the service is having trouble (HTTP 502)"
        );
    }
}
