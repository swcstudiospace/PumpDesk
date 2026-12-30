use actix_web::http::{StatusCode, header};
use actix_web::{App, test, web};
use pumpdesk_services::{ApiToken, MIN_TOKEN_LEN, routes};

async fn status(path: &str, authorization: Option<String>) -> StatusCode {
    let token = ApiToken::parse(&"t".repeat(MIN_TOKEN_LEN)).map(web::Data::new);
    let token = token.expect("a token of the minimum length is accepted");
    let app = test::init_service(App::new().configure(routes(token))).await;
    let mut request = test::TestRequest::get().uri(path);
    if let Some(value) = authorization {
        request = request.insert_header((header::AUTHORIZATION, value));
    }
    test::call_service(&app, request.to_request())
        .await
        .status()
}

#[actix_web::test]
async fn health_needs_no_token() {
    assert_eq!(status("/healthz", None).await, StatusCode::OK);
}

#[actix_web::test]
async fn versioned_routes_refuse_a_missing_or_wrong_token() {
    assert_eq!(status("/v1/version", None).await, StatusCode::UNAUTHORIZED);
    let wrong = format!("Bearer {}", "x".repeat(MIN_TOKEN_LEN));
    assert_eq!(
        status("/v1/version", Some(wrong)).await,
        StatusCode::UNAUTHORIZED
    );
}

#[actix_web::test]
async fn versioned_routes_accept_the_token() {
    let right = format!("Bearer {}", "t".repeat(MIN_TOKEN_LEN));
    assert_eq!(status("/v1/version", Some(right)).await, StatusCode::OK);
}

#[std::prelude::v1::test]
fn short_tokens_are_refused() {
    assert!(ApiToken::parse(&"t".repeat(MIN_TOKEN_LEN - 1)).is_none());
}
