//! Word completions are collected once at the start of an identifier, not
//! when repainting the cursor. Never complete a token using itself.
use super::*;
use std::collections::BTreeSet;

pub(super) const LIMIT: usize = 4096;

pub(super) fn ident(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric() || matches!(ch, '\u{0300}'..='\u{036f}')
}

pub(super) fn token(text: &str, at: usize, css: bool) -> Range<usize> {
    let part = |ch| ident(ch) || css && ch == '-';
    let start = text[..at]
        .char_indices()
        .rev()
        .take_while(|&(_, ch)| part(ch))
        .last()
        .map_or(at, |(i, _)| i);
    let end = at + text[at..].find(|ch| !part(ch)).unwrap_or(text.len() - at);
    start..end
}

fn scan(words: &mut BTreeSet<String>, text: &str) {
    for word in text.split(|c| !ident(c)) {
        if word.is_empty() || word.len() > 256 || word.chars().all(char::is_numeric) {
            continue;
        }
        if !words.contains(word) {
            words.insert(word.to_owned());
        }
        if words.len() >= 50_000 {
            break;
        }
    }
}

pub(super) fn words(app: &VSCodeClone, tab: &EditorTab, ignore: Range<usize>) -> BTreeSet<String> {
    let mut words = BTreeSet::new();
    let scope = app.str_setting("editor.wordBasedSuggestions", "matchingDocuments");
    let language = VSCodeClone::language_for(tab);
    if !app.custom_setting("editor.suggest.showWords", true)
        || !app.custom_setting("editor.wordBasedSuggestions", true)
        || scope == "off"
    {
        return words;
    }
    scan(&mut words, &tab.content[..ignore.start]);
    scan(&mut words, &tab.content[ignore.end..]);
    if scope == "currentDocument" {
        return words;
    }
    let mut budget = 8 * 1024 * 1024usize;
    for other in app.tabs.iter().chain(app.grid.other_tabs()) {
        if other.view_id == tab.view_id
            || other.same_document(tab)
            || !other.editable()
            || other.content.len() > budget
            || (scope != "allDocuments" && VSCodeClone::language_for(other) != language)
        {
            continue;
        }
        scan(&mut words, &other.content);
        budget -= other.content.len();
        if words.len() >= 50_000 {
            break;
        }
    }
    words
}

fn rank(candidate: &str, prefix: &str, lower: &str) -> Option<(u8, usize)> {
    if prefix.is_empty() || candidate.starts_with(prefix) {
        return Some((0, 0));
    }
    let text = candidate.to_lowercase();
    if text.starts_with(lower) {
        return Some((1, 0));
    }
    if !fuzzy_completion_match(candidate, prefix) {
        // The editor's fuzzy filter also tolerates adjacent transpositions
        // after a strong first character match ("cat" can find "contains").
        if text.chars().next() != lower.chars().next() || lower.len() < 3 || lower.len() > 96 {
            return None;
        }
        let mut letters: Vec<_> = lower.chars().collect();
        for i in 2..letters.len().min(8) {
            letters.swap(i - 1, i);
            let mut source = text.char_indices();
            let mut end = 0;
            let matched = letters.iter().all(|c| {
                source.find(|(_, ch)| ch == c).is_some_and(|(i, _)| {
                    end = i;
                    true
                })
            });
            if matched {
                return Some((5, end));
            }
            letters.swap(i - 1, i);
        }
        return None;
    }
    let (class, _) = completion_rank(candidate, prefix);
    // Word suggestions only match from the start or a word boundary.
    if text.chars().next() != lower.chars().next() && class != 1 {
        return None;
    }
    let mut source = text.char_indices();
    let mut pos = 0;
    for ch in lower.chars() {
        pos = source.find(|(_, c)| *c == ch)?.0;
    }
    Some((class + 1, pos))
}

pub(super) fn matches(text: &str, prefix: &str) -> Vec<usize> {
    let positions = |prefix: &[char]| {
        let mut source = text.chars().enumerate();
        prefix
            .iter()
            .copied()
            .filter_map(|ch| {
                source
                    .find(|(_, c)| {
                        c.eq_ignore_ascii_case(&ch) || c.to_lowercase().eq(ch.to_lowercase())
                    })
                    .map(|(i, _)| i)
            })
            .collect::<Vec<_>>()
    };
    let mut letters: Vec<_> = prefix.chars().collect();
    let hits = positions(&letters);
    if hits.len() != letters.len() {
        for i in 2..letters.len().min(8) {
            letters.swap(i - 1, i);
            let swapped = positions(&letters);
            if swapped.len() == letters.len() {
                return swapped;
            }
            letters.swap(i - 1, i);
        }
    }
    hits
}

