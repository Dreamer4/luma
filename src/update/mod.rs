//! Update check against the GitHub Releases API (one small HTTPS request, no telemetry).

use std::sync::{Arc, Mutex};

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

/// GitHub's API is rate-limited per IP (403 on shared networks and VPNs), so instead follow the
/// public `/releases/latest` redirect, which points at `/releases/tag/<tag>`.
fn fetch() -> Result<UpdateState, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(concat!("Luma/", env!("CARGO_PKG_VERSION")))
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let resp = agent.get(RELEASES_URL).call().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    if !(300..400).contains(&status) {
        return Err(format!("unexpected response (HTTP {status})"));
    }
    let location = resp
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .ok_or("no redirect from GitHub")?
        .to_string();
    let Some((_, tag)) = location.rsplit_once("/releases/tag/") else {
        return Err("No release has been published yet".into());
    };
    let tag = tag.trim_end_matches('/').to_string();
    if is_newer(&tag, VERSION) {
        Ok(UpdateState::Available {
            version: tag.trim_start_matches(['v', 'V']).to_string(),
            page: format!("{REPO_URL}/releases/tag/{tag}"),
            download: Some(format!("{REPO_URL}/releases/download/{tag}/Luma-setup.exe")),
        })
    } else {
        Ok(UpdateState::UpToDate)
    }
}

/// Run a check on a background thread; `wake` is called when the result is stored.
pub fn check_async(state: Shared, delay: std::time::Duration, wake: impl Fn() + Send + 'static) {
    {
        let mut s = state.lock().unwrap();
        if *s == UpdateState::Checking {
            return;
        }
        *s = UpdateState::Checking;
    }
    std::thread::spawn(move || {
        std::thread::sleep(delay);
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
