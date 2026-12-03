// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Exoasia Innovation Hub

//! The loop that lets a model edit through an API: ask, run the tools it
//! calls, hand back what they said, until it says it is done. One tool
//! executor and two wire formats - the Claude API's Messages, and the
//! chat completions every other model's server speaks (OmniRoute,
//! OpenRouter, OpenAI, Ollama, LM Studio).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine;
use habi_mcp::tools::{Context, Toolbox};
use serde_json::{Value, json};

use crate::assets::Assets;

/// How many tool calls a run may make before it is stopped: a model that
/// loops should cost minutes, not a day.
pub const MAX_TOOL_CALLS: usize = 150;

/// The Claude model an API run uses unless told otherwise.
pub const CLAUDE_MODEL: &str = "claude-opus-5-5";

/// What a tool gave back: words, and pictures as `(media type, base64)`.
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    /// What the tool said in words.
    pub text: String,
    /// Pictures it returned, as `(media type, base64)`.
    pub images: Vec<(String, String)>,
    /// Whether the call failed, for the model to read and correct.
    pub is_error: bool,
}

/// Habi's editing tools and the run's asset tools, behind one call.
pub struct Tools {
    toolbox: Toolbox,
    backend: habi_mcp::Headless,
    assets: Assets,
}

impl Tools {
    /// The tools over `backend`, which says where edits may be written.
    pub fn new(backend: habi_mcp::Headless, assets: Assets) -> Tools {
        Tools {
            toolbox: Toolbox::new(),
            backend,
            assets,
        }
    }

    /// Every tool as `(name, description, JSON Schema)`.
    pub fn list(&self) -> Vec<(String, String, Value)> {
        let mut tools: Vec<(String, String, Value)> = self
            .toolbox
            .list()
            .into_iter()
            .filter_map(|tool| {
                Some((
                    tool.get("name")?.as_str()?.to_owned(),
                    tool.get("description")?.as_str()?.to_owned(),
                    tool.get("inputSchema")?.clone(),
                ))
            })
            .collect();
        tools.extend(self.assets.specs().into_iter().map(|spec| {
            (
                spec.name.to_owned(),
                spec.description.to_owned(),
                spec.schema,
            )
        }));
        tools
    }

    /// Runs one tool call.
    pub fn call(&mut self, name: &str, arguments: Value, cancel: &AtomicBool) -> Said {
        if self.assets.has(name) {
            return match self.assets.call(name, &arguments) {
                Ok(value) => Said {
                    text: value.to_string(),
                    ..Said::default()
                },
                Err(error) => Said {
                    text: error,
                    is_error: true,
                    ..Said::default()
                },
            };
        }
        let context = Context {
            backend: &mut self.backend,
            cancelled: cancel,
            progress: None,
        };
        let Some(outcome) = self.toolbox.call(name, arguments, context) else {
            return Said {
                text: format!("there is no tool called {name}"),
                is_error: true,
                ..Said::default()
            };
        };
        let mut said = Said {
            is_error: outcome.is_error,
            ..Said::default()
        };
        for block in outcome.content {
            match block.get("type").and_then(Value::as_str) {
                Some("image") => said.images.push((
                    block["mimeType"].as_str().unwrap_or("image/png").to_owned(),
                    block["data"].as_str().unwrap_or_default().to_owned(),
                )),
                _ => {
                    if !said.text.is_empty() {
                        said.text.push('\n');
                    }
                    said.text
                        .push_str(block["text"].as_str().unwrap_or_default());
                }
            }
        }
        said
    }
}

/// Which wire a model is reached by.
#[derive(Clone, Debug)]
pub enum Api {
    /// The Claude API.
    Anthropic {
        /// The API key.
        key: String,
        /// The model id.
        model: String,
    },
    /// Any chat-completions server.
    OpenAi {
        /// The address before `/chat/completions`, e.g. `http://127.0.0.1:20128/v1`.
        base_url: String,
        /// The key, or empty for a server that needs none.
        key: String,
        /// The model id the server knows.
        model: String,
    },
}

