//! Convert explicitly, declining any conversion that would replace characters.
//! The on-disk fingerprint always refers to the original encoded bytes.
use super::*;
use encoding_rs::*;
use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Latin1,
    Legacy(&'static Encoding),
}

use FileEncoding::*;

pub(super) const ENCODINGS: &[(&str, &str, FileEncoding)] = &[
    ("UTF-8", "utf8", Utf8),
    ("UTF-8 with BOM", "utf8bom", Utf8Bom),
    ("UTF-16 LE", "utf16le", Utf16Le),
    ("UTF-16 BE", "utf16be", Utf16Be),
    (
        "Western (Windows 1252)",
        "windows1252",
        Legacy(WINDOWS_1252),
    ),
    ("Western (ISO 8859-1)", "iso88591", Latin1),
    ("Western (ISO 8859-3)", "iso88593", Legacy(ISO_8859_3)),
    ("Western (ISO 8859-15)", "iso885915", Legacy(ISO_8859_15)),
    ("Western (Mac Roman)", "macroman", Legacy(MACINTOSH)),
    ("Arabic (Windows 1256)", "windows1256", Legacy(WINDOWS_1256)),
    ("Arabic (ISO 8859-6)", "iso88596", Legacy(ISO_8859_6)),
    ("Baltic (Windows 1257)", "windows1257", Legacy(WINDOWS_1257)),
    ("Baltic (ISO 8859-4)", "iso88594", Legacy(ISO_8859_4)),
    ("Baltic (ISO 8859-13)", "iso885913", Legacy(ISO_8859_13)),
    (
        "Central European (Windows 1250)",
        "windows1250",
        Legacy(WINDOWS_1250),
    ),
    (
        "Central European (ISO 8859-2)",
        "iso88592",
        Legacy(ISO_8859_2),
    ),
    ("Chinese Simplified (GBK)", "gbk", Legacy(GBK)),
    ("Chinese Simplified (GB18030)", "gb18030", Legacy(GB18030)),
    ("Chinese Traditional (Big5)", "big5", Legacy(BIG5)),
    (
        "Cyrillic (Windows 1251)",
        "windows1251",
        Legacy(WINDOWS_1251),
    ),
    ("Cyrillic (ISO 8859-5)", "iso88595", Legacy(ISO_8859_5)),
    ("Cyrillic (KOI8-R)", "koi8r", Legacy(KOI8_R)),
    ("Cyrillic (KOI8-U)", "koi8u", Legacy(KOI8_U)),
    ("Cyrillic (IBM 866)", "cp866", Legacy(IBM866)),
    ("Greek (Windows 1253)", "windows1253", Legacy(WINDOWS_1253)),
    ("Greek (ISO 8859-7)", "iso88597", Legacy(ISO_8859_7)),
    ("Hebrew (Windows 1255)", "windows1255", Legacy(WINDOWS_1255)),
    ("Hebrew (ISO 8859-8)", "iso88598", Legacy(ISO_8859_8)),
    ("Japanese (Shift JIS)", "shiftjis", Legacy(SHIFT_JIS)),
    ("Japanese (EUC-JP)", "eucjp", Legacy(EUC_JP)),
    ("Japanese (ISO 2022-JP)", "iso2022jp", Legacy(ISO_2022_JP)),
    ("Korean (EUC-KR)", "euckr", Legacy(EUC_KR)),
    ("Thai (Windows 874)", "windows874", Legacy(WINDOWS_874)),
    (
        "Turkish (Windows 1254)",
        "windows1254",
        Legacy(WINDOWS_1254),
    ),
    (
        "Vietnamese (Windows 1258)",
        "windows1258",
        Legacy(WINDOWS_1258),
    ),
];

impl FileEncoding {
    pub(super) fn label(self) -> &'static str {
        ENCODINGS
            .iter()
            .find(|e| e.2 == self)
            .map(|e| e.0)
            .unwrap_or("Unknown")
    }
}

pub(super) fn encoding_state_name(encoding: FileEncoding) -> &'static str {
    ENCODINGS
        .iter()
        .find(|e| e.2 == encoding)
        .map(|e| e.1)
        .unwrap_or("")
}

pub(super) fn encoding_from_state_name(name: &str) -> Option<FileEncoding> {
    if name.eq_ignore_ascii_case("latin1") {
        return Some(Latin1);
    }
    ENCODINGS
        .iter()
        .find(|e| e.1.eq_ignore_ascii_case(name))
        .map(|e| e.2)
}

pub(super) fn decode_file_text(bytes: &[u8]) -> Option<(String, FileEncoding)> {
    let encoding = if bytes.starts_with(&[0xff, 0xfe]) {
        Utf16Le
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        Utf16Be
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        Utf8Bom
    } else {
        Utf8
    };
    decode_file_text_as(bytes, encoding).map(|s| (s, encoding))
}

