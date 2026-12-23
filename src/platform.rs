//! Whether Rotom runs on a Mac. There it reads its secrets from the Keychain (`secrets.rs`), opens
//! a message in Slack with macOS's `open` (`actions.rs`), and drives Chrome and Slack desktop
//! through Cua Driver, a macOS app (`cua.rs`). On Linux, such as Prompting Time's cloud instance,
//! it has none of those: it reads its secrets from files of its own, and refuses Open, Sign in to
//! Devin, Devin's pages in Chrome, and requests, saying why.
//!
//! A debug build takes `ROTOM_TEST_PLATFORM`, `macos` or `linux`, instead of the system it runs
//! on, so the black-box tests run either's paths on any machine; a release build ignores it.

/// Whether Rotom runs on macOS.
pub fn mac() -> bool {
    #[cfg(debug_assertions)]
    if let Ok(platform) = std::env::var("ROTOM_TEST_PLATFORM") {
        return platform == "macos";
    }
    cfg!(target_os = "macos")
}
