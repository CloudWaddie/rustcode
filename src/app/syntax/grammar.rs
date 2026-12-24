use super::*;
use std::{ops::ControlFlow, time::Duration};
use tree_sitter::{InputEdit, Language, ParseOptions, Parser, Point};

fn language(ext: &str) -> Option<Language> {
    Some(
        match ext {
            "rs" | "rust" => tree_sitter_rust::LANGUAGE,
            "py" | "pyi" | "pyw" | "python" => tree_sitter_python::LANGUAGE,
            "js" | "jsx" | "cjs" | "mjs" | "javascript" => tree_sitter_javascript::LANGUAGE,
            "ts" | "cts" | "mts" | "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            "tsx" => tree_sitter_typescript::LANGUAGE_TSX,
            "json" | "jsonc" | "jsonl" | "geojson" | "code-workspace" => tree_sitter_json::LANGUAGE,
            "css" | "scss" | "less" => tree_sitter_css::LANGUAGE,
            "html" | "htm" | "xml" | "svg" | "xhtml" | "vue" | "svelte" => {
                tree_sitter_html::LANGUAGE
            }
            "go" => tree_sitter_go::LANGUAGE,
            "java" => tree_sitter_java::LANGUAGE,
            "c" | "h" => tree_sitter_c::LANGUAGE,
            "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "c++" => tree_sitter_cpp::LANGUAGE,
            "sh" | "bash" | "zsh" | "shell" => tree_sitter_bash::LANGUAGE,
            "toml" => tree_sitter_toml_ng::LANGUAGE,
            "cs" | "csx" | "csharp" => tree_sitter_c_sharp::LANGUAGE,
            "php" | "phtml" => tree_sitter_php::LANGUAGE_PHP,
            "yaml" | "yml" => tree_sitter_yaml::LANGUAGE,
            "lua" => tree_sitter_lua::LANGUAGE,
            _ => return None,
        }
        .into(),
    )
}

