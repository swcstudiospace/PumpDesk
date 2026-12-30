//! Serves the core interface on loopback only.

use std::net::Ipv4Addr;
use std::process::ExitCode;

use actix_web::middleware::Logger;
use actix_web::{App, HttpServer, web};
use pumpdesk_services::{ApiToken, MIN_TOKEN_LEN, routes};

const DEFAULT_PORT: u16 = 4710;
const EXIT_CONFIG: u8 = 2;

fn port() -> Option<u16> {
    match std::env::var("PUMPDESK_CORE_PORT") {
        Ok(raw) => raw.parse().ok(),
        Err(_) => Some(DEFAULT_PORT),
    }
}

#[actix_web::main]
async fn main() -> std::io::Result<ExitCode> {
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));
    let raw = std::env::var("PUMPDESK_CORE_TOKEN").unwrap_or_default();
    let Some(token) = ApiToken::parse(&raw) else {
        eprintln!("PUMPDESK_CORE_TOKEN must hold at least {MIN_TOKEN_LEN} characters");
        return Ok(ExitCode::from(EXIT_CONFIG));
    };
    let Some(port) = port() else {
        eprintln!("PUMPDESK_CORE_PORT is not a port number");
        return Ok(ExitCode::from(EXIT_CONFIG));
    };
    let token = web::Data::new(token);
    HttpServer::new(move || {
        App::new()
            .wrap(Logger::default())
            .configure(routes(token.clone()))
    })
    .bind((Ipv4Addr::LOCALHOST, port))?
    .run()
    .await?;
    Ok(ExitCode::SUCCESS)
}
