//! Аккаунт YouTube Music: вход по cookie из браузера (окно ввода токена в настройках), как у SoundCloud.
//!
//! Cookie хранится только в хранилище паролей (`TokenStore`). Лайки и плейлисты сверяются общей сверкой (`likes_sync`).

use std::sync::Arc;

use mcrate_core::ProviderKind;
use mcrate_core::secrets::TokenStore;
use mcrate_providers::YoutubeMusicProvider;

use crate::account::{Account, AccountEvent, AccountState, Service};

use super::Controller;

impl Controller {
    /// Вошёл ли пользователь в YouTube Music и под каким именем.
    pub fn youtube_state(&self) -> &AccountState {
        self.yt_account.state()
    }

    /// Почему не удалось войти (для окна ввода).
    pub fn youtube_error(&self) -> Option<&str> {
        self.yt_account.error()
    }

    /// Предупреждение вне окна: cookie не сохранился или вход устарел.
    pub fn youtube_notice(&self) -> Option<&str> {
        self.yt_account.notice()
    }

    /// Окно ввода закрыли без входа: прежняя ошибка больше не нужна.
    pub fn youtube_dismiss_error(&mut self) {
        self.yt_account.clear_error();
    }

    /// Войти по заголовку `Cookie` с music.youtube.com. Проверка идёт в фоне, итог придёт в `tick`.
    pub fn youtube_sign_in(&mut self, raw_token: &str) {
        let Some(yt) = self.youtube.clone() else {
            self.yt_account.fail("YouTube Music сейчас недоступен: не создался сетевой клиент.");
            return;
        };
        if !self.yt_account.begin_sign_in() {
            return;
        }
        let (raw, tx) = (raw_token.to_owned(), self.yt_account_tx.clone());
        self.rt().spawn(async move {
            let result = yt.login_with_token(&raw).await;
            let storage_error = match (&result, yt.current_token()) {
                (Ok(_), Some(token)) => TokenStore::new().save(ProviderKind::YoutubeMusic, &token).err().map(|e| e.to_string()),
                _ => None,
            };
            let _ = tx.send(AccountEvent::SignIn { result, storage_error });
        });
    }

    /// Выйти: cookie забывается в приложении и удаляется из хранилища паролей.
    pub fn youtube_sign_out(&mut self) {
        if let Some(yt) = &self.youtube {
            yt.logout();
        }
        let storage_error = TokenStore::new().delete(ProviderKind::YoutubeMusic).err().map(|e| e.to_string());
        self.yt_account.sign_out(storage_error);
        self.forget_likes_sync(ProviderKind::YoutubeMusic);
    }

    /// Забирает ответы фоновых задач входа в YouTube Music.
    pub(super) fn poll_youtube_account(&mut self) {
        while let Ok(event) = self.yt_account_rx.try_recv() {
            if self.yt_account.apply(event) {
                // Сервис отказал в сохранённом cookie: перестаём его отправлять и стираем из хранилища.
                if let Some(yt) = &self.youtube {
                    yt.logout();
                }
                let _ = TokenStore::new().delete(ProviderKind::YoutubeMusic);
            }
        }
    }
}

/// Вход при запуске: если в хранилище паролей есть cookie, отдаём его провайдеру и в фоне узнаём имя аккаунта.
pub(super) fn restore_youtube_account(
    rt: &tokio::runtime::Runtime,
    youtube: Option<&Arc<YoutubeMusicProvider>>,
    tx: &std::sync::mpsc::Sender<AccountEvent>,
) -> Account {
    let none = || Account::new(Service::YoutubeMusic);
    let Some(yt) = youtube else { return none() };
    let Ok(Some(token)) = TokenStore::new().load(ProviderKind::YoutubeMusic) else { return none() };
    yt.set_token(Some(&token));
    if !yt.has_token() {
        return none(); // в хранилище лежит что-то непохожее на cookie
    }
    let (yt, tx) = (Arc::clone(yt), tx.clone());
    rt.spawn(async move {
        let _ = tx.send(AccountEvent::Name(yt.me().await));
    });
    Account::restored(Service::YoutubeMusic)
}
