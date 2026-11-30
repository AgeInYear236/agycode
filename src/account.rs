use anyhow::{Context, Result};
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

const CRED_FILES: &[&str] = &[
    "google_accounts.json",
    "jetski-standalone-oauth-token",
    "oauth_creds.json",
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsageStats {
    pub today_date: String,
    pub today_tokens: u64,
    pub all_time_tokens: u64,
}

impl UsageStats {
    fn path() -> Option<PathBuf> {
        let home = std::env::var("HOME").ok()?;
        Some(PathBuf::from(home).join(".config/agycode/usage.json"))
    }

    pub fn load() -> Self {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let mut stats = Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<UsageStats>(&s).ok())
            .unwrap_or_default();
        if stats.today_date != today {
            stats.today_date = today;
            stats.today_tokens = 0;
        }
        stats
    }

    pub fn record(&mut self, tokens: u64) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        if self.today_date != today {
            self.today_date = today;
            self.today_tokens = 0;
        }
        self.today_tokens = self.today_tokens.saturating_add(tokens);
        self.all_time_tokens = self.all_time_tokens.saturating_add(tokens);
        if let Some(path) = Self::path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(path, json);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelQuota {
    pub name: String,
    pub remaining_pct: f64,
    pub reset_in: String,
}

#[derive(Debug, Clone, Default)]
pub struct AccountState {
    pub active_email: Option<String>,
    pub auth_method: Option<String>,
    pub saved_accounts: Vec<String>,
    pub quotas: Vec<ModelQuota>,
    pub quota_error: Option<String>,
    pub loading_quota: bool,
}

fn gemini_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".gemini"))
}

fn accounts_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config/agycode/accounts"))
}

