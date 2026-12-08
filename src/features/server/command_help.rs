//! Ujednolicony rejestr pomocy dla wszystkich komend wbudowanych oraz komend modów (`/help [komenda]`).
//! Wszystkie opisy, składnia i przykłady pobierane są z `core::i18n` (EN/PL); bez platformowych `#[cfg]`.

use crate::core::i18n::{t, t_fmt};
use crate::features::modding::{find_mod_command, get_all_mod_commands};

use super::permissions::PermissionLevel;

#[derive(Copy, Clone, Debug)]
pub struct CommandHelpEntry {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub min_level: PermissionLevel,
    pub desc_key: &'static str,
    pub usage_key: &'static str,
    pub example_key: &'static str,
}

macro_rules! cmd_entry {
    ($name:literal, $aliases:expr, $lvl:expr) => {
        CommandHelpEntry {
            name: $name,
            aliases: $aliases,
            min_level: $lvl,
            desc_key: concat!("cmd.help.", $name, ".desc"),
            usage_key: concat!("cmd.help.", $name, ".usage"),
            example_key: concat!("cmd.help.", $name, ".example"),
        }
    };
}

pub const BUILTIN_COMMANDS: &[CommandHelpEntry] = &[
    cmd_entry!("help", &["?"], PermissionLevel::Player),
    cmd_entry!("list", &[], PermissionLevel::Player),
    cmd_entry!("msg", &["tell", "w"], PermissionLevel::Player),
    cmd_entry!("tps", &[], PermissionLevel::Player),
    cmd_entry!("perms", &[], PermissionLevel::Player),
    cmd_entry!("time", &[], PermissionLevel::Player),
    cmd_entry!("weather", &[], PermissionLevel::Player),
    cmd_entry!("mobs", &["moblist", "listmobs"], PermissionLevel::Player),
    cmd_entry!("reloadchunks", &[], PermissionLevel::Player),
    cmd_entry!("debug", &[], PermissionLevel::Player),
    cmd_entry!("kick", &[], PermissionLevel::Moderator),
    cmd_entry!("spawn", &[], PermissionLevel::GameMaster),
    cmd_entry!("back", &[], PermissionLevel::Player),
    cmd_entry!("tpa", &[], PermissionLevel::Player),
    cmd_entry!("tpahere", &[], PermissionLevel::Player),
    cmd_entry!("tpaccept", &["tpyes"], PermissionLevel::Player),
    cmd_entry!("tpdeny", &["tpno"], PermissionLevel::Player),
    cmd_entry!("gamemode", &["gm"], PermissionLevel::GameMaster),
    cmd_entry!("fly", &[], PermissionLevel::GameMaster),
    cmd_entry!("god", &[], PermissionLevel::GameMaster),
    cmd_entry!("setspawn", &[], PermissionLevel::GameMaster),
    cmd_entry!("give", &[], PermissionLevel::GameMaster),
    cmd_entry!("tp", &["teleport"], PermissionLevel::GameMaster),
    cmd_entry!("heal", &[], PermissionLevel::GameMaster),
    cmd_entry!("kill", &[], PermissionLevel::GameMaster),
    cmd_entry!("clear", &[], PermissionLevel::GameMaster),
    cmd_entry!("effect", &[], PermissionLevel::GameMaster),
    cmd_entry!("spawnmob", &[], PermissionLevel::GameMaster),
    cmd_entry!("seed", &[], PermissionLevel::GameMaster),
    cmd_entry!("locate", &[], PermissionLevel::GameMaster),
    cmd_entry!("difficulty", &[], PermissionLevel::GameMaster),
    cmd_entry!("ban", &[], PermissionLevel::Admin),
    cmd_entry!("unban", &["pardon"], PermissionLevel::Admin),
    cmd_entry!("banlist", &[], PermissionLevel::Admin),
    cmd_entry!("op", &[], PermissionLevel::Admin),
    cmd_entry!("deop", &[], PermissionLevel::Admin),
    cmd_entry!("say", &[], PermissionLevel::Admin),
    cmd_entry!("status", &[], PermissionLevel::Admin),
    cmd_entry!("save-all", &[], PermissionLevel::Admin),
    cmd_entry!("script", &[], PermissionLevel::Admin),
    cmd_entry!("stop", &["exit", "quit"], PermissionLevel::Owner),
];

/// Resolves a canonical built-in command or alias (leading `/` optional).
pub fn find_builtin_command(query: &str) -> Option<&'static CommandHelpEntry> {
    let key = query.trim().trim_start_matches('/').to_ascii_lowercase();
    BUILTIN_COMMANDS.iter().find(|entry| {
        entry.name == key || entry.aliases.iter().any(|alias| *alias == key)
    })
}

/// Returns sorted command names (canonical + aliases + loaded mod commands) for chat Tab-completion.
pub fn all_command_names_for_completion() -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(BUILTIN_COMMANDS.len() + 16);
    for entry in BUILTIN_COMMANDS {
        names.push(entry.name.to_string());
        for &alias in entry.aliases {
            if alias != "?" {
                names.push(alias.to_string());
            }
        }
    }
    for (mod_name, _) in get_all_mod_commands() {
        if !names.iter().any(|n| n == &mod_name) {
            names.push(mod_name);
        }
    }
    names.sort();
    names.dedup();
    names
}

