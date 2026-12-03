//! "Sign in with Google" for the Gemini API (OAuth 2.0 authorization-code flow
//! with PKCE over a loopback redirect, per RFC 8252).
//!
//! You supply your own Google Cloud OAuth client (type "Desktop app") via
//! `[google] client_id/client_secret` or GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET.

use crate::config::GoogleCfg;
use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const DEFAULT_SCOPES: &str =
    "https://www.googleapis.com/auth/generative-language.retriever openid email";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Unix seconds.
    pub expires_at: u64,
}

impl Tokens {
    pub fn fresh(&self, now: u64) -> bool {
        self.expires_at > now + 60
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn token_path() -> Result<PathBuf> {
    let dir = dirs::config_dir()
        .ok_or_else(|| anyhow!("no config directory"))?
        .join("nano-ai");
    Ok(dir.join("google_tokens.json"))
}

fn save(t: &Tokens) -> Result<()> {
    let p = token_path()?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(&p, serde_json::to_vec_pretty(t)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn load() -> Option<Tokens> {
    serde_json::from_slice(&std::fs::read(token_path().ok()?).ok()?).ok()
}

pub fn signed_in() -> bool {
    load().is_some()
}

pub fn logout() -> Result<()> {
    let p = token_path()?;
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

pub fn random_string(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// (verifier, challenge) with the S256 method.
pub fn pkce_pair() -> (String, String) {
    let verifier = random_string(32);
    let challenge = pkce_challenge(&verifier);
    (verifier, challenge)
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn dec(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let h = std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn auth_url(
    client_id: &str,
    redirect: &str,
    challenge: &str,
    state: &str,
    scopes: &str,
) -> String {
    format!(
        "{AUTH_URL}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}\
         &code_challenge={challenge}&code_challenge_method=S256&access_type=offline&prompt=consent",
        enc(client_id),
        enc(redirect),
        enc(scopes),
        enc(state)
    )
}

/// Pull the authorization code out of the browser's redirect request
/// (`GET /?code=...&state=... HTTP/1.1`), checking `state`.
pub fn parse_redirect(request: &str, expected_state: &str) -> Result<String> {
    let line = request.lines().next().unwrap_or("");
    let target = line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| anyhow!("malformed redirect"))?;
    let query = target.split_once('?').map(|(_, q)| q).unwrap_or("");
    let get = |k: &str| {
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(n, _)| *n == k)
            .map(|(_, v)| dec(v))
    };
    if let Some(e) = get("error") {
        bail!("Google sign-in was not completed: {e}");
    }
    if get("state").as_deref() != Some(expected_state) {
        bail!("sign-in state mismatch (possible forged redirect)");
    }
    get("code").ok_or_else(|| anyhow!("no authorization code in redirect"))
}

fn creds(cfg: &GoogleCfg) -> Result<(String, Option<String>)> {
    let id = cfg
        .client_id
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("GOOGLE_CLIENT_ID").ok().filter(|s| !s.is_empty()))
        .ok_or_else(|| {
            anyhow!("Google sign-in needs your OAuth client: set [google] client_id or GOOGLE_CLIENT_ID (Desktop-app client from Google Cloud Console)")
        })?;
    let secret = cfg
        .client_secret
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::env::var("GOOGLE_CLIENT_SECRET")
                .ok()
                .filter(|s| !s.is_empty())
        });
    Ok((id, secret))
}

#[derive(Deserialize)]
struct TokenResp {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

fn token_request(form: &[(&str, &str)]) -> Result<TokenResp> {
    let resp = reqwest::blocking::Client::new()
        .post(TOKEN_URL)
        .form(form)
        .send()?;
    let status = resp.status();
    let body = resp.text()?;
    if !status.is_success() {
        bail!("Google token error {status}: {body}");
    }
    Ok(serde_json::from_str(&body)?)
}

fn open_browser(url: &str) {
    let (prog, args): (&str, Vec<&str>) = if cfg!(target_os = "macos") {
        ("open", vec![url])
    } else if cfg!(target_os = "windows") {
        ("cmd", vec!["/C", "start", "", url])
    } else {
        ("xdg-open", vec![url])
    };
    let _ = std::process::Command::new(prog).args(args).spawn();
}

/// Run the interactive sign-in. Blocks until the browser redirects back (2 min limit).
pub fn login(cfg: &GoogleCfg) -> Result<()> {
    let (client_id, secret) = creds(cfg)?;
    let (verifier, challenge) = pkce_pair();
    let state = random_string(16);
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let scopes = cfg.scopes.clone().unwrap_or_else(|| DEFAULT_SCOPES.into());
    let url = auth_url(&client_id, &redirect, &challenge, &state, &scopes);
    println!("Opening your browser to sign in with Google.\nIf nothing opens, visit:\n{url}");
    open_browser(&url);

    listener.set_nonblocking(true)?;
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let mut stream = loop {
        match listener.accept() {
            Ok((s, _)) => break s,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if std::time::Instant::now() > deadline {
                    bail!("timed out waiting for Google sign-in");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.into()),
        }
    };
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf)?;
    let result = parse_redirect(&String::from_utf8_lossy(&buf[..n]), &state);
    let page = if result.is_ok() {
        "Signed in to Nano.AI. You can close this tab."
    } else {
        "Sign-in failed. Return to Nano.AI."
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style=\"font-family:sans-serif\"><h3>{page}</h3></body></html>"
    );
    let code = result?;

    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
    ];
    if let Some(s) = &secret {
        form.push(("client_secret", s));
    }
    let t = token_request(&form).context("exchanging authorization code")?;
    save(&Tokens {
        access_token: t.access_token,
        refresh_token: t.refresh_token,
        expires_at: now() + t.expires_in,
    })
}

/// A valid access token, refreshing (and re-saving) if it is about to expire.
pub fn access_token(cfg: &GoogleCfg) -> Result<String> {
    let t = load().ok_or_else(|| anyhow!("not signed in to Google: run `nano-ai login google`"))?;
    if t.fresh(now()) {
        return Ok(t.access_token);
    }
    let refresh = t
        .refresh_token
        .clone()
        .ok_or_else(|| anyhow!("Google session expired: run `nano-ai login google`"))?;
    let (client_id, secret) = creds(cfg)?;
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.as_str()),
        ("client_id", client_id.as_str()),
    ];
    if let Some(s) = &secret {
        form.push(("client_secret", s));
    }
    let r = token_request(&form).context("refreshing Google token")?;
    let new = Tokens {
        access_token: r.access_token.clone(),
        refresh_token: r.refresh_token.or(t.refresh_token),
        expires_at: now() + r.expires_in,
    };
    save(&new)?;
    Ok(r.access_token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_vector() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn random_strings_differ() {
        assert_ne!(random_string(16), random_string(16));
        assert!(pkce_pair().0.len() >= 43);
    }

    #[test]
    fn builds_auth_url() {
        let u = auth_url("id 1", "http://127.0.0.1:99", "chal", "st", "a b");
        assert!(u.starts_with("https://accounts.google.com/o/oauth2/v2/auth?response_type=code"));
        assert!(u.contains("client_id=id%201"));
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A99"));
        assert!(u.contains("scope=a%20b"));
        assert!(u.contains("code_challenge_method=S256"));
    }

    #[test]
    fn parses_redirect() {
        let ok = "GET /?state=abc&code=4%2F0Ab HTTP/1.1\r\nHost: x\r\n\r\n";
        assert_eq!(parse_redirect(ok, "abc").unwrap(), "4/0Ab");
        assert!(parse_redirect(ok, "other").is_err());
        assert!(
            parse_redirect("GET /?error=access_denied&state=abc HTTP/1.1", "abc")
                .unwrap_err()
                .to_string()
                .contains("access_denied")
        );
        assert!(parse_redirect("GET /favicon.ico HTTP/1.1", "abc").is_err());
    }

    #[test]
    fn token_freshness() {
        let t = Tokens {
            access_token: "a".into(),
            refresh_token: None,
            expires_at: 1000,
        };
        assert!(t.fresh(900));
        assert!(!t.fresh(950));
        assert!(!t.fresh(2000));
    }

    #[test]
    fn percent_decoding_edge_cases() {
        assert_eq!(dec("a%2Fb+c"), "a/b c");
        assert_eq!(dec("100%"), "100%");
        assert_eq!(dec("%zz"), "%zz");
    }
}
