//! Parse the search language once, including quoted category values.
use super::*;
use crate::extensions::{registry::Search, valid_id};
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Query {
    pub scope: String,
    pub text: String,
    pub category: String,
    pub sort: String,
    pub ids: Vec<String>,
    pub ext: String,
    pub tag: String,
    pub empty: bool,
    incomplete: bool,
}

pub(super) const CATEGORIES: &[&str] = &[
    "Programming Languages",
    "Snippets",
    "Linters",
    "Themes",
    "Debuggers",
    "Formatters",
    "Keymaps",
    "SCM Providers",
    "Other",
    "Extension Packs",
    "Language Packs",
    "Data Science",
    "Machine Learning",
    "Visualization",
    "Notebooks",
    "Education",
    "Testing",
    "AI",
    "Chat",
];
pub(super) const FILTERS: &[&str] = &[
    "@installed",
    "@enabled",
    "@disabled",
    "@updates",
    "@builtin",
    "@popular",
    "@recommended",
    "@recentlyPublished",
    "@workspaceUnsupported",
    "@sort:installs",
    "@sort:rating",
    "@sort:name",
    "@sort:publishedDate",
    "@sort:updatedDate",
    "@category:",
    "@id:",
    "@ext:",
    "@tag:",
];

impl Query {
    pub fn parse(input: &str) -> Self {
        let mut q = Self {
            empty: input.trim().is_empty(),
            ..Default::default()
        };
        let mut text = Vec::new();
        let mut quoted = false;
        let mut word = String::new();
        for c in input.chars().chain(std::iter::once(' ')) {
            if c == '"' {
                quoted = !quoted;
                continue;
            }
            if quoted || !c.is_whitespace() {
                word.push(c);
                continue;
            }
            if word.is_empty() {
                continue;
            }
            let lower = word.to_ascii_lowercase();
            let (key, value) = lower
                .trim_start_matches('@')
                .split_once(':')
                .unwrap_or(("", ""));
            let value = value.trim();
            match key {
                "category" => {
                    q.category = CATEGORIES
                        .iter()
                        .find(|s| s.eq_ignore_ascii_case(value))
                        .copied()
                        .unwrap_or(value)
                        .into()
                }
                "sort" => {
                    q.sort = match value {
                        "publisheddate" => "publishedDate",
                        "updateddate" => "updatedDate",
                        value => value,
                    }
                    .into()
                }
                "ext" => q.ext = value.trim_start_matches('.').into(),
                "tag" => q.tag = value.into(),
                "id" => {
                    for id in value.split(',') {
                        if valid_id(id) {
                            q.ids.push(id.to_owned());
                        } else {
                            q.incomplete = true;
                        }
                    }
                }
                _ if matches!(
                    lower.as_str(),
                    "@installed"
                        | "@enabled"
                        | "@disabled"
                        | "@builtin"
                        | "@popular"
                        | "@recommended"
                        | "@updates"
                        | "@outdated"
                        | "@recentlypublished"
                        | "@workspaceunsupported"
                        | "@running"
                        | "@workspace"
                ) =>
                {
                    q.scope = lower
                }
                _ if lower.starts_with('@') => q.incomplete = true,
                _ => text.push(std::mem::take(&mut word)),
            }
            word.clear();
        }
        if !word.is_empty() {
            text.push(word)
        }
        q.text = text.join(" ");
        q
    }
    pub fn title(&self) -> &'static str {
        if self.empty {
            return "Extensions";
        }
        match self.scope.as_str() {
            "@installed" => "Extensions: Installed",
            "@builtin" => "Extensions: Built-in",
            "@enabled" => "Extensions: Enabled",
            "@disabled" => "Extensions: Disabled",
            "@recommended" | "@workspace" => "Extensions: Recommended",
            "@updates" | "@outdated" => "Extensions: Updates",
            "@running" => "Extensions: Running",
            "@popular" => "Extensions: Most Popular",
            "@workspaceunsupported" => "Extensions: Workspace Unsupported",
            _ => "Extensions: Marketplace",
        }
    }
    pub fn online(&self, has_local: bool) -> Option<Search> {
        if self.incomplete
            || self.empty && has_local
            || !self.ids.is_empty()
            || !matches!(self.scope.as_str(), "" | "@popular" | "@recentlypublished")
        {
            return None;
        }
        let mut text = self.text.clone();
        // Open VSX indexes these terms as words rather than Marketplace flags.
        let tag = match self.tag.as_str() {
            "icon-theme" | "file-icon-theme" => "icon theme",
            "product-icon-theme" => "product icons",
            other => other,
        };
        for extra in [self.ext.as_str(), tag] {
            if !extra.is_empty() {
                if !text.is_empty() {
                    text.push(' ')
                }
                text.push_str(extra);
            }
        }
        Some(Search {
            text,
            category: self.category.clone(),
            sort: if self.scope == "@recentlypublished" {
                "timestamp".into()
            } else if self.scope == "@popular" {
                "installs".into()
            } else {
                self.sort.clone()
            },
            offset: 0,
        })
    }
    pub fn includes(&self, item: &Entry) -> bool {
        if !self.ids.is_empty() && !self.ids.contains(&item.id) {
            return false;
        }
        if !self.category.is_empty()
            && !item
                .categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&self.category))
        {
            return false;
        }
        if !self.ext.is_empty() && !item.supports(&self.ext) {
            return false;
        }
        let tag = match self.tag.as_str() {
            "" => true,
            "icon-theme" | "file-icon-theme" => item.has_icons(file_icons::Kind::File),
            "product-icon-theme" => item.has_icons(file_icons::Kind::Product),
            _ => item.matches(&self.tag),
        };
        if !tag {
            return false;
        }
        item.matches(&self.text)
    }
    pub fn suggestions(text: &str) -> Vec<String> {
        let last = text
            .trim_end()
            .rsplit_once(' ')
            .map_or(text, |(_, word)| word);
        let token = last.to_ascii_lowercase();
        if token.starts_with("@category:") || token.starts_with("category:") {
            let search = token.split_once(':').unwrap().1.trim_matches('"');
            CATEGORIES
                .iter()
                .filter(|s| s.to_lowercase().starts_with(search))
                .map(|cat| format!("@category:\"{cat}\""))
                .collect()
        } else if token.starts_with('@') {
            FILTERS
                .iter()
                .filter(|s| s.to_lowercase().starts_with(&token))
                .map(|s| s.to_string())
                .collect()
        } else {
            vec![]
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Batch {
    pub request: Search,
    pub exact: Vec<String>,
}
impl Batch {
    pub fn run(&self, active: std::sync::Weak<()>) -> Result<(Vec<Card>, usize), String> {
        if self.exact.is_empty() {
            let (items, total) = registry::search(&self.request)?;
            Ok((items.into_iter().map(Entry::remote).collect(), total))
        } else {
            let mut items = Vec::new();
            let mut error = None;
            for id in self.exact.iter().take(32) {
                if active.strong_count() == 0 {
                    break;
                }
                match registry::details(id, "latest") {
                    Ok(release) => items.push(Entry::remote(release)),
                    Err(err) => error = Some(err),
                }
            }
            if items.is_empty()
                && let Some(error) = error
            {
                return Err(error);
            }
            let len = items.len();
            Ok((items, len))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_filters_are_combined_without_contacting_a_registry() {
        let q = Query::parse("@Installed @category:\"Programming Languages\" hello @sort:name");
        assert_eq!(q.category, "Programming Languages");
        assert_eq!(q.text, "hello");
        assert_eq!(q.sort, "name");
        assert!(q.online(false).is_none());
        assert!(Query::parse("@disabled").online(false).is_none());
        assert!(Query::parse("@builtin python").online(false).is_none());
        assert!(Query::parse("").online(true).is_none());
        for partial in ["@", "@i", "@enab", "@id:", "@id:fixture"] {
            assert!(Query::parse(partial).online(false).is_none());
        }
    }
    #[test]
    fn category_tag_sort_and_id_queries() {
        let q = Query::parse("category:themes @sort:rating @tag:dark");
        let r = q.online(false).unwrap();
        assert_eq!(r.category, "Themes");
        assert_eq!(r.sort, "rating");
        assert_eq!(r.text, "dark");
        let q = Query::parse("@id:GitHub.Example @id:Sample.Other");
        assert_eq!(q.ids, ["github.example", "sample.other"]);
        assert!(q.online(true).is_none());
        assert_eq!(Query::suggestions("@ins"), ["@installed"]);
    }
}
