//! Tells when GitHub has a newer release. Only links to it: installing stays with the user.
use crate::{credit::REPO, github, poll};
use eframe::egui;
use serde_json::Value;
use std::time::Duration;

const LATEST: &str = "https://api.github.com/repos/hectorolisan/dynamic-island/releases/latest";
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);

type Version = (u32, u32, u32);

/// `v1.2.3` or `1.2.3`; anything else (`-beta`) is not offered.
fn version(tag: &str) -> Option<Version> {
    let mut parts = tag.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let found = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(found)
}

fn newer(tag: &str, current: &str) -> bool {
    version(tag).zip(version(current)).is_some_and(|(new, old)| new > old)
}

fn latest(agent: &ureq::Agent) -> Option<String> {
    let release: Value = agent
        .get(LATEST)
        .header("User-Agent", "dynamic-island")
        .header("Accept", "application/vnd.github+json")
        .call()
        .ok()?
        .body_mut()
        .read_json()
        .ok()?;
    let tag = release.get("tag_name")?.as_str()?;
    newer(tag, env!("CARGO_PKG_VERSION")).then(|| tag.to_owned())
}

pub struct Update {
    tag: poll::Shared<Option<String>>,
}

impl Update {
    pub fn new(ctx: &egui::Context) -> Self {
        let make = || {
            let agent = github::agent();
            let mut found = None;
            // A failed check keeps what an earlier one found.
            move || {
                found = latest(&agent).or(found.take());
                found.clone()
            }
        };
        Self {
            // The Store updates what it installs.
            tag: poll::spawn(ctx, EVERY, !crate::system::from_store(), make),
        }
    }

    /// Tag of the newer release and its page.
    pub fn available(&self) -> Option<(String, String)> {
        let tag = self.tag.get()?;
        let url = format!("{REPO}/releases/tag/{tag}");
        Some((tag, url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numbers_not_text() {
        assert!(newer("v0.10.0", "0.9.9"));
        assert!(newer("1.0.0", "0.1.4"));
        assert!(!newer("v0.1.4", "0.1.4"));
        assert!(!newer("v0.1.3", "0.1.4"));
    }

    #[test]
    fn ignores_odd_tags() {
        for tag in ["", "nightly", "v1.0", "v1.0.0-beta", "v1.0.0.1", "v2.0.0/../x"] {
            assert!(!newer(tag, "0.1.4"), "{tag:?}");
        }
    }
}
