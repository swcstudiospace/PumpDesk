//! Read-only boundary: port of `datafeed/readonly.py`.
//!
//! Endpoint policy (`_validate_endpoint`): TLS-only (`https`/`wss`),
//! a hostname, no userinfo, no port 0, NO query string, and no
//! key-bearing value anywhere in the (percent-decoded) URL
//! (`KEY_BEARING_VALUE_RE`: `api-key=` / `api_key=` / `apikey=` /
//! `secret=` / `password=` / `token=` / bare `key=`).
//! Method allowlists: RPC {getAccountInfo, logsSubscribe, getTransaction},
//! portal {subscribeNewToken, subscribeMigration}. Anything else is
//! refused by name before it is sent; no send path is reachable here.

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum BoundaryError {
    #[error("read-only endpoint is invalid")]
    InvalidEndpoint,
    #[error("refused non-allowlisted method: {0}")]
    MethodRefused(String),
}

pub const ALLOWED_RPC_METHODS: [&str; 3] = ["getAccountInfo", "logsSubscribe", "getTransaction"];
pub const ALLOWED_PORTAL_METHODS: [&str; 2] = ["subscribeNewToken", "subscribeMigration"];

fn key_bearing(decoded: &str) -> bool {
    let lower = decoded.to_lowercase();
    for pat in [
        "api-key=",
        "api_key=",
        "apikey=",
        "secret=",
        "password=",
        "token=",
    ] {
        if lower.contains(pat) {
            return true;
        }
    }
    // Bare `key=` requires a non-identifier char before it (so innocent
    // words containing "key", e.g. monkey=, do not match).
    let bytes = lower.as_bytes();
    let needle = b"key=";
    for i in 0..bytes.len().saturating_sub(needle.len() - 1) {
        if &bytes[i..i + needle.len()] == needle {
            let ok_before = i == 0 || {
                let c = bytes[i - 1] as char;
                !(c.is_ascii_alphanumeric() || c == '_' || c == '-')
            };
            if ok_before {
                return true;
            }
        }
    }
    false
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Validate one configured endpoint at startup. Refusals never echo the
/// rejected value.
pub fn validate_endpoint(endpoint: &str) -> Result<(), BoundaryError> {
    if endpoint.chars().any(char::is_whitespace) {
        return Err(BoundaryError::InvalidEndpoint);
    }
    let parsed = url::Url::parse(endpoint).map_err(|_| BoundaryError::InvalidEndpoint)?;
    let valid = matches!(parsed.scheme(), "https" | "wss")
        && parsed.host_str().is_some_and(|h| !h.is_empty())
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.port() != Some(0)
        && parsed.query().is_none();
    if !valid || key_bearing(&percent_decode(endpoint)) {
        return Err(BoundaryError::InvalidEndpoint);
    }
    Ok(())
}

/// Refuse a method outside the allowlists before any transport is touched.
pub fn check_method(method: &str) -> Result<(), BoundaryError> {
    if ALLOWED_RPC_METHODS.contains(&method) || ALLOWED_PORTAL_METHODS.contains(&method) {
        Ok(())
    } else {
        Err(BoundaryError::MethodRefused(method.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inherited_endpoints_accepted() {
        for url in [
            "wss://pumpportal.fun/api/data",
            "https://api.mainnet-beta.solana.com",
            "https://solana-rpc.publicnode.com",
            "https://api.jup.ag/swap/v2/order",
            "https://frontend-api.pump.fun",
        ] {
            assert!(validate_endpoint(url).is_ok(), "{url}");
        }
    }

    #[test]
    fn credential_and_plain_http_refused() {
        for url in [
            "http://api.mainnet-beta.solana.com",
            "https://user:pass@example.com",
            "https://example.com/?api-key=abc",
            "https://example.com/path?token=abc",
            "https://example.com/?monkey=1&key=2",
            "ftp://example.com",
            "https://example.com:0",
        ] {
            assert!(validate_endpoint(url).is_err(), "{url}");
        }
        // Innocent words containing "key" do not match.
        assert!(validate_endpoint("https://example.com").is_ok());
    }

    #[test]
    fn method_allowlist() {
        assert!(check_method("getAccountInfo").is_ok());
        assert!(check_method("subscribeNewToken").is_ok());
        assert!(check_method("sendTransaction").is_err());
        assert!(check_method("getBalance").is_err());
    }
}
