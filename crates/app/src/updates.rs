//! Is there a newer release. The only place that goes online, and only if the user said yes.

use std::{path::PathBuf, process::Command};

/// The answer: "on", "off", or nothing while it hasn't been asked.
pub const SETTING: &str = "updates";
/// The release the user has already waved away.
pub const DISMISSED: &str = "update_dismissed";

const RELEASES: &str = "https://github.com/z3nghoul/rusted-ring-map/releases";

pub type Version = [u32; 3];

/// A newer release, if there is one. Silent without a connection: it will be asked again next time.
pub fn newer() -> Option<Version> {
    // `latest` redirects to the page of the last release: its address is all we need.
    // `-q` skips the user's own curl settings.
    let output = curl()
        .args(["-q", "--silent", "--head", "--proto", "=https"])
        .args(["--max-time", "15", "--user-agent", "rusted-ring-map"])
        .args(["--write-out", "\n%{redirect_url}"])
        .arg(format!("{RELEASES}/latest"))
        .output()
        .ok()?;
    let answer = String::from_utf8(output.stdout).ok()?;
    let latest = released(answer.lines().last()?)?;
    (latest > current()).then_some(latest)
}

pub fn current() -> Version {
    parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

pub fn page(version: Version) -> String {
    format!("{RELEASES}/tag/v{}", text(version))
}

pub fn text([major, minor, patch]: Version) -> String {
    format!("{major}.{minor}.{patch}")
}

fn released(address: &str) -> Option<Version> {
    parse(address.strip_prefix(RELEASES)?.strip_prefix("/tag/v")?)
}

fn parse(text: &str) -> Option<Version> {
    let numbers: Result<Vec<u32>, _> = text.split('.').map(str::parse).collect();
    numbers.ok()?.try_into().ok()
}

/// Comes with the system: Windows and macOS have the same one.
fn curl() -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;

        /// Don't flash a console window.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut curl = Command::new(PathBuf::from(windows).join(r"System32\curl.exe"));
        curl.creation_flags(CREATE_NO_WINDOW);
        curl
    }
    #[cfg(not(windows))]
    Command::new(PathBuf::from("/usr/bin/curl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_release_page_names_a_version() {
        assert_eq!(released(&page([0, 10, 2])), Some([0, 10, 2]));
        for wrong in [
            "",
            "https://github.com/z3nghoul/rusted-ring-map/releases",
            "https://github.com/z3nghoul/rusted-ring-map/releases/tag/v1.0",
            "https://github.com/z3nghoul/rusted-ring-map/releases/tag/v1.0.0-beta",
            "https://example.com/releases/tag/v9.9.9",
        ] {
            assert_eq!(released(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(parse("0.10.0") > parse("0.9.9"));
        assert!(parse("1.0.0") > parse("0.99.0"));
        assert_ne!(current(), [0, 0, 0]);
    }
}
