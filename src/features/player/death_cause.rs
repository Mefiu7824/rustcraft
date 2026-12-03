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
            _ => Self::Unknown,
        }
    }

    pub fn death_message(self, nickname: &str) -> String {
        match self {
            Self::Unknown => format!("{nickname} died"),
            Self::Fall => format!("{nickname} died from fall damage"),
            Self::Lava => format!("{nickname} burned in lava"),
            Self::Drowning => format!("{nickname} drowned"),
            Self::Mob => format!("{nickname} was slain by a mob"),
            Self::Player => format!("{nickname} was slain by another player"),
            Self::Explosion => format!("{nickname} was blown up"),
            Self::Fire => format!("{nickname} burned to death"),
            Self::Starvation => format!("{nickname} starved to death"),
            Self::Void => format!("{nickname} fell out of the world"),
            Self::Poison => format!("{nickname} was poisoned"),
            Self::Lightning => format!("{nickname} was struck by lightning"),
            Self::Projectile => format!("{nickname} was killed by a projectile"),
        }
    }
}
