//! Вход в аккаунт сервиса (SoundCloud, YouTube Music): состояние для интерфейса и разбор ответов фоновых задач.
//! Здесь нет ни сети, ни окон: сеть и хранилище секретов живут в `Controller`, окна в `ui/settings`,
//! а тут только правила «что показывать после такого-то ответа», чтобы их можно было проверить тестами.

use mcrate_core::{ArtistInfo, ProviderError};

/// Вошёл ли пользователь в аккаунт.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum AccountState {
    #[default]
    SignedOut,
    /// Токен отправлен на проверку.
    Checking,
    /// Вход есть. Имя аккаунта известно не сразу: при запуске токен берётся из хранилища, а имя запрашивается в фоне.
    SignedIn { name: Option<String> },
}

/// Что пришло от фоновой задачи.
#[derive(Debug)]
pub enum AccountEvent {
    /// Итог входа по токену: аккаунт или причина отказа. `storage_error`: токен приняли, но сохранить не удалось.
    SignIn { result: Result<ArtistInfo, ProviderError>, storage_error: Option<String> },
    /// Имя аккаунта, запрошенное при запуске (токен взят из хранилища).
    Name(Result<ArtistInfo, ProviderError>),
}

/// Состояние входа вместе с сообщениями для пользователя.
#[derive(Debug)]
pub struct Account {
    /// Название сервиса для сообщений («SoundCloud»).
    service: Service,
    state: AccountState,
    /// Почему не удалось войти (показывается в окне ввода токена).
    error: Option<String>,
    /// Предупреждение вне окна (токен не сохранился, вход устарел).
    notice: Option<String>,
    /// Имя аккаунта ещё запрашивается: пока это так, интерфейс перерисовывается, чтобы показать его без движения мыши.
    waiting_name: bool,
}

/// Сервис, к которому относится вход: от него зависят тексты сообщений.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    SoundCloud,
    YoutubeMusic,
}

impl Service {
    /// Подсказка описывает способ подключения именно в Mcrate, а не вход на сайт сервиса.
    pub(crate) fn login_help(self) -> (&'static str, &'static str) {
        match self {
            Self::SoundCloud => (
                "Для синхронизации нужен токен доступа вашего аккаунта SoundCloud (access_token). Вставьте только его значение.\n\nclient_id, секрет приложения и код авторизации не подходят. Mcrate не обновляет токен автоматически.",
                "Токен доступа SoundCloud",
            ),
            Self::YoutubeMusic => (
                "Для поиска вход не нужен. Для лайков и плейлистов Mcrate использует Cookie веб-сеанса YouTube Music, а не вход через Google OAuth.\n\nCookie даёт доступ к аккаунту Google. Используйте только свой сеанс на доверенном устройстве. Не вводите пароль или код подтверждения.",
                "Cookie для music.youtube.com",
            ),
        }
    }

    /// Название для сообщений.
    pub fn name(self) -> &'static str {
        match self {
            Service::SoundCloud => "SoundCloud",
            Service::YoutubeMusic => "YouTube Music",
        }
    }
}

impl Default for Account {
    /// Аккаунт SoundCloud без входа.
    fn default() -> Self {
        Self::new(Service::SoundCloud)
    }
}

impl Account {
    /// Без входа.
    pub fn new(service: Service) -> Self {
        Self { service, state: AccountState::SignedOut, error: None, notice: None, waiting_name: false }
    }

    /// Токен нашёлся в хранилище при запуске: считаем, что вход есть, имя придёт позже.
    pub fn restored(service: Service) -> Self {
        Self { state: AccountState::SignedIn { name: None }, waiting_name: true, ..Self::new(service) }
    }

