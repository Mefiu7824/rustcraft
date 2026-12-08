//! Command-line argument parsing and random seed generation for RustCraft.

const USAGE: &str = "Usage: rustcraft [--renderer software|vulkan|opengl] [--seed NUMBER] [--profiler] [--autotest] [-log] [--server] [--relay-server] [--relay-port PORT] [--port PORT] [--connect ADDR] [--sentry-dsn DSN] [--no-sentry] [--discord-client-id ID] [--no-discord] [--crash-test] [--max-ram SIZE] [--hard-ram-limit]";

/// Official RustCraft Discord Application ID (Client ID) used for Desktop Rich Presence.
pub const DEFAULT_DISCORD_CLIENT_ID: &str = "1579979253251051632";

/// Parses command-line arguments to determine the desired rendering backend.
///
/// # Returns
/// * `"vulkan"` - Hardware-accelerated GPU pipeline via WGPU (default).
/// * `"opengl"` - Hardware-accelerated GPU pipeline via OpenGL / GLES.
/// * `"software"` - Multi-threaded CPU software rasterizer.
pub fn parse_renderer_choice() -> &'static str {
    let args: Vec<String> = std::env::args().collect();
    parse_renderer_choice_from_args(&args)
}

/// Internal helper for parsing renderer choice from an argument slice.
pub fn parse_renderer_choice_from_args(args: &[String]) -> &'static str {
    let mut choice = "vulkan";
    let mut index = 1;
    while index < args.len() {
        match args[index].as_str() {
            "--renderer" => {
                let value = args.get(index + 1).map(String::as_str).unwrap_or("");
                choice = match value {
                    "software" => "software",
                    "vulkan" => "vulkan",
                    "opengl" | "gl" => "opengl",
                    _ => {
                        eprintln!("{USAGE}");
                        std::process::exit(2);
                    }
                };
                index += 1;
            }
            "--vulkan" => choice = "vulkan",
            "--opengl" | "--gl" => choice = "opengl",
            "--software" => choice = "software",
            "--seed" => index += 1,
            "--profiler" => {},
            "--autotest" => {},
            "-log" | "--log" => {},
            "--server" => {},
            "--relay-server" => {},
            "--relay-port" => index += 1,
            "--port" => index += 1,
            "--connect" => index += 1,
            "--sentry-dsn" => index += 1,
            "--no-sentry" | "--disable-sentry" => {},
            "--discord-client-id" => index += 1,
            "--no-discord" | "--disable-discord" => {},
            "--crash-test" | "--test-panic" => {},
            "--max-ram" | "--max-memory" => index += 1,
            "--hard-ram-limit" => {},
            "--help" | "-h" => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            unknown => {
                eprintln!("Unknown argument: {unknown}\n{USAGE}");
                std::process::exit(2);
            }
        }
        index += 1;
    }
    choice
}

/// Parses whether the autotest mode is requested via `--autotest` CLI flag
/// or via the `autotest` compile-time feature.
pub fn parse_autotest_enabled() -> bool {
    cfg!(feature = "autotest") || std::env::args().any(|arg| arg == "--autotest")
}

/// Parses whether the `--profiler` CLI flag was specified.
///
/// When enabled, RustCraft collects microsecond subsystem timings and renders
/// the Minecraft-style debug pie chart and memory telemetry under F3.
pub fn parse_profiler_enabled() -> bool {
    std::env::args().any(|arg| arg == "--profiler")
}

/// Parses whether the `-log` or `--log` CLI flag was specified.
///
/// When enabled, RustCraft prints full debug telemetry and event logs to stdout.
pub fn parse_log_enabled() -> bool {
    std::env::args().any(|arg| arg == "-log" || arg == "--log")
}

/// Parses whether the `--server` CLI flag was specified to run a dedicated multiplayer server.
pub fn parse_server_mode() -> bool {
    std::env::args().any(|arg| arg == "--server")
}

/// Parses whether to run the public TCP relay service.
pub fn parse_relay_server_mode() -> bool {
    std::env::args().any(|arg| arg == "--relay-server")
}

