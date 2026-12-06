//! Describes the source of a player's fatal damage for gameplay and death broadcasts.
//! Mutated when damage is applied and serialized with the player's death event.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DeathCause {
    #[default]
    Unknown = 0,
    Fall = 1,
    Lava = 2,
    Drowning = 3,
    Mob = 4,
    Player = 5,
    Explosion = 6,
    Fire = 7,
    Starvation = 8,
    Void = 9,
    Poison = 10,
    Lightning = 11,
    Projectile = 12,
    Cactus = 13,
}

impl DeathCause {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Fall,
            2 => Self::Lava,
            3 => Self::Drowning,
            4 => Self::Mob,
            5 => Self::Player,
            6 => Self::Explosion,
            7 => Self::Fire,
            8 => Self::Starvation,
            9 => Self::Void,
            10 => Self::Poison,
            11 => Self::Lightning,
            12 => Self::Projectile,
            13 => Self::Cactus,
            _ => Self::Unknown,
        }
    }

    pub fn death_message(self, nickname: &str) -> String {
        self.death_message_with_killer(nickname, None)
    }

    pub fn death_message_with_killer(self, nickname: &str, killer: Option<&str>) -> String {
        use crate::core::i18n::t_fmt;
        let killer = killer.filter(|k| !k.is_empty());
        match (self, killer) {
            (Self::Player, Some(k)) => t_fmt("death.msg.player_named", &[nickname, k]),
            (Self::Projectile, Some(k)) => t_fmt("death.msg.projectile_named", &[nickname, k]),
            (Self::Mob, Some(k)) => t_fmt("death.msg.mob_named", &[nickname, k]),
            (Self::Fall, Some(k)) => t_fmt("death.msg.fall_fighting", &[nickname, k]),
            (Self::Void, Some(k)) => t_fmt("death.msg.knocked_into_void", &[nickname, k]),
            (Self::Unknown, _) => t_fmt("death.msg.unknown", &[nickname]),
            (Self::Fall, None) => t_fmt("death.msg.fall", &[nickname]),
            (Self::Lava, _) => t_fmt("death.msg.lava", &[nickname]),
            (Self::Drowning, _) => t_fmt("death.msg.drowning", &[nickname]),
            (Self::Mob, None) => t_fmt("death.msg.mob", &[nickname]),
            (Self::Player, None) => t_fmt("death.msg.player", &[nickname]),
            (Self::Explosion, _) => t_fmt("death.msg.explosion", &[nickname]),
            (Self::Fire, _) => t_fmt("death.msg.fire", &[nickname]),
            (Self::Starvation, _) => t_fmt("death.msg.starvation", &[nickname]),
            (Self::Void, None) => t_fmt("death.msg.void", &[nickname]),
            (Self::Poison, _) => t_fmt("death.msg.poison", &[nickname]),
            (Self::Lightning, _) => t_fmt("death.msg.lightning", &[nickname]),
            (Self::Projectile, None) => t_fmt("death.msg.projectile", &[nickname]),
            (Self::Cactus, _) => t_fmt("death.msg.cactus", &[nickname]),
        }
    }
}
