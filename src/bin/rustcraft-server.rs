use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
RustCraft headless server, relay, and scripting DX CLI

Usage:
  rustcraft-server --relay-server [--relay-port PORT]
  rustcraft-server --server [--port PORT] [--seed SEED]
  rustcraft-server --test-script PATH [--plugin-dir DIR]... [--gamemode-dir DIR]
  rustcraft-server --emit-lua-types [PATH]
";

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Relay {
        port: u16,
    },
    Server {
        port: u16,
        seed: u32,
    },
    TestScript {
        script_path: PathBuf,
        plugin_dirs: Vec<PathBuf>,
        gamemode_dir: Option<PathBuf>,
    },
    EmitLuaTypes {
        output_path: PathBuf,
    },
}

fn parse_args() -> Result<Mode, String> {
    parse_args_from(std::env::args().skip(1))
}

fn parse_args_from<I>(mut args: I) -> Result<Mode, String>
where
    I: Iterator<Item = String>,
{
    let mut mode = None;
    let mut relay_port = 26657;
    let mut server_port = rustcraft::net::DEFAULT_SERVER_PORT;
    let mut seed = 0;
    let mut test_script: Option<PathBuf> = None;
    let mut plugin_dirs: Vec<PathBuf> = Vec::new();
    let mut gamemode_dir: Option<PathBuf> = None;
    let mut types_output = PathBuf::from("types/rustcraft_api.lua");

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--relay-server" => {
                if mode.replace("relay").is_some() {
                    return Err("Choose only one primary mode.".to_string());
                }
            }
            "--server" => {
                if mode.replace("server").is_some() {
                    return Err("Choose only one primary mode.".to_string());
                }
            }
            "--test-script" => {
                if mode.replace("test-script").is_some() {
                    return Err("Choose only one primary mode.".to_string());
                }
                let path = args
                    .next()
                    .ok_or_else(|| "--test-script requires a path to a .lua file.".to_string())?;
                test_script = Some(PathBuf::from(path));
            }
            "--plugin-dir" => {
                let path = args
                    .next()
                    .ok_or_else(|| "--plugin-dir requires a directory path.".to_string())?;
                plugin_dirs.push(PathBuf::from(path));
            }
            "--gamemode-dir" => {
                let path = args
                    .next()
                    .ok_or_else(|| "--gamemode-dir requires a directory path.".to_string())?;
                gamemode_dir = Some(PathBuf::from(path));
            }
            "--emit-lua-types" => {
                if mode.replace("emit-lua-types").is_some() {
                    return Err("Choose only one primary mode.".to_string());
                }
                if let Some(next_arg) = args.next() {
                    if !next_arg.starts_with('-') {
                        types_output = PathBuf::from(next_arg);
                    } else {
                        return Err(format!("Unexpected flag after --emit-lua-types: {next_arg}"));
                    }
                }
            }
            "--relay-port" => {
                relay_port = parse_port("--relay-port", args.next())?;
            }
            "--port" => {
                server_port = parse_port("--port", args.next())?;
            }
            "--seed" => {
                let value = args
                    .next()
                    .ok_or_else(|| "--seed requires a numeric or text seed.".to_string())?;
                seed = rustcraft::net::parse_seed_value(&value)
                    .ok_or_else(|| format!("Invalid seed: {value}"))?;
            }
            "--help" | "-h" => return Err(USAGE.to_string()),
            unknown => return Err(format!("Unknown argument: {unknown}\n\n{USAGE}")),
        }
    }

    match mode {
        Some("relay") => Ok(Mode::Relay { port: relay_port }),
        Some("server") => Ok(Mode::Server {
            port: server_port,
            seed,
        }),
        Some("test-script") => Ok(Mode::TestScript {
            script_path: test_script.ok_or_else(|| USAGE.to_string())?,
            plugin_dirs,
            gamemode_dir,
        }),
        Some("emit-lua-types") => Ok(Mode::EmitLuaTypes {
            output_path: types_output,
        }),
        _ => Err(USAGE.to_string()),
    }
}