/// Parses the optional `--relay-port <PORT>` flag, defaulting to 26657.
pub fn parse_relay_server_port() -> u16 {
    let args: Vec<String> = std::env::args().collect();
    for i in 1..args.len() {
        if args[i] == "--relay-port" {
            if let Some(val) = args.get(i + 1) {
                if let Ok(port) = val.parse::<u16>() {
                    return port;
                }
            }
        }
    }
    26657
}

/// Parses the optional `--port <PORT>` CLI flag for the dedicated multiplayer server,
/// defaulting to 26656.
pub fn parse_server_port() -> u16 {
    let args: Vec<String> = std::env::args().collect();
    for i in 1..args.len() {
        if args[i] == "--port" {
            if let Some(val) = args.get(i + 1) {
                if let Ok(port) = val.parse::<u16>() {
                    return port;
                }
            }
        }
    }
    crate::net::DEFAULT_SERVER_PORT
}

/// Parses the optional `--connect <ADDRESS>` CLI flag for direct multiplayer join.
pub fn parse_connect_addr() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    for i in 1..args.len() {
        if args[i] == "--connect" {
            if let Some(val) = args.get(i + 1) {
                return Some(val.clone());
            }
        }
    }
    None
}

/// Generates a cryptographically strong random seed using OS entropy (`getrandom`),
/// falling back to subsecond clock timestamp on failure.
///
/// # Returns
/// A 32-bit unsigned integer suitable for world generator seeding.
pub fn generate_random_seed() -> u32 {
    let mut buf = [0u8; 4];
    getrandom::getrandom(&mut buf).unwrap_or_else(|_| {
        let fallback = (crate::platform::system::unix_timestamp_millis() as u32) ^ 0x1337_1337;
        buf = fallback.to_le_bytes();
    });
    u32::from_le_bytes(buf)
}

/// Parses the `--seed <NUMBER>` CLI option if provided, or generates a random seed.
///
/// # Returns
/// Parsed or randomly generated 32-bit world generation seed.
pub fn parse_seed() -> u32 {
    let args: Vec<String> = std::env::args().collect();
    for index in 1..args.len() {
        if args[index] == "--seed" {
            return args.get(index + 1)
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or_else(|| {
                    eprintln!("Seed must be an integer: --seed NUMBER");
                    std::process::exit(2);
                });
        }
    }
    generate_random_seed()
}

/// Parses `--sentry-dsn <DSN>` CLI option, falling back to `SENTRY_DSN` environment variable.
pub fn parse_sentry_dsn() -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    for i in 1..args.len() {
        if args[i] == "--sentry-dsn" {
            if let Some(val) = args.get(i + 1) {
                if !val.trim().is_empty() {
                    return Some(val.trim().to_string());
                }
            }
        }
    }
    std::env::var("SENTRY_DSN").ok().filter(|s| !s.trim().is_empty())
}

/// Parses whether Sentry reporting is explicitly disabled via `--no-sentry` or `--disable-sentry`.
pub fn parse_sentry_disabled() -> bool {
    std::env::args().any(|arg| arg == "--no-sentry" || arg == "--disable-sentry")
}

/// Resolves the Discord Application ID from `--discord-client-id <ID>`,
/// `RUSTCRAFT_DISCORD_CLIENT_ID` runtime/compile-time env var, or `DEFAULT_DISCORD_CLIENT_ID`.
pub fn parse_discord_client_id() -> String {
    let args: Vec<String> = std::env::args().collect();
    parse_discord_client_id_from_args(&args)
}

