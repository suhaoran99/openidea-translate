// SPDX-License-Identifier: MIT
//! Translate for OpenIDEA：参照 JetBrains 的 TranslationPlugin。
//!
//! - 编辑器选中文本 → `Translate: 翻译选中文本`；对话框展示译文、词典释义、例句
//! - `Translate: 用译文替换选中文本` 直接替换选中的标识符/句子
//! - `Translate: 翻译剪贴板内容`、状态栏引擎指示、多引擎/多目标语言切换
//! - 历史记录与收藏存在插件 storage 里

mod engine;

use openidea_plugin::views::{View, ViewEvent, Viewport, Views};
use openidea_plugin::{
    Context, Error, Event, EventKind, Invocation, Plugin, StatusItem, TextEdit, host,
    register_plugin,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// 对话框 id，与 plugin.toml 的 `[[contributes.dialogs]]` 对应。
const DIALOG: &str = "translate-dialog";
const OVERLAY: &str = "translating";
/// 设置页 id（插件 id）。
const SETTINGS_PAGE: &str = "suhaoran.translate";
/// 持久化状态在插件 storage 里的 key。
const STATE_KEY: &str = "state";
/// 单次翻译的文本上限（字符数）。
const MAX_TEXT_CHARS: usize = 5000;

const ENGINES: [(&str, &str); 4] = [
    ("mymemory", "MyMemory"),
    ("youdao", "有道翻译"),
    ("microsoft", "微软翻译"),
    ("google", "Google 翻译"),
];

const TARGETS: [(&str, &str); 9] = [
    ("auto", "自动（中 ↔ 英）"),
    ("zh-CN", "简体中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("ru", "Русский"),
    ("es", "Español"),
];

/// 一条翻译记录（同时用于历史记录和收藏）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Entry {
    id: u64,
    /// 用户输入/选中的原文。
    text: String,
    /// 实际送去翻译的文本（断词后可能与原文不同；没断词时为空）。
    query: String,
    translation: String,
    engine: String,
    /// 实际的目标语言代码（不会是 `auto`）。
    target: String,
    /// 引擎检测到的源语言（可能为空）。
    source: String,
    phonetic_us: String,
    phonetic_uk: String,
    explains: Vec<String>,
    /// `[英文例句, 中文译文]`。
    examples: Vec<(String, String)>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    /// 最新在前的历史记录。
    history: Vec<Entry>,
    favorites: Vec<Entry>,
    next_id: u64,
    /// 在对话框/状态栏切换过的引擎（覆盖设置；设置被改动时会清空）。
    engine: Option<String>,
    /// 在对话框里切换过的目标语言（覆盖设置）。
    target: Option<String>,
    /// 在对话框里切换过的源语言（覆盖会话；`auto` 表示让引擎自动检测）。
    source: Option<String>,
    /// 命令翻译完成、等待对话框 `ready` 后展示的结果。
    pending_show: Option<Entry>,
    /// 命令翻译失败时、等待对话框 `ready` 后填入的原文。
    pending_text: String,
    pending_error: Option<String>,
}

/// 一次调用内读取到的设置快照（纯数据，方便单测）。
#[derive(Clone, Debug)]
struct Prefs {
    engine: String,
    target: String,
    source: String,
    show_dictionary: bool,
    split_words: bool,
    max_history: usize,
}

fn is_engine(id: &str) -> bool {
    ENGINES.iter().any(|(e, _)| *e == id)
}

fn is_target(code: &str) -> bool {
    TARGETS.iter().any(|(t, _)| *t == code)
}

fn engine_label(id: &str) -> &'static str {
    ENGINES
        .iter()
        .find(|(e, _)| *e == id)
        .map(|(_, l)| *l)
        .unwrap_or("MyMemory")
}

fn target_label(code: &str) -> &'static str {
    TARGETS
        .iter()
        .find(|(t, _)| *t == code)
        .map(|(_, l)| *l)
        .unwrap_or("自动（中 ↔ 英）")
}

