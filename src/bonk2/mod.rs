//! Native client for the bonk2.io HTTP API: accounts (login / register /
//! auto-login), avatars (skin slots), room lists, room address
//! lookup, player counts, friends and map browser endpoints.
//!
//! The request/response shapes match the reference client
//! (`builds/alpha2.readable.js`) and are sent as form-encoded POSTs with a
//! bonk.io Origin/Referer, exactly like the web client.

use crate::game::avatar::Avatar;
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use ureq::Agent;

mod client;
mod types;
pub use client::*;
pub use types::*;

pub const API_BASE: &str = "https://bonk2.io";
/// `object["version"]` in the reference client.
pub const CLIENT_VERSION: u32 = 49;
/// `object["mapVersion"]` in the reference client.
pub const MAP_VERSION: u32 = 15;
pub const UA: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36";

#[allow(deprecated)]
fn ensure_crypto_provider() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[allow(deprecated)]
fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        ensure_crypto_provider();
        let provider = rustls::crypto::ring::default_provider();
        let mut roots = rustls::RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .expect("ring provider supports the default TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        ureq::AgentBuilder::new()
            .tls_config(Arc::new(cfg))
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(20))
            .timeout_write(Duration::from_secs(20))
            .redirects(0)
            .build()
    })
}

fn form_encode(params: &[(&str, String)]) -> String {
    let mut out = String::new();
    for (i, (k, v)) in params.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        out.push_str(&percent_encode(k));
        out.push('=');
        out.push_str(&percent_encode(v));
    }
    out
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn map_api_error(e: &str) -> String {
    match e {
        "username_fail" => "No account with that username".to_string(),
        "password" => "Password incorrect, please check and try again".to_string(),
        "banned" => "This account has been banned.".to_string(),
        "username_invalid" => "Username contains invalid characters".to_string(),
        "username_taken" => "Username not available".to_string(),
        "rate_limited" => "Please try again later".to_string(),
        "data_missing" => "Please enter both a username and password".to_string(),
        "password_weak" => "This password is too weak! Make it stronger!".to_string(),
        "not_logged_in" | "token" => "Not logged in".to_string(),
        "" => "Unknown server error".to_string(),
        other => other.to_string(),
    }
}

fn check_result(v: &Value) -> Result<(), String> {
    match v.get("r").and_then(Value::as_str) {
        Some("success") | Some("join") | Some("create") => Ok(()),
        Some(_) => Err(map_api_error(
            v.get("e").and_then(Value::as_str).unwrap_or(""),
        )),
        None => Ok(()),
    }
}

/// Deserialize a field that may be missing **or** JSON `null` into `T`'s
/// default value. bonk2.io sends `"friends": null` for guests (logged-in
/// accounts get a list), which plain `#[serde(default)]` rejects.
fn null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

fn jstr(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn ju64(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

fn jf64(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests;
