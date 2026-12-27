//! opencode-go — текстовый (LLM) и речевой (STT) провайдер для YaJarvis поверх opencode.ai (Go).
//! stdout/stdin заняты бинарным RPC — писать в лог только через eprintln!.

use jarvis_plugin_sdk::{Map, Plugin, Response, Value, json, process};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CHAT_URL: &str = "https://opencode.ai/zen/go/v1/chat/completions";
const MODELS_URL: &str = "https://opencode.ai/zen/go/v1/models";
const DEFAULT_MODEL: &str = "deepseek-v4.1-flash";
const DEFAULT_STT_MODEL: &str = "gemini-4-argon";
const DEFAULT_STT_PROMPT: &str = "Распознай речь из аудио дословно и верни только распознанный текст, без комментариев.";
const STT_PROMPT_EN: &str = "Transcribe the speech in the audio verbatim. Return only the transcribed text, without comments.";
/// Ядро ждёт llm.chat не дольше 30 с, stt.transcribe — 45 с; отвечаем ошибкой чуть раньше.
const LLM_TIMEOUT: Duration = Duration::from_secs(27);
const STT_TIMEOUT: Duration = Duration::from_secs(42);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct Settings {
    api_key: String,
    model: String,
    model_custom: String,
    effort: String,
    stt_model: String,
    stt_model_custom: String,
    stt_prompt: String,
    /// true — модель из профиля ассистента перекрывает настройки плагина; false (по умолчанию) —
    /// всегда используется выбор из настроек плагина (ядро может подставлять в профиль чужую модель).
    use_profile_model: bool,
}

impl Settings {
    fn from_map(m: &Map<String, Value>) -> Self {
        let text = |key: &str| m.get(key).and_then(Value::as_str).unwrap_or("").trim().to_owned();
        Self {
            api_key: text("api_key"),
            model: text("model"),
            model_custom: text("model_custom"),
            effort: text("effort"),
            stt_model: text("stt_model"),
            stt_model_custom: text("stt_model_custom"),
            stt_prompt: text("stt_prompt"),
            use_profile_model: m.get("use_profile_model").and_then(Value::as_bool).unwrap_or(false),
        }
    }

    /// По умолчанию жёстко берём модель из настроек плагина (своя модель важнее списка).
    /// Модель из профиля (params.model) учитывается только при включённом «Брать модель из профиля».
    fn effective_model(&self, requested: &str) -> String {
        let requested = requested.trim();
        if self.use_profile_model && !requested.is_empty() {
            return requested.to_owned();
        }
        if !self.model_custom.is_empty() {
            return self.model_custom.clone();
        }
        if !self.model.is_empty() {
            return self.model.clone();
        }
        DEFAULT_MODEL.to_owned()
    }

    fn effective_stt_model(&self, requested: &str) -> String {
        let requested = requested.trim();
        if self.use_profile_model && !requested.is_empty() {
            return requested.to_owned();
        }
        if !self.stt_model_custom.is_empty() {
            return self.stt_model_custom.clone();
        }
        if !self.stt_model.is_empty() {
            return self.stt_model.clone();
        }
        DEFAULT_STT_MODEL.to_owned()
    }
}

struct State {
    settings: RwLock<Settings>,
    client: reqwest::Client,
    /// Обязателен для opencode.ai (иначе 400 MissingSessionID): привязывает запросы к одной сессии.
    session: String,
}

fn new_session() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("yajarvis-{nanos:x}-{:x}", std::process::id())
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        s.chars().take(max).collect::<String>() + "…"
    }
}

fn network_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        return "opencode-go не ответил вовремя".into();
    }
    if e.is_connect() {
        return "Нет связи с opencode.ai — проверьте интернет на колонке".into();
    }
    let detail = e.to_string();
    let detail = detail.split(" for url").next().unwrap_or(&detail);
    format!("opencode-go: {}", clip(detail, 160))
}

