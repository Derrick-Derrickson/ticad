//! Model backends: the Claude Messages API over SSE, and a scripted model for offline tests.

use serde_json::{json, Value};
use std::io::BufRead;

/// Streaming events the harness cares about.
#[derive(Debug, Clone)]
pub enum Event {
    BlockStart { index: usize, block: Value },
    TextDelta { index: usize, text: String },
    ThinkingDelta { index: usize, text: String },
    SignatureDelta { index: usize, sig: String },
    InputJsonDelta { index: usize, json: String },
    BlockStop { index: usize },
    Stop { reason: String },
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Usage {
    pub fn add(&mut self, o: Usage) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
    }
}

pub trait Model {
    /// Stream one request. `on` returns false to cancel the stream (drops the connection).
    fn stream(&mut self, body: &Value, on: &mut dyn FnMut(Event) -> bool) -> Result<Usage, String>;
}

/// Claude Messages API (raw HTTP; Rust has no official SDK).
pub struct Anthropic {
    pub base: String,
    auth: (String, String),
    pub betas: Vec<String>,
}

impl Anthropic {
    /// Uses ANTHROPIC_API_KEY, or ANTHROPIC_AUTH_TOKEN (Bearer + oauth beta).
    pub fn from_env() -> Result<Anthropic, String> {
        let base = std::env::var("ANTHROPIC_BASE_URL").unwrap_or_else(|_| "https://api.anthropic.com".into());
        if let Ok(k) = std::env::var("ANTHROPIC_API_KEY") {
            return Ok(Anthropic { base, auth: ("x-api-key".into(), k), betas: vec![] });
        }
        if let Ok(t) = std::env::var("ANTHROPIC_AUTH_TOKEN") {
            return Ok(Anthropic { base, auth: ("authorization".into(), format!("Bearer {t}")), betas: vec!["oauth-2025-04-20".into()] });
        }
        Err("set ANTHROPIC_API_KEY (or ANTHROPIC_AUTH_TOKEN)".into())
    }
}

impl Model for Anthropic {
    fn stream(&mut self, body: &Value, on: &mut dyn FnMut(Event) -> bool) -> Result<Usage, String> {
        let mut betas = self.betas.clone();
        if let Some(b) = body.get("_betas").and_then(|b| b.as_array()) {
            betas.extend(b.iter().filter_map(|x| x.as_str().map(str::to_owned)));
        }
        let mut body = body.clone();
        body.as_object_mut().unwrap().remove("_betas");
        let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
        let mut req = agent
            .post(&format!("{}/v1/messages", self.base))
            .header("content-type", "application/json")
            .header("anthropic-version", "2026-10-21")
            .header(&self.auth.0, &self.auth.1);
        if !betas.is_empty() {
            req = req.header("anthropic-beta", &betas.join(","));
        }
        let resp = req.send(body.to_string()).map_err(|e| format!("http: {e}"))?;
        let status = resp.status();
        let mut reader = std::io::BufReader::new(resp.into_body().into_reader());
        if !status.is_success() {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut reader, &mut s);
            return Err(format!("HTTP {status}: {s}"));
        }
        let mut usage = Usage::default();
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).map_err(|e| format!("read: {e}"))? == 0 {
                break;
            }
            let Some(data) = line.trim_end().strip_prefix("data: ") else { continue };
            let Ok(v) = serde_json::from_str::<Value>(data) else { continue };
            let idx = v.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
            let ev = match v["type"].as_str().unwrap_or("") {
                "message_start" => {
                    let u = &v["message"]["usage"];
                    usage.input += u["input_tokens"].as_u64().unwrap_or(0);
                    usage.cache_read += u["cache_read_input_tokens"].as_u64().unwrap_or(0);
                    usage.cache_write += u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                    None
                }
                "content_block_start" => Some(Event::BlockStart { index: idx, block: v["content_block"].clone() }),
                "content_block_delta" => {
                    let d = &v["delta"];
                    match d["type"].as_str().unwrap_or("") {
                        "text_delta" => Some(Event::TextDelta { index: idx, text: d["text"].as_str().unwrap_or("").into() }),
                        "thinking_delta" => Some(Event::ThinkingDelta { index: idx, text: d["thinking"].as_str().unwrap_or("").into() }),
                        "signature_delta" => Some(Event::SignatureDelta { index: idx, sig: d["signature"].as_str().unwrap_or("").into() }),
                        "input_json_delta" => Some(Event::InputJsonDelta { index: idx, json: d["partial_json"].as_str().unwrap_or("").into() }),
                        _ => None,
                    }
                }
                "content_block_stop" => Some(Event::BlockStop { index: idx }),
                "message_delta" => {
                    usage.output = v["usage"]["output_tokens"].as_u64().unwrap_or(usage.output);
                    v["delta"]["stop_reason"].as_str().map(|r| Event::Stop { reason: r.into() })
                }
                "error" => return Err(format!("stream error: {}", v["error"])),
                _ => None,
            };
            if let Some(ev) = ev {
                if !on(ev) {
                    // Dropping the reader closes the connection: generation stops server-side.
                    return Ok(usage);
                }
            }
        }
        Ok(usage)
    }
}

/// Offline model: replies with canned turns, streamed in small chunks.
pub struct Scripted {
    pub turns: Vec<String>,
    pub requests: Vec<Value>,
}

impl Model for Scripted {
    fn stream(&mut self, body: &Value, on: &mut dyn FnMut(Event) -> bool) -> Result<Usage, String> {
        self.requests.push(body.clone());
        let text = if self.turns.is_empty() { "done\n".to_string() } else { self.turns.remove(0) };
        if !on(Event::BlockStart { index: 0, block: json!({"type": "text", "text": ""}) }) {
            return Ok(Usage::default());
        }
        let chars: Vec<char> = text.chars().collect();
        for chunk in chars.chunks(7) {
            if !on(Event::TextDelta { index: 0, text: chunk.iter().collect() }) {
                return Ok(Usage { output: 1, ..Default::default() });
            }
        }
        on(Event::BlockStop { index: 0 });
        on(Event::Stop { reason: "end_turn".into() });
        Ok(Usage { output: text.len() as u64 / 4, ..Default::default() })
    }
}
