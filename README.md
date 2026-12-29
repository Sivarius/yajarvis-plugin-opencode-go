# YaJarvis plugin: OpenCode Go (`opencode-go`)

[![GitHub](https://img.shields.io/badge/GitHub-Sivarius%2Fyajarvis--plugin--opencode--go-blue)](https://github.com/Sivarius/yajarvis-plugin-opencode-go) · сообщество YaJarvis (topic `yajarvis-plugin`)

Текстовая модель (LLM) и распознавание речи (STT) для [YaJarvis](https://github.com/newfpv/YaJarvis) через шлюз **opencode.ai Zen/Go**
(`https://opencode.ai/zen/go/v1/chat/completions`, OpenAI-совместимый Chat Completions).

Rust-плагин, `kind: "rust"`, `api: 1`, `main: "opencode-go"`, `provides: ["llm", "stt"]`, сборка под `arm64` и `armv7` (musl, статический бинарник).

> **Версия 1.2.0 требует YaJarvis 0.11.8+** (PR #325: списки моделей плагинов-провайдеров в профиле). Модель выбирается в профиле ассистента выпадающим списком; пустое значение — модель из настроек плагина. Для ядер 0.11.7 и старше используйте тег `v1.1.1` или выключите `use_profile_model` — тогда модель всегда берётся из меню плагина.

## Возможности

- **LLM** (`llm.chat`): системный промпт, история, вызовы инструментов Джарвиса (tool calls) и возврат их результатов.
- **Выбор модели** (1.2.0, YaJarvis 0.11.8+):
  1. выпадающий список «Модель» в профиле ассистента (варианты — из настроек плагина; первый пункт — «По умолчанию плагина (deepseek-v4.1-flash)»);
  2. если в профиле пусто — «Своя модель» (`model_custom`) из настроек плагина, затем «Модель для текста (LLM)» (`model`, по умолчанию `deepseek-v4.1-flash`);
  3. на ядре ≤0.11.7 (или при выключенном `use_profile_model`) модель из профиля игнорируется — всегда используется выбор из меню плагина.
  В лог `jarvisd` пишется выбранная модель: `opencode-go: текст, модель deepseek-v4.1-flash, effort low`.

- **STT** (`stt.transcribe`): аудио WAV 16 кГц уходит в чат-API как `input_audio`.
  - `deepseek-v4.1-flash` **не принимает аудио** — распознаванием занимается `gemini-4-argon` (по умолчанию, `reasoning_effort=low`, ~3–5 с на фразу);
  - `mimo-v2.6-flash` числится аудио-входной, но на тестах зависла — только как ручная «своя модель STT»;
  - модель STT: выпадающий список в профиле (YaJarvis 0.11.8+) → «Своя модель STT» плагина → список (`gemini-4-argon`).

## Настройки плагина

| Ключ | Тип | Смысл |
|---|---|---|
| `api_key` | password | ключ OpenCode Go (Bearer) |
| `model` | select | модель LLM по умолчанию |
| `model_custom` | text | своя модель LLM |
| `effort` | select | `reasoning_effort` (low/none/medium/high/xhigh/max), по умолчанию `low` |
| `stt_model` | select | модель STT (`gemini-4-argon`) |
| `stt_model_custom` | text | своя аудио-модель |
| `stt_prompt` | textarea | подсказка распознавания |
| `use_profile_model` | bool | брать модель из профиля ассистента (по умолчанию вкл.; выкл. — всегда выбор из меню плагина, нужно для ядер ≤0.11.7) |

Действие карточки: **«Проверить подключение»** (`panel.action` → `test`) — GET `/models`, показывает число доступных моделей и предупреждает, если выбранной нет в списке.

## Использование в профиле

Профиль → «Модель» → голосовой режим **«Свой пайплайн (STT → LLM → TTS)»**:

1. «Распознавание речи (STT)» → **OpenCode Go** (модель можно оставить пустой — возьмётся из плагина);
2. «Текстовая модель (LLM)» → **OpenCode Go** (модель — выпадающий список: «По умолчанию плагина (deepseek-v4.1-flash)» или любая из списка);
3. «Озвучка (TTS)» → любой обычный провайдер (ElevenLabs / OpenAI / Gemini).

В живых режимах (GPT-Live, Gemini Live, ElevenLabs Realtime) провайдер STT не используется, но текстовая модель плагина доступна в поле «Текстовая модель из плагина».

## Технические детали

- opencode.ai требует заголовок `x-opencode-session` (иначе `400 MissingSessionID`) — плагин генерирует его на процесс.
- Таймауты: LLM 27 с, STT 42 с (ядро ждёт 30/45 с), connect 10 с — ошибки возвращаются текстом, процесс не убивается супервизором.
- TLS: `reqwest` + `rustls` + `webpki-roots` (ring), без системных библиотек; статическая сборка musl.
- `stdout`/`stdin` заняты RPC — диагностика только в `stderr` (`eprintln!`).

## Сборка

```sh
cargo check
./build.sh           # Linux/macOS/WSL: cargo-zigbuild + jq + zip → jarvis-plugin-arm64.zip / -armv7.zip + SHA256SUMS
```

На Windows без WSL сборка проверена так: `scoop install zig`, `cargo install cargo-zigbuild --locked`,
`rustup target add aarch64-unknown-linux-musl armv7-unknown-linux-musleabihf`,
затем `cargo zigbuild --release --target aarch64-unknown-linux-musl`. CI — `.github/workflows/release.yml`.

## Установка на колонку

Веб-панель → «Подключения» → «Плагины» → загрузить ZIP (или `POST /api/plugins/upload` с cookie панели и `X-Jarvis: 1`),
затем «Настроить» → вставить API-ключ → «Проверить подключение».

## Станции на Android

Для Яндекс Станции 1 на Android нужен отдельный пакет `jarvis-plugin-android-arm64.zip`: программа для Linux-станций на Android не подходит. Пакет собирается из готового `jarvis-plugin-arm64.zip`, нужен Android NDK r25 или новее:

```sh
sh scripts/android.sh путь/к/jarvis-plugin-arm64.zip
```

Релизный workflow добавляет этот пакет в релиз сам.
