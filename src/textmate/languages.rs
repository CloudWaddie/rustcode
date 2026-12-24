//! One language table for the mode picker, extension API, icons and editor.
//! The first extension is also the syntax key for a manually selected mode.
use std::path::Path;
macro_rules! languages {
    ($($name:literal, $id:literal, $ext:literal $(| $other:literal)*;)+) => {
        pub const LANGUAGES: &[(&str, &str)] = &[$(($name, $id)),+];
        pub fn mode_extension(id: &str) -> &str {
            match id {$($id => $ext,)+ _ => id}
        }
        pub fn builtin_id(ext: &str) -> Option<&'static str> {
            match ext {$($ext $(| $other)* => Some($id),)+ _ => None}
        }
    }
}

languages! {
    "Agent", "chatagent", "agent.md" | "chatmode.md";
    "Batch", "bat", "bat" | "cmd";
    "BibTeX", "bibtex", "bib";
    "Binary", "code-text-binary", "code-text-binary";
    "C", "c", "c" | "i";
    "C#", "csharp", "cs" | "csx" | "cake";
    "C++", "cpp", "cpp" | "cc" | "cxx" | "c++" | "hpp" | "h" | "hh" | "hxx" | "h++" | "tcc" | "inl" | "ipp" | "ixx" | "cppm" | "cxxm" | "ii";
    "CMake", "cmake", "cmake";
    "Clojure", "clojure", "clj" | "cljs" | "cljc" | "cljx" | "clojure" | "edn";
    "Code Snippets", "snippets", "code-snippets";
    "CoffeeScript", "coffeescript", "coffee" | "cson" | "iced";
    "Compose", "dockercompose", "compose.yaml";
    "CSS", "css", "css";
    "CUDA C++", "cuda-cpp", "cu" | "cuh";
    "Dart", "dart", "dart";
    "Diff", "diff", "diff" | "patch" | "rej";
    "Docker", "dockerfile", "dockerfile" | "containerfile";
    "Dotenv", "dotenv", "env";
    "F#", "fsharp", "fs" | "fsi" | "fsx" | "fsscript";
    "Git Commit Message", "git-commit", "git-commit";
    "Git Rebase Message", "git-rebase", "git-rebase";
    "Go", "go", "go";
    "GraphQL", "graphql", "graphql" | "gql";
    "Groovy", "groovy", "groovy" | "gvy" | "gradle" | "jenkinsfile" | "nf";
    "Handlebars", "handlebars", "hbs" | "handlebars" | "hjs";
    "HLSL", "hlsl", "hlsl" | "hlsli" | "fx" | "fxh" | "vsh" | "psh" | "cginc" | "compute";
    "HTML", "html", "html" | "htm" | "shtml" | "xhtml" | "xht" | "mdoc" | "jsp" | "asp" | "aspx" | "jshtm" | "volt" | "ejs" | "rhtml";
    "Ignore", "ignore", "gitignore" | "gitignore_global" | "npmignore" | "ignore" | "hgignore" | "dockerignore" | "git-blame-ignore-revs";
    "Ini", "ini", "ini";
    "Instructions", "instructions", "instructions.md";
    "Java", "java", "java" | "jav";
    "JavaScript", "javascript", "js" | "mjs" | "cjs" | "es6" | "pac";
    "JavaScript JSX", "javascriptreact", "jsx";
    "JSON", "json", "json" | "jsonld" | "geojson" | "ipynb" | "bowerrc" | "jscsrc" | "webmanifest" | "js.map" | "css.map" | "ts.map" | "har" | "jslintrc" | "vuerc" | "tsbuildinfo" | "code-profile";
    "JSON Lines", "jsonl", "jsonl" | "ndjson";
    "JSON with Comments", "jsonc", "jsonc" | "code-workspace" | "eslintrc" | "jsfmtrc" | "jshintrc" | "swcrc" | "hintrc" | "babelrc";
    "Julia", "julia", "jl";
    "Julia Markdown", "juliamarkdown", "jmd";
    "Kotlin", "kotlin", "kt" | "kts";
    "LaTeX", "latex", "tex" | "ltx" | "ctx";
    "Less", "less", "less";
    "Log", "log", "log";
    "Lua", "lua", "lua";
    "Makefile", "makefile", "makefile" | "mak" | "mk";
    "Markdown", "markdown", "md" | "mkd" | "mkdn" | "mdwn" | "mdown" | "markdown" | "markdn" | "mdtxt" | "mdtext" | "litcoffee" | "ron" | "ronn" | "workbook" | "copilotmd";
    "MDX", "mdx", "mdx";
    "MS SQL", "sql", "sql" | "dsql";
    "Objective-C", "objective-c", "m";
    "Objective-C++", "objective-cpp", "mm";
    "Perl", "perl", "pl" | "pm" | "pod" | "t" | "psgi";
    "PHP", "php", "php" | "php4" | "php5" | "phtml" | "ctp";
    "Plain Text", "plaintext", "txt" | "text";
    "PowerShell", "powershell", "ps1" | "psm1" | "psd1" | "pssc" | "psrc";
    "Prompt", "prompt", "prompt.md";
    "Properties", "properties", "properties" | "cfg" | "conf" | "directory" | "gitattributes" | "gitconfig" | "gitmodules" | "editorconfig" | "npmrc" | "repo";
    "Pug", "jade", "pug" | "jade";
    "Python", "python", "py" | "rpy" | "pyw" | "cpy" | "gyp" | "gypi" | "pyi" | "ipy" | "pyt";
    "R", "r", "r" | "rhistory" | "rprofile" | "rt";
    "Raku", "raku", "raku" | "rakumod" | "rakutest" | "rakudoc" | "nqp" | "p6" | "pl6" | "pm6";
    "Razor", "razor", "cshtml" | "razor";
    "reStructuredText", "restructuredtext", "rst";
    "Ruby", "ruby", "rb" | "rbx" | "rjs" | "gemspec" | "rake" | "ru" | "erb" | "podspec" | "rbi";
    "Rust", "rust", "rs";
    "SCSS", "scss", "scss";
    "Search Result", "search-result", "code-search";
    "ShaderLab", "shaderlab", "shader";
    "Shell Script", "shellscript", "sh" | "bash" | "zsh" | "bashrc" | "bash_profile" | "bash_aliases" | "bash_login" | "bash_logout" | "profile" | "zshrc" | "zshenv" | "zprofile" | "zlogin" | "zlogout" | "ksh" | "csh" | "tcsh" | "fish" | "command" | "ebuild" | "eclass" | "bats" | "sh.in";
    "Skill", "skill", "skill.md";
    "Svelte", "svelte", "svelte";
    "Swift", "swift", "swift";
    "TeX", "tex", "sty" | "cls" | "bbx" | "cbx";
    "TOML", "toml", "toml";
    "TypeScript", "typescript", "ts" | "mts" | "cts";
    "TypeScript JSX", "typescriptreact", "tsx";
    "Visual Basic", "vb", "vb" | "brs" | "vbs" | "bas" | "vba";
    "Vue", "vue", "vue";
    "WebAssembly Text Format", "wat", "wat";
    "XML", "xml", "xml" | "xsd" | "xaml" | "svg" | "rss" | "plist" | "xib" | "resx" | "pom" | "csproj" | "vbproj" | "props" | "targets" | "fsproj" | "vcxproj" | "nuspec" | "wsdl" | "xul" | "dtd" | "axml" | "xlf" | "tmtheme" | "tmlanguage" | "iml" | "manifest";
    "XSL", "xsl", "xsl" | "xslt";
    "YAML", "yaml", "yaml" | "yml" | "eyaml" | "eyml" | "cff" | "yaml-tmlanguage" | "yaml-tmpreferences" | "yaml-tmtheme" | "winget";
    "Zig", "zig", "zig" | "zon";
}

