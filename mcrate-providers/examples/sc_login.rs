//! Проверка входа в SoundCloud по токену без интерфейса: так видно, виноват движок или окно ввода.
//!
//! Токен берём из переменной окружения, а не из аргумента: аргументы остаются в истории консоли.
//!   PowerShell:  $env:SC_TOKEN = "значение oauth_token"; cargo run -p mcrate-providers --example sc_login
//! Токен не печатается и не сохраняется. В консоль идут только код ответа и путь запроса (см. `eprintln!` в провайдере).

use std::path::PathBuf;

use mcrate_providers::SoundCloudProvider;

// current_thread хватает примеру: он делает несколько запросов подряд
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let Ok(raw) = std::env::var("SC_TOKEN") else {
        eprintln!("Задайте переменную SC_TOKEN (значение oauth_token с сайта soundcloud.com).");
        std::process::exit(2);
    };
    // Те же настройки, что в приложении: файл с client_id в %APPDATA%\Mcrate.
    let dir = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Mcrate");
    let provider = match SoundCloudProvider::new() {
        Ok(p) => p.with_client_id_file(dir.join("soundcloud_client_id.txt")),
        Err(e) => {
            eprintln!("ОШИБКА: не создался клиент: {e}");
            std::process::exit(1);
        }
    };
    println!("вставлено символов: {}", raw.chars().count());
    match provider.login_with_token(&raw).await {
        Ok(me) => println!("вход принят: {}", me.name),
        Err(e) => {
            println!("вход НЕ принят: {e}");
            std::process::exit(1);
        }
    }
}
