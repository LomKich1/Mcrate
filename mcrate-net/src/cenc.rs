//! Разбор CENC-метаданных из fMP4 init-сегмента и AES-CTR дешифровка.
//! Ключевая проверка: `schm.scheme_type` решает, идём ли в Widevine-ветку.
//! Только `cenc` (AES-CTR, полный sample) — наш путь. `cbcs`/`cens`/`cbc1` — отказ.

use crate::drm::{DrmError, DrmScheme};

/// Результат разбора `schm` из init-сегмента.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchmInfo {
    pub scheme: DrmScheme,
    /// Версия схемы (обычно 0x00010000).
    pub scheme_version: u32,
}

/// Найти box `schm` в байтах init-сегмента и разобрать `scheme_type`.
/// `schm` лежит внутри `sinf` в `stsd` sample entry.
/// Возвращает `None`, если `schm` не найден (поток не зашифрован CENC).
pub fn parse_schm(data: &[u8]) -> Option<SchmInfo> {
    // Ищем FourCC "schm" в байтах. Валидный schm: [size:4][b"schm"][version:1][flags:3][scheme_type:4][scheme_version:4]
    let needle = b"schm";
    let pos = data.windows(4).position(|w| w == needle)?;
    // После "schm" идут version(1) + flags(3) = 4 байта, затем scheme_type(4), scheme_version(4).
    let after = pos + 4;
    if data.len() < after + 12 {
        return None;
    }
    let scheme_type = std::str::from_utf8(&data[after + 4..after + 8]).ok()?;
    let scheme = DrmScheme::from_fourcc(scheme_type).ok()?;
    let version = u32::from_be_bytes([
        data[after + 8],
        data[after + 9],
        data[after + 10],
        data[after + 11],
    ]);
    Some(SchmInfo {
        scheme,
        scheme_version: version,
    })
}

/// Проверить, что поток — `cenc` (наш Widevine-путь).
/// `cbcs`/`cens`/`cbc1` возвращают `UnsupportedScheme`.
pub fn require_cenc(info: &SchmInfo) -> Result<(), DrmError> {
    info.scheme.require_widevine_cenc()
}

/// Расшифровать sample AES-CTR.
/// `key` — 16 байт content key, `iv` — 16 байт (или 8, дополняется нулями справа до 16).
/// `data` — зашифрованные байты sample; дешифровка на месте.
/// Это упрощённый путь для полного sample без sub-sample encryption (аудио).
pub fn decrypt_ctr_sample(key: &[u8; 16], iv: &[u8], data: &mut [u8]) -> Result<(), DrmError> {
    if key.len() != 16 {
        return Err(DrmError::MissingContentKey);
    }
    // IV для CENC: 8 или 16 байт. 8 байт дополняются нулями справа до 16.
    let mut full_iv = [0u8; 16];
    let copy_len = iv.len().min(16);
    full_iv[..copy_len].copy_from_slice(&iv[..copy_len]);

    // AES-CTR: счётчик = IV, инкремент на каждый 16-байтный блок.
    // Используем крейт `aes` + `ctr` (или ручной CTR через aes::Aes128).
    // Для прототипа — ручной CTR на aes::Aes128 (без новой зависимости ctr).
    use aes::cipher::{BlockCipherEncrypt, KeyInit};
    use aes::Aes128;

    let cipher = Aes128::new_from_slice(key).map_err(|_| DrmError::MissingContentKey)?;
    let mut counter = u128::from_be_bytes(full_iv);

    for chunk in data.chunks_mut(16) {
        let mut block = aes::Block::from(counter.to_be_bytes());
        cipher.encrypt_block(&mut block);
        for (b, k) in chunk.iter_mut().zip(block.iter()) {
            *b ^= *k;
        }
        counter = counter.wrapping_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Known-answer test: AES-128-CTR, key=00..00, iv=00..00, plaintext=00..00 (16 байт).
    /// Ожидаемый шифротекст = AES-128(key=0, block=counter=0) = 66e94bd4ef8a2c3b884cfa59ca342b2e.
    #[test]
    fn ctr_known_answer() {
        let key = [0u8; 16];
        let iv = [0u8; 16];
        let mut data = [0u8; 16];
        decrypt_ctr_sample(&key, &iv, &mut data).unwrap();
        let expected = [
            0x66, 0xe9, 0x4b, 0xd4, 0xef, 0x8a, 0x2c, 0x3b,
            0x88, 0x4c, 0xfa, 0x59, 0xca, 0x34, 0x2b, 0x2e,
        ];
        assert_eq!(data, expected);
    }

    #[test]
    fn parse_schm_finds_cenc() {
        // Минимальный фейковый schm: size(4) + "schm" + version/flags(4) + "cenc" + version(4)
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 20]); // size
        bytes.extend_from_slice(b"schm");
        bytes.extend_from_slice(&[0, 0, 0, 0]); // version + flags
        bytes.extend_from_slice(b"cenc");
        bytes.extend_from_slice(&[0, 1, 0, 0]); // scheme_version
        let info = parse_schm(&bytes).unwrap();
        assert_eq!(info.scheme, DrmScheme::Cenc);
    }

    #[test]
    fn parse_schm_rejects_cbcs_for_widevine() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&[0, 0, 0, 20]);
        bytes.extend_from_slice(b"schm");
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(b"cbcs");
        bytes.extend_from_slice(&[0, 1, 0, 0]);
        let info = parse_schm(&bytes).unwrap();
        assert_eq!(info.scheme, DrmScheme::Cbcs);
        assert!(require_cenc(&info).is_err());
    }
}