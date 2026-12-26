//! 翻译与词典后端：
//! - MyMemory 公共翻译接口（自动检测源语言，国内可直连，无需 key）
//! - 有道 `dict.youdao.com/jsonapi_s` 网页翻译接口（免密钥，国内可直连）；
//! - 微软 Edge `translatetext` 免密钥接口（整句质量好，国内可直连）
//! - Google 网页翻译接口（需能访问 Google）
//! - 有道词典 `jsonapi`（音标、释义、例句，仅用于单词/短语）
//!
//! 只用 `host::fetch`，权限由 manifest 的 `net:<host>` 能力控制。

use std::time::{SystemTime, UNIX_EPOCH};

use openidea_plugin::{host, HttpRequest};
use serde_json::Value;

#[derive(Debug)]
pub struct Translation {
    pub translation: String,
    /// 引擎返回的检测到的源语言代码；空串表示引擎没给。
    pub detected: String,
}

#[derive(Default, Clone, Debug)]
pub struct Dictionary {
    pub phonetic_us: String,
    pub phonetic_uk: String,
    pub explains: Vec<String>,
    pub examples: Vec<(String, String)>,
}

fn http_get(url: &str) -> Result<String, String> {
    let req = HttpRequest {
        method: "GET".to_string(),
        url: url.to_string(),
        headers: vec![
            (
                "Accept".to_string(),
                "application/json,text/plain,*/*".to_string(),
            ),
            ("User-Agent".to_string(), "OpenIDEATranslate/0.1".to_string()),
        ],
        body: None,
        timeout_ms: Some(12_000),
    };
    let resp = host::fetch(&req).map_err(|e| format!("网络请求失败：{e}"))?;
    let body = resp.text();
    if resp.status != 200 {
        return Err(format!(
            "HTTP {}：{}",
            resp.status,
            truncate(body.trim(), 120)
        ));
    }
    Ok(body)
}

fn http_post_json(url: &str, body: &str) -> Result<String, String> {
    http_post(url, "application/json", body)
}

fn http_post(url: &str, content_type: &str, body: &str) -> Result<String, String> {
    let req = HttpRequest {
        method: "POST".to_string(),
        url: url.to_string(),
        headers: vec![
            ("Content-Type".to_string(), content_type.to_string()),
            (
                "Accept".to_string(),
                "application/json,text/plain,*/*".to_string(),
            ),
            ("User-Agent".to_string(), "OpenIDEATranslate/0.1".to_string()),
        ],
        body: Some(body.as_bytes().to_vec()),
        timeout_ms: Some(12_000),
    };
    let resp = host::fetch(&req).map_err(|e| format!("网络请求失败：{e}"))?;
    let text = resp.text();
    if resp.status != 200 {
        return Err(format!(
            "HTTP {}：{}",
            resp.status,
            truncate(text.trim(), 120)
        ));
    }
    Ok(text)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push('…');
        out
    }
}

fn flex_i64(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// 百分号编码：非 unreserved 的 UTF-8 字节都写成 %XX（空格是 %20）。
pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    out
}

pub fn translate(engine: &str, text: &str, target: &str) -> Result<Translation, String> {
    match engine {
        "google" => translate_google(text, target),
        "youdao" => translate_youdao_web(text, target),
        "microsoft" => translate_microsoft(text, target),
        _ => translate_mymemory(text, target),
    }
}

/// 各引擎的目标语言代码差异：内部统一用 zh-CN，各家接口的名字不同。
pub fn engine_lang(engine: &str, code: &str) -> String {
    match code {
        "zh-CN" => match engine {
            "youdao" => "zh-CHS".to_string(),
            "microsoft" => "zh-Hans".to_string(),
            _ => "zh-CN".to_string(),
        },
        other => other.to_string(),
    }
}

fn translate_mymemory(text: &str, target: &str) -> Result<Translation, String> {
    let pair = format!("autodetect|{}", target);
    let url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair={}",
        url_encode(text),
        url_encode(&pair)
    );
    let body = http_get(&url)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("MyMemory 响应解析失败：{e}"))?;
    let status = flex_i64(&v["responseStatus"]).unwrap_or(0);
    let translated = decode_entities(v["responseData"]["translatedText"].as_str().unwrap_or("").trim());
    if status != 200 || translated.is_empty() {
        let details = v["responseDetails"].as_str().unwrap_or("未知错误");
        return Err(format!(
            "MyMemory 翻译失败（{status}）：{}",
            truncate(details, 160)
        ));
    }
    let lower = translated.to_lowercase();
    if lower.contains("mymemory warning") || lower.contains("used all available free") {
        return Err("MyMemory 今日免费额度已用完，请切换翻译引擎或明天再试".to_string());
    }
    let detected = v["responseData"]["detectedLanguage"]
        .as_str()
        .unwrap_or("")
        .to_string();
    Ok(Translation {
        translation: translated,
        detected,
    })
}

