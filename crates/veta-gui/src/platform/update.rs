//! The check for new versions (#290, decision 121): once per start, in the
//! background, Veta asks GitHub for the repository's published releases
//! and takes the newest one newer than itself that has a package for this
//! system (packages arrive some time after the release is published). Any
//! failure means no answer: nothing is shown. Opening the release page is left to the browser.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

/// The repository, from `Cargo.toml` (`https://github.com/<owner>/<repo>`).
const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// This build's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Set to another URL to check against it instead of GitHub (testing).
const URL_VARIABLE: &str = "VETA_UPDATE_URL";

/// How long the whole check may take.
const TIMEOUT: Duration = Duration::from_secs(10);

/// A published version newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The version, without the tag's `v` (`1.0.1`).
    pub version: String,
    /// The release's page.
    pub url: String,
}

/// Asks GitHub for a version newer than this build. Blocks for up to
/// [`TIMEOUT`]; `None` when there is none or the check failed.
pub fn check() -> Option<Release> {
    let url = std::env::var(URL_VARIABLE).unwrap_or_else(|_| releases_api());
    let body = fetch(&url).ok()?;
    newest(&body, VERSION, std::env::consts::OS)
}

/// The GitHub API address of the repository's releases.
fn releases_api() -> String {
    let path = REPOSITORY
        .strip_prefix("https://github.com/")
        .unwrap_or(REPOSITORY);
    format!("https://api.github.com/repos/{path}/releases?per_page=30")
}

/// The repository's releases page, opened when a release names no usable
/// page of its own.
fn releases_page() -> String {
    format!("{REPOSITORY}/releases")
}

fn fetch(url: &str) -> Result<String, ureq::Error> {
    use ureq::tls::{RootCerts, TlsConfig};
    // The system's certificates (as browsers use, so it also works where a
    // company proxy inspects HTTPS) checked with ring (decision 121). rustls
    // marks ring deprecated for lacking post-quantum key exchange, which
    // doesn't matter for reading a list of versions; aws-lc-rs, its
    // replacement, is harder to build on Windows.
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .unversioned_rustls_crypto_provider(Arc::new(provider))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(TIMEOUT))
        .user_agent(format!("Veta/{VERSION}"))
        .build()
        .into();
    agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()?
        .body_mut()
        .read_to_string()
}

/// One release as GitHub lists it (other fields are ignored).
#[derive(Debug, Deserialize)]
struct Listed {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

/// A file of a release.
#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    /// `uploaded` once the whole file is there.
    #[serde(default)]
    state: String,
}

impl Asset {
    /// Whether this is a finished package for `system` (as in
    /// `std::env::consts::OS`), going by the names `scripts/release.sh`
    /// gives them. Veta is only packaged for these three.
    fn is_for(&self, system: &str) -> bool {
        let named = match system {
            "windows" => self.name.contains("-windows-"),
            "macos" => self.name.contains("-apple-darwin") || self.name.ends_with(".dmg"),
            "linux" => self.name.contains("-linux-") || self.name.ends_with(".AppImage"),
            _ => false,
        };
        named && self.state == "uploaded"
    }
}

/// The newest release in GitHub's answer `body` that is newer than
/// `current` and has a package for `system`. Pre-releases count only when `current` is one: beta users
/// hear of newer betas and releases, release users of releases only, and
/// only those tagged exactly `vMAJOR.MINOR.PATCH` (so a beta whose
/// pre-release box was left unticked stays hidden from them).
fn newest(body: &str, current: &str, system: &str) -> Option<Release> {
    let current = Version::parse(current)?;
    let listed: Vec<Listed> = serde_json::from_str(body).ok()?;
    listed
        .into_iter()
        .filter(|r| {
            !r.draft && (current.is_pre_release() || (!r.prerelease && is_release_tag(&r.tag_name)))
        })
        .filter(|r| r.assets.iter().any(|a| a.is_for(system)))
        .filter_map(|r| {
            let version = Version::parse(r.tag_name.strip_prefix('v').unwrap_or(&r.tag_name))?;
            (version > current).then_some((version, r))
        })
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(version, r)| Release {
            version: version.text,
            url: if is_release_page(&r.html_url) {
                r.html_url
            } else {
                releases_page()
            },
        })
}