/// Builds the summary `/help` output filtered to commands visible at `level`.
pub fn format_help_summary(
    level: PermissionLevel,
    allow_spawn: bool,
    allow_back: bool,
    allow_tpa: bool,
) -> Vec<String> {
    let mut lines = vec![
        "Commands: /help, /list, /msg <player> <msg>, /tps, /time query, /weather query, /perms"
            .to_string(),
    ];
    let mut player_tp = Vec::new();
    if allow_spawn {
        player_tp.push("/spawn");
    }
    if allow_back {
        player_tp.push("/back");
    }
    if allow_tpa {
        player_tp.extend(["/tpa", "/tpahere", "/tpaccept", "/tpdeny"]);
    }
    if !player_tp.is_empty() {
        lines.push(format!("Player teleport: {}", player_tp.join(", ")));
    }
    if level >= PermissionLevel::Moderator {
        lines.push("Moderator (1+): /kick <player> [reason], /perms <player>".to_string());
    }
    if level >= PermissionLevel::GameMaster {
        lines.push(
            "GameMaster (2+): /gamemode, /fly, /god, /setspawn, /give, /tp, /time set, /weather, /heal, /kill, /clear, /effect, /spawnmob, /seed, /locate"
                .to_string(),
        );
    }
    if level >= PermissionLevel::Admin {
        lines.push(
            "Admin (3+): /op, /deop, /ban, /unban, /banlist, /say, /status, /save-all, /script"
                .to_string(),
        );
    }
    if level >= PermissionLevel::Owner {
        lines.push("Owner (4): /stop".to_string());
    }
    let mod_cmds = get_all_mod_commands();
    if !mod_cmds.is_empty() {
        let joined = mod_cmds
            .iter()
            .map(|(n, _)| format!("/{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(t_fmt("cmd.help.mod_header", &[&joined]));
    }
    lines.push(t("cmd.help.summary_tip").to_string());
    lines
}

/// Formats detailed localized help for `/help <command>` (built-in, alias, or mod command).
pub fn format_command_help(query: &str, allow_spawn: bool) -> Result<Vec<String>, String> {
    let cleaned = query.trim().trim_start_matches('/').to_ascii_lowercase();
    if let Some(entry) = find_builtin_command(&cleaned) {
        let effective_level = if entry.name == "spawn" && allow_spawn {
            PermissionLevel::Player
        } else {
            entry.min_level
        };
        let mut lines = Vec::with_capacity(5);
        lines.push(t_fmt("cmd.help.header", &[entry.name]));
        lines.push(t(entry.desc_key).to_string());
        lines.push(t_fmt("cmd.help.usage_label", &[t(entry.usage_key)]));
        lines.push(t_fmt("cmd.help.example_label", &[t(entry.example_key)]));
        if !entry.aliases.is_empty() {
            let aliases = entry
                .aliases
                .iter()
                .map(|a| format!("/{a}"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(t_fmt("cmd.help.aliases", &[&aliases]));
        }
        let lvl_str = effective_level.to_u8().to_string();
        lines.push(t_fmt(
            "cmd.help.permission",
            &[effective_level.name(), &lvl_str],
        ));
        return Ok(lines);
    }

    if let Some(mod_cmd) = find_mod_command(&cleaned) {
        let mut lines = Vec::with_capacity(3);
        lines.push(t_fmt("cmd.help.header", &[&mod_cmd.name]));
        let detail = mod_cmd
            .help
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                let d = mod_cmd.description.trim();
                (!d.is_empty()).then_some(d)
            })
            .unwrap_or_else(|| t("cmd.help.mod_default_desc"));
        lines.push(detail.to_string());
        let usage = format!("/{}", mod_cmd.name);
        lines.push(t_fmt("cmd.help.usage_label", &[&usage]));
        return Ok(lines);
    }

    Err(t_fmt("cmd.help.unknown", &[&cleaned]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::i18n::{translate_lang, Language};

    #[test]
    fn every_builtin_command_has_non_empty_en_and_pl_help() {
        for entry in BUILTIN_COMMANDS {
            for &lang in &[Language::English, Language::Polish] {
                let desc = translate_lang(lang, entry.desc_key);
                let usage = translate_lang(lang, entry.usage_key);
                let example = translate_lang(lang, entry.example_key);
                assert!(
                    !desc.is_empty(),
                    "missing {:?} description for /{}",
                    lang,
                    entry.name
                );
                assert!(
                    !usage.is_empty(),
                    "missing {:?} usage for /{}",
                    lang,
                    entry.name
                );
                assert!(
                    !example.is_empty(),
                    "missing {:?} example for /{}",
                    lang,
                    entry.name
                );
            }
        }
    }

    #[test]
    fn aliases_resolve_to_canonical_help_and_unknown_returns_error() {
        let tell_help = format_command_help("tell", false).expect("/help tell should resolve");
        assert!(tell_help[0].contains("/msg"));
        assert!(tell_help.iter().any(|l| l.contains("/w")));

        let w_help = format_command_help("/w", false).expect("/help /w should resolve");
        assert_eq!(tell_help, w_help);

        let locate_help =
            format_command_help("locate", false).expect("/help locate should resolve");
        assert!(locate_help.iter().any(|l| l.contains("/locate")));

        let err = format_command_help("nonexistent_cmd", false).unwrap_err();
        assert!(err.contains("nonexistent_cmd"));
    }
}