impl Session {
    pub(super) fn refresh(&mut self) {
        let mut scored = Vec::new();
        let mut seen = HashSet::new();
        let lower = self.prefix.to_lowercase();
        let mut add = |item: Item| {
            let filter = item.filter.as_deref().unwrap_or(&item.label);
            let Some(score) = rank(filter, &self.prefix, &lower) else {
                return;
            };
            if !seen.insert(item.label.clone()) {
                return;
            }
            let key = item
                .sort
                .clone()
                .unwrap_or_else(|| item.label.to_lowercase());
            scored.push((score, key, item));
        };
        for item in &self.providers {
            add(item.clone());
        }
        // Language providers are authoritative when they have a match.
        // A zero-result response still leaves the word provider available.
        if scored.iter().all(|(_, _, i)| i.template) {
            for word in &self.words {
                if word == &self.prefix || word == &self.original || seen.contains(word) {
                    continue;
                }
                let Some(score) = rank(word, &self.prefix, &lower) else {
                    continue;
                };
                scored.push((score, word.to_lowercase(), Item::new(word, "word")));
            }
        }
        scored.sort_unstable_by(|(a, ak, ai), (b, bk, bi)| {
            let order = match self.snippet_order.as_str() {
                "top" => bi.snippet.cmp(&ai.snippet),
                "bottom" => ai.snippet.cmp(&bi.snippet),
                _ => std::cmp::Ordering::Equal,
            };
            order
                .then(a.cmp(b))
                .then(ak.cmp(bk))
                .then(ai.label.cmp(&bi.label))
        });
        let previous = self
            .user_selected
            .then(|| self.items.get(self.selected).map(|i| i.label.clone()))
            .flatten();
        self.items = scored
            .into_iter()
            .take(LIMIT)
            .map(|(_, _, item)| item)
            .collect();
        self.selected = previous
            .and_then(|key| self.items.iter().position(|i| i.label == key))
            .unwrap_or(0);
        self.reveal = true;
    }
}

// Minimal offline language services used when the workspace has no running
// language server. Commands and document words remain available offline.
pub(super) fn markup(extension: &str, before: &str, prefix: &str) -> Vec<Item> {
    let mut items = vec![];
    if matches!(extension, "html" | "htm" | "xml")
        && (before.ends_with('<') || before.ends_with("</"))
    {
        for tag in "a abbr address area article aside audio b base bdi bdo blockquote body br button canvas caption cite code col colgroup data datalist dd del details dfn dialog div dl dt em embed fieldset figcaption figure footer form h1 h2 h3 h4 h5 h6 head header hgroup hr html i iframe img input ins kbd label legend li link main map mark menu meta meter nav noscript object ol optgroup option output p picture pre progress q rp rt ruby s samp script search section select slot small source span strong style sub summary sup svg table tbody td template textarea tfoot th thead time title tr track u ul var video wbr".split_whitespace(){
            items.push(Item::new(tag,"property"));
        }
    }
    if matches!(extension, "css" | "scss" | "less")
        && before.rsplit_once('{').is_some_and(|(_, last)| {
            !last.contains('}') && !last.rsplit(';').next().unwrap_or("").contains(':')
        })
    {
        let expanded = match prefix {
            "col" => "columns",
            "c" => "color",
            "m" => "margin",
            "mt" => "margin-top",
            "mb" => "margin-bottom",
            "ml" => "margin-left",
            "mr" => "margin-right",
            "p" => "padding",
            "pos" => "position",
            "h" => "height",
            "w" => "width",
            "bg" => "background",
            "bgc" => "background-color",
            "fz" => "font-size",
            "d" => "display",
            "bd" => "border",
            "lh" => "line-height",
            "fw" => "font-weight",
            _ => "",
        };
        if !expanded.is_empty() {
            let mut item = Item::new(&format!("{expanded}: ;"), "property");
            item.filter = Some(prefix.into());
            item.insert = Some(format!("{expanded}: $0;"));
            item.snippet = true;
            item.sort = Some(String::new());
            item.detail = "Emmet Abbreviation".into();
            items.push(item);
        }
        for prop in "align-content align-items align-self animation appearance aspect-ratio background background-color background-image background-position background-repeat background-size border border-color border-radius border-style border-width bottom box-shadow box-sizing clear color color-scheme column-count column-fill column-gap column-rule column-rule-color column-rule-style column-rule-width column-span column-width columns content cursor display filter flex flex-basis flex-direction flex-flow flex-grow flex-shrink flex-wrap float font font-family font-size font-style font-weight gap grid grid-area grid-column grid-row grid-template-columns grid-template-rows height inset justify-content left letter-spacing line-height list-style margin margin-bottom margin-left margin-right margin-top max-height max-width min-height min-width object-fit opacity order outline overflow overflow-x overflow-y padding padding-bottom padding-left padding-right padding-top pointer-events position resize right row-gap text-align text-decoration text-overflow text-transform top transform transition user-select vertical-align visibility white-space width word-break z-index".split_whitespace(){
            let mut item=Item::new(prop,"property");
            item.insert=Some(format!("{prop}: $0;"));
            item.snippet=true;
            items.push(item);
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_current_token_at_either_edge_or_interior() {
        let t = "foo caféαβ_1😄bar";
        for byte in [4, 6, 9, 13, 15] {
            let part = token(t, byte, false);
            assert_eq!(&t[part], "caféαβ_1");
        }
        assert_eq!(&t[token(t, 15, false)], "caféαβ_1");
        assert_eq!(token("abcinitial", 3, false), 0..10);
        assert_eq!(token("a:foo-ba", 7, true), 2..8);
    }
    #[test]
    fn words_exclude_numeric_literals_and_allow_single_letters() {
        let mut set = BTreeSet::new();
        scan(&mut set, "a x 28 2031_2 301 αβ a");
        assert_eq!(
            set.into_iter().collect::<Vec<_>>(),
            ["2031_2", "a", "x", "αβ"]
        );
    }
    #[test]
    fn ranks_prefix_case_boundary_and_subsequence_and_highlights_unicode() {
        assert!(rank("apple", "app", "app") < rank("Applause", "app", "app"));
        assert!(rank("Applause", "app", "app") < rank("happyApplicant", "app", "app"));
        assert_eq!(matches("caféAndThé", "cat"), [0, 1, 7]);
        assert!(rank("contains", "cat", "cat").is_some());
        assert_eq!(matches("contains", "cat"), [0, 3, 4]);
        assert!(rank("notcat", "cat", "cat").is_none());
    }
}
