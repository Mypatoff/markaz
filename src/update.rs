//! Updating from the admin panel: ask GitHub for the newest release, download its installer,
//! check it against the release's `SHA256SUMS.txt`, and run it silently (Windows). The installer
//! closes the program, replaces it and starts it again; the data folder is not touched.
//!
//! These functions block (network); call them through `tokio::task::spawn_blocking`.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};

/// Where releases are published.
pub const REPO: &str = "Mypatoff/markaz";
pub const SETUP_FILE: &str = "Markaz-Setup.exe";
pub const SUMS_FILE: &str = "SHA256SUMS.txt";
/// The installer is a few MB; anything far bigger is not ours.
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Release {
    pub version: semver::Version,
    pub notes: String,
    pub setup_url: Option<String>,
    pub sums_url: Option<String>,
}

/// The version in GitHub's "latest release" redirect: `.../releases/tag/v1.2.3` -> 1.2.3.
/// `None` when there is no tag (no release published yet).
pub fn version_from_location(location: &str) -> Option<semver::Version> {
    let (_, tag) = location.rsplit_once("/releases/tag/")?;
    semver::Version::parse(tag.trim_start_matches('v')).ok()
}

/// The version of this program.
pub fn current_version() -> semver::Version {
    semver::Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo.toml has a valid version")
}

pub fn is_newer(release: &Release) -> bool {
    release.version > current_version()
}

/// The checksum listed for `file` in a `SHA256SUMS.txt` ("<hex>  <name>" per line).
pub fn checksum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == file).then(|| hash.to_lowercase())
    })
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into()
}

fn get_text(url: &str) -> anyhow::Result<String> {
    let mut response = agent()
        .get(url)
        .header("User-Agent", "markaz-updater")
        .call()?;
    Ok(response.body_mut().read_to_string()?)
}

/// Asks GitHub for the newest release (needs the internet). It reads where
/// `github.com/<repo>/releases/latest` points instead of using GitHub's API, whose 60 anonymous
/// requests an hour are often used up by other computers sharing the centre's internet.
/// `None` when no release has been published yet.
pub fn latest_release() -> anyhow::Result<Option<Release>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                .build(),
        )
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let response = agent
        .get(format!("https://github.com/{REPO}/releases/latest"))
        .header("User-Agent", "markaz-updater")
        .call()?;
    let location = response
        .headers()
        .get("location")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let Some(version) = version_from_location(location) else {
        return Ok(None);
    };
    let base = format!("https://github.com/{REPO}/releases/download/v{version}");
    Ok(Some(Release {
        version,
        notes: String::new(),
        setup_url: Some(format!("{base}/{SETUP_FILE}")),
        sums_url: Some(format!("{base}/{SUMS_FILE}")),
    }))
}

/// Downloads the release's installer, checks it, and saves it in the temp folder.
pub fn download_installer(release: &Release) -> anyhow::Result<PathBuf> {
    let (Some(setup_url), Some(sums_url)) = (&release.setup_url, &release.sums_url) else {
        bail!("the release has no {SETUP_FILE} or {SUMS_FILE}");
    };
    let sums = get_text(sums_url)?;
    let expected = checksum_for(&sums, SETUP_FILE)
        .with_context(|| format!("{SUMS_FILE} does not list {SETUP_FILE}"))?;
    let mut response = agent()
        .get(setup_url)
        .header("User-Agent", "markaz-updater")
        .call()?;
    let mut bytes = vec![];
    response
        .body_mut()
        .as_reader()
        .take(MAX_DOWNLOAD)
        .read_to_end(&mut bytes)?;
    let actual = hex::encode(Sha256::digest(&bytes));
    if actual != expected {
        bail!("the downloaded installer does not match its checksum; nothing was installed");
    }
    let path = std::env::temp_dir().join(format!("Markaz-Setup-{}.exe", release.version));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Starts the installer without questions. It closes this program, replaces it and starts the
/// new one. Windows only.
pub fn run_installer(path: &std::path::Path) -> anyhow::Result<()> {
    if !cfg!(windows) {
        bail!("updating from the program works on Windows only");
    }
    std::process::Command::new(path)
        .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
        .spawn()
        .context("starting the installer")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: semver::Version) -> Release {
        Release {
            version,
            notes: String::new(),
            setup_url: None,
            sums_url: None,
        }
    }

    #[test]
    fn reads_the_version_from_the_redirect() {
        let v = version_from_location("https://github.com/Mypatoff/markaz/releases/tag/v9.1.0");
        assert_eq!(v, Some(semver::Version::new(9, 1, 0)));
        assert_eq!(
            version_from_location("https://github.com/Mypatoff/markaz/releases"),
            None
        );
        assert_eq!(version_from_location(""), None);
        assert_eq!(version_from_location("/releases/tag/latest"), None);
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        assert!(is_newer(&release(semver::Version::new(99, 0, 0))));
        assert!(!is_newer(&release(current_version())));
        assert!(!is_newer(&release(semver::Version::new(0, 0, 1))));
    }

    #[test]
    fn finds_the_installers_checksum() {
        let sums = "ABCDEF01  Markaz-Setup.exe\n0123  Markaz.exe\n";
        assert_eq!(
            checksum_for(sums, "Markaz-Setup.exe").as_deref(),
            Some("abcdef01")
        );
        assert_eq!(checksum_for(sums, "Markaz.exe").as_deref(), Some("0123"));
        assert_eq!(checksum_for(sums, "other.exe"), None);
        assert_eq!(
            checksum_for("abc *Markaz-Setup.exe", "Markaz-Setup.exe").as_deref(),
            Some("abc")
        );
    }
}