fn read_keyring_oauth() -> Option<Value> {
    let out = std::process::Command::new("secret-tool")
        .args(["lookup", "service", "gemini", "username", "antigravity"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

fn write_keyring_oauth(json_bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut child = std::process::Command::new("secret-tool")
        .args([
            "store",
            "--label=Password for 'antigravity' on 'gemini'",
            "service",
            "gemini",
            "username",
            "antigravity",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("Failed to run secret-tool store")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(json_bytes)?;
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::bail!("secret-tool store failed: {err}");
    }
    Ok(())
}

pub fn read_active_email() -> Option<String> {
    if let Some(val) = read_keyring_oauth() {
        if let Some(email) = val.get("id_token_email").and_then(|v| v.as_str()) {
            if !email.trim().is_empty() {
                return Some(email.to_string());
            }
        }
    }
    if let Some(gdir) = gemini_dir() {
        let log_path = gdir.join("antigravity-cli/cli.log");
        if let Ok(data) = std::fs::read_to_string(log_path) {
            for line in data.lines().rev() {
                if let Some(idx) = line.find("applyAuthResult: email=") {
                    let rest = &line[idx + "applyAuthResult: email=".len()..];
                    let email = rest.split(',').next().unwrap_or("").trim();
                    if !email.is_empty() {
                        return Some(email.to_string());
                    }
                }
            }
        }
        if let Ok(data) = std::fs::read_to_string(gdir.join("jetski-standalone-oauth-token")) {
            if let Ok(val) = serde_json::from_str::<Value>(&data) {
                if let Some(email) = val.get("id_token_email").and_then(|v| v.as_str()) {
                    if !email.trim().is_empty() {
                        return Some(email.to_string());
                    }
                }
            }
        }
        if let Ok(data) = std::fs::read_to_string(gdir.join("google_accounts.json")) {
            if let Ok(val) = serde_json::from_str::<Value>(&data) {
                if let Some(email) = val.get("active").and_then(|v| v.as_str()) {
                    if !email.trim().is_empty() {
                        return Some(email.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn read_auth_method() -> Option<String> {
    if let Some(val) = read_keyring_oauth() {
        if let Some(m) = val.get("auth_method").and_then(|v| v.as_str()) {
            return Some(m.to_string());
        }
    }
    let gdir = gemini_dir()?;
    let data = std::fs::read_to_string(gdir.join("jetski-standalone-oauth-token")).ok()?;
    let val: Value = serde_json::from_str(&data).ok()?;
    val.get("auth_method")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn save_current_account() -> Result<Option<String>> {
    let Some(email) = read_active_email() else {
        return Ok(None);
    };
    let gdir = gemini_dir().context("HOME not set")?;
    let adir = accounts_dir().context("HOME not set")?.join(&email);
    std::fs::create_dir_all(&adir)?;
    if let Some(kr) = read_keyring_oauth() {
        if let Ok(json) = serde_json::to_string_pretty(&kr) {
            let _ = std::fs::write(adir.join("keyring-oauth.json"), json);
        }
    }
    for file in CRED_FILES {
        let src = gdir.join(file);
        if src.exists() {
            std::fs::copy(&src, adir.join(file))?;
        }
    }
    Ok(Some(email))
}

pub fn list_saved_accounts() -> Vec<String> {
    let mut list = Vec::new();
    if let Some(adir) = accounts_dir() {
        if let Ok(entries) = std::fs::read_dir(adir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    list.push(entry.file_name().to_string_lossy().to_string());
                }
            }
        }
    }
    list.sort();
    list
}

pub fn switch_account(email: &str) -> Result<()> {
    let _ = save_current_account();
    let gdir = gemini_dir().context("HOME not set")?;
    let adir = accounts_dir().context("HOME not set")?.join(email);
    if !adir.exists() {
        anyhow::bail!("Saved profile for {email} not found");
    }
    let kr_path = adir.join("keyring-oauth.json");
    let fallback_kr = adir.join("jetski-standalone-oauth-token");
    if kr_path.exists() {
        let bytes = std::fs::read(&kr_path)?;
        write_keyring_oauth(&bytes)?;
    } else if fallback_kr.exists() {
        let bytes = std::fs::read(&fallback_kr)?;
        write_keyring_oauth(&bytes)?;
    } else {
        anyhow::bail!("No OAuth credentials saved for {email}");
    }
    for file in CRED_FILES {
        let src = adir.join(file);
        let dst = gdir.join(file);
        if src.exists() {
            std::fs::copy(&src, &dst)?;
        }
    }
    Ok(())
}

fn read_access_token(gdir: &Path) -> Result<String> {
    if let Some(val) = read_keyring_oauth() {
        if let Some(tok) = val
            .get("token")
            .and_then(|t| t.get("access_token"))
            .and_then(|v| v.as_str())
        {
            return Ok(tok.to_string());
        }
    }
    let data = std::fs::read_to_string(gdir.join("jetski-standalone-oauth-token"))
        .context("No OAuth token found in keyring or ~/.gemini/jetski-standalone-oauth-token")?;
    let val: Value = serde_json::from_str(&data)?;
    val.get("token")
        .and_then(|t| t.get("access_token"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .context("access_token missing in OAuth state")
}

pub async fn fetch_account_quota(proxy: Option<String>) -> Result<Vec<ModelQuota>, String> {
    let gdir = gemini_dir().ok_or_else(|| "HOME not set".to_string())?;
    let access_token = read_access_token(&gdir).map_err(|e| e.to_string())?;

    let mut builder = reqwest::Client::builder().timeout(std::time::Duration::from_secs(12));
    if let Some(ref p) = proxy {
        if !p.trim().is_empty() {
            let req_proxy = reqwest::Proxy::all(p).map_err(|e| format!("Invalid proxy: {e}"))?;
            builder = builder.proxy(req_proxy);
        }
    }
    let client = builder.build().map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .post("https://daily-cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels")
        .bearer_auth(&access_token)
        .header("User-Agent", "antigravity/1.0")
        .json(&serde_json::json!({}))
        .send()
        .await
        .map_err(|e| format!("Request failed: {e}"))?;

    let (status, body) = if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        let new_token = refresh_access_token(&gdir, proxy.as_deref()).await?;
        let retry = client
            .post("https://daily-cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels")
            .bearer_auth(&new_token)
            .header("User-Agent", "antigravity/1.0")
            .json(&serde_json::json!({}))
            .send()
            .await
            .map_err(|e| format!("Retry failed: {e}"))?;
        let st = retry.status();
        let b: Value = retry
            .json()
            .await
            .map_err(|e| format!("Invalid JSON ({st}): {e}"))?;
        (st, b)
    } else {
        let st = resp.status();
        let b: Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid JSON ({st}): {e}"))?;
        (st, b)
    };

    if !status.is_success() {
        let msg = body
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("API error");
        return Err(format!("HTTP {status}: {msg}"));
    }

    let mut quotas = Vec::new();
    if let Some(models) = body.get("models").and_then(|m| m.as_object()) {
        for (key, info) in models {
            let Some(qi) = info.get("quotaInfo") else {
                continue;
            };
            let display = info
                .get("displayName")
                .and_then(|v| v.as_str())
                .unwrap_or(key)
                .to_string();
            let frac = qi
                .get("remainingFraction")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let reset_raw = qi
                .get("resetTime")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let reset_in = format_reset_time(reset_raw);
            quotas.push(ModelQuota {
                name: display,
                remaining_pct: (frac * 100.0).clamp(0.0, 100.0),
                reset_in,
            });
        }
    }
    quotas.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(quotas)
}

async fn refresh_access_token(
    gdir: &Path,
    proxy: Option<&str>,
) -> Result<String, String> {
    let old_access = read_access_token(gdir).unwrap_or_default();

    // Ask `agy` to refresh its keyring token via a lightweight `agy models` call
    let mut cmd = tokio::process::Command::new("agy");
    cmd.arg("models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(p) = proxy {
        if !p.trim().is_empty() {
            cmd.env("HTTP_PROXY", p)
                .env("HTTPS_PROXY", p)
                .env("ALL_PROXY", p);
        }
    }
    let _ = cmd.status().await;

    if let Some(kr) = read_keyring_oauth() {
        if let Some(new_at) = kr
            .get("token")
            .and_then(|t| t.get("access_token"))
            .and_then(|v| v.as_str())
        {
            if !new_at.is_empty() && new_at != old_access {
                let _ = save_current_account();
                return Ok(new_at.to_string());
            }
        }
    }

    Err("OAuth token expired (run `n` -> /logout -> login to refresh this account).".to_string())
}

fn format_reset_time(iso: &str) -> String {
    if iso.is_empty() {
        return "-".to_string();
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
        let now = Utc::now();
        let secs = (dt.with_timezone(&Utc) - now).num_seconds();
        if secs <= 0 {
            return "now".to_string();
        }
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if h > 0 {
            format!("{h}h {m}m")
        } else {
            format!("{m}m")
        }
    } else {
        iso.to_string()
    }
}