fn translate_google(text: &str, target: &str) -> Result<Translation, String> {
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
        url_encode(target),
        url_encode(text)
    );
    let body = http_get(&url)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("Google 翻译响应解析失败：{e}"))?;
    let mut out = String::new();
    if let Some(segments) = v.get(0).and_then(|s| s.as_array()) {
        for segment in segments {
            if let Some(part) = segment.get(0).and_then(|p| p.as_str()) {
                out.push_str(part);
            }
        }
    }
    let out = out.trim().to_string();
    if out.is_empty() {
        return Err("Google 翻译返回了空结果".to_string());
    }
    let detected = v.get(2).and_then(|d| d.as_str()).unwrap_or("").to_string();
    Ok(Translation {
        translation: out,
        detected,
    })
}

// ── 有道翻译（dict.youdao.com/jsonapi_s，网页同款签名）──────────

const YOUDAO_KEYFROM: &str = "webfanyi.webmain";
const YOUDAO_CLIENT: &str = "webmain";
const YOUDAO_SECRET: &str = "t2he2k4m2g6QKRigK0KAmSpXKgAezywG";

/// 与有道网页版一致：flag = (q+keyfrom).length % 10，t = 毫秒时间戳字符串
/// 拼接 flag，sign = md5(client + q + t + secret + md5(q + keyfrom))。
fn youdao_sign(q: &str, millis: u64) -> (String, String) {
    let flag = (q.chars().count() + YOUDAO_KEYFROM.len()) % 10;
    let t = format!("{millis}{flag}");
    let digest = md5_hex(&format!("{q}{YOUDAO_KEYFROM}"));
    let sign = md5_hex(&format!(
        "{YOUDAO_CLIENT}{q}{t}{YOUDAO_SECRET}{digest}"
    ));
    (sign, t)
}

fn translate_youdao_web(text: &str, target: &str) -> Result<Translation, String> {
    let to = engine_lang("youdao", target);
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let (sign, t) = youdao_sign(text, millis);
    let url = format!(
        "https://dict.youdao.com/jsonapi_s?doctype=json&jsonversion=4&q={}&from=auto&to={}&sign={}&t={}&client={}&keyfrom={}",
        url_encode(text),
        url_encode(&to),
        sign,
        t,
        YOUDAO_CLIENT,
        YOUDAO_KEYFROM
    );
    let body = http_get(&url)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("有道翻译响应解析失败：{e}"))?;
    parse_youdao_s(&v)
}

/// 解析 `jsonapi_s` 翻译响应：fanyi → 词典(ec/ce) → 网络释义 → 简单词条。
pub fn parse_youdao_s(v: &Value) -> Result<Translation, String> {
    let detected = v
        .pointer("/meta/guessLanguage")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();

    if let Some(tran) = v.pointer("/fanyi/tran").and_then(|s| s.as_str()) {
        let tran = decode_entities(tran.trim());
        if !tran.is_empty() {
            return Ok(Translation {
                translation: tran,
                detected,
            });
        }
    }

    let mut parts: Vec<String> = Vec::new();
    if let Some(word) = v.pointer("/ec/word").or_else(|| v.pointer("/ce/word")) {
        if let Some(trs) = word["trs"].as_array() {
            for tr in trs {
                let value = tr["tran"]
                    .as_str()
                    .or_else(|| tr["#text"].as_str())
                    .or_else(|| tr["#tran"].as_str());
                if let Some(s) = value {
                    let s = decode_entities(s.trim());
                    if !s.is_empty() && !parts.contains(&s) {
                        parts.push(s);
                    }
                }
            }
        }
    }
    if parts.is_empty() {
        if let Some(items) = v
            .pointer("/web_trans/web-translation")
            .and_then(|x| x.as_array())
        {
            for item in items {
                if let Some(val) = item["trans"][0]["value"].as_str() {
                    let val = decode_entities(val.trim());
                    if !val.is_empty() {
                        parts.push(val);
                        break;
                    }
                }
            }
        }
    }
    if parts.is_empty() {
        if let Some(p) = v
            .pointer("/simple/word/0/return-phrase")
            .and_then(|s| s.as_str())
        {
            let p = p.trim().to_string();
            if !p.is_empty() {
                parts.push(p);
            }
        }
    }
    if parts.is_empty() {
        return Err("有道翻译返回了空结果".to_string());
    }
    Ok(Translation {
        translation: parts.join("\n"),
        detected,
    })
}

