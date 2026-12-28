use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use thiserror::Error;

/// Why a key from the settings is refused. Never contains the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum KeyProblem {
    #[error("not in the expected form")]
    Format,
    /// Published in a standard, or obviously not random.
    #[error("not a secret")]
    NotSecret,
    #[error("valid for too long")]
    ValidTooLong,
    #[error("listed twice")]
    Repeated,
}

/// The private keys of the examples in RFC 8032 (tests 1 to 3) and RFC 8037, which uses the
/// first one too.
const PUBLISHED: [&str; 3] = [
    "nWGxne_9WmC6hEr0kuwsxERJxWl7MmkZcDusAxyuf2A",
    "TM0Imyj_ltqdtsNG7BFOD1uKMZ81q6Yk2oz27U-4pvs",
    "xaqN9D-fg3vttt0QvMdy3sWbThTUHbwlLhc46LgtEWc",
];

/// Reads 32 bytes in base64url without padding. There is one way to write them.
pub fn read_bytes(text: &str) -> Result<[u8; 32], KeyProblem> {
    let bytes = URL_SAFE_NO_PAD
        .decode(text)
        .map_err(|_| KeyProblem::Format)?;
    bytes.try_into().map_err(|_| KeyProblem::Format)
}

/// Reads a private key.
pub fn read_secret(text: &str) -> Result<[u8; 32], KeyProblem> {
    let key = read_bytes(text)?;
    let is_repeated = key.iter().all(|byte| *byte == key[0]);
    if is_repeated || PUBLISHED.contains(&text) {
        return Err(KeyProblem::NotSecret);
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_one_form() {
        let key = [7, 8].repeat(16);
        let text = URL_SAFE_NO_PAD.encode(&key);
        assert_eq!(read_secret(&text).unwrap().as_slice(), key);
        let mut last = text.clone().into_bytes();
        last[42] += 1;
        for wrong in [
            String::new(),
            format!("{text}="),
            format!(" {text}"),
            format!("{text}\n"),
            text[..42].to_owned(),
            URL_SAFE_NO_PAD.encode([7; 31]),
            URL_SAFE_NO_PAD.encode([7; 33]),
            // Other unused bits in the last character.
            String::from_utf8(last).unwrap(),
            "/".repeat(43),
        ] {
            assert_eq!(read_secret(&wrong), Err(KeyProblem::Format), "{wrong}");
        }
    }

    #[test]
    fn published_and_constant_keys_are_refused() {
        for text in PUBLISHED {
            assert!(read_bytes(text).is_ok(), "{text}");
            assert_eq!(read_secret(text), Err(KeyProblem::NotSecret));
        }
        for byte in [0, 1, 255] {
            let text = URL_SAFE_NO_PAD.encode([byte; 32]);
            assert_eq!(read_secret(&text), Err(KeyProblem::NotSecret));
        }
    }
}