pub(super) fn grammar_id(ext: &str) -> &str {
    match builtin_id(ext).unwrap_or(ext) {
        "javascriptreact" => "jsx",
        "typescriptreact" => "tsx",
        "coffeescript" => "coffee",
        "dockerfile" => "docker",
        "makefile" => "make",
        "jade" => "pug",
        "jsonl" => "json",
        "snippets" => "jsonc",
        "dockercompose" => "yaml",
        "xsl" => "xml",
        "cuda-cpp" => "cpp",
        "htmldjango" => "jinja",
        "chatagent" | "prompt" | "instructions" | "skill" | "juliamarkdown" => "markdown",
        "properties" => "ini",
        "restructuredtext" => "rst",
        "wat" => "wasm",
        other => other,
    }
}

fn special_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "gemfile" | "rakefile" | "vagrantfile" | "podfile" | "guardfile" | "capfile" => "rb",
        "dockerfile" | "containerfile" => "dockerfile",
        "makefile" | "gnumakefile" | "bsdmakefile" => "makefile",
        "jenkinsfile" => "groovy",
        "cargo.lock" | "pipfile" => "toml",
        "cmakelists.txt" => "cmake",
        "commit_editmsg" | "merge_msg" | "tag_editmsg" | "squash_msg" => "git-commit",
        "git-rebase-todo" => "git-rebase",
        "tsconfig.json"
        | "jsconfig.json"
        | "keybindings.json"
        | "settings.json"
        | "launch.json"
        | "tasks.json"
        | "extensions.json"
        | ".eslintrc.json"
        | "devcontainer.json"
        | "argv.json"
        | "language-configuration.json" => "jsonc",
        "copilot-instructions.md" => "instructions.md",
        "skill.md" => "skill.md",
        _ if name.starts_with("dockerfile.") || name.starts_with("containerfile.") => "dockerfile",
        _ if name.starts_with(".env.") => "env",
        _ if name.ends_with(".json")
            && (name.starts_with("tsconfig.")
                || name.starts_with("jsconfig.")
                || name.ends_with("-theme.json")) =>
        {
            "jsonc"
        }
        _ if (name.starts_with("compose.") || name.starts_with("docker-compose."))
            && (name.ends_with(".yaml") || name.ends_with(".yml")) =>
        {
            "compose.yaml"
        }
        _ => return None,
    })
}

