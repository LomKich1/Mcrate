//! Типы и проверки DRM-потоков.
//!
//! Здесь описываем сигналы DRM и проверяем фактическую ISO BMFF-схему. Само наличие
//! `ctr-encrypted-hls` ещё не доказывает `cenc`: решающим источником остаётся `schm`.

use std::fmt;

/// Тип потока, выбранный провайдером.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrmType {
    /// Обычный HLS или progressive: DRM-путь вообще не запускается.
    Plain,
    /// Кандидат на Widevine. Перед дешифровкой всё равно нужна проверка `schm`.
    Widevine,
    /// SoundCloud CBC-вариант, который текущий Windows-плеер не поддерживает.
    FairPlayUnsupported,
}

impl DrmType {
    /// Безопасная короткая метка для debug-лога.
    pub const fn as_log_label(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Widevine => "widevine",
            Self::FairPlayUnsupported => "fairplay_unsupported",
        }
    }
}

/// Значение `scheme_type` из ISO BMFF-бокса `schm`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrmScheme {
    /// AES-CTR без pattern encryption.
    Cenc,
    /// AES-CBC с pattern encryption.
    Cbcs,
    /// AES-CTR с pattern encryption.
    Cens,
    /// AES-CBC без pattern encryption.
    Cbc1,
}

impl DrmScheme {
    /// Разбирает FourCC из `schm`. Неизвестные схемы отклоняются, а не угадываются.
    pub fn from_fourcc(value: &str) -> Result<Self, DrmError> {
        match value {
            "cenc" => Ok(Self::Cenc),
            "cbcs" => Ok(Self::Cbcs),
            "cens" => Ok(Self::Cens),
            "cbc1" => Ok(Self::Cbc1),
            other => Err(DrmError::UnknownScheme(other.to_string())),
        }
    }

    pub fn require_widevine_cenc(self) -> Result<(), DrmError> {
        if self == Self::Cenc {
            Ok(())
        } else {
            Err(DrmError::UnsupportedScheme(self))
        }
    }
}


/// Ошибки разбора и подготовки DRM-потока.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DrmError {
    /// `schm` содержит неизвестный FourCC.
    UnknownScheme(String),
    /// Схема известна, но не поддерживается текущей Widevine/CENC-веткой.
    UnsupportedScheme(DrmScheme),
    /// В MP4 init segment или HLS-сигнализации не нашлось PSSH.
    MissingPssh,
    /// PSSH присутствует, но имеет некорректную структуру.
    InvalidPssh,
    /// Для потока не удалось получить авторизованный license endpoint.
    MissingLicenseEndpoint,
    /// Лицензирующий сервер вернул отказ; HTTP-тело намеренно не сохраняется.
    LicenseRejected { status: u16 },
    /// Сетевая ошибка при запросе лицензии (или отказ с текстом причины).
    LicenseRequestFailed { status: u16, reason: String },
    /// Из принятой лицензии не удалось получить content key.
    NoContentKeys,
    /// Для sample нет ключа с нужным KID.
    MissingContentKey,
    /// `.wvd` отсутствует, недоступен или имеет неверную структуру.
    InvalidDeviceFile,
    /// Устройство не соответствует ожидаемому уровню безопасности.
    UnsupportedSecurityLevel,
}

impl fmt::Display for DrmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownScheme(value) => write!(f, "неизвестная схема шифрования: {value}"),
            Self::UnsupportedScheme(DrmScheme::Cbcs) => f.write_str("схема cbcs не поддерживается в CTR-пути"),
            Self::UnsupportedScheme(DrmScheme::Cenc) => f.write_str("неожиданная схема cenc"),
            Self::UnsupportedScheme(DrmScheme::Cens) => f.write_str("схема cens пока не поддерживается"),
            Self::UnsupportedScheme(DrmScheme::Cbc1) => f.write_str("схема cbc1 пока не поддерживается"),
            Self::MissingPssh => f.write_str("в потоке отсутствуют Widevine initialization data (PSSH)"),
            Self::InvalidPssh => f.write_str("некорректные Widevine initialization data (PSSH)"),
            Self::MissingLicenseEndpoint => f.write_str("не найден подтверждённый license endpoint"),
            Self::LicenseRejected { status } => write!(f, "сервер отклонил DRM-лицензию (HTTP {status})"),
            Self::LicenseRequestFailed { status, reason } => {
                if *status == 0 {
                    write!(f, "сетевая ошибка license-запроса: {reason}")
                } else {
                    write!(f, "сервер отклонил license-запрос (HTTP {status}): {reason}")
                }
            }
            Self::NoContentKeys => f.write_str("лицензия не содержит content keys"),
            Self::MissingContentKey => f.write_str("в лицензии нет ключа для этого KID"),
            Self::InvalidDeviceFile => f.write_str("файл Widevine .wvd не удалось прочитать"),
            Self::UnsupportedSecurityLevel => f.write_str("для этого потока требуется Widevine L3"),
        }
    }
}

impl std::error::Error for DrmError {}

#[cfg(test)]
mod tests {
    use super::{DrmError, DrmScheme, DrmType};

    #[test]
    fn parses_iso_bmff_scheme_fourccs() {
        assert_eq!(DrmScheme::from_fourcc("cenc"), Ok(DrmScheme::Cenc));
        assert_eq!(DrmScheme::from_fourcc("cbcs"), Ok(DrmScheme::Cbcs));
        assert_eq!(DrmScheme::from_fourcc("cens"), Ok(DrmScheme::Cens));
        assert_eq!(DrmScheme::from_fourcc("cbc1"), Ok(DrmScheme::Cbc1));
        assert_eq!(DrmScheme::from_fourcc("xxxx"), Err(DrmError::UnknownScheme("xxxx".into())));
    }

    #[test]
    fn widevine_ctr_path_rejects_cbcs_and_other_schemes() {
        assert_eq!(DrmScheme::Cenc.require_widevine_cenc(), Ok(()));
        assert_eq!(DrmScheme::Cbcs.require_widevine_cenc(), Err(DrmError::UnsupportedScheme(DrmScheme::Cbcs)));
        assert_eq!(DrmScheme::Cens.require_widevine_cenc(), Err(DrmError::UnsupportedScheme(DrmScheme::Cens)));
        assert_eq!(DrmScheme::Cbc1.require_widevine_cenc(), Err(DrmError::UnsupportedScheme(DrmScheme::Cbc1)));
    }

    #[test]
    fn drm_log_labels_are_safe_and_stable() {
        assert_eq!(DrmType::Plain.as_log_label(), "plain");
        assert_eq!(DrmType::Widevine.as_log_label(), "widevine");
        assert_eq!(DrmType::FairPlayUnsupported.as_log_label(), "fairplay_unsupported");
    }
}
