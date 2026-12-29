//! Повторы только для идемпотентного чтения метаданных. Не используем для действий с аккаунтом и загрузок аудио.
use reqwest::{RequestBuilder, StatusCode};
use std::time::Duration;

fn pause(attempt: u32, status: u16, after: Option<&str>) -> Option<Duration> {
    if attempt >= 2 || !matches!(status, 408 | 429 | 500 | 502 | 503 | 504) {
        return None;
    }
    if let Some(after) = after {
        // Не повторяем раньше разрешённого срока, если сервер требует долгого ожидания или прислал дату.
        let seconds = after.trim().parse::<u64>().ok()?;
        return (seconds <= 8).then(|| Duration::from_secs(seconds.max(1)));
    }
    let base = if status == 429 { 2000 } else { 350 };
    Some(Duration::from_millis(base << attempt))
}

/// Повтор охватывает и обрыв при чтении тела, а не только получение заголовков.
pub async fn read_text(request: RequestBuilder, retry: bool) -> reqwest::Result<(StatusCode, String)> {
    let mut attempt = 0;
    loop {
        let spare = if retry && attempt < 2 { request.try_clone() } else { None };
        let Some(next) = spare else {
            let response = request.timeout(Duration::from_secs(45)).send().await?;
            return Ok((response.status(), response.text().await?));
        };
        let result = async {
            let response = next.timeout(Duration::from_secs(35)).send().await?;
            let status = response.status();
            let after = response.headers().get(reqwest::header::RETRY_AFTER).map(|h| h.to_str().unwrap_or(""));
            let wait = pause(attempt, status.as_u16(), after);
            let body = response.text().await?;
            Ok::<_, reqwest::Error>((status, body, wait))
        }
        .await;
        let delay = match result {
            Ok((_, _, Some(wait))) => wait,
            Ok((status, body, None)) => return Ok((status, body)),
            Err(e) if e.is_timeout() || e.is_connect() || e.is_body() || e.is_request() || e.is_decode() => {
                Duration::from_millis(350 << attempt)
            }
            Err(e) => return Err(e),
        };
        tokio::time::sleep(delay).await;
        attempt += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn respects_retry_after_and_stops_on_permanent_failures() {
        for status in [200, 400, 401, 403, 404, 451, 501] {
            assert!(pause(0, status, None).is_none());
        }
        assert_eq!(pause(0, 429, Some("3")), Some(Duration::from_secs(3)));
        assert!(pause(0, 503, Some("90")).is_none());
        assert!(pause(2, 502, None).is_none());
    }

    #[tokio::test]
    async fn interrupted_body_is_retried_but_access_denied_is_not() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for (code, size) in [(200, 80), (200, 2), (403, 2)] {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let _ = client.read(&mut buf).await.unwrap();
                client
                    .write_all(format!("HTTP/1.1 {code} Test\r\nConnection: close\r\nContent-Length: {size}\r\n\r\nok").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(read_text(client.get(&url), true).await.unwrap().1, "ok");
        assert_eq!(read_text(client.get(&url), true).await.unwrap().0.as_u16(), 403);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn transient_error_then_success_and_no_retry_on_write() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for code in [503, 200, 503] {
                let (mut client, _) = listener.accept().await.unwrap();
                let mut buf = [0; 1024];
                let _ = client.read(&mut buf).await.unwrap();
                client
                    .write_all(format!("HTTP/1.1 {code} Test\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        assert_eq!(read_text(client.get(&url), true).await.unwrap().0.as_u16(), 200);
        assert_eq!(read_text(client.put(&url), false).await.unwrap().0.as_u16(), 503);
        server.await.unwrap();
    }
}