fn load_state() -> State {
    host::storage::get(STATE_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_state(state: &State) {
    if let Ok(raw) = serde_json::to_string(state) {
        let _ = host::storage::set(STATE_KEY, &raw);
    }
}

/// 有效设置 = 本次会话里切过的值，否则 `settings.schema.json` 对应的设置值，否则默认值。
fn load_prefs(state: &State) -> Prefs {
    let setting_engine = host::setting_string("engine").unwrap_or_default();
    let engine = match &state.engine {
        Some(e) if is_engine(e) => e.clone(),
        _ if is_engine(&setting_engine) => setting_engine,
        _ => ENGINES[0].0.to_string(),
    };
    let setting_target = host::setting_string("targetLang").unwrap_or_default();
    let target = match &state.target {
        Some(t) if is_target(t) => t.clone(),
        _ if is_target(&setting_target) => setting_target,
        _ => "auto".to_string(),
    };
    let source = match &state.source {
        Some(s) if s == "auto" || is_target(s) => s.clone(),
        _ => "auto".to_string(),
    };
    let n = host::setting_number("maxHistory").unwrap_or(100.0);
    let max_history = if n.is_finite() {
        (n.max(10.0) as usize).min(500)
    } else {
        100
    };
    Prefs {
        engine,
        target,
        source,
        show_dictionary: host::setting_bool("showDictionary").unwrap_or(true),
        split_words: host::setting_bool("splitWords").unwrap_or(true),
        max_history,
    }
}

fn text_has_chinese(text: &str) -> bool {
    let mut has_cjk = false;
    for c in text.chars() {
        let u = c as u32;
        if (0x3040..=0x30FF).contains(&u) || (0xAC00..=0xD7AF).contains(&u) {
            // 有假名或谚文：不是"中文为主"，自动目标取中文。
            return false;
        }
        if (0x4E00..=0x9FFF).contains(&u) || (0x3400..=0x4DBF).contains(&u) || (0xF900..=0xFAFF).contains(&u) {
            has_cjk = true;
        }
    }
    has_cjk
}

/// 解析最终目标语言：`auto` 时中文→英文，其它→简体中文。
fn resolve_target(text: &str, target: &str) -> String {
    if target != "auto" {
        return target.to_string();
    }
    if text_has_chinese(text) {
        "en".to_string()
    } else {
        "zh-CN".to_string()
    }
}

/// 结合显式选择的源语言解析目标语言：源语言被固定且与目标相同时，
/// 中文 → 英文、其它 → 中文，避免"英语翻成英语"。
fn resolve_with_source(text: &str, target: &str, source: &str) -> String {
    if source != "auto" && source == target {
        return if text_has_chinese(text) {
            "en".to_string()
        } else {
            "zh-CN".to_string()
        };
    }
    resolve_target(text, target)
}

fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_' || first == '$') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// 拆分驼峰/下划线/美元符标识符：`getUserById` → `get User By Id`。
fn split_identifier(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    for part in input.split(['_', '$']) {
        if part.is_empty() {
            continue;
        }
        let chars: Vec<char> = part.chars().collect();
        let mut start = 0;
        for i in 1..chars.len() {
            let prev = chars[i - 1];
            let cur = chars[i];
            let next = chars.get(i + 1).copied();
            let boundary = (cur.is_uppercase() && (prev.is_lowercase() || prev.is_ascii_digit()))
                || (cur.is_uppercase()
                    && prev.is_uppercase()
                    && next.map(|n| n.is_lowercase()).unwrap_or(false));
            if boundary {
                words.push(chars[start..i].iter().collect());
                start = i;
            }
        }
        words.push(chars[start..].iter().collect());
    }
    words
}

/// 返回（实际查询文本，是否发生了断词）。
fn query_text(text: &str, split_words: bool) -> (String, bool) {
    let t = text.trim();
    if split_words && is_identifier(t) {
        let words = split_identifier(t);
        if words.len() > 1 {
            return (words.join(" "), true);
        }
    }
    (t.to_string(), false)
}

/// 把一条记录放进历史：同文同译文去重（保留旧 id）、截断到上限。返回入库后的 entry。
fn record_entry(state: &mut State, mut entry: Entry, max_history: usize) -> Entry {
    let same = state.history.iter().position(|e| {
        e.text == entry.text
            && e.engine == entry.engine
            && e.target == entry.target
            && e.translation == entry.translation
    });
    match same {
        Some(pos) => {
            entry.id = state.history[pos].id;
            state.history.remove(pos);
        }
        None => {
            state.next_id += 1;
            entry.id = state.next_id;
        }
    }
    state.history.insert(0, entry.clone());
    let cap = max_history.max(1);
    if state.history.len() > cap {
        state.history.truncate(cap);
    }
    entry
}

/// 调翻译引擎并写入历史（可能同时查词典）。
fn translate_and_record(
    state: &mut State,
    raw_text: &str,
    prefs: &Prefs,
    lookup_dictionary: bool,
) -> Result<Entry, String> {
    let text = raw_text.trim();
    if text.is_empty() {
        return Err("没有可翻译的文本".to_string());
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("文本太长：最多 {MAX_TEXT_CHARS} 个字符"));
    }
    let (query, split) = query_text(text, prefs.split_words);
    let target = resolve_with_source(&query, &prefs.target, &prefs.source);
    let out = engine::translate(&prefs.engine, &query, &target)?;
    let translation = out.translation.trim().to_string();
    if translation.is_empty() {
        return Err("引擎返回了空译文".to_string());
    }
    let mut entry = Entry {
        text: text.to_string(),
        query: if split { query } else { String::new() },
        translation,
        engine: prefs.engine.clone(),
        target,
        source: out.detected.trim().to_string(),
        ..Entry::default()
    };
    if lookup_dictionary && prefs.show_dictionary {
        if let Some(dict) = engine::dictionary(text) {
            entry.phonetic_us = dict.phonetic_us;
            entry.phonetic_uk = dict.phonetic_uk;
            entry.explains = dict.explains;
            entry.examples = dict.examples;
        }
    }
    Ok(record_entry(state, entry, prefs.max_history))
}

fn options_json(pairs: &[(&str, &str)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(id, label)| json!({"id": id, "label": label}))
            .collect(),
    )
}