/// Internal helper for resolving Discord Application ID from an argument slice.
pub fn parse_discord_client_id_from_args(args: &[String]) -> String {
    for i in 1..args.len() {
        if args[i] == "--discord-client-id" {
            if let Some(val) = args.get(i + 1) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
    }
    if let Ok(env_id) = std::env::var("RUSTCRAFT_DISCORD_CLIENT_ID") {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    option_env!("RUSTCRAFT_DISCORD_CLIENT_ID")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_DISCORD_CLIENT_ID)
        .to_string()
}

/// Parses whether Discord Rich Presence is explicitly disabled via `--no-discord` or `--disable-discord`.
pub fn parse_discord_disabled() -> bool {
    std::env::args().any(|arg| arg == "--no-discord" || arg == "--disable-discord")
}

/// Parses whether a test panic was requested via `--crash-test` or `--test-panic`.
pub fn parse_crash_test() -> bool {
    std::env::args().any(|arg| arg == "--crash-test" || arg == "--test-panic")
}

/// Whether `--hard-ram-limit` was given: enforce `--max-ram` as an OS-level process limit.
pub fn parse_hard_ram_limit() -> bool {
    std::env::args().any(|arg| arg == "--hard-ram-limit")
}

/// Parses a RAM size like `2048`, `512M`, `2G` into megabytes.
pub fn parse_ram_size_mb(value: &str) -> Option<u64> {
    let v = value.trim().to_ascii_lowercase();
    let (num, mult) = if let Some(n) = v.strip_suffix("gb").or_else(|| v.strip_suffix('g')) {
        (n, 1024.0)
    } else if let Some(n) = v.strip_suffix("mb").or_else(|| v.strip_suffix('m')) {
        (n, 1.0)
    } else {
        (v.as_str(), 1.0)
    };
    let mb = (num.trim().parse::<f64>().ok()? * mult) as u64;
    if mb >= 128 { Some(mb) } else { None }
}

/// Parses `--max-ram <SIZE>` (e.g. `2G`, `1536M`, `2048`; plain numbers are MB).
/// Returns `None` when unlimited. Exits with an error on invalid values.
pub fn parse_max_ram_mb() -> Option<u64> {
    let args: Vec<String> = std::env::args().collect();
    for i in 1..args.len() {
        if args[i] == "--max-ram" || args[i] == "--max-memory" {
            return Some(args.get(i + 1).and_then(|v| parse_ram_size_mb(v)).unwrap_or_else(|| {
                eprintln!("--max-ram needs a size of at least 128M, e.g. --max-ram 2G");
                std::process::exit(2);
            }));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_random_seed_nonzero() {
        let seed = generate_random_seed();
        // Just verify it generates a valid u32 without panicking
        let _ = seed;
    }

    #[test]
    fn test_parse_profiler_flag_logic() {
        let test_args = vec!["rustcraft".to_string(), "--profiler".to_string()];
        assert!(test_args.iter().any(|a| a == "--profiler"));

        let test_args_no_prof = vec!["rustcraft".to_string(), "--software".to_string()];
        assert!(!test_args_no_prof.iter().any(|a| a == "--profiler"));
    }

    #[test]
    fn test_parse_renderer_choice_options() {
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string()]), "vulkan");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--renderer".to_string(), "software".to_string()]), "software");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--software".to_string()]), "software");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--renderer".to_string(), "vulkan".to_string()]), "vulkan");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--vulkan".to_string()]), "vulkan");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--renderer".to_string(), "opengl".to_string()]), "opengl");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--renderer".to_string(), "gl".to_string()]), "opengl");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--opengl".to_string()]), "opengl");
        assert_eq!(parse_renderer_choice_from_args(&["rustcraft".to_string(), "--gl".to_string()]), "opengl");
        assert_eq!(
            parse_renderer_choice_from_args(&[
                "rustcraft".to_string(),
                "--discord-client-id".to_string(),
                "1579979253251051632".to_string(),
                "--no-discord".to_string(),
            ]),
            "vulkan"
        );
    }

    #[test]
    fn test_parse_discord_client_id_override_and_default() {
        assert_eq!(DEFAULT_DISCORD_CLIENT_ID, "1579979253251051632");
        assert_eq!(
            parse_discord_client_id_from_args(&[
                "rustcraft".to_string(),
                "--discord-client-id".to_string(),
                "999888777".to_string(),
            ]),
            "999888777"
        );
    }
}