// ── 微软翻译（Edge 免密钥 translatetext 接口）───────────────────

fn translate_microsoft(text: &str, target: &str) -> Result<Translation, String> {
    let to = engine_lang("microsoft", target);
    let url = format!(
        "https://edge.microsoft.com/translate/translatetext?from=&to={}&isEnterpriseClient=false",
        url_encode(&to)
    );
    let payload = serde_json::to_string(&[text]).map_err(|e| format!("请求编码失败：{e}"))?;
    let body = http_post_json(&url, &payload)?;
    let v: Value = serde_json::from_str(&body).map_err(|e| format!("微软翻译响应解析失败：{e}"))?;
    parse_microsoft(&v)
}

/// 解析 `translatetext` 响应：`[{detectedLanguage, translations:[{text}]}]`。
pub fn parse_microsoft(v: &Value) -> Result<Translation, String> {
    let arr = v.as_array().ok_or("微软翻译响应格式异常")?;
    let first = arr.first().ok_or("微软翻译返回了空结果")?;
    let detected = first["detectedLanguage"]["language"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let text = decode_entities(first["translations"][0]["text"].as_str().unwrap_or("").trim());
    if text.is_empty() {
        return Err("微软翻译返回了空结果".to_string());
    }
    Ok(Translation {
        translation: text,
        detected,
    })
}

// ── MD5（有道签名用；纯 Rust 实现，避免引第三方依赖）────────────

const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, //
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, //
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, //
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// 小写十六进制 MD5，输入按 UTF-8 字节处理。
pub fn md5_hex(input: &str) -> String {
    let msg = input.as_bytes();
    let bit_len = (msg.len() as u64) * 8;

    // 填充：0x80 + 若干 0x00 使长度 ≡ 56 (mod 64)，再补 8 字节小端比特长度。
    let mut data = Vec::with_capacity(msg.len() + 72);
    data.extend_from_slice(msg);
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_le_bytes());

    let mut state: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];

    for chunk in data.chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, word) in m.iter_mut().enumerate() {
            *word = u32::from_le_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = f
                .wrapping_add(a)
                .wrapping_add(MD5_K[i])
                .wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(tmp.rotate_left(MD5_S[i]));
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in state {
        for byte in word.to_le_bytes() {
            out.push_str(&format!("{byte:02x}"));
        }
    }
    out
}

/// 单词/短语的有道词典释义；查询失败或没有词典数据都返回 `None`（不影响翻译结果）。
pub fn dictionary(text: &str) -> Option<Dictionary> {
    let q = text.trim();
    if q.is_empty() || q.chars().count() > 48 || q.contains('\n') {
        return None;
    }
    let url = format!("https://dict.youdao.com/jsonapi?q={}", url_encode(q));
    let body = http_get(&url).ok()?;
    let v: Value = serde_json::from_str(&body).ok()?;
    parse_dictionary(&v)
}