/// Runs the loop until the model is done, the call budget is spent or
/// `cancel` is set. Returns the model's closing words.
pub fn run(
    api: &Api,
    tools: &mut Tools,
    system: &str,
    task: &str,
    pictures: &[std::path::PathBuf],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<String, String> {
    let images: Vec<(String, String)> = pictures
        .iter()
        .filter_map(|path| {
            let bytes = std::fs::read(path).ok()?;
            Some((
                "image/jpeg".to_owned(),
                base64::engine::general_purpose::STANDARD.encode(bytes),
            ))
        })
        .collect();
    match api {
        Api::Anthropic { key, model } => {
            anthropic(key, model, tools, system, task, &images, cancel, progress)
        }
        Api::OpenAi {
            base_url,
            key,
            model,
        } => openai(
            base_url, key, model, tools, system, task, &images, cancel, progress,
        ),
    }
}

/// One question with no tools, for a plan: the model reads the task and
/// the pictures and answers once. Returns its words.
pub fn ask(
    api: &Api,
    system: &str,
    task: &str,
    pictures: &[std::path::PathBuf],
) -> Result<String, String> {
    let images: Vec<(String, String)> = pictures
        .iter()
        .filter_map(|path| {
            let bytes = std::fs::read(path).ok()?;
            Some((
                "image/jpeg".to_owned(),
                base64::engine::general_purpose::STANDARD.encode(bytes),
            ))
        })
        .collect();
    match api {
        Api::Anthropic { key, model } => {
            let mut body = anthropic_body(model, &[], system);
            body.as_object_mut().map(|body| body.remove("tools"));
            let mut content: Vec<Value> = images
                .iter()
                .map(|(kind, data)| json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }))
                .collect();
            content.push(json!({ "type": "text", "text": task }));
            body["messages"] = json!([{ "role": "user", "content": content }]);
            let headers = [
                ("x-api-key", key.as_str()),
                ("anthropic-version", "2023-06-01"),
                ("anthropic-beta", "server-side-fallback-2026-07-01"),
            ];
            let reply = post("https://api.anthropic.com/v1/messages", &headers, &body)?;
            if reply["stop_reason"] == "refusal" {
                return Err("the model declined to plan this edit".to_owned());
            }
            Ok(reply["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"))
        }
        Api::OpenAi {
            base_url,
            key,
            model,
        } => {
            let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
            let mut content = vec![json!({ "type": "text", "text": task })];
            content.extend(image_parts(&images));
            let body = json!({
                "model": model,
                "messages": [
                    { "role": "system", "content": system },
                    { "role": "user", "content": content },
                ],
            });
            let bearer = format!("Bearer {key}");
            let headers: Vec<(&str, &str)> = if key.is_empty() {
                Vec::new()
            } else {
                vec![("authorization", bearer.as_str())]
            };
            let reply = post(&url, &headers, &body)?;
            reply
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| "the model's server gave no answer".to_owned())
        }
    }
}

