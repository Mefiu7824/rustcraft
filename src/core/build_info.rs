//! Compile-time build information, git commit/author metadata, platform telemetry, and compiler flags.

pub const GIT_COMMIT: &str = env!("RUSTCRAFT_GIT_COMMIT");
pub const VERSION: &str = GIT_COMMIT;
pub const CARGO_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_AUTHOR: &str = env!("RUSTCRAFT_GIT_AUTHOR");
pub const VERSION_FULL: &str = env!("RUSTCRAFT_VERSION_FULL");
pub const BUILD_DATETIME: &str = env!("RUSTCRAFT_BUILD_DATETIME");
pub const BUILD_PROFILE: &str = env!("RUSTCRAFT_BUILD_PROFILE");
pub const BUILD_TARGET: &str = env!("RUSTCRAFT_BUILD_TARGET");
pub const BUILD_PLATFORM: &str = env!("RUSTCRAFT_BUILD_PLATFORM");
pub const BUILD_FLAGS: &str = env!("RUSTCRAFT_BUILD_FLAGS");
pub const BUILD_INFO: &str = env!("RUSTCRAFT_BUILD_INFO");

/// Returns the formatted build information string (version, commit, author, profile, date/time, platform, flags).
#[inline]
pub fn get_build_info() -> &'static str {
    BUILD_INFO
}

/// Prints build metadata unconditionally to stdout on startup, even when debug logging is disabled.
pub fn print_startup_banner() {
    println!("================================================================");
    println!(" {}", BUILD_INFO);
    println!(
        " Commit: {} | Author: {} | Target: {}",
        GIT_COMMIT, GIT_AUTHOR, BUILD_TARGET
    );
    println!("================================================================");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_info_contents() {
        let info = get_build_info();
        assert!(!info.is_empty(), "Build info string must not be empty");
        assert_eq!(VERSION, GIT_COMMIT, "Primary VERSION must match GIT_COMMIT");
        assert!(
            info.starts_with(&format!("RustCraft {GIT_COMMIT}")),
            "Build info must lead with RustCraft commit identifier"
        );
        assert!(!GIT_COMMIT.is_empty(), "Git commit must not be empty");
        assert!(!GIT_AUTHOR.is_empty(), "Git author must not be empty");
        assert!(VERSION_FULL.starts_with(GIT_COMMIT), "VERSION_FULL must start with short commit id");
        assert!(VERSION_FULL.contains(GIT_AUTHOR), "VERSION_FULL must contain commit author");
        assert!(info.contains(GIT_COMMIT), "Build info must contain short commit id");
        assert!(info.contains(GIT_AUTHOR), "Build info must contain commit author");
        assert!(!BUILD_DATETIME.is_empty(), "Build datetime must not be empty");
        assert!(!BUILD_PLATFORM.is_empty(), "Build platform must not be empty");
        assert!(!BUILD_PROFILE.is_empty(), "Build profile must not be empty");
        assert!(!BUILD_FLAGS.is_empty(), "Build flags must not be empty");
        println!("Test build info output: {}", info);
    }
}

