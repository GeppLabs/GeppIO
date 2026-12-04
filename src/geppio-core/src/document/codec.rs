//! Disk bytes ↔ document text.
//!
//! A document is UTF-8 decoded strictly (`TextDecoder('utf-8', { fatal: true, ignoreBOM:
//! true })` after stripping one leading byte-order mark, which is remembered and written
//! back). The whole file, mark included, is at most [`DOCUMENT_LIMIT`] bytes. Text holding a
//! C0 control other than tab, LF and CR, or DEL, is binary data and refused; C1 controls,
//! U+FEFF after the first mark and every other scalar value are text.
use super::DOCUMENT_LIMIT;

/// The UTF-8 byte-order mark.
pub const BOM: [u8; 3] = [0xef, 0xbb, 0xbf];

/// A document operation's refusal, with its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DocumentError {
    Invalid,
    Stale,
    Busy,
    Unsupported,
    Oversized,
    Limit,
    Unavailable,
    Conflict,
    Write,
    Unconfirmed,
}

impl DocumentError {
    pub const ALL: [Self; 10] = [
        Self::Invalid,
        Self::Stale,
        Self::Busy,
        Self::Unsupported,
        Self::Oversized,
        Self::Limit,
        Self::Unavailable,
        Self::Conflict,
        Self::Write,
        Self::Unconfirmed,
    ];

    /// The stable code (`'invalid'`, `'stale'`, …).
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Stale => "stale",
            Self::Busy => "busy",
            Self::Unsupported => "unsupported",
            Self::Oversized => "oversized",
            Self::Limit => "limit",
            Self::Unavailable => "unavailable",
            Self::Conflict => "conflict",
            Self::Write => "write",
            Self::Unconfirmed => "unconfirmed",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    /// The message shown for this refusal (pt-BR, exact).
    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => "Solicitação de documento inválida.",
            Self::Stale => "Autorização expirada. Verifique o arquivo antes de retomar a edição.",
            Self::Busy => "Aguarde a operação de arquivo em andamento.",
            Self::Unsupported => {
                "Arquivo não suportado. Selecione texto UTF-8 válido, sem dados binários, links ou caminhos especiais."
            }
            Self::Oversized => "O arquivo excede o limite de 1 MiB.",
            Self::Limit => {
                "Limite de 8 arquivos abertos ou 8 MiB de conteúdo. Feche uma aba antes de abrir outro arquivo."
            }
            Self::Unavailable => "Arquivo indisponível. O rascunho foi mantido.",
            Self::Conflict => {
                "O arquivo ou seu destino mudou no disco. O rascunho foi mantido. Você pode copiá-lo antes de usar Recarregar do disco."
            }
            Self::Write => {
                "A gravação foi recusada antes de substituir o arquivo. Verifique as permissões. O rascunho foi mantido."
            }
            Self::Unconfirmed => {
                "Não foi possível confirmar o conteúdo final no disco. O rascunho foi mantido. Copie o texto que deseja guardar antes de usar Recarregar do disco."
            }
        }
    }
}

impl std::fmt::Display for DocumentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for DocumentError {}

/// A decoded document: the exact text (every EOL as on disk) and whether a mark preceded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    pub bom: bool,
}

/// Whether `text` is document text: no C0 control except tab, LF and CR, and no DEL.
pub fn supported_text(text: &str) -> bool {
    // Every byte below 0x80 is a whole ASCII character in UTF-8.
    !text
        .bytes()
        .any(|b| (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r')) || b == 0x7f)
}

/// Bytes `text` takes on disk.
pub fn encoded_len(text: &str, bom: bool) -> usize {
    text.len() + if bom { BOM.len() } else { 0 }
}

/// Reads a document from its bytes: the size first, then strict UTF-8, then the text rules.
pub fn decode(bytes: &[u8]) -> Result<Decoded, DocumentError> {
    if bytes.len() > DOCUMENT_LIMIT {
        return Err(DocumentError::Oversized);
    }
    let bom = bytes.starts_with(&BOM);
    let body = if bom { &bytes[BOM.len()..] } else { bytes };
    let text = std::str::from_utf8(body).map_err(|_| DocumentError::Unsupported)?;
    check(text, bom)?;
    Ok(Decoded {
        text: text.to_owned(),
        bom,
    })
}

/// The bytes a save writes: the mark when the document had one, then the exact text.
pub fn encode(text: &str, bom: bool) -> Result<Vec<u8>, DocumentError> {
    check(text, bom)?;
    let mut bytes = Vec::with_capacity(encoded_len(text, bom));
    if bom {
        bytes.extend_from_slice(&BOM);
    }
    bytes.extend_from_slice(text.as_bytes());
    Ok(bytes)
}

fn check(text: &str, bom: bool) -> Result<(), DocumentError> {
    if !supported_text(text) {
        return Err(DocumentError::Unsupported);
    }
    if encoded_len(text, bom) > DOCUMENT_LIMIT {
        return Err(DocumentError::Oversized);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_controls_and_limits() {
        let d = decode(b"\xef\xbb\xbfol\xc3\xa1\r\nx").unwrap();
        assert_eq!((d.text.as_str(), d.bom), ("olá\r\nx", true));
        // A second mark is text.
        assert_eq!(
            decode(b"\xef\xbb\xbf\xef\xbb\xbf").unwrap().text,
            "\u{feff}"
        );
        assert_eq!(decode(b"\xef\xbb").unwrap_err(), DocumentError::Unsupported);
        assert_eq!(decode(b"a\0b").unwrap_err(), DocumentError::Unsupported);
        assert_eq!(decode(b"\x7f").unwrap_err(), DocumentError::Unsupported);
        assert!(decode("\u{85}\t".as_bytes()).is_ok());
        assert_eq!(
            decode(b"\xed\xa0\x80").unwrap_err(),
            DocumentError::Unsupported
        );
        let full = vec![b'x'; DOCUMENT_LIMIT];
        assert!(decode(&full).is_ok());
        assert_eq!(
            decode(&[full.as_slice(), b"x"].concat()).unwrap_err(),
            DocumentError::Oversized
        );
        let text = "x".repeat(DOCUMENT_LIMIT - 3);
        assert_eq!(encode(&text, true).unwrap().len(), DOCUMENT_LIMIT);
        assert_eq!(
            encode(&format!("{text}x"), true).unwrap_err(),
            DocumentError::Oversized
        );
        // Binary data is refused before the size.
        assert_eq!(
            encode(&format!("{text}\0x"), true).unwrap_err(),
            DocumentError::Unsupported
        );
        assert_eq!(
            DocumentError::parse("limit").map(DocumentError::code),
            Some("limit")
        );
    }
}