/// 解析有道 `jsonapi` 响应（拆成纯函数，方便测试）。
pub fn parse_dictionary(v: &Value) -> Option<Dictionary> {
    let mut dict = Dictionary::default();

    // 英汉：ec.word[0]（带音标）
    if let Some(word) = v.pointer("/ec/word/0") {
        dict.phonetic_us = word["usphone"].as_str().unwrap_or("").to_string();
        dict.phonetic_uk = word["ukphone"].as_str().unwrap_or("").to_string();
        if let Some(trs) = word["trs"].as_array() {
            for item in trs {
                if let Some(tr) = item["tr"].get(0) {
                    if let Some(l) = tr.get("l") {
                        if let Some(arr) = l.get("i").and_then(|i| i.as_array()) {
                            let mut line = String::new();
                            for part in arr {
                                if let Some(s) = part.as_str() {
                                    line.push_str(s);
                                }
                            }
                            let line = line.trim().to_string();
                            if !line.is_empty() && !dict.explains.contains(&line) {
                                dict.explains.push(line);
                            }
                        }
                    }
                }
            }
        }
    }

    // 汉英：ce.word[0].trs[].tr[0].l.#tran
    if dict.explains.is_empty() {
        if let Some(word) = v.pointer("/ce/word/0") {
            if let Some(trs) = word["trs"].as_array() {
                for item in trs {
                    if let Some(tr) = item["tr"].get(0) {
                        if let Some(l) = tr.get("l") {
                            if let Some(t) = l.get("#tran").and_then(|s| s.as_str()) {
                                let line = t.trim();
                                if !line.is_empty() && !dict.explains.contains(&line.to_string()) {
                                    dict.explains.push(line.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 双语例句：blng_sents_part.sentence-pair[].sentence / sentence-translation
    if let Some(pairs) = v
        .pointer("/blng_sents_part/sentence-pair")
        .and_then(|p| p.as_array())
    {
        for pair in pairs.iter().take(3) {
            let en = clean_fragment(pair["sentence"].as_str().unwrap_or(""));
            let zh = clean_fragment(pair["sentence-translation"].as_str().unwrap_or(""));
            if !en.is_empty() && !zh.is_empty() {
                dict.examples.push((en, zh));
            }
        }
    }

    if dict.explains.is_empty()
        && dict.examples.is_empty()
        && dict.phonetic_us.is_empty()
        && dict.phonetic_uk.is_empty()
    {
        return None;
    }
    dict.explains.truncate(8);
    Some(dict)
}

fn clean_fragment(s: &str) -> String {
    decode_entities(&strip_tags(s)).trim().to_string()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// 解码常见 HTML 实体（含十进制与十六进制数字实体）。
pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail[..tail.len().min(32)].find(';') else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..end];
        let replacement = match ent {
            "amp" => Some("&".to_string()),
            "lt" => Some("<".to_string()),
            "gt" => Some(">".to_string()),
            "quot" => Some("\"".to_string()),
            "apos" | "#39" => Some("'".to_string()),
            "nbsp" => Some(" ".to_string()),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32).map(|c| c.to_string())
            }
            _ if ent.starts_with('#') => {
                ent[1..].parse::<u32>().ok().and_then(char::from_u32).map(|c| c.to_string())
            }
            _ => None,
        };
        match replacement {
            Some(r) => {
                out.push_str(&r);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_utf8_and_reserved() {
        assert_eq!(url_encode("a b&c"), "a%20b%26c");
        assert_eq!(url_encode("你好"), "%E4%BD%A0%E5%A5%BD");
        assert_eq!(url_encode("Hello-world_1.0~"), "Hello-world_1.0~");
    }

    #[test]
    fn decodes_entities_and_strips_tags() {
        assert_eq!(decode_entities("it&#39;s &amp; &quot;ok&quot;"), "it's & \"ok\"");
        assert_eq!(decode_entities("&#x4F60;&#22909;"), "你好");
        assert_eq!(strip_tags("<b>hello</b> world"), "hello world");
    }

    #[test]
    fn parses_youdao_word() {
        let v: Value = serde_json::from_str(
            r##"{
              "ec": {"word": [{"usphone": "həˈloʊ", "ukphone": "həˈləʊ",
                "trs": [{"tr": [{"l": {"i": ["int. 喂，你好；招呼"]}}]},
                        {"tr": [{"l": {"i": ["n. 招呼，问候"]}}]}]}]},
              "blng_sents_part": {"sentence-pair": [
                {"sentence": "<b>Hello</b>, world.", "sentence-translation": "你好，世界。"}
              ]}
            }"##,
        )
        .unwrap();
        let d = parse_dictionary(&v).unwrap();
        assert_eq!(d.phonetic_us, "həˈloʊ");
        assert_eq!(d.phonetic_uk, "həˈləʊ");
        assert_eq!(d.explains.len(), 2);
        assert_eq!(d.examples[0].0, "Hello, world.");
        assert_eq!(d.examples[0].1, "你好，世界。");
    }

    #[test]
    fn parses_youdao_chinese_query() {
        let v: Value = serde_json::from_str(
            r##"{"ce": {"word": [{"trs": [{"tr": [{"l": {"i": ["", {"#text": "hello"}], "#tran": "喂，你好"}}]}]}]}}"##,
        )
        .unwrap();
        let d = parse_dictionary(&v).unwrap();
        assert_eq!(d.explains, vec!["喂，你好".to_string()]);
        assert!(d.examples.is_empty());
    }

    #[test]
    fn no_dictionary_data_returns_none() {
        let v: Value = serde_json::from_str(r##"{"web_trans": {}}"##).unwrap();
        assert!(parse_dictionary(&v).is_none());
    }

    #[test]
    fn parses_google_payload_shape() {
        let v: Value = serde_json::from_str(r##"[[["你好","hello",null,null,10]],null,"en"]"##).unwrap();
        let mut out = String::new();
        for seg in v[0].as_array().unwrap() {
            out.push_str(seg[0].as_str().unwrap());
        }
        assert_eq!(out, "你好");
        assert_eq!(v[2].as_str().unwrap(), "en");
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex("a"), "0cc175b9c0f1b6a831c399e269772661");
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex("message digest"), "f96b697d7cb7938d525a2f31aaf161d0");
        assert_eq!(
            md5_hex("abcdefghijklmnopqrstuvwxyz"),
            "c3fcd3d76192e4007dfb496cca67e13b"
        );
        assert_eq!(
            md5_hex("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789"),
            "d174ab98d277d9f5a5611c2c9f419d9f"
        );
        assert_eq!(
            md5_hex("12345678901234567890123456789012345678901234567890123456789012345678901234567890"),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    #[test]
    fn youdao_sign_follows_web_scheme() {
        // flag = (11 + 16) % 10 = 7；t 是毫秒字符串与 flag 的 JS 字符串拼接。
        let (sign, t) = youdao_sign("hello world", 1_700_000_000_000);
        assert_eq!(t, "17000000000007");
        let digest = md5_hex("hello worldwebfanyi.webmain");
        let expect = md5_hex(&format!(
            "webmainhello world{t}t2he2k4m2g6QKRigK0KAmSpXKgAezywG{digest}"
        ));
        assert_eq!(sign, expect);
    }

    #[test]
    fn parses_youdao_s_web_translation() {
        let v: Value = serde_json::from_str(
            r##"{"web_trans":{"web-translation":[
                {"@same":"true","key":"hello world","trans":[{"value":"你好世界","support":496}]},
                {"key":"echo hello world","trans":[{"value":"多个空格输出"}]}
            ]},"meta":{"guessLanguage":"en"}}"##,
        )
        .unwrap();
        let t = parse_youdao_s(&v).unwrap();
        assert_eq!(t.translation, "你好世界");
        assert_eq!(t.detected, "en");
    }

    #[test]
    fn parses_youdao_s_ce_translation() {
        let v: Value = serde_json::from_str(
            r##"{"input":"今天天气很好","ce":{"word":{"trs":[
                {"voice":"x&type=2","#text":"The weather is good today."},
                {"voice":"y&type=2","#text":"It's a nice day today."}
            ]}},"meta":{"guessLanguage":"zh"}}"##,
        )
        .unwrap();
        let t = parse_youdao_s(&v).unwrap();
        assert_eq!(t.translation, "The weather is good today.\nIt's a nice day today.");
    }

    #[test]
    fn parses_microsoft_payload() {
        let v: Value = serde_json::from_str(
            r##"[{"detectedLanguage":{"language":"en","score":0.9},"translations":[{"text":"你好，世界","to":"zh-Hans","sentLen":{"srcSentLen":[11],"transSentLen":[5]}}]}]"##,
        )
        .unwrap();
        let t = parse_microsoft(&v).unwrap();
        assert_eq!(t.translation, "你好，世界");
        assert_eq!(t.detected, "en");

        let empty: Value = serde_json::from_str("[]").unwrap();
        assert!(parse_microsoft(&empty).is_err());
    }

    #[test]
    fn maps_target_codes_per_engine() {
        assert_eq!(engine_lang("youdao", "zh-CN"), "zh-CHS");
        assert_eq!(engine_lang("microsoft", "zh-CN"), "zh-Hans");
        assert_eq!(engine_lang("google", "zh-CN"), "zh-CN");
        assert_eq!(engine_lang("mymemory", "ja"), "ja");
    }
}
