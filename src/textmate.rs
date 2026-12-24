//! TextMate language contributions and incremental, off-thread tokenization.
//! Grammars from extensions and trusted workspaces use the same scope stack
//! as bundled grammars. The editor keeps all offsets in UTF-8 bytes.
mod configuration;
pub use configuration::{Configuration, Indent};
mod document;
mod grammar;
mod languages;
pub use languages::{LANGUAGES, mode_extension, mode_id, syntax_key};
mod registry;
pub use document::{Attributes, Document, Inspected, Report, install_wake};
use grammar::TextMateGrammar;
pub use registry::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_tokenizes_tmlanguage_json() {
        let json = r##"{
            "scopeName": "source.demo",
            "fileTypes": ["demo"],
            "patterns": [
                { "include": "#comments" },
                { "name": "keyword.control.demo", "match": "\\b(if|else|return)\\b" },
                { "name": "constant.numeric.demo", "match": "\\b[0-9]+\\b" },
                { "name": "string.quoted.double.demo", "begin": "\"", "end": "\"" }
            ],
            "repository": {
                "comments": {
                    "name": "comment.line.double-slash.demo",
                    "match": "//.*$"
                }
            }
        }"##;
        let g = TextMateGrammar::from_json(json).expect("parse grammar");
        let tokens = g.tokenize_line("if x == 42 return \"ok\" // done");
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("keyword.control"))
        );
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("constant.numeric"))
        );
        assert!(
            tokens
                .iter()
                .any(|(_, _, s)| s.starts_with("string.quoted"))
        );
        assert!(tokens.iter().any(|(_, _, s)| s.starts_with("comment.line")));
    }
}
