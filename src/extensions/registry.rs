//! Open VSX REST client. Only the gallery worker and explicit CLI operations
//! make requests. A search never downloads or runs extension code.
use super::*;
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::Url;

const BASE: &str = "https://open-vsx.org/api";
fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("open-vsx.org" | "openvsx.eclipsecontent.org")
        )
}

pub fn bytes(source: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut url = Url::parse(source).map_err(|e| e.to_string())?;
    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(if limit > MANIFEST_LIMIT {
            180
        } else {
            25
        }))
        .redirects(0)
        .build();
    for _ in 0..5 {
        if !allowed(&url) {
            return Err("Unexpected Open VSX resource URL.".into());
        }
        let response = agent
            .get(url.as_str())
            .set(
                "User-Agent",
                concat!("RustCode/", env!("CARGO_PKG_VERSION")),
            )
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(404, _) => {
                    "The requested extension or version was not found on Open VSX.".to_string()
                }
                ureq::Error::Status(code, _) => format!("Open VSX returned HTTP {code}."),
                ureq::Error::Transport(error) => format!("Could not connect to Open VSX: {error}"),
            })?;
        if (300..400).contains(&response.status()) {
            url = url
                .join(
                    response
                        .header("location")
                        .ok_or("Unexpected redirect from Open VSX.")?,
                )
                .map_err(|e| e.to_string())?;
            continue;
        }
        if response
            .header("content-length")
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|n| n > limit)
        {
            return Err("The Open VSX download is too large.".into());
        }
        let mut data = Vec::new();
        response
            .into_reader()
            .take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        if data.len() as u64 > limit {
            return Err("The Open VSX download is too large.".into());
        }
        return Ok(data);
    }
    Err("Too many redirects from Open VSX.".into())
}

fn json(url: &str) -> Result<Value, String> {
    serde_json::from_slice(&bytes(url, MANIFEST_LIMIT)?)
        .map_err(|e| format!("Invalid Open VSX response: {e}"))
}

#[derive(Debug, Clone)]
pub struct Release {
    pub id: String,
    pub version: String,
    pub raw: Arc<Value>,
}

