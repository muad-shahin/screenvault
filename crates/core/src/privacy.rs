//! Privacy guard: decides, from the foreground process/title alone,
//! whether a frame may be captured at all.
//!
//! The pipeline checks this BEFORE capturing pixels, OCR, or storage, so
//! a skipped window leaves no trace — no image, no OCR text, no title in
//! the database. Matching is case-insensitive substring against both the
//! process name and the window title (Unicode lowercase, so Arabic
//! titles compare correctly and simply never match the Latin list).
//!
//! Two layers:
//! - Built-in sensitive list ([`BUILTIN_SENSITIVE`]), toggleable via
//!   `Settings::sensitive_guard_enabled`.
//! - The user's custom blacklist, always enforced (an explicit user rule
//!   must not be silently disabled by toggling the built-in guard).

use crate::foreground::ForegroundWindow;
use crate::types::Settings;

/// Built-in sensitive substrings (lowercase). Deliberately broad: a false
/// positive costs one skipped frame; a false negative stores a password
/// manager screenshot. `"bank"`/`"chase"` can false-positive on innocent
/// titles (e.g. "data bank notes") — acceptable for a guard whose whole
/// job is erring on the side of not recording, and users can disable the
/// built-in list while keeping their own blacklist.
pub const BUILTIN_SENSITIVE: &[&str] = &[
    // Password managers / credential stores
    "1password",
    "bitwarden",
    "keepass",
    "lastpass",
    "dashlane",
    "credential manager",
    "authenticator",
    // OS security surfaces
    "windows security",
    "securityhealth",
    "windows defender",
    // Private browsing
    "inprivate",
    "incognito",
    "private browsing",
    // Banking / payments
    "bank",
    "banking",
    "chase",
    "wells fargo",
    "bank of america",
    "paypal",
    // Generic credential prompts
    "password",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivacyDecision {
    Allow,
    /// Skip capture entirely. Reason names the matched rule (the pattern,
    /// never the window title itself) so it is safe to log.
    Skip(String),
}

impl PrivacyDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, PrivacyDecision::Allow)
    }
}

#[derive(Debug, Clone)]
pub struct PrivacyGuard {
    sensitive_enabled: bool,
    custom_blacklist: Vec<String>, // stored lowercased
}

impl PrivacyGuard {
    pub fn new(sensitive_enabled: bool, custom_blacklist: Vec<String>) -> Self {
        Self {
            sensitive_enabled,
            custom_blacklist: custom_blacklist
                .into_iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect(),
        }
    }

    pub fn from_settings(settings: &Settings) -> Self {
        Self::new(
            settings.sensitive_guard_enabled,
            settings.custom_blacklist.clone(),
        )
    }

    /// Check a foreground window. `None` (unknown foreground) is allowed:
    /// there is nothing to match, and refusing all capture whenever the
    /// desktop is focused would make the app useless. Documented tradeoff.
    pub fn check(&self, window: Option<&ForegroundWindow>) -> PrivacyDecision {
        let Some(window) = window else {
            return PrivacyDecision::Allow;
        };
        let process = window.process_name.to_lowercase();
        let title = window.window_title.to_lowercase();

        // Custom rules first: they are the user's explicit instruction.
        for pattern in &self.custom_blacklist {
            if process.contains(pattern) || title.contains(pattern) {
                return PrivacyDecision::Skip(format!("custom blacklist: {pattern}"));
            }
        }
        if self.sensitive_enabled {
            for pattern in BUILTIN_SENSITIVE {
                if process.contains(pattern) || title.contains(pattern) {
                    return PrivacyDecision::Skip(format!("sensitive: {pattern}"));
                }
            }
        }
        PrivacyDecision::Allow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(process: &str, title: &str) -> ForegroundWindow {
        ForegroundWindow {
            process_name: process.into(),
            display_name: String::new(),
            window_title: title.into(),
        }
    }

    #[test]
    fn builtin_sensitive_apps_skip() {
        let guard = PrivacyGuard::new(true, vec![]);
        for (process, title) in [
            ("1Password.exe", "1Password"),
            ("Bitwarden.exe", "Vault"),
            ("KeePass.exe", "Database.kdbx"),
            ("SecurityHealthHost.exe", "Windows Security"),
            ("msedge.exe", "New InPrivate tab"),
            ("chrome.exe", "New Tab - Incognito"),
            ("firefox.exe", "Private Browsing"),
            ("chrome.exe", "Chase Online Banking"),
            ("chrome.exe", "Wells Fargo - Sign On"),
            ("chrome.exe", "PayPal Summary"),
            ("app.exe", "Enter your password"),
        ] {
            let decision = guard.check(Some(&win(process, title)));
            assert!(
                matches!(decision, PrivacyDecision::Skip(_)),
                "{process} / {title} should skip, got {decision:?}"
            );
        }
    }

    #[test]
    fn matching_is_case_insensitive() {
        let guard = PrivacyGuard::new(true, vec![]);
        assert!(!guard.check(Some(&win("1PASSWORD.EXE", ""))).is_allowed());
        assert!(!guard
            .check(Some(&win("chrome.exe", "MY BANK ACCOUNT")))
            .is_allowed());
    }

    #[test]
    fn ordinary_and_arabic_windows_pass() {
        let guard = PrivacyGuard::new(true, vec![]);
        assert!(guard
            .check(Some(&win("Code.exe", "main.rs - screenvault")))
            .is_allowed());
        // Arabic title/process: no Latin pattern matches, passes through.
        assert!(guard
            .check(Some(&win("notepad.exe", "ملاحظات الاجتماع - المفكرة")))
            .is_allowed());
        assert!(guard.check(None).is_allowed());
    }

    #[test]
    fn custom_blacklist_matches_process_or_title() {
        let guard = PrivacyGuard::new(true, vec!["Slack".into(), "secret project".into()]);
        assert!(!guard.check(Some(&win("slack.exe", "general"))).is_allowed());
        assert!(!guard
            .check(Some(&win("Code.exe", "Secret Project plan.md")))
            .is_allowed());
        assert!(guard
            .check(Some(&win("Code.exe", "readme.md")))
            .is_allowed());
    }

    #[test]
    fn disabling_builtin_guard_keeps_custom_blacklist() {
        let guard = PrivacyGuard::new(false, vec!["slack".into()]);
        assert!(guard.check(Some(&win("1Password.exe", ""))).is_allowed());
        assert!(!guard.check(Some(&win("slack.exe", ""))).is_allowed());
    }

    #[test]
    fn skip_reason_never_contains_title() {
        let guard = PrivacyGuard::new(true, vec![]);
        let decision = guard.check(Some(&win("chrome.exe", "Chase - account 12345 secret")));
        match decision {
            PrivacyDecision::Skip(reason) => {
                assert!(!reason.contains("12345"));
                assert!(!reason.contains("secret"));
            }
            PrivacyDecision::Allow => panic!("should skip"),
        }
    }
}
