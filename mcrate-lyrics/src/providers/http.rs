//! Общие настройки HTTP для источников.

use std::time::Duration;

use reqwest::{Client, RequestBuilder, Response};
use serde::de::DeserializeOwned;

use crate::LyricsError;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(7);
const READ_TIMEOUT: Duration = Duration::from_secs(12);

pub(super) fn client(user_agent: &str) -> Result<Client, LyricsError> {
    #[cfg(target_os = "android")]
    let builder = mcrate_net::http::client_builder();
    #[cfg(not(target_os = "android"))]
    let builder = Client::builder();
    builder
        .user_agent(user_agent)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .build()
        .map_err(network)
}

fn network(error: reqwest::Error) -> LyricsError {
    LyricsError::Network(error.without_url().to_string())
}

async fn send(request: RequestBuilder) -> Result<Response, LyricsError> {
    let response = request.send().await.map_err(network)?;
    let status = response.status();
    if !status.is_success() {
        return Err(LyricsError::Http { status: status.as_u16() });
    }
    Ok(response)
}

fn parse(error: reqwest::Error) -> LyricsError {
    LyricsError::Parse(error.without_url().to_string())
}

/// Выполняет запрос и разбирает JSON.
pub(super) async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, LyricsError> {
    send(request).await?.json().await.map_err(parse)
}

/// Выполняет запрос и возвращает тело как текст.
pub(super) async fn text(request: RequestBuilder) -> Result<String, LyricsError> {
    send(request).await?.text().await.map_err(parse)
}
