//! OpenAI-compatible API transport for isolated reviews.
//!
//! Endpoint, model, and credentials come from `config`.
//! This module owns only request construction, HTTP timeouts,
//! and response extraction; `app` owns orchestration, concurrency,
//! and output writing.

use crate::Result;
use crate::config::Config;
use std::thread;
use std::time::Duration;

/// Attempts per review request before reporting a transient failure.
const MAX_ATTEMPTS: u32 = 3;

/// Builds an HTTP agent with request timeouts for parallel workers.
pub(crate) fn review_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(300))
        .timeout_write(Duration::from_secs(30))
        .build()
}

/// Sends one input to the chat API and returns the response text.
///
/// The request contains one user message with `input` and no tools.
/// Transport errors and HTTP 429 or 5xx responses are retried up to
/// `MAX_ATTEMPTS` times with exponential backoff; other failures stop at once.
/// Final non-2xx responses include the status and response body in the error.
pub(crate) fn review_input(agent: &ureq::Agent, config: &Config, input: &str) -> Result<String> {
    let Some(key) = config.api_key.as_deref() else {
        return Err("API key is not configured".into());
    };
    let body = serde_json::json!({
        "model": config.model,
        "messages": [{"role": "user", "content": input}],
    });
    let response = send_request(agent, config, key, &body)?;
    let value: serde_json::Value = response
        .into_json()
        .map_err(|err| format!("invalid API response: {err}"))?;
    let content = value
        .get("choices")
        .and_then(|choices| choices.get(0))
        .and_then(|choice| choice.get("message"))
        .and_then(|message| message.get("content"))
        .and_then(|content| content.as_str())
        .ok_or("API response missing choices[0].message.content")?;
    Ok(content.to_string())
}

/// Posts `body` and retries transient failures with exponential backoff.
fn send_request(
    agent: &ureq::Agent,
    config: &Config,
    key: &str,
    body: &serde_json::Value,
) -> Result<ureq::Response> {
    let mut attempt = 1;
    loop {
        let result = agent
            .post(&config.api_url)
            .set("Authorization", &format!("Bearer {key}"))
            .set("Content-Type", "application/json")
            .send_json(body);
        match result {
            Ok(response) => return Ok(response),
            Err(err) if attempt < MAX_ATTEMPTS && is_transient(&err) => {
                eprintln!(
                    "warning: API request failed ({err}); retrying ({}/{MAX_ATTEMPTS})",
                    attempt + 1
                );
                thread::sleep(Duration::from_secs(1 << (attempt - 1)));
                attempt += 1;
            }
            Err(ureq::Error::Status(status, response)) => {
                let body = response.into_string().unwrap_or_default();
                return Err(format!("API request failed with status {status}: {body}").into());
            }
            Err(other) => return Err(format!("API request failed: {other}").into()),
        }
    }
}

/// Reports whether a failed request may succeed when retried.
fn is_transient(err: &ureq::Error) -> bool {
    matches!(err, ureq::Error::Transport(_))
        || matches!(err, ureq::Error::Status(code, _) if *code == 429 || *code >= 500)
}
