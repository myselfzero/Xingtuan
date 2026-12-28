use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const AGENTS: [&str; 5] = ["codex", "claude", "antigravity", "deepseek", "grok"];

pub fn key(text: &str) -> String {
    let d = Sha256::digest(text.as_bytes());
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(24);
    for byte in &d[..12] {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn name(v: &str) -> String {
    let v = v.trim();
    let v = v
        .strip_prefix("[Cloud]")
        .or_else(|| v.strip_prefix("[ASP]"))
        .unwrap_or(v);
    if v.is_empty()
        || v.len() > 84
        || v.starts_with("sk-")
        || !v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-/".contains(c))
    {
        "unknown".into()
    } else {
        v.to_ascii_lowercase()
    }
}

fn account_value(v: &Value) -> Option<String> {
    for key_name in [
        "creator_account_id",
        "account_id",
        "accountId",
        "user_id",
        "userId",
    ] {
        if let Some(value) = v[key_name].as_str().filter(|v| !v.trim().is_empty()) {
            return Some(value.trim().chars().take(128).collect());
        }
    }
    None
}

#[derive(Clone, Default, Serialize, Deserialize, Debug)]
pub struct Cursor {
    pub session: String,
    #[serde(default)]
    pub account: String,
    pub model: String,
    pub provider: String,
    pub last_total: Option<i64>,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub struct Usage {
    pub input: i64,
    pub output: i64,
    pub read: i64,
    pub write: i64,
}
impl Usage {
    pub fn total(&self) -> i64 {
        self.input + self.output + self.read + self.write
    }
    pub fn valid(&self) -> bool {
        [self.input, self.output, self.read, self.write]
            .iter()
            .all(|x| (0..=10_000_000_000).contains(x))
            && self.total() > 0
    }
}
pub struct Event {
    pub id: String,
    pub session: String,
    pub account: String,
    pub model: String,
    pub provider: String,
    pub at: i64,
    pub usage: Usage,
    pub calls: u32,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Quota {
    pub title: String,
    pub left: f64,
    #[serde(default)]
    pub change: f64,
    #[serde(default)]
    pub changed_at: i64,
    pub reset: i64,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub valid_until: i64,
    pub at: i64,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}
fn timestamp(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_i64().or_else(|| v.as_str()?.parse().ok()) {
        return if n < 10_000_000 {
            None
        } else if n < 100_000_000_000 {
            Some(n * 1000)
        } else {
            Some(n)
        };
    }
    Some(
        chrono::DateTime::parse_from_rfc3339(v.as_str()?)
            .ok()?
            .timestamp_millis(),
    )
}
fn num(v: &Value, k: &str) -> i64 {
    let value = &v[k];
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| value.as_str().and_then(|s| s.trim().parse().ok()))
        .unwrap_or(0)
}
fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn inclusive(u: &Value) -> Usage {
    let read = num(u, "cached_input_tokens").max(num(&u["input_tokens_details"], "cached_tokens"));
    let write = num(u, "cache_write_input_tokens");
    Usage {
        input: num(u, "input_tokens")
            .saturating_sub(read)
            .saturating_sub(write),
        read,
        write,
        output: num(u, "output_tokens"),
    }
}
pub fn merge_quota(current: &mut Vec<Quota>, updates: Vec<Quota>) {
    for mut q in updates {
        if let Some(prev) = current.iter_mut().find(|p| p.title == q.title) {
            if prev.at <= q.at {
                // 本机日志同一周期的 resets_at 会前后漂移一秒。
                if prev.reset.abs_diff(q.reset) <= 2000 && prev.at < q.reset {
                    if prev.left != q.left && q.changed_at == 0 {
                        q.change = q.left - prev.left;
                        q.changed_at = q.at;
                    } else if q.changed_at == 0 {
                        q.change = prev.change;
                        q.changed_at = prev.changed_at;
                    }
                }
                *prev = q
            }
        } else {
            current.push(q)
        }
    }
}

pub fn quotas(v: &Value, at: i64) -> Vec<Quota> {
    // 专项额度和 Codex 主额度可能交替出现在同一份日志中。
    if v["limit_id"]
        .as_str()
        .is_some_and(|id| !matches!(id, "codex" | ""))
    {
        return Vec::new();
    }
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|k| {
            let w = &v[k];
            let used = w["used_percent"].as_f64()?;
            if !(0.0..=100.0).contains(&used) {
                return None;
            }
            let title = match w["window_minutes"].as_i64()? {
                300 => "5 小时额度".into(),
                10080 => "每周额度".into(),
                n => format!("{n} 分钟额度"),
            };
            Some(Quota {
                title,
                left: 100. - used,
                change: 0.,
                changed_at: 0,
                reset: timestamp(&w["resets_at"])?,
                valid_until: 0,
                at,
            })
        })
        .collect()
}
impl Cursor {
    pub fn parse(
        &mut self,
        agent: &str,
        v: &Value,
        position: u64,
        quota: &mut Vec<Quota>,
    ) -> Option<Event> {
        let typ = text(v, "type");
        if let Some(account) = account_value(v).or_else(|| account_value(&v["payload"])) {
            self.account = account;
        }
        let mut at = timestamp(&v["timestamp"])
            .or_else(|| timestamp(&v["time"]))
            .or_else(|| timestamp(&v["created"]))
            .or_else(|| timestamp(&v["created_at"]));
        let mut id = position.to_string();
        let mut calls = 1;
        let mut session = self.session.clone();
        let mut model = self.model.clone();
        let mut provider = self.provider.clone();
        let usage = match agent {
            "codex" => {
                let p = &v["payload"];
                if typ == "session_meta" || typ == "thread.started" {
                    let raw = if typ == "session_meta" {
                        text(p, "id")
                    } else {
                        text(v, "thread_id")
                    };
                    if !raw.is_empty() {
                        self.session = key(raw)
                    }
                    if let Some(account) = account_value(p) {
                        self.account = account;
                    }
                    return None;
                }
                if typ == "turn_context" {
                    self.model = name(text(p, "model"));
                    return None;
                }
                if typ == "turn.completed" {
                    if v["model"].is_string() {
                        model = name(text(v, "model"))
                    }
                    inclusive(&v["usage"])
                } else {
                    if typ != "event_msg" || text(p, "type") != "token_count" {
                        return None;
                    }
                    merge_quota(quota, quotas(&p["rate_limits"], at?));
                    let info = &p["info"];
                    let last = &info["last_token_usage"];
                    if let Some(t) = info["total_token_usage"]["total_tokens"].as_i64() {
                        if self.last_total == Some(t) {
                            return None;
                        }
                        self.last_total = Some(t);
                        id = format!("{t}:{}", at?);
                    }
                    inclusive(last)
                }
            }
            "claude" => {
                if typ != "assistant" {
                    return None;
                }
                let m = &v["message"];
                let u = &m["usage"];
                if let Some(raw) = v["sessionId"].as_str() {
                    session = key(raw)
                }
                if let Some(raw) = m["id"].as_str().or_else(|| v["requestId"].as_str()) {
                    id = raw.into()
                }
                model = name(text(m, "model"));
                Usage {
                    input: num(u, "input_tokens"),
                    output: num(u, "output_tokens"),
                    read: num(u, "cache_read_input_tokens"),
                    write: num(u, "cache_creation_input_tokens"),
                }
            }
            "deepseek" => {
                let data = if v["data"].is_object() { &v["data"] } else { v };
                if matches!(
                    typ,
                    "request/context" | "model/selection" | "session/config"
                ) {
                    self.model = name(text(data, "model"));
                    self.provider = name(text(data, "provider"));
                    return None;
                }
                if !matches!(typ, "assistant/message" | "compaction/summary") {
                    return None;
                }
                if data["model"].is_string() {
                    model = name(text(data, "model"))
                }
                if data["provider"].is_string() {
                    provider = name(text(data, "provider"))
                }
                if let Some(seq) = v["seq"].as_i64() {
                    id = format!("{seq}")
                }
                let u = &data["usage"];
                Usage {
                    input: num(u, "inputTokens"),
                    output: num(u, "outputTokens"),
                    read: num(u, "cacheReadTokens"),
                    write: num(u, "cacheWriteTokens"),
                }
            }
            "grok" if v["params"]["update"].is_object() => {
                let p = &v["params"];
                let update = &p["update"];
                if let Some(m) = update["_meta"]["modelId"].as_str() {
                    self.model = name(m)
                }
                let u = update.get("usage")?;
                if let Some(s) = p["sessionId"].as_str() {
                    session = key(s)
                }
                if let Some(s) = update["prompt_id"].as_str().filter(|s| !s.is_empty()) {
                    id = s.to_owned()
                }
                model = self.model.clone();
                if model.is_empty() {
                    if let Some(k) = u["modelUsage"].as_object().and_then(|v| v.keys().next()) {
                        model = name(k.trim_end_matches("-build"))
                    }
                }
                calls = u["modelCalls"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(1)
                    .max(1);
                let read = num(u, "cachedReadTokens");
                let write = num(u, "cacheCreationTokens");
                Usage {
                    input: num(u, "inputTokens")
                        .saturating_sub(read)
                        .saturating_sub(write),
                    read,
                    write,
                    output: num(u, "outputTokens"),
                }
            }
            "grok" | "antigravity" => {
                let d = if v["response"].is_object() {
                    &v["response"]
                } else {
                    v
                };
                if let Some(s) = v["sessionId"].as_str().or_else(|| v["session_id"].as_str()) {
                    session = key(s)
                }
                if let Some(s) = d["id"].as_str().or_else(|| d["responseId"].as_str()) {
                    id = s.into()
                }
                if d["model"].is_string() || d["modelVersion"].is_string() {
                    model = name(d["model"].as_str().unwrap_or(text(d, "modelVersion")))
                }
                at = at
                    .or_else(|| timestamp(&d["created_at"]))
                    .or_else(|| timestamp(&d["createTime"]));
                let u = &d["usage"];
                if let Some(input) = u["prompt_tokens"].as_i64() {
                    let read = num(&u["prompt_tokens_details"], "cached_tokens");
                    let output = u["total_tokens"]
                        .as_i64()
                        .map(|n| n.saturating_sub(input))
                        .unwrap_or(num(u, "completion_tokens"));
                    Usage {
                        input: input.saturating_sub(read),
                        output,
                        read,
                        write: 0,
                    }
                } else if let Some(g) = d.get("usageMetadata") {
                    let read = num(g, "cachedContentTokenCount");
                    let input = num(g, "promptTokenCount");
                    let output = g["totalTokenCount"]
                        .as_i64()
                        .map(|n| n.saturating_sub(input))
                        .unwrap_or(
                            num(g, "candidatesTokenCount")
                                .saturating_add(num(g, "thoughtsTokenCount")),
                        );
                    Usage {
                        input: input.saturating_sub(read),
                        output,
                        read,
                        write: 0,
                    }
                } else if u["inputTokens"].is_number() {
                    Usage {
                        input: num(u, "inputTokens"),
                        output: num(u, "outputTokens"),
                        read: num(u, "cacheReadTokens"),
                        write: num(u, "cacheWriteTokens"),
                    }
                } else {
                    inclusive(u)
                }
            }
            _ => return None,
        };
        if !usage.valid() {
            return None;
        }
        let at = at?;
        if model.is_empty() {
            model = "unknown".into()
        }
        let account = if self.account.is_empty() {
            "default".into()
        } else {
            self.account.clone()
        };
        Some(Event {
            id: key(&format!("{account}:{session}:{id}")),
            session,
            account,
            at,
            model,
            provider,
            usage,
            calls,
        })
    }
}
