//! Update check against the GitHub Releases API (one small HTTPS request, no telemetry).

use std::sync::{Arc, Mutex};

pub const REPO: &str = "Dreamer4/luma";
pub const REPO_URL: &str = "https://github.com/Dreamer4/luma";
pub const RELEASES_URL: &str = "https://github.com/Dreamer4/luma/releases/latest";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available { version: String, page: String, download: Option<String> },
    Failed(String),
}

pub type Shared = Arc<Mutex<UpdateState>>;

/// Parse "v1.2.3" / "1.2.3" (ignoring any "-suffix") into a comparable tuple.
pub fn parse_version(s: &str) -> Option<(u32, u32, u32)> {
    let s = s.trim().trim_start_matches(['v', 'V']);
    let core = s.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>());
    let a = it.next()?.ok()?;
    let b = it.next().unwrap_or(Ok(0)).ok()?;
    let c = it.next().unwrap_or(Ok(0)).ok()?;
    Some((a, b, c))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn fetch() -> Result<UpdateState, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let mut resp = ureq::get(&url)
        .header("User-Agent", concat!("Luma/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "No release has been published yet".to_string(),
            e => e.to_string(),
        })?;
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let rel: Release = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if is_newer(&rel.tag_name, VERSION) {
        let download = rel.assets.iter().find(|a| a.name.eq_ignore_ascii_case("Luma-setup.exe")).map(|a| a.browser_download_url.clone());
        Ok(UpdateState::Available { version: rel.tag_name.trim_start_matches(['v', 'V']).to_string(), page: rel.html_url, download })
    } else {
        Ok(UpdateState::UpToDate)
    }
}

/// Run a check on a background thread; `wake` is called when the result is stored.
pub fn check_async(state: Shared, wake: impl Fn() + Send + 'static) {
    {
        let mut s = state.lock().unwrap();
        if *s == UpdateState::Checking {
            return;
        }
        *s = UpdateState::Checking;
    }
    std::thread::spawn(move || {
        let result = fetch().unwrap_or_else(UpdateState::Failed);
        *state.lock().unwrap() = result;
        wake();
    });
}

pub fn open_url(url: &str) {
    if let Err(e) = open::that_detached(url) {
        tracing::warn!("cannot open {url}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_compare() {
        assert!(is_newer("v0.1.4", "0.1.3"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.3", "0.1.3"));
        assert!(!is_newer("v0.1.2", "0.1.3"));
        assert!(!is_newer("garbage", "0.1.3"));
        assert_eq!(parse_version("v2.3.4-beta.1"), Some((2, 3, 4)));
    }
}
