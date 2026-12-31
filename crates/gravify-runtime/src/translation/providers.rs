//! Explicit alternatives to offline translation. Never use session credentials.
use super::*;
use serde_json::{json, Value};
use std::io::Read;

fn is_local(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

pub fn address(base: &str) -> Result<url::Url> {
    let mut url = url::Url::parse(base).map_err(|_| SETTINGS)?;
    let local = is_local(&url);
    if !(url.scheme() == "https" || local && url.scheme() == "http")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(SETTINGS);
    }
    let path = url.path().trim_end_matches('/');
    if !path.ends_with("/translate") {
        url.set_path(&format!("{path}/translate"));
    }
    Ok(url)
}
fn json_response(request: reqwest::blocking::RequestBuilder) -> Result<Value> {
    let response = success(request.send().map_err(|_| NETWORK)?)?;
    let mut bytes = Vec::new();
    response.take(1_048_577).read_to_end(&mut bytes).map_err(|_| NETWORK)?;
    if bytes.len() > 1_048_576 {
        return Err(NETWORK);
    }
    serde_json::from_slice(&bytes).map_err(|_| NETWORK)
}

pub fn translate(
    config: &Config,
    from: &str,
    lines: &[String],
    job: &Job,
    emit: &impl Fn(usize, String),
) -> Result<()> {
    let own = config.provider == Provider::LibreTranslate;
    let http = client(own && address(&config.endpoint).is_ok_and(|url| is_local(&url)))?;
    let to = config.target.replace('_', "-");
    let from = from.replace('_', "-");
    let chunk = if config.provider == Provider::MyMemory { 1 } else { 25 };
    for (i, group) in lines.chunks(chunk).enumerate() {
        job.check()?;
        let results = match config.provider {
            Provider::MyMemory => {
                if group[0].len() > 500 {
                    return Err("This line exceeds the MyMemory limit.");
                }
                let pair = format!("{from}|{to}");
                let value = json_response(
                    http.get("https://api.mymemory.translated.net/get").query(&[("q", &group[0]), ("langpair", &pair)]),
                )?;
                if value["quotaFinished"] == true || value["responseStatus"].as_u64().is_some_and(|v| v != 200) {
                    return Err("MyMemory is unavailable or its translation limit was reached.");
                }
                vec![value["responseData"]["translatedText"].clone()]
            }
            Provider::DeepL => {
                let url = if config.key.ends_with(":fx") {
                    "https://api-free.deepl.com/v2/translate"
                } else {
                    "https://api.deepl.com/v2/translate"
                };
                let mut auth = reqwest::header::HeaderValue::from_str(&format!("DeepL-Auth-Key {}", config.key))
                    .map_err(|_| SETTINGS)?;
                auth.set_sensitive(true);
                let value=json_response(http.post(url).header(reqwest::header::AUTHORIZATION,auth).json(&json!({
                    "text":group,"source_lang":from.split('-').next().unwrap().to_uppercase(),"target_lang":to.to_uppercase()
                })))?;
                value["translations"].as_array().ok_or(NETWORK)?.iter().map(|v| v["text"].clone()).collect()
            }
            Provider::LibreTranslate => {
                let mut body = json!({"q":group,"source":from,"target":to,"format":"text"});
                if !config.key.is_empty() {
                    body["api_key"] = json!(config.key);
                }
                let value = json_response(http.post(address(&config.endpoint)?).json(&body))?;
                value["translatedText"].as_array().ok_or(NETWORK)?.clone()
            }
            Provider::Mozilla => return Err(SETTINGS),
        };
        if results.len() != group.len() {
            return Err(NETWORK);
        }
        job.check()?;
        for (j, v) in results.into_iter().enumerate() {
            let text = v.as_str().filter(|s| !s.trim().is_empty() && s.len() <= 8192).ok_or(NETWORK)?;
            emit(i * chunk + j, text.into());
        }
    }
    Ok(())
}

#[test]
fn endpoints_are_explicit_and_keys_never_travel_over_plain_remote_http() {
    assert_eq!(address("http://localhost:5000/").unwrap().as_str(), "http://localhost:5000/translate");
    assert!(address("http://example.com").is_err());
    assert!(address("https://user@example.com").is_err());
    assert_eq!(address("https://example.com/translate").unwrap().path(), "/translate");
}
