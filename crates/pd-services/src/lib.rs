//! The desk's local HTTP interface to the Rust core (ADR-0007).
//! `openapi.yaml` in this crate is the contract.

use actix_web::body::{BoxBody, MessageBody};
use actix_web::dev::{ServiceRequest, ServiceResponse};
use actix_web::http::header;
use actix_web::middleware::{Next, from_fn};
use actix_web::{Error, HttpResponse, web};
use serde::Serialize;
use subtle::ConstantTimeEq;

/// Shortest token the server accepts.
pub const MIN_TOKEN_LEN: usize = 32;

/// The bearer token a caller must present on `/v1` routes.
#[derive(Clone)]
pub struct ApiToken(String);

impl ApiToken {
    /// Accepts a token of at least [`MIN_TOKEN_LEN`] characters.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        (raw.len() >= MIN_TOKEN_LEN).then(|| Self(raw.to_owned()))
    }

    fn matches(&self, presented: &str) -> bool {
        self.0.as_bytes().ct_eq(presented.as_bytes()).into()
    }
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

#[derive(Serialize)]
struct Version {
    version: &'static str,
}

async fn healthz() -> HttpResponse {
    HttpResponse::Ok().json(Health { status: "ok" })
}

async fn version() -> HttpResponse {
    HttpResponse::Ok().json(Version {
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Refuses a request unless it carries the configured token. Fails closed when
/// no token is configured.
async fn require_token<B: MessageBody + 'static>(
    request: ServiceRequest,
    next: Next<B>,
) -> Result<ServiceResponse<BoxBody>, Error> {
    let allowed = request
        .app_data::<web::Data<ApiToken>>()
        .zip(
            request
                .headers()
                .get(header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("Bearer ")),
        )
        .is_some_and(|(token, presented)| token.matches(presented));
    if !allowed {
        return Ok(request.into_response(HttpResponse::Unauthorized().finish()));
    }
    Ok(next.call(request).await?.map_into_boxed_body())
}

/// Registers every route on an Actix application.
pub fn routes(token: web::Data<ApiToken>) -> impl FnOnce(&mut web::ServiceConfig) {
    move |config| {
        config
            .app_data(token)
            .route("/healthz", web::get().to(healthz))
            .service(
                web::scope("/v1")
                    .wrap(from_fn(require_token))
                    .route("/version", web::get().to(version)),
            );
    }
}