fn decode_file_text_as(bytes: &[u8], encoding: FileEncoding) -> Option<String> {
    match encoding {
        Utf8 | Utf8Bom => {
            std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
                .ok()
                .map(str::to_owned)
        }
        Utf16Le | Utf16Be => {
            let bom = if encoding == Utf16Le {
                [0xff, 0xfe]
            } else {
                [0xfe, 0xff]
            };
            let bytes = bytes.strip_prefix(&bom).unwrap_or(bytes);
            if bytes.len() % 2 != 0 {
                return None;
            }
            let decode = if encoding == Utf16Le {
                u16::from_le_bytes
            } else {
                u16::from_be_bytes
            };
            let units: Vec<_> = bytes
                .chunks_exact(2)
                .map(|pair| decode([pair[0], pair[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        Latin1 => Some(bytes.iter().map(|&b| char::from(b)).collect()),
        Legacy(codec) => codec
            .decode_without_bom_handling_and_without_replacement(bytes)
            .map(|s| s.into_owned()),
    }
}

pub(super) fn encode_file_text(
    content: &str,
    crlf: bool,
    encoding: FileEncoding,
) -> io::Result<Vec<u8>> {
    let text = if crlf {
        content.replace('\n', "\r\n")
    } else {
        content.to_string()
    };
    let fail = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Some characters cannot be saved as {}. Save with UTF-8 instead.",
                encoding.label()
            ),
        )
    };
    Ok(match encoding {
        Utf8 => text.into_bytes(),
        Utf8Bom => [vec![0xef, 0xbb, 0xbf], text.into_bytes()].concat(),
        Utf16Le => [
            vec![0xff, 0xfe],
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ]
        .concat(),
        Utf16Be => [
            vec![0xfe, 0xff],
            text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        ]
        .concat(),
        Latin1 => text
            .chars()
            .map(|ch| u8::try_from(ch as u32).map_err(|_| fail()))
            .collect::<Result<Vec<_>, _>>()?,
        Legacy(codec) => {
            let (encoded, _, errors) = codec.encode(&text);
            if errors || decode_file_text_as(&encoded, encoding).as_deref() != Some(text.as_str()) {
                return Err(fail());
            }
            encoded.into_owned()
        }
    })
}

impl EditorTab {
    pub(super) fn reopen_with(&mut self, encoding: FileEncoding) -> Result<(), String> {
        if self.dirty() {
            return Err("Save or revert changes before reopening with another encoding.".into());
        }
        let path = self
            .path
            .as_ref()
            .filter(|p| p.is_file())
            .ok_or("Select a saved file first.")?;
        if self.image.is_some() || self.diff_original.is_some() || self.webview_html.is_some() {
            return Err("Select a text file first.".into());
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let text = decode_file_text_as(&bytes, encoding)
            .filter(|s| !s.contains('\0'))
            .ok_or_else(|| {
                format!(
                    "Cannot decode this file as {} without data loss.",
                    encoding.label()
                )
            })?;
        self.crlf = text.contains("\r\n");
        self.content = text.replace("\r\n", "\n");
        self.history = history::History::default();
        self.saved.clone_from(&self.content);
        self.detected_indent = indentation::detect(&self.content);
        self.disk_fingerprint = Some(documents::fingerprint(&bytes));
        self.modified_time = fs::metadata(path).and_then(|m| m.modified()).ok();
        self.encoding = if encoding == Utf8 && bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            Utf8Bom
        } else {
            encoding
        };
        self.disk_format = (self.crlf, self.encoding);
        self.read_only = false;
        self.cursor_line = self.cursor_line.min(editor_line_count(&self.content) - 1);
        self.cursor_col = self.cursor_col.min(
            self.content
                .split('\n')
                .nth(self.cursor_line)
                .unwrap_or_default()
                .chars()
                .count(),
        );
        self.restore_position = true;
        self.extra_cursors.clear();
        self.extra_selections.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codecs_round_trip_without_replacement() {
        for (text, codec) in [
            ("£ café €", Legacy(WINDOWS_1252)),
            ("東京", Legacy(SHIFT_JIS)),
            ("Привет", Legacy(WINDOWS_1251)),
            ("你好", Legacy(GBK)),
            ("café", Latin1),
        ] {
            let bytes = encode_file_text(text, false, codec).unwrap();
            assert_eq!(decode_file_text_as(&bytes, codec).as_deref(), Some(text));
        }
        for &(_, key, codec) in ENCODINGS {
            assert_eq!(encoding_from_state_name(key), Some(codec));
            assert_eq!(encoding_state_name(codec), key);
        }
        assert!(encode_file_text("🦀", false, Legacy(WINDOWS_1252)).is_err());
        assert!(encode_file_text("€", false, Latin1).is_err());
        assert!(decode_file_text(&[255, 254, 0]).is_none());
        assert!(decode_file_text(&[255, 254, 0, 216]).is_none());
    }
    #[test]
    fn cannot_discard_changes_by_reopening_in_another_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("legacy.txt");
        fs::write(&file, b"caf\xe9").unwrap();
        let mut tab = EditorTab::file(file);
        assert!(tab.read_only);
        tab.reopen_with(Latin1).unwrap();
        assert!(tab.editable());
        assert_eq!(tab.content, "café");
        tab.content.push('!');
        assert!(tab.reopen_with(Latin1).is_err());
        assert_eq!(tab.content, "café!");
    }
}