/// Whether `tag` is exactly `vMAJOR.MINOR.PATCH`: three numbers, nothing
/// before or after.
fn is_release_tag(tag: &str) -> bool {
    let Some(numbers) = tag.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = numbers.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `url` is a page on GitHub safe to hand to the browser: HTTPS,
/// no spaces or other characters a command line could misread.
fn is_release_page(url: &str) -> bool {
    url.starts_with("https://github.com/")
        && url
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'\'' | b'\\' | b'`'))
}

/// A SemVer version: `MAJOR.MINOR.PATCH`, optionally `-pre.release`
/// (build metadata after `+` is ignored, as SemVer says).
#[derive(Debug, Clone)]
struct Version {
    numbers: [u64; 3],
    pre: Vec<String>,
    text: String,
}

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let core = text.split('+').next()?;
        let (numbers, pre) = match core.split_once('-') {
            Some((numbers, pre)) => (numbers, Some(pre)),
            None => (core, None),
        };
        let mut parts = numbers.split('.').map(|n| n.parse::<u64>().ok());
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        if parts.next().is_some() {
            return None;
        }
        let pre: Vec<String> = match pre {
            Some(pre) => pre.split('.').map(str::to_owned).collect(),
            None => Vec::new(),
        };
        if pre.iter().any(|p| p.is_empty()) {
            return None;
        }
        Some(Self {
            numbers,
            pre,
            text: core.to_owned(),
        })
    }

    fn is_pre_release(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for Version {
    /// SemVer precedence: numbers first; then a pre-release comes before
    /// the release, and pre-releases compare part by part (numbers as
    /// numbers, below text; fewer parts first).
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        self.numbers.cmp(&other.numbers).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(&other.pre) {
                        let order = match (a.parse::<u64>(), b.parse::<u64>()) {
                            (Ok(a), Ok(b)) => a.cmp(&b),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => a.cmp(b),
                        };
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            }
        })
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Version {}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Opens `target`, a web page or a folder, with the system's default app.
/// Waits for the opener in the background, so nothing is left behind.
pub fn open(target: impl AsRef<std::ffi::OsStr>) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer.exe");
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    let mut child = command
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_follow_semver_order() {
        let ordered = [
            "0.9.9",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.2.0",
            "10.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
        assert_eq!(
            v("1.0.0+build.5").cmp(&v("1.0.0")),
            std::cmp::Ordering::Equal
        );
        for bad in [
            "",
            "1",
            "1.0",
            "1.0.0.0",
            "1.x.0",
            "1.0.0-",
            "1.0.0-beta..1",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
    }

    /// On Linux; the listings below have a package for it.
    fn newest(body: &str, current: &str) -> Option<Release> {
        super::newest(body, current, "linux")
    }

    fn listing(releases: &[(&str, bool, bool)]) -> String {
        let items: Vec<serde_json::Value> = releases
            .iter()
            .map(|(tag, draft, pre)| {
                serde_json::json!({
                    "tag_name": tag,
                    "html_url": format!("https://github.com/o/r/releases/tag/{tag}"),
                    "draft": draft,
                    "prerelease": pre,
                    "assets": [{"name": "Veta.AppImage", "state": "uploaded"}],
                })
            })
            .collect();
        serde_json::to_string(&items).unwrap()
    }

    #[test]
    fn newest_newer_release_wins() {
        let body = listing(&[
            ("v1.0.0", false, false),
            ("v1.0.2", false, false),
            ("v1.0.1", false, false),
            ("v2.0.0", true, false),
            ("v1.1.0-beta.1", false, true),
        ]);
        let found = newest(&body, "1.0.0").unwrap();
        assert_eq!(found.version, "1.0.2");
        assert_eq!(found.url, "https://github.com/o/r/releases/tag/v1.0.2");
        // Nothing newer: no answer.
        assert_eq!(newest(&body, "1.0.2"), None);
        assert_eq!(newest(&body, "3.0.0"), None);
    }

    #[test]
    fn pre_releases_count_only_for_pre_releases() {
        let body = listing(&[
            ("v1.0.0-beta.1", false, true),
            ("v1.0.0-beta.2", false, true),
            ("v1.0.1-beta.1", false, true),
        ]);
        // A release user hears of no beta.
        assert_eq!(newest(&body, "0.9.0"), None);
        // A beta user hears of the newest beta.
        assert_eq!(
            newest(&body, "1.0.0-beta.1").unwrap().version,
            "1.0.1-beta.1"
        );
        // And of the release that follows it.
        let body = listing(&[("v1.0.0", false, false), ("v1.0.0-beta.2", false, true)]);
        assert_eq!(newest(&body, "1.0.0-beta.1").unwrap().version, "1.0.0");
    }

    #[test]
    fn release_users_hear_only_of_plain_tags() {
        // Not marked as pre-releases on GitHub, but not vX.Y.Z either.
        let body = listing(&[
            ("v1.1.0-beta.1", false, false),
            ("v1.2.0+build.5", false, false),
            ("1.3.0", false, false),
            ("v1.4", false, false),
            ("v1.5.0.1", false, false),
            ("release-1.6.0", false, false),
        ]);
        assert_eq!(newest(&body, "1.0.0"), None);
        // A plain tag among them is found.
        let body = listing(&[("v1.1.0-beta.1", false, false), ("v1.0.1", false, false)]);
        assert_eq!(newest(&body, "1.0.0").unwrap().version, "1.0.1");
        assert!(is_release_tag("v10.20.30"));
        assert!(!is_release_tag("v1.0.0-rc.1"));
        assert!(!is_release_tag("v1..0"));
    }

    #[test]
    fn only_releases_with_a_package_for_the_system_count() {
        // The names of a real release's files.
        let windows = [
            "veta-1.0.2-windows-x64.exe",
            "veta-1.0.2-x86_64-pc-windows-msvc.zip",
        ];
        let linux = [
            "Veta-1.0.2-x86_64.AppImage",
            "veta-1.0.2-x86_64-unknown-linux-gnu.tar.gz",
        ];
        let mac = [
            "Veta-1.0.2-aarch64.dmg",
            "veta-1.0.2-aarch64-apple-darwin.tar.gz",
        ];
        let found = |names: &[&str], state: &str, system: &str| {
            let files = |names: &[&str]| -> Vec<serde_json::Value> {
                names
                    .iter()
                    .map(|n| serde_json::json!({"name": n, "state": state}))
                    .collect()
            };
            let all = [&windows[..], &linux, &mac].concat();
            let older: Vec<_> = all
                .iter()
                .map(|n| serde_json::json!({"name": n, "state": "uploaded"}))
                .collect();
            let body = serde_json::json!([
                {"tag_name": "v1.0.2", "assets": files(names)},
                {"tag_name": "v1.0.1", "assets": older},
            ]);
            super::newest(&body.to_string(), "1.0.0", system).map(|r| r.version)
        };
        for (own, system) in [(windows, "windows"), (linux, "linux"), (mac, "macos")] {
            for name in own {
                let new = found(&["SHA256SUMS", name], "uploaded", system);
                assert_eq!(new.as_deref(), Some("1.0.2"), "{name}");
                // Not while it is being uploaded.
                let new = found(&[name], "starter", system);
                assert_eq!(new.as_deref(), Some("1.0.1"), "{name}");
            }
            // Other systems' packages don't count: the version before does.
            let others: Vec<&str> = [windows, linux, mac]
                .into_iter()
                .filter(|o| *o != own)
                .flatten()
                .collect();
            let new = found(&others, "uploaded", system);
            assert_eq!(new.as_deref(), Some("1.0.1"), "{system}");
        }
        // Published, with no files yet.
        assert_eq!(found(&[], "uploaded", "macos").as_deref(), Some("1.0.1"));
    }

    #[test]
    fn odd_answers_give_nothing_or_the_releases_page() {
        for body in ["", "{}", "null", "not json", "[{\"name\": 1}]"] {
            assert_eq!(newest(body, "1.0.0"), None, "{body:?}");
        }
        // Tags that aren't versions are skipped.
        let body = listing(&[("nightly", false, false), ("v1.0.1", false, false)]);
        assert_eq!(newest(&body, "1.0.0").unwrap().version, "1.0.1");
        // A page that isn't GitHub's, or could be misread, isn't opened.
        for url in [
            "http://github.com/o/r",
            "https://example.com/",
            "https://github.com/o/r\" --x",
            "https://github.com/o r",
        ] {
            assert!(!is_release_page(url), "{url}");
        }
        let body = serde_json::json!([{
            "tag_name": "v2.0.0",
            "html_url": "file:///etc",
            "assets": [{"name": "Veta.AppImage", "state": "uploaded"}],
        }]);
        assert_eq!(
            newest(&body.to_string(), "1.0.0").unwrap().url,
            format!("{REPOSITORY}/releases")
        );
    }

    #[test]
    fn asks_this_repository() {
        assert!(releases_api().starts_with("https://api.github.com/repos/"));
        assert!(releases_api().contains("/releases"));
        assert!(Version::parse(VERSION).is_some());
    }
}