fn parse_port(name: &str, value: Option<String>) -> Result<u16, String> {
    let value = value.ok_or_else(|| format!("{name} requires a port number."))?;
    let port = value
        .parse::<u16>()
        .map_err(|_| format!("Invalid port for {name}: {value}"))?;
    if port == 0 {
        return Err(format!("Port for {name} must be between 1 and 65535."));
    }
    Ok(port)
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(Mode::Relay { port }) => {
            rustcraft::core::build_info::print_startup_banner();
            let address = format!("0.0.0.0:{port}");
            match rustcraft::net::run_relay_server(&address) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("Failed to start RustCraft relay: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Ok(Mode::Server { port, seed }) => {
            rustcraft::core::build_info::print_startup_banner();
            rustcraft::net::run_dedicated_server(port, seed);
            ExitCode::SUCCESS
        }
        Ok(Mode::TestScript {
            script_path,
            plugin_dirs,
            gamemode_dir,
        }) => {
            let plugin_refs: Vec<&std::path::Path> =
                plugin_dirs.iter().map(PathBuf::as_path).collect();
            let report = rustcraft::features::scripting::run_headless_test_script(
                &script_path,
                &plugin_refs,
                gamemode_dir.as_deref(),
            );
            for line in &report.logs {
                println!("{line}");
            }
            if report.passed {
                println!(
                    "PASS {} ({} assertion(s), {} tick(s))",
                    script_path.display(),
                    report.assertions,
                    report.ticks_simulated
                );
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "FAIL {} ({} assertion(s), {} tick(s)): {}",
                    script_path.display(),
                    report.assertions,
                    report.ticks_simulated,
                    report.error.as_deref().unwrap_or("unknown error")
                );
                ExitCode::FAILURE
            }
        }
        Ok(Mode::EmitLuaTypes { output_path }) => {
            match rustcraft::features::scripting::write_luals_definitions(&output_path) {
                Ok(lines) => {
                    println!(
                        "Wrote LuaLS API definitions ({lines} lines) to {}",
                        output_path.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("Failed to emit LuaLS types: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Err(message) => {
            eprintln!("{message}");
            if message == USAGE {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(2)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relay_port() {
        assert_eq!(
            parse_port("--relay-port", Some("8080".to_string())).unwrap(),
            8080
        );
    }

    #[test]
    fn rejects_invalid_and_zero_ports() {
        assert!(parse_port("--port", Some("0".to_string())).is_err());
        assert!(parse_port("--port", Some("not-a-port".to_string())).is_err());
        assert!(parse_port("--port", None).is_err());
    }

    #[test]
    fn parses_text_seed_and_preserves_default_zero_seed() {
        let parsed = parse_args_from(
            ["--server", "--port", "25566", "--seed", "anarchy"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(
            parsed,
            Mode::Server {
                port: 25566,
                seed: 3430793942
            }
        );

        let default_seed = parse_args_from(["--server"].into_iter().map(String::from)).unwrap();
        assert_eq!(
            default_seed,
            Mode::Server {
                port: rustcraft::net::DEFAULT_SERVER_PORT,
                seed: 0
            }
        );
    }

    #[test]
    fn parses_test_script_and_emit_lua_types_modes() {
        let test_mode = parse_args_from(
            [
                "--test-script",
                "tests/arena_test.lua",
                "--gamemode-dir",
                "gamemodes/parkour",
                "--plugin-dir",
                "plugins/essentials",
            ]
            .into_iter()
            .map(String::from),
        )
        .unwrap();
        assert_eq!(
            test_mode,
            Mode::TestScript {
                script_path: PathBuf::from("tests/arena_test.lua"),
                plugin_dirs: vec![PathBuf::from("plugins/essentials")],
                gamemode_dir: Some(PathBuf::from("gamemodes/parkour")),
            }
        );

        let default_types =
            parse_args_from(["--emit-lua-types"].into_iter().map(String::from)).unwrap();
        assert_eq!(
            default_types,
            Mode::EmitLuaTypes {
                output_path: PathBuf::from("types/rustcraft_api.lua"),
            }
        );

        let custom_types = parse_args_from(
            ["--emit-lua-types", "out/api.lua"]
                .into_iter()
                .map(String::from),
        )
        .unwrap();
        assert_eq!(
            custom_types,
            Mode::EmitLuaTypes {
                output_path: PathBuf::from("out/api.lua"),
            }
        );
    }
}