impl Release {
    fn parse(value: Value) -> Option<Self> {
        let id = format!(
            "{}.{}",
            value["namespace"].as_str()?,
            value["name"].as_str()?
        )
        .to_ascii_lowercase();
        if !valid_id(&id) {
            return None;
        }
        let version = value["version"].as_str()?.to_owned();
        Version::parse(&version).ok()?;
        Some(Self {
            id,
            version,
            raw: Arc::new(value),
        })
    }
    pub fn asset(&self, kind: &str) -> Option<&str> {
        self.raw
            .get("files")?
            .get(kind)?
            .as_str()
            .filter(|s| Url::parse(s).is_ok_and(|u| allowed(&u)))
    }
    pub fn text(&self, kind: &str) -> Option<String> {
        let raw = bytes(
            self.asset(kind)?,
            if kind == "manifest" {
                MANIFEST_LIMIT
            } else {
                2 * 1024 * 1024
            },
        )
        .ok()?;
        String::from_utf8(raw).ok()
    }
    pub fn title(&self) -> &str {
        self.raw["displayName"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| self.raw["name"].as_str())
            .unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Search {
    pub text: String,
    pub category: String,
    pub sort: String,
    pub offset: usize,
}
pub const PAGE: usize = 50;
pub fn search(request: &Search) -> Result<(Vec<Release>, usize), String> {
    let mut url = Url::parse(&format!("{BASE}/-/search")).unwrap();
    let sort = match request.sort.as_str() {
        "rating" => "averageRating",
        "publishedDate" | "updatedDate" | "timestamp" => "timestamp",
        "installs" | "downloads" => "downloadCount",
        _ if request.text.is_empty() => "downloadCount",
        _ => "relevance",
    };
    {
        let mut q = url.query_pairs_mut();
        if !request.text.is_empty() {
            q.append_pair("query", &request.text);
        }
        if !request.category.is_empty() {
            q.append_pair("category", &request.category);
        }
        q.append_pair("sortBy", sort)
            .append_pair("sortOrder", "desc")
            .append_pair("size", &PAGE.to_string())
            .append_pair("offset", &request.offset.to_string());
    }
    let mut result = json(url.as_str())?;
    let items = result
        .get_mut("extensions")
        .and_then(Value::as_array_mut)
        .ok_or("No extension list in Open VSX response.")?;
    let items: Vec<_> = std::mem::take(items)
        .into_iter()
        .filter_map(Release::parse)
        .collect();
    let count = result["totalSize"]
        .as_u64()
        .map_or(items.len(), |n| n as usize);
    Ok((items, count))
}

fn check(raw: Value, id: &str, version: &str) -> Result<Release, String> {
    let details = Release::parse(raw).ok_or("No extension metadata in Open VSX response.")?;
    if details.id != id
        || !matches!(version, "latest" | "pre-release") && details.version != version
    {
        return Err("The server returned metadata for a different extension or version.".into());
    }
    Ok(details)
}

pub fn details(id: &str, version: &str) -> Result<Release, String> {
    if !valid_id(id)
        || !(matches!(version, "latest" | "pre-release") || Version::parse(version).is_ok())
    {
        return Err("Expected publisher.name or publisher.name@version.".into());
    }
    let id = id.to_ascii_lowercase();
    let path = id.replace('.', "/");
    let release = check(json(&format!("{BASE}/{path}/{version}"))?, &id, version)?;
    let platform = platform();
    let target = release.raw["targetPlatform"]
        .as_str()
        .unwrap_or("universal");
    if target != platform && release.raw["downloads"].get(&platform).is_some() {
        let exact = check(
            json(&format!("{BASE}/{path}/{platform}/{}", release.version))?,
            &id,
            &release.version,
        )?;
        if exact.raw["targetPlatform"] != platform {
            return Err(format!("Open VSX did not return a {platform} package."));
        }
        return Ok(exact);
    }
    if target != "universal" && target != platform {
        return Err(format!("No compatible extension package for {platform}."));
    }
    Ok(release)
}

fn verify(data: &[u8], expected: &str) -> Result<(), String> {
    let hash = expected.split_whitespace().next().unwrap_or("");
    if !format!("{:x}", Sha256::digest(data)).eq_ignore_ascii_case(hash) {
        return Err("The VSIX checksum does not match the Open VSX release.".into());
    }
    Ok(())
}

pub fn install(root: &Path, id: &str, version: &str, force: bool) -> Result<Local, String> {
    let release = details(id, version)?;
    if release.raw["downloadable"] == false {
        return Err(format!("No download is available for {id}."));
    }
    let source = release
        .asset("download")
        .ok_or("The release has no VSIX package.")?;
    let sha = release
        .asset("sha256")
        .ok_or("The release has no SHA-256 checksum.")?;
    let expected = String::from_utf8(bytes(sha, 1024)?).map_err(|e| e.to_string())?;
    let data = bytes(source, install::MAX_PACKAGE)?;
    verify(&data, &expected)?;
    let wanted = install::Expected {
        id: release.id,
        version: release.version,
    };
    install::download(root, &data, &wanted, force)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unrelated_metadata_and_restricts_gallery_assets() {
        let raw = serde_json::json!({"namespace":"Example","name":"demo","version":"1.2.3","files":{"download":"https://open-vsx.org/api/example/demo/latest/file/package.vsix","icon":"https://example.org/logo.png"}});
        assert!(check(raw.clone(), "other.demo", "latest").is_err());
        assert!(check(raw.clone(), "example.demo", "1.1.0").is_err());
        let release = check(raw, "example.demo", "latest").unwrap();
        assert!(release.asset("download").is_some());
        assert_eq!(release.asset("icon"), None);
    }
    #[test]
    fn requires_matching_checksum() {
        let bytes = b"sample package";
        let sha = format!("{:x}", Sha256::digest(bytes));
        assert!(verify(bytes, &format!("{sha}  demo.vsix\n")).is_ok());
        assert!(verify(b"modified", &sha).is_err());
    }
}