fn api_error_message(status: reqwest::StatusCode, value: &Value, raw: &[u8]) -> String {
    let fallback = String::from_utf8_lossy(raw);
    let detail = value["error"]["message"]
        .as_str()
        .or_else(|| value["message"].as_str())
        .or_else(|| value["error"].as_str())
        .unwrap_or(fallback.trim());
    let detail = clip(detail.trim(), 180);
    match status.as_u16() {
        401 => "Ключ OpenCode Go не подошёл (401) — проверьте ключ в настройках плагина".into(),
        402 | 403 => format!("opencode-go: доступ запрещён ({}): {detail}", status.as_u16()),
        429 => format!("opencode-go: лимит запросов (429): {detail}"),
        code => format!("opencode-go ответил {code}: {detail}"),
    }
}

impl State {
    async fn post_json(&self, url: &str, body: &Value, timeout: Duration) -> Result<Value, String> {
        let key = self.settings.read().unwrap().api_key.clone();
        if key.is_empty() {
            return Err("Укажите API-ключ OpenCode Go в настройках плагина".into());
        }
        let res = self
            .client
            .post(url)
            .timeout(timeout)
            .header("Authorization", format!("Bearer {key}"))
            .header("x-opencode-session", &self.session)
            .header("x-opencode-plugin", "yajarvis-opencode-go/1.0.0")
            .json(body)
            .send()
            .await
            .map_err(|e| network_error(&e))?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(|e| network_error(&e))?;
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(api_error_message(status, &value, &bytes));
        }
        if value.is_null() {
            return Err("opencode-go вернул не JSON".into());
        }
        Ok(value)
    }

    async fn llm_chat(&self, params: &Value) -> Result<Value, String> {
        let s = self.settings.read().unwrap().clone();
        let messages = params.get("messages").cloned().unwrap_or(Value::Null);
        if !messages.as_array().is_some_and(|m| !m.is_empty()) {
            return Err("Нет сообщений для текстовой модели".into());
        }
        let model = s.effective_model(params.get("model").and_then(Value::as_str).unwrap_or(""));
        eprintln!("opencode-go: текст, модель {model}, effort {}", if s.effort.is_empty() { "по умолчанию" } else { &s.effort });
        let mut body = json!({"model": model, "messages": messages, "stream": false});
        if let Some(tools) = params.get("tools").and_then(Value::as_array)
            && !tools.is_empty()
        {
            body["tools"] = Value::Array(tools.clone());
        }
        if !s.effort.is_empty() {
            body["reasoning_effort"] = json!(s.effort);
        }
        let value = self.post_json(CHAT_URL, &body, LLM_TIMEOUT).await?;
        let message = &value["choices"][0]["message"];
        if message.is_null() {
            let detail = value["choices"][0]["finish_reason"].as_str().unwrap_or("");
            return Err(format!("opencode-go вернул пустой ответ. {}", clip(detail, 80)).trim().to_owned());
        }
        let text = message.get("content").and_then(Value::as_str).unwrap_or("").trim().to_owned();
        let mut calls = Vec::new();
        if let Some(items) = message.get("tool_calls").and_then(Value::as_array) {
            for (i, item) in items.iter().enumerate() {
                let Some(name) = item["function"]["name"].as_str().filter(|n| !n.is_empty()) else {
                    continue;
                };
                let arguments = match &item["function"]["arguments"] {
                    Value::String(s) => s.clone(),
                    Value::Null => "{}".to_owned(),
                    other => other.to_string(),
                };
                let id = item
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| clip(s, 120))
                    .unwrap_or_else(|| format!("call_{i}"));
                calls.push(json!({"id": id, "name": name, "arguments": arguments}));
            }
        }
        if calls.is_empty() {
            if text.is_empty() {
                return Err("opencode-go вернул пустой ответ".into());
            }
            Ok(json!(text))
        } else {
            Ok(json!({"text": text, "tool_calls": calls}))
        }
    }

    async fn stt_transcribe(&self, params: &Value) -> Result<Value, String> {
        let s = self.settings.read().unwrap().clone();
        let audio = params.get("audio_b64").and_then(Value::as_str).unwrap_or("").trim();
        if audio.is_empty() {
            return Err("Нет аудио для распознавания".into());
        }
        let format = params.get("format").and_then(Value::as_str).unwrap_or("wav");
        let format = if format.is_empty() { "wav" } else { format };
        let language = params.get("language").and_then(Value::as_str).unwrap_or("").trim();
        let model = s.effective_stt_model(params.get("model").and_then(Value::as_str).unwrap_or(""));
        eprintln!("opencode-go: распознавание речи, модель {model}");
        let mut prompt = if s.stt_prompt.is_empty() { DEFAULT_STT_PROMPT.to_owned() } else { s.stt_prompt.clone() };
        let non_russian = !language.is_empty() && !language.to_ascii_lowercase().starts_with("ru");
        if non_russian && s.stt_prompt == DEFAULT_STT_PROMPT {
            prompt = format!("{STT_PROMPT_EN} Language: {language}.");
        }
        let mut body = json!({
            "model": model,
            "stream": false,
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": prompt},
                    {"type": "input_audio", "input_audio": {"data": audio, "format": format}}
                ]
            }]
        });
        // Gemini на аудио по умолчанию «думает» долго (18 с против 4 с с low) — просим самый быстрый уровень.
        if model.starts_with("gemini") || model.starts_with("mimo") {
            body["reasoning_effort"] = json!("low");
        }
        let value = self.post_json(CHAT_URL, &body, STT_TIMEOUT).await?;
        let message = &value["choices"][0]["message"];
        let text = message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .trim_matches('"')
            .trim()
            .to_owned();
        if text.is_empty() {
            return Err("opencode-go не распознал речь (пустой ответ модели)".into());
        }
        Ok(json!({"text": text}))
    }

    async fn test_connection(&self) -> Result<Value, String> {
        let s = self.settings.read().unwrap().clone();
        if s.api_key.is_empty() {
            return Err("Укажите API-ключ OpenCode Go в настройках плагина".into());
        }
        let res = self
            .client
            .get(MODELS_URL)
            .timeout(Duration::from_secs(12))
            .header("Authorization", format!("Bearer {}", s.api_key))
            .header("x-opencode-session", &self.session)
            .header("x-opencode-plugin", "yajarvis-opencode-go/1.0.0")
            .send()
            .await
            .map_err(|e| network_error(&e))?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(|e| network_error(&e))?;
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if !status.is_success() {
            return Err(api_error_message(status, &value, &bytes));
        }
        let ids: Vec<String> = value["data"]
            .as_array()
            .map(|items| items.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let llm = s.effective_model("");
        let stt = s.effective_stt_model("");
        let mut msg = format!(
            "Связь с opencode.ai есть. Моделей: {}. Текст: {llm}. Распознавание речи: {stt}.",
            ids.len()
        );
        if !ids.is_empty() && !ids.iter().any(|id| id == &llm) {
            msg.push_str(&format!(" Внимание: модели «{llm}» нет в списке — проверьте имя."));
        }
        if !ids.is_empty() && !ids.iter().any(|id| id == &stt) {
            msg.push_str(&format!(" Внимание: модели STT «{stt}» нет в списке."));
        }
        Ok(json!({"message": clip(&msg, 480)}))
    }
}

impl Plugin for State {
    fn configure(&self, settings: Map<String, Value>) {
        if let Ok(mut s) = self.settings.write() {
            *s = Settings::from_map(&settings);
        }
    }

    fn stop(&self) {}

    fn request(&self, method: &str, params: Value) -> Response<'_> {
        let method = method.to_owned();
        Box::pin(async move {
            match method.as_str() {
                "llm.chat" => self.llm_chat(&params).await,
                "stt.transcribe" => self.stt_transcribe(&params).await,
                "panel.action" => {
                    let action = params.get("action").and_then(Value::as_str).unwrap_or("");
                    match action {
                        "test" => self.test_connection().await,
                        _ => Err(format!("Неизвестное действие: {action}")),
                    }
                }
                _ => Ok(Value::Null),
            }
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    let client = reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .build()
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    process::serve(move |init| {
        let session = new_session();
        eprintln!("opencode-go: запуск, сессия {session}");
        Ok(Box::new(State {
            settings: RwLock::new(Settings::from_map(&init.settings)),
            client: client.clone(),
            session,
        }))
    })
    .await
}
