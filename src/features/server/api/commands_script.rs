//! Dynamiczny rejestr komend serwerowych (`ScriptCommandRegistry`) integrowany z `ServerCore` i `/help`.
//! Obsługuje aliasy, `PermissionLevel`, flagę `player_only` oraz usuwanie po `OwnerId`.

use std::collections::HashMap;
use std::sync::Arc;

use super::super::core::ServerCore;
use super::super::permissions::PermissionLevel;
use super::types::OwnerId;

/// Kontekst wykonania dynamicznej komendy skryptowej/API.
#[derive(Clone, Debug)]
pub struct ScriptCommandContext {
    pub sender_id: Option<u32>,
    pub sender_name: String,
    pub permission_level: PermissionLevel,
    pub command: String,
    pub args: Vec<String>,
}

/// Sygnatura handlera dynamicznej komendy serwera.
pub type ScriptCommandHandler = Arc<dyn Fn(&mut ServerCore, &ScriptCommandContext) + Send + Sync>;

/// Definicja komendy rejestrowanej w `ScriptCommandRegistry`.
#[derive(Clone)]
pub struct ScriptCommandDef {
    pub owner: OwnerId,
    pub name: String,
    pub aliases: Vec<String>,
    pub permission: PermissionLevel,
    pub description: String,
    pub usage: String,
    pub player_only: bool,
    pub handler: ScriptCommandHandler,
}

/// Rejestr dynamicznych komend dodawanych przez natywne moduły i skrypty serwera.
#[derive(Default)]
pub struct ScriptCommandRegistry {
    commands: HashMap<String, ScriptCommandDef>,
    aliases: HashMap<String, String>,
}

impl ScriptCommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rejestruje nową komendę (lub nadpisuje istniejącą o tej samej nazwie).
    pub fn register(&mut self, mut def: ScriptCommandDef) -> Result<(), &'static str> {
        let name = normalize_cmd_name(&def.name);
        if name.is_empty() {
            return Err("Command name cannot be empty");
        }
        if self.commands.contains_key(&name) {
            self.unregister(&name);
        }
        def.name = name.clone();
        let mut clean_aliases = Vec::new();
        for raw_alias in &def.aliases {
            let alias = normalize_cmd_name(raw_alias);
            if !alias.is_empty() && alias != name && !clean_aliases.contains(&alias) {
                self.aliases.insert(alias.clone(), name.clone());
                clean_aliases.push(alias);
            }
        }
        def.aliases = clean_aliases;
        self.commands.insert(name, def);
        Ok(())
    }

    /// Wyrejestrowuje komendę oraz wszystkie wskazujące na nią aliasy.
    pub fn unregister(&mut self, name: &str) -> bool {
        let key = normalize_cmd_name(name);
        let canonical = self
            .aliases
            .get(&key)
            .cloned()
            .unwrap_or(key);
        if self.commands.remove(&canonical).is_none() {
            return false;
        }
        self.aliases.retain(|_, target| target != &canonical);
        true
    }

    /// Usuwa wszystkie komendy należące do podanego `OwnerId`. Zwraca liczbę usuniętych komend.
    pub fn remove_by_owner(&mut self, owner: OwnerId) -> usize {
        let names: Vec<String> = self
            .commands
            .values()
            .filter(|def| def.owner == owner)
            .map(|def| def.name.clone())
            .collect();
        let count = names.len();
        for name in names {
            self.unregister(&name);
        }
        count
    }

    /// Wyszukuje definicję komendy po głównej nazwie lub aliasie.
    pub fn resolve(&self, name_or_alias: &str) -> Option<&ScriptCommandDef> {
        let key = normalize_cmd_name(name_or_alias);
        if let Some(def) = self.commands.get(&key) {
            return Some(def);
        }
        self.aliases
            .get(&key)
            .and_then(|canonical| self.commands.get(canonical))
    }

    /// Klonuje definicję komendy wraz z `Arc` handlera do bezpiecznego wywołania na `&mut ServerCore`.
    pub fn resolve_cloned(&self, name_or_alias: &str) -> Option<ScriptCommandDef> {
        self.resolve(name_or_alias).cloned()
    }

    /// Zwraca posortowaną listę komend dostępnych dla danego poziomu uprawnień.
    pub fn list_for_level(&self, level: PermissionLevel) -> Vec<&ScriptCommandDef> {
        let mut list: Vec<&ScriptCommandDef> = self
            .commands
            .values()
            .filter(|def| level >= def.permission)
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    }

    /// Formatuje pojedynczą linię podsumowania dla `/help` (zwraca `None`, jeśli brak dostępnych komend).
    pub fn format_help_summary_line(&self, level: PermissionLevel) -> Option<String> {
        let list = self.list_for_level(level);
        if list.is_empty() {
            return None;
        }
        let names: Vec<String> = list.into_iter().map(|d| format!("/{}", d.name)).collect();
        Some(format!("Custom: {}", names.join(", ")))
    }

    /// Formatuje szczegółową pomoc dla `/help <command>` jeśli komenda jest zarejestrowana w rejestrze.
    pub fn format_command_help(&self, query: &str) -> Option<Vec<String>> {
        let def = self.resolve(query)?;
        let mut lines = Vec::new();
        let usage = if def.usage.trim().is_empty() {
            format!("/{}", def.name)
        } else {
            def.usage.clone()
        };
        let desc = if def.description.trim().is_empty() {
            "Custom server command."
        } else {
            def.description.as_str()
        };
        lines.push(format!("/{} - {}", def.name, desc));
        lines.push(format!("Usage: {usage}"));
        if !def.aliases.is_empty() {
            let alias_str: Vec<String> = def.aliases.iter().map(|a| format!("/{a}")).collect();
            lines.push(format!("Aliases: {}", alias_str.join(", ")));
        }
        lines.push(format!(
            "Permission: {} ({}+)",
            def.permission.name(),
            def.permission.to_u8()
        ));
        Some(lines)
    }

    /// Zwraca wszystkie nazwy głównych komend i aliasów do autouzupełniania.
    pub fn all_command_names(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .commands
            .keys()
            .chain(self.aliases.keys())
            .cloned()
            .collect();
        out.sort();
        out.dedup();
        out
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

fn normalize_cmd_name(raw: &str) -> String {
    raw.trim().trim_start_matches('/').to_ascii_lowercase()
}