/// Preserve grammar-specific extensions for contributions and for languages
/// with distinct dialects in the native parsers.
pub fn syntax_key(path: &Path) -> String {
    if let Some(custom) = super::file_extension(path) {
        return custom;
    }
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    if let Some(ext) = special_name(&name) {
        return ext.into();
    }
    if let Some((id, suffix)) = name.match_indices('.').find_map(|(i, _)| {
        let suffix = &name[i + 1..];
        builtin_id(suffix).map(|id| (id, suffix))
    }) {
        return match suffix {
            "svg" | "tsx" | "jsx" | "mjs" | "cjs" | "cts" | "mts" | "pyi" | "pyw" | "zsh"
            | "bash" | "xhtml" | "cc" | "cxx" | "hpp" | "jsonl" | "geojson" => suffix,
            _ => mode_extension(id),
        }
        .to_owned();
    }
    path.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn mode_id(key: &str) -> Option<String> {
    super::language_for_extension(key).or_else(|| builtin_id(key).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_mode_names_round_trip() {
        let mut names = std::collections::HashSet::new();
        for &(name, id) in LANGUAGES {
            assert!(names.insert(name));
            assert_eq!(builtin_id(mode_extension(id)), Some(id), "{name}");
        }
    }
    #[test]
    fn filenames_and_compound_extensions_resolve_like_manual_modes() {
        for (name, id) in [
            ("hello.RB", "ruby"),
            ("Dockerfile.debug", "dockerfile"),
            (".zshrc", "shellscript"),
            ("code.kts", "kotlin"),
            ("script.PS1", "powershell"),
            ("test.code-snippets", "snippets"),
            ("a.prompt.md", "prompt"),
            ("tsconfig.app.json", "jsonc"),
            ("hello.vue", "vue"),
            ("Makefile", "makefile"),
            ("file.js.map", "json"),
            ("Gemfile", "ruby"),
            ("compose.test.yml", "dockercompose"),
        ] {
            let key = syntax_key(Path::new(name));
            assert_eq!(mode_id(&key).as_deref(), Some(id), "{name}");
        }
    }
}