fn state_payload(state: &State, prefs: &Prefs) -> Value {
    let mut sources: Vec<(&str, &str)> = vec![("auto", "检测语言")];
    sources.extend(TARGETS.iter().filter(|(id, _)| *id != "auto").copied());
    json!({
        "type": "state",
        "history": state.history,
        "favorites": state.favorites,
        "engine": prefs.engine,
        "target": prefs.target,
        "source": prefs.source,
        "engines": options_json(&ENGINES),
        "targets": options_json(&TARGETS),
        "sources": options_json(&sources),
        "maxHistory": prefs.max_history,
        "showDictionary": prefs.show_dictionary,
        "splitWords": prefs.split_words,
    })
}

fn send(value: Value) {
    let text = value.to_string();
    let _ = host::post_view_message(DIALOG, &text);
}

fn push_state(state: &State) {
    let prefs = load_prefs(state);
    send(state_payload(state, &prefs));
}

fn toast(message: &str) {
    send(json!({"type": "toast", "message": message}));
}

fn reply_error(message: &str) {
    send(json!({"type": "error", "message": message}));
}

fn update_status(state: &State) {
    let prefs = load_prefs(state);
    let label = engine_label(&prefs.engine);
    let target = target_label(&prefs.target);
    host::set_status_item(
        "engine",
        &StatusItem {
            text: format!("Translate · {label}"),
            tooltip: Some(format!("翻译引擎：{label}；目标语言：{target}。点击打开翻译窗口")),
            command: Some("open".to_string()),
        },
    );
}