    pub fn state(&self) -> &AccountState {
        &self.state
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Нужна ли перерисовка, чтобы показать ответ фоновой задачи.
    pub fn is_busy(&self) -> bool {
        self.state == AccountState::Checking || self.waiting_name
    }

    /// Начало входа. `false`, если проверка уже идёт (второй раз не запускаем).
    pub fn begin_sign_in(&mut self) -> bool {
        if self.state == AccountState::Checking {
            return false;
        }
        self.state = AccountState::Checking;
        self.error = None;
        self.notice = None;
        true
    }

    /// Вход невозможен до запроса (например, не создался сетевой клиент).
    pub fn fail(&mut self, message: impl Into<String>) {
        self.state = AccountState::SignedOut;
        self.error = Some(message.into());
    }

    /// Выход. `storage_error`: токен из хранилища удалить не удалось.
    pub fn sign_out(&mut self, storage_error: Option<String>) {
        self.state = AccountState::SignedOut;
        self.error = None;
        self.waiting_name = false;
        self.notice = storage_error.map(|e| format!("Данные входа не удалось удалить из системного хранилища: {e}"));
    }

    /// Окно ввода закрыли: старая ошибка при следующем открытии не нужна.
    pub fn clear_error(&mut self) {
        self.error = None;
    }

    /// Применяет ответ фоновой задачи. `true` значит «токен из хранилища больше не нужен, удалите его»
    /// (сервис отказал в нём при запуске).
    pub fn apply(&mut self, event: AccountEvent) -> bool {
        match event {
            AccountEvent::SignIn { result: Ok(me), storage_error } => {
                self.state = AccountState::SignedIn { name: Some(me.name) };
                self.error = None;
                self.waiting_name = false;
                self.notice = storage_error
                    .map(|e| format!("Вход выполнен, но доступ не сохранился. При следующем запуске подключите аккаунт заново. ({e})"));
                false
            }
            AccountEvent::SignIn { result: Err(e), .. } => {
                self.state = AccountState::SignedOut;
                self.error = Some(sign_in_error_text(self.service, &e));
                false
            }
            AccountEvent::Name(result) => {
                self.waiting_name = false;
                // Ответ про имя интересен, только пока вход есть: за время запроса пользователь мог выйти или войти заново.
                if !matches!(self.state, AccountState::SignedIn { .. }) {
                    return false;
                }
                match result {
                    Ok(me) => {
                        self.state = AccountState::SignedIn { name: Some(me.name) };
                        false
                    }
                    Err(ProviderError::NotAuthorized) => {
                        self.state = AccountState::SignedOut;
                        self.notice =
                            Some(format!("Вход в {} устарел. Подключите аккаунт заново в разделе «Интеграции».", self.service.name()));
                        true
                    }
                    Err(_) => false, // нет сети и подобное: вход оставляем, имя покажем позже
                }
            }
        }
    }
}

/// Текст для окна ввода токена: что случилось и что делать.
pub fn sign_in_error_text(service: Service, error: &ProviderError) -> String {
    let name = service.name();
    match (error, service) {
        (ProviderError::NotAuthorized, Service::SoundCloud) => {
            "SoundCloud не принял токен. Проверьте срок действия и доступ к аккаунту. Нужен пользовательский access_token, а не client_id.".to_string()
        }
        (ProviderError::NotAuthorized, Service::YoutubeMusic) => {
            "YouTube Music не подтвердил сеанс. Cookie может быть неполным или устаревшим. Проверьте вход на music.youtube.com. Для поиска подключать аккаунт не нужно.".to_string()
        }
        (ProviderError::Network(_), _) => format!("Не удалось связаться с {name}. Проверьте соединение и повторите."),
        (ProviderError::UnexpectedResponse(_), _) => format!("{name} ответил неожиданно. Попробуйте ещё раз позже."),
        (other, _) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcrate_core::ProviderKind;

    fn me(name: &str) -> ArtistInfo {
        ArtistInfo {
            provider: ProviderKind::SoundCloud,
            id: "1".into(),
            name: name.into(),
            avatar_url: None,
            followers: None,
            track_count: None,
            details: Default::default(),
        }
    }

    fn signed_in(name: &str) -> Account {
        let mut a = Account::default();
        a.begin_sign_in();
        a.apply(AccountEvent::SignIn { result: Ok(me(name)), storage_error: None });
        a
    }

    #[test]
    fn starts_signed_out_and_idle() {
        let a = Account::default();
        assert_eq!(*a.state(), AccountState::SignedOut);
        assert!(!a.is_busy() && a.error().is_none() && a.notice().is_none());
    }

    #[test]
    fn successful_sign_in_shows_the_name() {
        let mut a = Account::default();
        assert!(a.begin_sign_in());
        assert!(a.is_busy());
        assert!(!a.begin_sign_in(), "пока идёт проверка, второй раз не запускаем");
        assert!(!a.apply(AccountEvent::SignIn { result: Ok(me("Я")), storage_error: None }));
        assert_eq!(*a.state(), AccountState::SignedIn { name: Some("Я".into()) });
        assert!(!a.is_busy() && a.error().is_none() && a.notice().is_none());
    }

    #[test]
    fn rejected_token_keeps_the_dialog_open_with_a_reason() {
        let mut a = Account::default();
        a.begin_sign_in();
        a.apply(AccountEvent::SignIn { result: Err(ProviderError::NotAuthorized), storage_error: None });
        assert_eq!(*a.state(), AccountState::SignedOut);
        assert!(a.error().unwrap().contains("не принял токен"));
        assert!(!a.is_busy());
        a.begin_sign_in();
        assert!(a.error().is_none(), "новая попытка стирает прежнюю ошибку");
        a.apply(AccountEvent::SignIn { result: Err(ProviderError::Network("x".into())), storage_error: None });
        assert!(a.error().unwrap().contains("связаться"));
    }

    #[test]
    fn the_error_text_never_repeats_service_details() {
        // В тексте для пользователя нет ни кода ответа, ни фрагмента тела: токен и чужие данные там оказаться не могут.
        let text = sign_in_error_text(Service::SoundCloud, &ProviderError::Network("код 500: secret-body".into()));
        assert!(!text.contains("secret-body") && !text.contains("500"));
        let text = sign_in_error_text(Service::SoundCloud, &ProviderError::UnexpectedResponse("secret-body".into()));
        assert!(!text.contains("secret-body"));
    }

    #[test]
    fn unsaved_token_is_reported_but_sign_in_stands() {
        let mut a = Account::default();
        a.begin_sign_in();
        a.apply(AccountEvent::SignIn { result: Ok(me("Я")), storage_error: Some("нет доступа".into()) });
        assert!(matches!(a.state(), AccountState::SignedIn { .. }));
        assert!(a.notice().unwrap().contains("не сохранился"));
    }

    #[test]
    fn restored_login_fetches_the_name_in_the_background() {
        let mut a = Account::restored(Service::SoundCloud);
        assert_eq!(*a.state(), AccountState::SignedIn { name: None });
        assert!(a.is_busy(), "пока имя запрашивается, перерисовываемся");
        assert!(!a.apply(AccountEvent::Name(Ok(me("Я")))));
        assert_eq!(*a.state(), AccountState::SignedIn { name: Some("Я".into()) });
        assert!(!a.is_busy());
    }

    #[test]
    fn offline_start_keeps_the_login() {
        let mut a = Account::restored(Service::SoundCloud);
        assert!(!a.apply(AccountEvent::Name(Err(ProviderError::Network("нет сети".into())))));
        assert_eq!(*a.state(), AccountState::SignedIn { name: None }, "нет сети: вход не теряем");
        assert!(!a.is_busy() && a.notice().is_none(), "и не крутим перерисовку вечно");
    }

    #[test]
    fn expired_token_signs_out_and_asks_to_delete_it() {
        let mut a = Account::restored(Service::SoundCloud);
        assert!(a.apply(AccountEvent::Name(Err(ProviderError::NotAuthorized))), "токен из хранилища надо удалить");
        assert_eq!(*a.state(), AccountState::SignedOut);
        assert!(a.notice().unwrap().contains("устарел"));
    }

    #[test]
    fn late_name_answer_does_not_undo_a_sign_out_or_a_new_sign_in() {
        let mut a = Account::restored(Service::SoundCloud);
        a.sign_out(None);
        assert!(!a.apply(AccountEvent::Name(Ok(me("Старый")))));
        assert_eq!(*a.state(), AccountState::SignedOut);

        let mut b = Account::restored(Service::SoundCloud);
        b.sign_out(None);
        b.begin_sign_in();
        assert!(!b.apply(AccountEvent::Name(Err(ProviderError::NotAuthorized))), "чужой устаревший ответ токен не трогает");
        assert_eq!(*b.state(), AccountState::Checking);
    }

    #[test]
    fn sign_out_clears_everything_and_reports_a_storage_failure() {
        let mut a = signed_in("Я");
        a.sign_out(None);
        assert_eq!(*a.state(), AccountState::SignedOut);
        assert!(a.error().is_none() && a.notice().is_none());
        a.sign_out(Some("отказано".into()));
        assert!(a.notice().unwrap().contains("не удалось удалить"));
        a.begin_sign_in();
        assert!(a.notice().is_none(), "новая попытка стирает прежнее предупреждение");
    }

    #[test]
    fn failing_before_the_request_shows_a_reason() {
        let mut a = Account::default();
        a.fail("SoundCloud сейчас недоступен.");
        assert_eq!(a.error(), Some("SoundCloud сейчас недоступен."));
        a.clear_error();
        assert!(a.error().is_none());
    }

    #[test]
    fn login_help_distinguishes_account_tokens_and_web_sessions() {
        let (sc, _) = Service::SoundCloud.login_help();
        assert!(sc.contains("access_token") && sc.contains("client_id"));
        let (yt, hint) = Service::YoutubeMusic.login_help();
        assert!(yt.contains("Cookie") && hint.contains("music.youtube.com"));
        assert!(yt.contains("Для поиска вход не нужен"));
    }

    #[test]
    fn texts_name_the_service_and_the_youtube_hint_is_about_cookies() {
        let yt = sign_in_error_text(Service::YoutubeMusic, &ProviderError::NotAuthorized);
        assert!(yt.contains("YouTube Music") && yt.contains("Cookie") && !yt.contains("oauth_token"));
        let net = sign_in_error_text(Service::YoutubeMusic, &ProviderError::Network("x".into()));
        assert!(net.contains("YouTube Music") && !net.contains("SoundCloud"));
        let mut a = Account::restored(Service::YoutubeMusic);
        a.apply(AccountEvent::Name(Err(ProviderError::NotAuthorized)));
        assert!(a.notice().unwrap().contains("YouTube Music"));
    }
}