pub(in crate::app) fn parse(source: &str, ext: &str, old: Option<&Tree>, started: Instant) -> Option<Tree> {
    let mut parser = Parser::new();
    parser.set_language(&language(ext)?).ok()?;
    // A pathological incomplete expression should never stall the UI.
    let mut progress = |_: &tree_sitter::ParseState| {
        if started.elapsed() > Duration::from_millis(120) {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let options = ParseOptions::new().progress_callback(&mut progress);
    parser.parse_with_options(
        &mut |byte, _| source.as_bytes().get(byte..).unwrap_or_default(),
        old,
        Some(options),
    )
}

fn point(text: &str, byte: usize) -> Point {
    let before = &text[..byte];
    Point::new(
        before.bytes().filter(|b| *b == b'\n').count(),
        before.rfind('\n').map_or(byte, |at| byte - at - 1),
    )
}

pub(super) fn edit(old: &str, new: &str) -> InputEdit {
    let prefix = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let start = old.floor_char_boundary(prefix);
    let tail = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = old.ceil_char_boundary(old.len() - tail);
    let new_end = new.len() - (old.len() - old_end);
    InputEdit {
        start_byte: start,
        old_end_byte: old_end,
        new_end_byte: new_end,
        start_position: point(old, start),
        old_end_position: point(old, old_end),
        new_end_position: point(new, new_end),
    }
}

fn block(kind: &str) -> bool {
    matches!(
        kind,
        "function_item"
            | "function_definition"
            | "method_definition"
            | "class_definition"
            | "function_declaration"
            | "class_declaration"
            | "method_declaration"
            | "constructor_declaration"
            | "if_statement"
            | "for_statement"
            | "while_statement"
            | "with_statement"
            | "try_statement"
            | "match_statement"
            | "impl_item"
            | "struct_item"
            | "enum_item"
            | "mod_item"
            | "interface_declaration"
            | "element"
            | "style_element"
            | "script_element"
            | "rule_set"
            | "mapping_pair"
            | "block_mapping_pair"
    )
}

/// Walk the concrete tree iteratively, including punctuation omitted by named
/// node queries. Stopping at literal nodes keeps their delimiters out of the
/// brace stack. Interpolated strings descend back into code at substitutions.
pub(super) fn paint(p: &mut Painter<'_>, ext: &str, tree: &Tree, offset: usize) {
    let mut cursor = tree.walk();
    let mut parents = Vec::new();
    loop {
        let node = cursor.node();
        let kind = node.kind();
        let parent = parents.last().copied().unwrap_or("");
        let grand = parents.iter().rev().nth(1).copied().unwrap_or("");
        let range = offset + node.start_byte()..offset + node.end_byte();
        let Some(word) = p.source.get(range.clone()) else {
            break;
        };
        let field = cursor.field_name().unwrap_or("");
        let mut descend = false;
        if !range.is_empty() {
            if block(kind) && node.start_position().row != node.end_position().row {
                p.scope(range.start, range.end);
            }
            use Role::*;
            let atom = match kind {
                "comment"
                | "line_comment"
                | "block_comment"
                | "documentation_comment"
                | "shebang"
                | "hash_bang_line" => Some(Comment),
                "string"
                    if matches!(
                        ext,
                        "json" | "jsonc" | "jsonl" | "geojson" | "code-workspace"
                    ) && field == "key" =>
                {
                    Some(StringKey)
                }
                "string"
                    if matches!(
                        ext,
                        "json" | "jsonc" | "jsonl" | "geojson" | "code-workspace" | "toml"
                    ) =>
                {
                    Some(String)
                }
                "string_literal"
                | "raw_string_literal"
                | "char_literal"
                | "character_literal"
                | "system_lib_string"
                | "raw_string"
                | "rune_literal"
                | "string_value"
                | "quoted_attribute_value"
                | "interpreted_string_literal"
                | "verbatim_string_literal"
                | "double_quote_scalar"
                | "single_quote_scalar"
                | "block_scalar"
                | "heredoc_body"
                | "ansi_c_string" => Some(String),
                "regex" | "regex_pattern" => Some(Regex),
                "color_value" => Some(Value),
                "integer_value" | "float_value" => Some(Number),
                "attribute_value" => Some(String),
                "raw_text" if matches!(parent, "script_element" | "style_element") => {
                    let ext = if parent == "style_element" {
                        "css"
                    } else {
                        "js"
                    };
                    if let Some(tree) = parse(word, ext, None, p.started) {
                        let outer = std::mem::take(&mut p.stack);
                        paint(p, ext, &tree, range.start);
                        p.stack = outer;
                    }
                    Some(Text)
                }
                _ => None,
            };
            if let Some(role) = atom {
                p.span(range, role);
            } else if node.child_count() > 0 {
                descend = true;
            } else if matches!(kind, "(" | ")" | "[" | "]" | "{" | "}") && word.len() == 1 {
                p.bracket(range.start, word.as_bytes()[0]);
            } else if word == "\u{24}{"
                && matches!(
                    parent,
                    "template_substitution" | "expansion" | "interpolation"
                )
            {
                p.span(range.start..range.start + 1, Constant);
                p.bracket(range.start + 1, b'{');
            } else if matches!(kind, "[[" | "]]") && matches!(ext, "sh" | "bash" | "zsh" | "shell")
            {
                for at in range {
                    p.bracket(at, word.as_bytes()[0]);
                }
            } else if kind == "string_start" && word.starts_with(['f', 'F', 'b', 'r', 'u']) {
                let prefix = word.find(['\'', '"']).unwrap_or(0);
                p.span(range.start..range.start + prefix, Declaration);
                p.span(range.start + prefix..range.end, String);
            } else {
                let token = Token {
                    kind,
                    word,
                    parent,
                    grand,
                    field,
                    named: node.is_named(),
                };
                let role = token.role(ext);
                p.span(range, role);
            }
        }
        if descend && cursor.goto_first_child() {
            parents.push(kind);
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            parents.pop();
        }
    }
}

struct Token<'a> {
    kind: &'a str,
    word: &'a str,
    parent: &'a str,
    grand: &'a str,
    field: &'a str,
    named: bool,
}

fn uppercase_constant(word: &str) -> bool {
    word.len() > 1
        && word.bytes().any(|c| c.is_ascii_uppercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

impl Token<'_> {
    fn role(&self, ext: &str) -> Role {
        use Role::*;
        let Self {
            kind,
            word,
            parent,
            grand,
            field,
            named,
        } = *self;
        if matches!(
            kind,
            "string_content"
                | "string_fragment"
                | "string_start"
                | "string_end"
                | "escape_interpolation"
                | "string_scalar"
                | "heredoc_content"
        ) || matches!(
            parent,
            "string" | "template_string" | "encapsed_string" | "interpolated_string_expression"
        ) && kind != "escape_sequence"
        {
            return String;
        }
        if matches!(
            kind,
            "escape_sequence" | "escape" | "escape_interpolation_sequence"
        ) {
            return Escape;
        }
        if parent == "predefined_type" || kind == "predefined_type" {
            return Type;
        }
        if matches!(
            kind,
            "integer"
                | "integer_literal"
                | "int_literal"
                | "float"
                | "float_literal"
                | "number"
                | "number_literal"
                | "decimal_integer_literal"
                | "decimal_floating_point_literal"
                | "hex_integer_literal"
                | "binary_integer_literal"
                | "octal_integer_literal"
                | "integer_scalar"
                | "float_scalar"
                | "imaginary_literal"
                | "int_scalar"
                | "real_literal"
                | "integer_constant"
        ) && word.as_bytes().first().is_some_and(u8::is_ascii_digit)
        {
            return Number;
        }
        if matches!(ext, "css" | "less" | "scss") {
            return match kind {
                "tag_name" | "class_name" | "id_name" | "identifier" | "universal_selector"
                | "." | "#" | "pseudo_class" | "pseudo_element" => Selector,
                ":" if parent.contains("selector") => Selector,
                "property_name" | "feature_name" => Property,
                "plain_value" if word.starts_with("--") => Property,
                "plain_value" | "important" => Value,
                "function_name" => Builtin,
                "at_keyword" | "@media" | "@import" | "@keyframes" => Control,
                _ => Operator,
            };
        }
        if matches!(
            ext,
            "html" | "htm" | "xml" | "svg" | "xhtml" | "vue" | "svelte"
        ) {
            return match kind {
                "tag_name" | "doctype" | "erroneous_end_tag_name" => Tag,
                "attribute_name" => Attribute,
                "entity" => Declaration,
                "text" => Text,
                _ => TagDelimiter,
            };
        }
        if matches!(ext, "yaml" | "yml" | "toml") {
            return match kind {
                "bare_key" | "quoted_key" => Property,
                "boolean" | "boolean_scalar" | "null_scalar" => Keyword,
                "local_date" | "local_time" | "local_date_time" | "offset_date_time" => Number,
                "anchor_name" | "alias_name" => Type,
                _ => Text,
            };
        }
        if matches!(ext, "sh" | "bash" | "zsh" | "shell") {
            return match kind {
                "word" if parent == "command_name" => Builtin,
                "word" if word.starts_with('-') => Keyword,
                "variable_name" | "special_variable_name" => Variable,
                "function" | "local" | "declare" => Declaration,
                "then" | "do" | "fi" | "if" | "case" | "esac" | "for" | "in" | "done" | "else"
                | "elif" | "while" | "until" | "select" | "return" => Control,
                "$" | "string_special" => Constant,
                _ => Text,
            };
        }
        if matches!(
            parent,
            "jsx_opening_element" | "jsx_closing_element" | "jsx_self_closing_element"
        ) {
            return if kind == "identifier" {
                Tag
            } else {
                TagDelimiter
            };
        }
        if parent == "jsx_attribute" && kind == "property_identifier" {
            return Attribute;
        }
        if matches!(kind, "jsx_text" | "text") {
            return Text;
        }
        if matches!(
            kind,
            "true"
                | "false"
                | "none"
                | "nil"
                | "null"
                | "null_literal"
                | "boolean_literal"
                | "undefined"
                | "this"
                | "super"
        ) {
            return if parent == "literal_type" {
                Type
            } else if kind == "this" {
                Constant
            } else {
                Keyword
            };
        }
        if matches!(ext, "rs" | "rust") {
            match kind {
                "primitive_type" | "crate" | "as" | "in" | "ref" | "extern" | "where" | "dyn" => {
                    return Declaration;
                }
                "self" => return Constant,
                "mutable_specifier" | "pub" | "mut" | "unsafe" => return Keyword,
                "identifier"
                | "field_identifier"
                | "type_identifier"
                | "shorthand_field_identifier" => {
                    if word == "Self" || uppercase_constant(word) {
                        return Constant;
                    }
                    if parent == "attribute" {
                        return Property;
                    }
                    if kind == "type_identifier"
                        || word.starts_with(char::is_uppercase)
                        || matches!(
                            parent,
                            "use_list" | "lifetime" | "scoped_identifier" | "use_as_clause"
                        ) && (field != "name"
                            || parent == "scoped_identifier"
                                && matches!(
                                    grand,
                                    "scoped_identifier" | "scoped_use_list" | "use_declaration"
                                ))
                    {
                        return Type;
                    }
                    if (parent == "scoped_identifier"
                        && grand == "call_expression"
                        && field == "name")
                        || parent == "macro_invocation"
                        || parent == "function_item" && field == "name"
                        || field == "function"
                        || field == "field" && grand == "call_expression"
                    {
                        return Function;
                    }
                    return Variable;
                }
                "!" if parent == "macro_invocation" => return Function,
                _ => {}
            }
        }
        if matches!(ext, "py" | "python" | "pyw" | "pyi") {
            match kind {
                "as" | "with" | "in" | "from" | "import" | "pass" | "raise" | "except" | "elif"
                | "lambda" | "del" | "global" | "nonlocal" => return Control,
                "and" | "or" | "not" | "is" => return Keyword,
                "@" => return Function,
                "identifier" => {
                    if parent == "decorator" {
                        return Function;
                    }
                    if parent == "class_definition" && field == "name" || parent == "type" {
                        return Type;
                    }
                    if (parent == "function_definition" && field == "name")
                        || matches!(
                            word,
                            "print"
                                | "len"
                                | "enumerate"
                                | "zip"
                                | "list"
                                | "map"
                                | "sum"
                                | "any"
                                | "all"
                                | "bool"
                                | "dict"
                                | "min"
                                | "max"
                                | "float"
                                | "range"
                                | "set"
                                | "str"
                                | "int"
                                | "open"
                                | "next"
                                | "sorted"
                                | "filter"
                                | "abs"
                                | "isinstance"
                                | "getattr"
                                | "setattr"
                                | "hasattr"
                                | "input"
                                | "type"
                                | "tuple"
                                | "iter"
                                | "object"
                                | "bytes"
                                | "super"
                                | "round"
                                | "repr"
                        ) && field == "function"
                    {
                        return Builtin;
                    }
                    if word == "self" && parent == "attribute" {
                        return Constant;
                    }
                    if parent == "keyword_argument" && field == "name" {
                        return Parameter;
                    }
                    return Variable;
                }
                _ => {}
            }
        }
        if matches!(
            ext,
            "js" | "ts"
                | "tsx"
                | "jsx"
                | "cjs"
                | "mjs"
                | "cts"
                | "mts"
                | "javascript"
                | "typescript"
        ) {
            match kind {
                "type" if parent == "import_statement" || parent == "export_statement" => {
                    return Control;
                }
                "import" | "export" | "from" | "as" | "of" | "in" => return Control,
                "async" | "new" | "readonly" | "private" | "public" | "protected" | "static"
                | "get" | "set" | "typeof" | "instanceof" | "delete" | "void" | "abstract"
                | "declare" | "override" | "keyof" | "extends" | "implements" => return Keyword,
                "=>" => return Declaration,
                "property_identifier"
                    if matches!(
                        parent,
                        "property_signature" | "public_field_definition" | "pair"
                    ) =>
                {
                    return Parameter;
                }
                "identifier"
                | "property_identifier"
                | "shorthand_property_identifier_pattern"
                | "shorthand_property_identifier" => {
                    if field == "name" && parent == "class_declaration" {
                        return Type;
                    }
                    if field == "name"
                        && matches!(
                            parent,
                            "function_declaration"
                                | "function_expression"
                                | "method_definition"
                                | "generator_function_declaration"
                                | "method_signature"
                        )
                        || field == "function"
                        || field == "constructor"
                        || field == "property" && grand == "call_expression"
                    {
                        return Function;
                    }
                    if matches!(
                        parent,
                        "required_parameter" | "optional_parameter" | "formal_parameters"
                    ) || field == "parameter"
                        || parent == "object_pattern"
                            && matches!(grand, "required_parameter" | "formal_parameters")
                    {
                        return Parameter;
                    }
                    if uppercase_constant(word)
                        || parent == "array_pattern"
                        || kind == "shorthand_property_identifier_pattern"
                    {
                        return Constant;
                    }
                    return Variable;
                }
                _ => {}
            }
        }
        if matches!(
            ext,
            "c" | "cpp" | "cc" | "hpp" | "h" | "hh" | "hxx" | "cxx" | "c++"
        ) {
            match kind {
                "primitive_type" | "public" | "private" | "protected" | "typename" | "template"
                | "namespace" | "using" | "auto" => return Declaration,
                "const" | "explicit" | "static" | "volatile" | "virtual" | "inline" | "new"
                | "delete" | "constexpr" | "override" => return Keyword,
                _ if word.starts_with('#') => return Control,
                _ if parent == "preproc_def" && field == "name" => return Keyword,
                "preproc_arg" if word.starts_with(char::is_numeric) => return Number,
                _ => {}
            }
        }
        if ext == "java" || ext == "cs" || ext == "csx" || ext == "csharp" {
            match kind {
                "import" | "using" => return Declaration,
                "class" | "interface" | "public" | "private" | "protected" | "final" | "static"
                | "new" | "abstract" | "virtual" | "override" | "extends" | "implements" => {
                    return Keyword;
                }
                "type_identifier" if word != "String" => return Variable,
                "void_type" | "void" => return Type,
                _ => {}
            }
        }
        if ext == "go" {
            match kind {
                "go" | "import" | "defer" | "range" | "select" | "fallthrough" => return Control,
                "type_identifier" | "package_identifier" => return Type,
                _ => {}
            }
        }
        match kind {
            "if" | "else" | "elseif" | "elif" | "while" | "for" | "foreach" | "do" | "return"
            | "break" | "continue" | "try" | "catch" | "finally" | "throw" | "yield" | "await"
            | "switch" | "case" | "default" | "match" | "loop" | "goto" | "then" | "end"
            | "repeat" | "until" => Control,
            "type_identifier" | "namespace_identifier" | "primitive_type" | "builtin_type" => Type,
            "identifier" | "field_identifier" | "name" | "variable" | "property_identifier" => {
                if field == "name"
                    && matches!(
                        parent,
                        "class_declaration"
                            | "struct_declaration"
                            | "enum_declaration"
                            | "interface_declaration"
                    )
                {
                    Type
                } else if field == "function"
                    || field == "name"
                        && matches!(
                            parent,
                            "function_declaration"
                                | "constructor_declaration"
                                | "method_declaration"
                                | "method_invocation"
                                | "local_function_statement"
                        )
                    || parent == "function_declarator"
                    || parent == "field_initializer" && kind == "field_identifier"
                    || grand == "call_expression" && kind == "field_identifier"
                {
                    Function
                } else if matches!(
                    parent,
                    "formal_parameter" | "parameter_declaration" | "parameter"
                ) && field != "type"
                {
                    Parameter
                } else if uppercase_constant(word) {
                    Constant
                } else {
                    Variable
                }
            }
            "fn" | "let" | "const" | "type" | "function" | "def" | "class" | "struct" | "trait"
            | "impl" | "enum" | "use" | "mod" | "var" | "func" | "package" | "interface"
            | "static" | "typedef" | "union" | "local" => Declaration,
            _ if !named && word.starts_with(char::is_alphabetic) => Keyword,
            _ => Operator,
        }
    }
}

pub(super) fn sql(p: &mut Painter<'_>) {
    use std::sync::LazyLock;
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?is)--[^\n]*|/\*.*?\*/|'(?:''|[^'])*'|"(?:""|[^"])*"|\b\d+(?:\.\d+)?\b|\b[a-z_]\w*\b|[(){}\[\]]"#).unwrap()
    });
    for m in RE.find_iter(p.source) {
        let word = m.as_str();
        let role = match word.as_bytes()[0] {
            b'-' | b'/' => Role::Comment,
            b'\'' | b'"' => Role::String,
            b'0'..=b'9' => Role::Number,
            c @ (b'(' | b')' | b'{' | b'}' | b'[' | b']') => {
                p.bracket(m.start(), c);
                continue;
            }
            _ => match word.to_ascii_lowercase().as_str() {
                "select" | "from" | "where" | "join" | "left" | "outer" | "right" | "inner"
                | "insert" | "into" | "values" | "update" | "set" | "on" | "or" | "not" | "in"
                | "and" | "as" | "order" | "by" | "asc" | "desc" | "group" | "having" | "limit"
                | "offset" | "delete" | "create" | "drop" | "alter" | "table" | "index"
                | "distinct" | "union" | "all" | "null" | "is" | "case" | "when" | "then"
                | "else" | "end" | "begin" | "transaction" | "commit" | "rollback" | "primary"
                | "key" | "constraint" | "references" => Role::Keyword,
                "count" | "max" | "min" | "sum" | "avg" | "coalesce" | "length" | "cast" => {
                    Role::Function
                }
                _ => Role::Variable,
            },
        };
        p.span(m.range(), role);
    }
}