fn open_settings() {
    if host::open_settings(Some(SETTINGS_PAGE)).is_err() {
        let _ = host::open_settings(None);
    }
}

fn selected_text(ctx: &Invocation) -> Option<String> {
    let editor = ctx.editor()?;
    let doc = editor.document().ok()?;
    let selections = editor.selections().ok()?;
    let mut parts: Vec<String> = Vec::new();
    for range in selections {
        if let Some(text) = doc.text_in(range).map(str::trim) {
            if !text.is_empty() {
                parts.push(text.to_string());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// 开关「翻译中」浮层：主通道是直接给 overlay 页面发消息；set_context 兜底（when 条件版本）。
fn spinner(on: bool) {
    let message = json!({"type": "spinner", "on": on}).to_string();
    let _ = host::post_view_message(OVERLAY, &message);
    if on {
        let _ = host::set_context("translating", true);
    } else {
        host::remove_context("translating");
    }
}

/// 命令入口：翻译文本并展示在对话框里（对话框未打开则打开）。失败时把原文和错误带回对话框。
fn show_translation(state: &mut State, text: &str, prefs: &Prefs) -> Result<Option<String>, Error> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        let _ = host::reveal_view(DIALOG);
        return Ok(Some("没有可翻译的文本".to_string()));
    }
    let result = {
        let _task = host::begin_task("Translate", false);
        spinner(true);
        let out = translate_and_record(state, trimmed, prefs, true);
        spinner(false);
        out
    };
    match result {
        Ok(entry) => {
            state.pending_show = Some(entry.clone());
            state.pending_text.clear();
            state.pending_error = None;
            save_state(state);
            let _ = host::reveal_view(DIALOG);
            push_state(state);
            send(json!({"type": "show", "entry": entry}));
            Ok(None)
        }
        Err(message) => {
            state.pending_show = None;
            state.pending_text = trimmed.to_string();
            state.pending_error = Some(message.clone());
            save_state(state);
            let _ = host::reveal_view(DIALOG);
            push_state(state);
            reply_error(&message);
            send(json!({"type": "fill", "text": trimmed}));
            Ok(None)
        }
    }
}

/// 替换编辑器里的选中文本：每个非空选区调一次翻译，最后一次 apply_edits。
fn replace_selection(state: &mut State, ctx: &Invocation, prefs: &Prefs) -> Result<Option<String>, Error> {
    let Some(editor) = ctx.editor() else {
        return Err(Error::Failed("当前没有活动的编辑器".to_string()));
    };
    let doc = editor
        .document()
        .map_err(|e| Error::Failed(format!("读取文档失败：{e}")))?;
    let selections = editor
        .selections()
        .map_err(|e| Error::Failed(format!("读取选区失败：{e}")))?;
    let mut texts: Vec<(openidea_plugin::Range, String)> = Vec::new();
    for range in selections {
        if let Some(text) = doc.text_in(range) {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                texts.push((range, trimmed.to_string()));
            }
        }
    }
    if texts.is_empty() {
        return Err(Error::Failed("请先选中要翻译的文本".to_string()));
    }
    let result = {
        let _task = host::begin_task("Translate", false);
        spinner(true);
        (|| -> Result<Vec<TextEdit>, String> {
            let mut edits = Vec::new();
            for (range, text) in &texts {
                let entry = translate_and_record(state, text, prefs, false)?;
                edits.push(TextEdit {
                    range: *range,
                    text: entry.translation,
                });
            }
            Ok(edits)
        })()
    };
    // 无论成败都撤掉浮层。
    spinner(false);
    match result {
        Ok(edits) => match editor.apply_edits(doc.version, &edits) {
            Ok(_) => {
                save_state(state);
                let _ = host::reveal_view(DIALOG);
                push_state(state);
                Ok(Some(format!("已用译文替换 {} 处选中的文本", edits.len())))
            }
            Err(e) => {
                save_state(state);
                push_state(state);
                Err(Error::Failed(format!("替换失败（文档可能已修改）：{e}")))
            }
        },
        Err(message) => {
            save_state(state);
            push_state(state);
            Err(Error::Failed(message))
        }
    }
}

#[derive(Default)]
struct Translate;

impl Plugin for Translate {
    fn activate(&mut self, _ctx: &Context) -> Result<(), Error> {
        let _ = host::subscribe(EventKind::SettingsChanged);
        update_status(&load_state());
        Ok(())
    }

    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        let mut state = load_state();
        let prefs = load_prefs(&state);
        match id {
            "open" => {
                let _ = host::reveal_view(DIALOG);
                Ok(None)
            }
            "translate" => match selected_text(ctx) {
                Some(text) => show_translation(&mut state, &text, &prefs),
                None => {
                    let _ = host::reveal_view(DIALOG);
                    Ok(None)
                }
            },
            "paste" => {
                let content = host::read_clipboard()
                    .map_err(|e| Error::Failed(format!("读取剪贴板失败：{e}")))?;
                let text = content.text.unwrap_or_default();
                if text.trim().is_empty() {
                    return Err(Error::Failed("剪贴板里没有文本".to_string()));
                }
                show_translation(&mut state, &text, &prefs)
            }
            "replace" => replace_selection(&mut state, ctx, &prefs),
            "switch-engine" => {
                let idx = ENGINES
                    .iter()
                    .position(|(id, _)| *id == prefs.engine)
                    .unwrap_or(0);
                let next = ENGINES[(idx + 1) % ENGINES.len()];
                state.engine = Some(next.0.to_string());
                save_state(&state);
                push_state(&state);
                update_status(&state);
                Ok(Some(format!("翻译引擎 → {}", next.1)))
            }
            "switch-language" => {
                let idx = TARGETS
                    .iter()
                    .position(|(id, _)| *id == prefs.target)
                    .unwrap_or(0);
                let next = TARGETS[(idx + 1) % TARGETS.len()];
                state.target = Some(next.0.to_string());
                save_state(&state);
                push_state(&state);
                update_status(&state);
                Ok(Some(format!("目标语言 → {}", next.1)))
            }
            "settings" => {
                open_settings();
                Ok(None)
            }
            other => Err(Error::NotFound(format!("command {other}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        let mut state = load_state();
        let mut changed = false;
        for event in events {
            let Event::Other { kind, data } = event else {
                continue;
            };
            if kind != "settings-changed" {
                continue;
            }
            let keys: Vec<String> = serde_json::from_str::<Value>(data)
                .ok()
                .and_then(|v| v.as_array().cloned())
                .map(|arr| {
                    arr.into_iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let hit = |name: &str| keys.is_empty() || keys.iter().any(|k| k == name);
            if hit("engine") {
                state.engine = None;
            }
            if hit("targetLang") {
                state.target = None;
            }
            if hit("maxHistory") {
                let max = load_prefs(&state).max_history;
                if state.history.len() > max {
                    state.history.truncate(max);
                }
            }
            changed = true;
        }
        if changed {
            save_state(&state);
            push_state(&state);
            update_status(&state);
        }
    }
}

impl Views for Translate {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        // dialog 的页面由 web/index.html 加载，这里只是占位。
        if view == DIALOG {
            Ok(View::message(""))
        } else {
            Err(Error::NotFound(format!("view {view}")))
        }
    }

    fn handle(&mut self, view: &str, event: ViewEvent, _ctx: &Invocation) -> Result<(), Error> {
        if view != DIALOG {
            return Err(Error::NotFound(format!("view {view}")));
        }
        let ViewEvent::Message(text) = event else {
            return Ok(());
        };
        let request: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => {
                reply_error(&format!("消息格式错误：{e}"));
                return Ok(());
            }
        };
        let op = request.get("op").and_then(|v| v.as_str()).unwrap_or("");
        let mut state = load_state();
        match op {
            "refresh" => push_state(&state),
            "ready" => {
                push_state(&state);
                if let Some(entry) = state.pending_show.take() {
                    state.pending_text.clear();
                    state.pending_error = None;
                    save_state(&state);
                    send(json!({"type": "show", "entry": entry}));
                }
                if let Some(message) = state.pending_error.take() {
                    save_state(&state);
                    reply_error(&message);
                }
                if !state.pending_text.is_empty() {
                    let text = std::mem::take(&mut state.pending_text);
                    save_state(&state);
                    send(json!({"type": "fill", "text": text}));
                }
            }
            "translate" => {
                let text = request
                    .get("text")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let mut overridden = false;
                if let Some(engine) = request.get("engine").and_then(|v| v.as_str()) {
                    if is_engine(engine) && state.engine.as_deref() != Some(engine) {
                        state.engine = Some(engine.to_string());
                        overridden = true;
                    }
                }
                if let Some(target) = request.get("target").and_then(|v| v.as_str()) {
                    if is_target(target) && state.target.as_deref() != Some(target) {
                        state.target = Some(target.to_string());
                        overridden = true;
                    }
                }
                if let Some(source) = request.get("source").and_then(|v| v.as_str()) {
                    if (source == "auto" || is_target(source)) && state.source.as_deref() != Some(source) {
                        state.source = Some(source.to_string());
                        overridden = true;
                    }
                }
                let prefs = load_prefs(&state);
                let result = {
                    let _task = host::begin_task("Translate", false);
                    translate_and_record(&mut state, &text, &prefs, true)
                };
                match result {
                    Ok(entry) => {
                        save_state(&state);
                        push_state(&state);
                        update_status(&state);
                        send(json!({"type": "result", "entry": entry}));
                    }
                    Err(message) => {
                        if overridden {
                            save_state(&state);
                            push_state(&state);
                            update_status(&state);
                        }
                        reply_error(&message);
                    }
                }
            }
            "setEngine" => {
                if let Some(engine) = request
                    .get("engine")
                    .and_then(|v| v.as_str())
                    .filter(|e| is_engine(e))
                {
                    state.engine = Some(engine.to_string());
                    save_state(&state);
                    push_state(&state);
                    update_status(&state);
                }
            }
            "switchEngine" => {
                let current = load_prefs(&state).engine;
                let idx = ENGINES
                    .iter()
                    .position(|(id, _)| *id == current)
                    .unwrap_or(0);
                state.engine = Some(ENGINES[(idx + 1) % ENGINES.len()].0.to_string());
                save_state(&state);
                push_state(&state);
                update_status(&state);
            }
            "setTarget" => {
                if let Some(target) = request
                    .get("target")
                    .and_then(|v| v.as_str())
                    .filter(|t| is_target(t))
                {
                    state.target = Some(target.to_string());
                    save_state(&state);
                    push_state(&state);
                    update_status(&state);
                }
            }
            "switchTarget" => {
                let current = load_prefs(&state).target;
                let idx = TARGETS
                    .iter()
                    .position(|(id, _)| *id == current)
                    .unwrap_or(0);
                state.target = Some(TARGETS[(idx + 1) % TARGETS.len()].0.to_string());
                save_state(&state);
                push_state(&state);
                update_status(&state);
            }
            "setSource" => {
                if let Some(source) = request
                    .get("source")
                    .and_then(|v| v.as_str())
                    .filter(|s| *s == "auto" || is_target(s))
                {
                    state.source = Some(source.to_string());
                    push_state(&state);
                }
            }
            "favorite" => {
                if let Some(value) = request.get("entry") {
                    if let Ok(entry) = serde_json::from_value::<Entry>(value.clone()) {
                        if let Some(pos) = state.favorites.iter().position(|e| e.id == entry.id) {
                            state.favorites.remove(pos);
                            save_state(&state);
                            push_state(&state);
                            toast("已取消收藏");
                        } else {
                            state.favorites.insert(0, entry);
                            save_state(&state);
                            push_state(&state);
                            toast("已收藏");
                        }
                    }
                }
            }
            "removeHistory" => {
                if let Some(id) = request.get("id").and_then(|v| v.as_u64()) {
                    let before = state.history.len();
                    state.history.retain(|e| e.id != id);
                    if state.history.len() != before {
                        save_state(&state);
                        push_state(&state);
                    }
                }
            }
            "clearHistory" => {
                state.history.clear();
                save_state(&state);
                push_state(&state);
                toast("已清空历史记录");
            }
            "clearFavorites" => {
                state.favorites.clear();
                save_state(&state);
                push_state(&state);
                toast("已清空收藏");
            }
            "copy" => {
                let text = request.get("text").and_then(|v| v.as_str()).unwrap_or("");
                match host::copy_to_clipboard(text) {
                    Ok(()) => toast("已复制到剪贴板"),
                    Err(e) => reply_error(&format!("复制失败：{e}")),
                }
            }
            "paste" => match host::read_clipboard() {
                Ok(content) => match content.text {
                    Some(text) => send(json!({"type": "clipboard", "text": text})),
                    None => reply_error("剪贴板中没有文本"),
                },
                Err(e) => reply_error(&format!("读取剪贴板失败：{e}")),
            },
            "openSettings" => open_settings(),
            other => reply_error(&format!("未知操作：{other}")),
        }
        Ok(())
    }
}

register_plugin!(Translate, views);

#[cfg(test)]
mod tests {
    use super::*;

    fn prefs() -> Prefs {
        Prefs {
            engine: "mymemory".to_string(),
            target: "auto".to_string(),
            source: "auto".to_string(),
            show_dictionary: true,
            split_words: true,
            max_history: 3,
        }
    }

    #[test]
    fn credential_mode_and_plaintext_settings_are_removed() {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../settings.schema.json")).unwrap();
        let properties = schema["properties"].as_object().unwrap();
        assert!(!properties.contains_key("youdaoAppKey"));
        assert!(!properties.contains_key("youdaoAppSecret"));
        let manifest = include_str!("../plugin.toml");
        assert!(!manifest.contains("openapi.youdao.com"));
    }

    #[test]
    fn explicit_source_pins_target_and_avoids_noop_translation() {
        // 源语言未固定：行为与 auto 一致
        assert_eq!(resolve_with_source("hello", "auto", "auto"), "zh-CN");
        // 源语言固定且不同于目标：直接用目标
        assert_eq!(resolve_with_source("你好", "en", "zh-CN"), "en");
        assert_eq!(resolve_with_source("hello", "ja", "en"), "ja");
        // 源语言固定且与目标相同：中文 → 英文，其它 → 中文
        assert_eq!(resolve_with_source("hello", "en", "en"), "zh-CN");
        assert_eq!(resolve_with_source("你好", "zh-CN", "zh-CN"), "en");
    }

    fn entry(text: &str, translation: &str) -> Entry {
        Entry {
            text: text.to_string(),
            translation: translation.to_string(),
            engine: "mymemory".to_string(),
            target: "zh-CN".to_string(),
            ..Entry::default()
        }
    }

    #[test]
    fn auto_target_switches_between_chinese_and_english() {
        assert_eq!(resolve_target("hello world", "auto"), "zh-CN");
        assert_eq!(resolve_target("你好，世界", "auto"), "en");
        assert_eq!(resolve_target("你好 hello", "auto"), "en");
        assert_eq!(resolve_target("こんにちは", "auto"), "zh-CN");
        assert_eq!(resolve_target("안녕하세요", "auto"), "zh-CN");
        assert_eq!(resolve_target("hello", "ja"), "ja");
    }

    #[test]
    fn chinese_detection_handles_kana_and_hangul() {
        assert!(text_has_chinese("你好"));
        assert!(!text_has_chinese("hello"));
        assert!(!text_has_chinese("こんにちは漢字"));
        assert!(!text_has_chinese("안녕"));
    }

    #[test]
    fn splits_camel_case_and_underscore_words() {
        assert_eq!(split_identifier("getUserById"), vec!["get", "User", "By", "Id"]);
        assert_eq!(split_identifier("HTTPServer"), vec!["HTTP", "Server"]);
        assert_eq!(split_identifier("user_name"), vec!["user", "name"]);
        assert_eq!(split_identifier("MAX_SIZE"), vec!["MAX", "SIZE"]);
        assert_eq!(split_identifier("$count$total"), vec!["count", "total"]);
        assert_eq!(split_identifier("hello"), vec!["hello"]);
    }

    #[test]
    fn query_text_only_splits_identifiers() {
        assert_eq!(query_text("getUserById", true), ("get User By Id".to_string(), true));
        assert_eq!(query_text("user_name", true), ("user name".to_string(), true));
        assert_eq!(query_text("hello world", true), ("hello world".to_string(), false));
        assert_eq!(query_text("Hello, World!", true), ("Hello, World!".to_string(), false));
        assert_eq!(query_text("getUserById", false), ("getUserById".to_string(), false));
        assert_eq!(query_text("  hello  ", true), ("hello".to_string(), false));
        assert_eq!(query_text("42", true), ("42".to_string(), false));
    }

    #[test]
    fn record_entry_dedupes_and_caps_history() {
        let mut state = State::default();
        let a = record_entry(&mut state, entry("a", "甲"), 3);
        let b = record_entry(&mut state, entry("b", "乙"), 3);
        assert_eq!((a.id, b.id), (1, 2));
        // 同文同译文：保留原 id，并移到最前
        let a2 = record_entry(&mut state, entry("a", "甲"), 3);
        assert_eq!(a2.id, 1);
        assert_eq!(state.history.len(), 2);
        assert_eq!(state.history[0].id, 1);
        record_entry(&mut state, entry("c", "丙"), 3);
        record_entry(&mut state, entry("d", "丁"), 3);
        assert_eq!(state.history.len(), 3);
        assert_eq!(state.history[0].text, "d");
        // 不同译文算新记录
        let a3 = record_entry(&mut state, entry("a", "甲2"), 3);
        assert_ne!(a3.id, 1);
        assert_eq!(state.next_id, 5);
    }

    #[test]
    fn state_payload_lists_options_and_prefs() {
        let mut state = State::default();
        state.history.push(entry("hello", "你好"));
        let payload = state_payload(&state, &prefs());
        assert_eq!(payload["type"], "state");
        assert_eq!(payload["engine"], "mymemory");
        assert_eq!(payload["target"], "auto");
        assert_eq!(payload["engines"].as_array().unwrap().len(), 4);
        assert_eq!(payload["targets"].as_array().unwrap().len(), 9);
        assert_eq!(payload["history"].as_array().unwrap().len(), 1);
        assert_eq!(payload["maxHistory"], 3);
        assert_eq!(payload["splitWords"], true);
        assert_eq!(payload["showDictionary"], true);
    }

    #[test]
    fn option_helpers_fall_back_safely() {
        assert!(is_engine("mymemory"));
        assert!(!is_engine("baidu"));
        assert!(is_target("zh-CN"));
        assert!(!is_target("klingon"));
        assert_eq!(engine_label("google"), "Google 翻译");
        assert_eq!(target_label("en"), "English");
        assert_eq!(target_label("???"), "自动（中 ↔ 英）");
    }

    #[test]
    fn entry_roundtrips_with_defaults_for_missing_fields() {
        let e: Entry = serde_json::from_str(r#"{"text":"hi","translation":"嗨"}"#).unwrap();
        assert_eq!(e.translation, "嗨");
        assert!(e.explains.is_empty());
        let back = serde_json::to_string(&e).unwrap();
        assert!(back.contains("\"examples\":[]"));
    }
}
