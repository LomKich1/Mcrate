//! Общие мелочи для работы с сетью: HTTP-клиент и перевод ошибок.
//! Функции `pub`: ими пользуются другие крейты (провайдеры, движок).

use std::time::Duration;

use mcrate_core::ProviderError;

// Притворяемся обычным браузером: так сайты отдают данные так же, как человеку.
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
(KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

/// На Android нет Schannel. Задаём проверяемые корни Mozilla явно, без JNI и зависимости от OpenSSL.
pub fn client_builder() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    #[cfg(target_os = "android")]
    {
        let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let mut tls = rustls::ClientConfig::builder_with_provider(rustls::crypto::ring::default_provider().into())
            .with_safe_default_protocol_versions()
            .expect("ring поддерживает TLS 1.2 и 1.3")
            .with_root_certificates(roots)
            .with_no_client_auth();
        tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
        builder.tls_backend_preconfigured(tls).https_only(true)
    }
    #[cfg(not(target_os = "android"))]
    builder
}

/// Создаёт HTTP-клиент. Один клиент можно использовать для многих запросов (он держит соединения).
pub fn build_client() -> Result<reqwest::Client, ProviderError> {
    routed_client(None)
}

/// Отдельный пул для маршрута. Смена адреса не переиспользует старые CONNECT-туннели.
pub fn routed_client(proxy: Option<String>) -> Result<reqwest::Client, ProviderError> {
    let mut builder = client_builder();
    if let Some(endpoint) = proxy {
        let (scheme, socket) = match endpoint.strip_prefix("socks5h://") {
            Some(value) => ("socks5h", value),
            None => ("http", endpoint.as_str()),
        };
        let address: std::net::SocketAddrV4 = socket.parse().map_err(|_| ProviderError::Unsupported)?;
        let ip = address.ip();
        if address.port() == 0 || ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() {
            return Err(ProviderError::Unsupported);
        }
        builder = builder.proxy(reqwest::Proxy::https(format!("{scheme}://{address}")).map_err(net_err)?).https_only(true);
    }
    builder
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(10)) // на установку соединения даём 10 секунд
        .read_timeout(Duration::from_secs(30)) // если данные не приходят 30 секунд подряд, сдаёмся
        // (общий таймаут на запрос не ставим: большой файл может честно качаться дольше)
        .build()
        .map_err(net_err)
}

/// Ошибка reqwest -> наша ошибка ProviderError::Network.
pub fn net_err(e: reqwest::Error) -> ProviderError {
    // Полный адрес в тексте ошибки содержит временные подписи и токены (`?track_authorization=...`,
    // `client_id=...`). В сообщение кладём только сервер и путь, без `?...`.
    let place = e.url().map(|u| format!(" ({}{})", u.origin().ascii_serialization(), u.path()));
    ProviderError::Network(format!("{}{}", e.without_url(), place.unwrap_or_default()))
}

/// Первые `max` символов строки (по символам, а не по байтам: иначе можно разрезать кириллицу).
pub fn short(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}