/// POSTs `body` and reads JSON back, with the error's own words when the
/// server gives a status.
fn post(url: &str, headers: &[(&str, &str)], body: &Value) -> Result<Value, String> {
    let agent = habi_host::net::agent_for(url, Duration::from_secs(20), Duration::from_secs(600));
    let mut request = agent.post(url).set("content-type", "application/json");
    for (name, value) in headers {
        request = request.set(name, value);
    }
    match request.send_string(&body.to_string()) {
        Ok(response) => {
            let text = response
                .into_string()
                .map_err(|error| format!("the model's answer could not be read: {error}"))?;
            serde_json::from_str(&text)
                .map_err(|error| format!("the model's answer was not JSON: {error}"))
        }
        Err(ureq::Error::Status(status, response)) => {
            let text = response.into_string().unwrap_or_default();
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|value| {
                    value
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or(text);
            Err(format!("the model's server answered {status}: {message}"))
        }
        Err(error) => Err(format!("could not reach the model: {error}")),
    }
}

/// One line for the progress log about a tool call.
pub(crate) fn describe_call(name: &str, arguments: &Value) -> String {
    let detail = ["prompt", "query", "file", "text", "content"]
        .iter()
        .find_map(|key| arguments.get(key).and_then(Value::as_str))
        .or_else(|| arguments.pointer("/style/content").and_then(Value::as_str))
        .map(|detail| {
            let short: String = detail.chars().take(60).collect();
            format!(": {short}")
        })
        .unwrap_or_default();
    format!("{name}{detail}")
}

/// The request body for the Claude API, without the conversation.
pub fn anthropic_body(model: &str, tools: &[(String, String, Value)], system: &str) -> Value {
    let mut tools: Vec<Value> = tools
        .iter()
        .map(|(name, description, schema)| {
            json!({ "name": name, "description": description, "input_schema": schema })
        })
        .collect();
    // The tool list and the system prompt are the same every turn: cached
    // after the first, they cost a tenth on every turn after it.
    if let Some(last) = tools.last_mut() {
        last["cache_control"] = json!({ "type": "ephemeral" });
    }
    json!({
        "model": model,
        "max_tokens": 16000,
        "thinking": { "type": "adaptive" },
        "output_config": { "effort": "high" },
        // A request the safety checks decline is retried on a model that
        // can take it, chosen by the server for the reason it gave.
        "fallbacks": "default",
        "system": [{ "type": "text", "text": system, "cache_control": { "type": "ephemeral" } }],
        "tools": tools,
    })
}

#[allow(clippy::too_many_arguments)]
fn anthropic(
    key: &str,
    model: &str,
    tools: &mut Tools,
    system: &str,
    task: &str,
    images: &[(String, String)],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<String, String> {
    let mut body = anthropic_body(model, &tools.list(), system);
    let mut first: Vec<Value> = images
        .iter()
        .map(|(kind, data)| json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }))
        .collect();
    first.push(json!({ "type": "text", "text": task }));
    let mut messages = vec![json!({ "role": "user", "content": first })];
    let headers = [
        ("x-api-key", key),
        ("anthropic-version", "2023-06-01"),
        ("anthropic-beta", "server-side-fallback-2026-07-01"),
    ];
    let mut calls = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        body["messages"] = json!(messages);
        let reply = post("https://api.anthropic.com/v1/messages", &headers, &body)?;
        let content = reply["content"].as_array().cloned().unwrap_or_default();
        let stop = reply["stop_reason"].as_str().unwrap_or_default().to_owned();
        // Thinking blocks go back exactly as they came.
        messages.push(json!({ "role": "assistant", "content": content }));
        for block in &content {
            if block["type"] == "text"
                && let Some(text) = block["text"]
                    .as_str()
                    .filter(|text| !text.trim().is_empty())
            {
                progress(text.trim().to_owned());
            }
        }
        match stop.as_str() {
            "tool_use" => {
                let mut results = Vec::new();
                for block in content.iter().filter(|block| block["type"] == "tool_use") {
                    calls += 1;
                    if calls > MAX_TOOL_CALLS {
                        return Err(format!("stopped after {MAX_TOOL_CALLS} tool calls"));
                    }
                    let name = block["name"].as_str().unwrap_or_default();
                    progress(describe_call(name, &block["input"]));
                    let said = tools.call(name, block["input"].clone(), cancel);
                    let mut parts = vec![
                        json!({ "type": "text", "text": if said.text.is_empty() { "done".to_owned() } else { said.text } }),
                    ];
                    parts.extend(said.images.iter().map(|(kind, data)| {
                        json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } })
                    }));
                    results.push(json!({
                        "type": "tool_result",
                        "tool_use_id": block["id"],
                        "content": parts,
                        "is_error": said.is_error,
                    }));
                }
                // Every result in one message, so the model keeps calling
                // tools in parallel.
                messages.push(json!({ "role": "user", "content": results }));
            }
            "max_tokens" => {
                messages.push(json!({ "role": "user", "content": "Continue." }));
            }
            "refusal" => {
                let why = reply
                    .pointer("/stop_details/explanation")
                    .and_then(Value::as_str)
                    .unwrap_or("no reason given");
                return Err(format!("the model declined to continue: {why}"));
            }
            _ => {
                return Ok(content
                    .iter()
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"));
            }
        }
    }
}

/// The request body for a chat-completions server, without the
/// conversation.
pub fn openai_body(model: &str, tools: &[(String, String, Value)]) -> Value {
    let tools: Vec<Value> = tools
        .iter()
        .map(|(name, description, schema)| {
            json!({ "type": "function", "function": { "name": name, "description": description, "parameters": schema } })
        })
        .collect();
    json!({ "model": model, "tools": tools, "tool_choice": "auto" })
}

