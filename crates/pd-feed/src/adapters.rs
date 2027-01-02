//! One adapter per inherited free/public source (PRD §3). All endpoints
//! are validated through the read-only boundary at construction.
//!
//! - `portal_ws`: PumpPortal websocket, subscribe-only frames.
//! - `solana_rpc`: Solana JSON-RPC over HTTPS with failover; only
//!   allowlisted methods. Slot freshness comes from `getAccountInfo`'s
//!   response context (the allowlist carries no getSlot).
//! - `jupiter_quote`: Jupiter order API, QUOTE-ONLY. There is no swap
//!   execution call, no wallet and no key material in this crate.
//! - `pumpfun_rest`: feature-gated stub only (see the module).

use crate::boundary::{check_method, validate_endpoint, BoundaryError};
use serde_json::{json, Value};

pub const PORTAL_WS_ENDPOINT: &str = "wss://pumpportal.fun/api/data";
pub const SOLANA_RPC_ENDPOINT: &str = "https://api.mainnet-beta.solana.com";
pub const SOLANA_RPC_FAILOVER: &str = "https://solana-rpc.publicnode.com";
pub const JUPITER_QUOTE_ENDPOINT: &str = "https://api.jup.ag/swap/v2/order";
pub const PUMPFUN_REST_ENDPOINT: &str = "https://frontend-api.pump.fun";
/// Clock sysvar account: its getAccountInfo response context carries the
/// current slot, which is the RPC freshness signal.
pub const CLOCK_SYSVAR: &str = "SysvarC1ock11111111111111111111111111111111";

#[derive(Debug, thiserror::Error)]
pub enum FeedError {
    #[error("boundary: {0}")]
    Boundary(#[from] BoundaryError),
    #[error("http: {0}")]
    Http(String),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("rpc error: {0}")]
    Rpc(String),
}

/// Solana RPC adapter with failover, allowlisted methods only.
pub struct SolanaRpc {
    endpoints: Vec<String>,
    agent: ureq::Agent,
}

impl SolanaRpc {
    pub fn new() -> Result<Self, FeedError> {
        let endpoints = vec![
            SOLANA_RPC_ENDPOINT.to_string(),
            SOLANA_RPC_FAILOVER.to_string(),
        ];
        for e in &endpoints {
            validate_endpoint(e)?;
        }
        Ok(Self {
            endpoints,
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(15))
                .build(),
        })
    }

    /// One allowlisted JSON-RPC call, trying each endpoint in order.
    pub fn call(&self, method: &str, params: Value) -> Result<Value, FeedError> {
        check_method(method)?;
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut last_err = String::new();
        for endpoint in &self.endpoints {
            match self.agent.post(endpoint).send_json(body.clone()) {
                Ok(resp) => {
                    let value: Value = resp
                        .into_json()
                        .map_err(|e| FeedError::Http(e.to_string()))?;
                    if let Some(err) = value.get("error") {
                        return Err(FeedError::Rpc(err.to_string()));
                    }
                    return Ok(value);
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(FeedError::Http(format!(
            "all RPC endpoints failed: {last_err}"
        )))
    }

    /// Current slot from the clock sysvar's response context.
    pub fn current_slot(&self) -> Result<i64, FeedError> {
        let value = self.call(
            "getAccountInfo",
            json!([CLOCK_SYSVAR, {"encoding": "base64"}]),
        )?;
        value
            .pointer("/result/context/slot")
            .and_then(Value::as_i64)
            .ok_or_else(|| FeedError::Rpc("getAccountInfo response has no context slot".into()))
    }
}

/// PumpPortal websocket adapter: subscribe-only.
pub struct PortalWs;

impl PortalWs {
    pub fn endpoint() -> Result<&'static str, FeedError> {
        validate_endpoint(PORTAL_WS_ENDPOINT)?;
        Ok(PORTAL_WS_ENDPOINT)
    }

    /// The subscribe frame for one allowlisted portal method.
    pub fn subscribe_frame(method: &str) -> Result<Value, FeedError> {
        check_method(method)?;
        Ok(json!({"method": method}))
    }
}

/// Jupiter quote adapter: quote-only, by construction. The order
/// endpoint is queried for a quote; this crate contains no execution
/// call of any kind.
pub struct JupiterQuote {
    agent: ureq::Agent,
}

impl JupiterQuote {
    pub fn new() -> Result<Self, FeedError> {
        validate_endpoint(JUPITER_QUOTE_ENDPOINT)?;
        Ok(Self {
            agent: ureq::AgentBuilder::new()
                .timeout(std::time::Duration::from_secs(15))
                .build(),
        })
    }

    /// Build the quote URL (base endpoint validated at construction;
    /// parameters are quote data, never credentials).
    pub fn quote_url(input_mint: &str, output_mint: &str, amount: i64) -> String {
        format!(
            "{JUPITER_QUOTE_ENDPOINT}?inputMint={input_mint}&outputMint={output_mint}&amount={amount}"
        )
    }

    pub fn fetch_quote(
        &self,
        input_mint: &str,
        output_mint: &str,
        amount: i64,
    ) -> Result<Value, FeedError> {
        let url = Self::quote_url(input_mint, output_mint, amount);
        let resp = self
            .agent
            .get(&url)
            .call()
            .map_err(|e| FeedError::Http(e.to_string()))?;
        resp.into_json().map_err(|e| FeedError::Http(e.to_string()))
    }
}

/// pump.fun REST: FEATURE-GATED STUB (PRD R-6).
///
/// Probe evidence: `curl https://frontend-api.pump.fun/coins` returned
/// HTTP 530 at the W1 probe (2027-01-01) and again at the W2 probe
/// (2027-01-02). The adapter is optional enrichment only; pricing never
/// depends on it, and this stub performs no network call at all.
#[cfg(feature = "pumpfun-rest")]
pub mod pumpfun_rest {
    use super::PUMPFUN_REST_ENDPOINT;

    pub const PROBE_EVIDENCE: &str =
        "HTTP 530 from https://frontend-api.pump.fun/coins at W1 probe (2027-01-01) and W2 probe (2027-01-02)";

    #[derive(Debug, thiserror::Error)]
    #[error("pumpfun_rest is a stub: endpoint unavailable at probe time ({PROBE_EVIDENCE}); endpoint {PUMPFUN_REST_ENDPOINT}")]
    pub struct Stubbed;

    /// Always refuses: the endpoint was down at probe time and the
    /// adapter is enrichment-only by design.
    pub fn fetch_coin(_mint: &str) -> Result<serde_json::Value, Stubbed> {
        Err(Stubbed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_validate() {
        assert!(SolanaRpc::new().is_ok());
        assert_eq!(PortalWs::endpoint().unwrap(), PORTAL_WS_ENDPOINT);
        assert!(JupiterQuote::new().is_ok());
    }

    #[test]
    fn portal_frames_are_allowlisted() {
        assert!(PortalWs::subscribe_frame("subscribeNewToken").is_ok());
        assert!(PortalWs::subscribe_frame("subscribeTokenTrade").is_err());
    }

    #[test]
    fn rpc_methods_are_allowlisted() {
        let rpc = SolanaRpc::new().unwrap();
        // Refused before any transport is touched.
        assert!(rpc.call("sendTransaction", json!([])).is_err());
        assert!(rpc.call("getBalance", json!([])).is_err());
    }

    #[test]
    fn jupiter_url_is_the_quote_endpoint() {
        let url = JupiterQuote::quote_url("So111", "EPjF", 1_000_000);
        assert!(url.starts_with("https://api.jup.ag/swap/v2/order?"));
    }
}
