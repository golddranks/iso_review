//! User configuration and credential loading.
//!
//! Settings are read from `~/.config/iso-review/config` as simple `key = value`
//! lines with keys `api_url`, `model`, and `concurrency`.
//! Malformed configuration (missing `=`, unknown key, empty value,
//! or invalid/zero concurrency) is an error. The API key is read as trimmed
//! text from `~/.config/iso-review/credentials`, which must have `0600`
//! permissions on Unix. No environment variables are used for configuration.

use crate::Result;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Default chat-completions endpoint.
const DEFAULT_API_URL: &str = "https://api.deepseek.com/chat/completions";

/// Default model identifier.
const DEFAULT_MODEL: &str = "deepseek-flash";

/// Default maximum number of concurrent reviewer requests.
const DEFAULT_CONCURRENCY: usize = 16;

/// Loaded tool configuration.
pub(crate) struct Config {
    /// Chat-completions endpoint URL.
    pub(crate) api_url: String,
    /// Model identifier sent in requests.
    pub(crate) model: String,
    /// Maximum number of concurrent reviewer requests.
    pub(crate) concurrency: usize,
    /// Optional API key read from the credentials file.
    pub(crate) api_key: Option<String>,
}

impl Config {
    /// Returns configuration with built-in defaults and no API key.
    fn defaults() -> Self {
        Config {
            api_url: DEFAULT_API_URL.to_string(),
            model: DEFAULT_MODEL.to_string(),
            concurrency: DEFAULT_CONCURRENCY,
            api_key: None,
        }
    }
}

/// Loads config and credentials from the default user config directory.
///
/// Missing files are allowed; malformed config or bad credentials permissions
/// are errors.
pub(crate) fn load() -> Result<Config> {
    let dir = config_dir()?;
    let mut config = Config::defaults();
    if let Some(text) = read_optional(&dir.join("config"))? {
        apply_config(&mut config, &text)?;
    }
    config.api_key = read_credentials(&dir)?;
    Ok(config)
}

/// Returns `~/.config/iso-review`.
fn config_dir() -> Result<PathBuf> {
    let home = home_dir().ok_or("cannot determine home directory")?;
    Ok(home.join(".config").join("iso-review"))
}

/// Returns the user's home directory.
#[allow(deprecated)]
fn home_dir() -> Option<PathBuf> {
    std::env::home_dir()
}

/// Reads a file if it exists, returning `None` when missing.
fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(format!("{}: {err}", path.display()).into()),
    }
}

/// Applies simple `key = value` config lines to `config`.
///
/// Blank lines and lines starting with `#` are ignored.
/// Supported keys are `api_url`, `model`, and `concurrency`.
fn apply_config(config: &mut Config, text: &str) -> Result<()> {
    for (index, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line_number = index + 1;
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("config line {line_number}: expected key = value").into());
        };
        let key = key.trim();
        let value = unquote(value.trim());
        match key {
            "api_url" => {
                if value.is_empty() {
                    return Err(format!("config line {line_number}: api_url is empty").into());
                }
                config.api_url = value.to_string();
            }
            "model" => {
                if value.is_empty() {
                    return Err(format!("config line {line_number}: model is empty").into());
                }
                config.model = value.to_string();
            }
            "concurrency" => {
                let concurrency: usize = value
                    .parse()
                    .map_err(|_| format!("config line {line_number}: invalid concurrency"))?;
                if concurrency == 0 {
                    return Err(
                        format!("config line {line_number}: concurrency must be positive").into(),
                    );
                }
                config.concurrency = concurrency;
            }
            _ => {
                return Err(format!("config line {line_number}: unknown key `{key}`").into());
            }
        }
    }
    Ok(())
}

/// Removes one matching pair of surrounding single or double quotes.
///
/// Used by `apply_config` for simple quoted config values.
fn unquote(value: &str) -> &str {
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        let first = bytes[0];
        let last = bytes[value.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &value[1..value.len() - 1];
        }
    }
    value
}

/// Reads the API key from `credentials` inside `dir`, enforcing `0600`.
fn read_credentials(dir: &Path) -> Result<Option<String>> {
    let path = dir.join("credentials");
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("{}: {err}", path.display()).into()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o777;
        if mode != 0o600 {
            return Err(format!(
                "{}: credentials file must have permissions 0600 (got {mode:03o})",
                path.display()
            )
            .into());
        }
    }
    #[cfg(not(unix))]
    let _ = metadata;
    let text = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
    let key = text.trim();
    if key.is_empty() {
        return Ok(None);
    }
    Ok(Some(key.to_string()))
}