fn image_parts(images: &[(String, String)]) -> Vec<Value> {
    images
        .iter()
        .map(|(kind, data)| json!({ "type": "image_url", "image_url": { "url": format!("data:{kind};base64,{data}") } }))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn openai(
    base_url: &str,
    key: &str,
    model: &str,
    tools: &mut Tools,
    system: &str,
    task: &str,
    images: &[(String, String)],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(String),
) -> Result<String, String> {
    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let mut body = openai_body(model, &tools.list());
    let mut first = vec![json!({ "type": "text", "text": task })];
    first.extend(image_parts(images));
    let mut messages = vec![
        json!({ "role": "system", "content": system }),
        json!({ "role": "user", "content": first }),
    ];
    let bearer = format!("Bearer {key}");
    let headers: Vec<(&str, &str)> = if key.is_empty() {
        Vec::new()
    } else {
        vec![("authorization", bearer.as_str())]
    };
    let mut calls = 0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        body["messages"] = json!(messages);
        let reply = post(&url, &headers, &body)?;
        let message = reply
            .pointer("/choices/0/message")
            .cloned()
            .ok_or_else(|| {
                format!(
                    "the model's server gave no answer: {}",
                    reply.to_string().chars().take(300).collect::<String>()
                )
            })?;
        messages.push(message.clone());
        if let Some(text) = message["content"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
        {
            progress(text.trim().to_owned());
        }
        let Some(called) = message["tool_calls"]
            .as_array()
            .filter(|calls| !calls.is_empty())
        else {
            return Ok(message["content"].as_str().unwrap_or_default().to_owned());
        };
        let mut pictures = Vec::new();
        for call in called {
            calls += 1;
            if calls > MAX_TOOL_CALLS {
                return Err(format!("stopped after {MAX_TOOL_CALLS} tool calls"));
            }
            let name = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            // Arguments come as a JSON string; a model that sends broken
            // JSON hears so and tries again.
            let raw = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .unwrap_or("{}");
            let said =
                match serde_json::from_str::<Value>(if raw.trim().is_empty() { "{}" } else { raw })
                {
                    Ok(arguments) => {
                        progress(describe_call(name, &arguments));
                        tools.call(name, arguments, cancel)
                    }
                    Err(error) => Said {
                        text: format!("the arguments were not valid JSON: {error}"),
                        is_error: true,
                        ..Said::default()
                    },
                };
            let text = match (said.is_error, said.text.is_empty()) {
                (true, _) => format!("Error: {}", said.text),
                (false, true) => "done".to_owned(),
                (false, false) => said.text,
            };
            messages.push(json!({ "role": "tool", "tool_call_id": call["id"], "content": text }));
            pictures.extend(said.images);
        }
        // A tool message carries words only: the pictures follow as the
        // user's, which every server accepts.
        if !pictures.is_empty() {
            let mut parts =
                vec![json!({ "type": "text", "text": "The pictures the tools returned:" })];
            parts.extend(image_parts(&pictures));
            messages.push(json!({ "role": "user", "content": parts }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<(String, String, Value)> {
        vec![
            (
                "clip_add".into(),
                "Places a clip.".into(),
                json!({ "type": "object" }),
            ),
            (
                "title_add".into(),
                "Adds a title.".into(),
                json!({ "type": "object" }),
            ),
        ]
    }

    #[test]
    fn the_claude_request_caches_tools_and_system_and_falls_back_on_refusal() {
        let body = anthropic_body(CLAUDE_MODEL, &tools(), "be good");
        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["thinking"]["type"], "adaptive");
        assert_eq!(body["fallbacks"], "default");
        assert!(body["tools"][0].get("cache_control").is_none());
        assert_eq!(body["tools"][1]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["tools"][1]["input_schema"]["type"], "object");
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    }

    #[test]
    fn the_chat_request_wraps_each_tool_as_a_function() {
        let body = openai_body("gpt-x", &tools());
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["function"]["name"], "clip_add");
        assert_eq!(body["tools"][1]["function"]["parameters"]["type"], "object");
    }

    #[test]
    fn a_call_is_described_by_what_it_is_about() {
        assert_eq!(
            describe_call("music_search", &json!({ "query": "upbeat" })),
            "music_search: upbeat"
        );
        assert_eq!(describe_call("timeline_read", &json!({})), "timeline_read");
    }
}
