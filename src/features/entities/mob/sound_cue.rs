//! Maps mob sound effects to stable cues in replicated world events.
//! Inputs are a mob kind and `SoundId`; output is a validated compact cue code.

use crate::audio::SoundId;

use super::kind::MobKind;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MobSoundCue {
    Idle = 0,
    Hurt = 1,
    Death = 2,
    StepGrass = 3,
    StepDirt = 4,
    StepStone = 5,
    StepWood = 6,
    StepSand = 7,
    StepGravel = 8,
    StepWater = 9,
    ReaperHiss = 10,
    IronGolemAttack = 11,
    DolphinJump = 12,
    FishFlop = 13,
    BowShoot = 14,
    StepRetherrack = 15,
    FallenGuardianAttack = 16,
}

impl MobSoundCue {
    pub fn from_sound(kind: MobKind, sound: SoundId) -> Option<Self> {
        if kind.idle_sound() == Some(sound) {
            return Some(Self::Idle);
        }
        if kind.hurt_sound() == sound {
            return Some(Self::Hurt);
        }
        if kind.death_sound() == sound {
            return Some(Self::Death);
        }
        match sound {
            SoundId::StepGrass => Some(Self::StepGrass),
            SoundId::StepDirt => Some(Self::StepDirt),
            SoundId::StepStone => Some(Self::StepStone),
            SoundId::StepWood => Some(Self::StepWood),
            SoundId::StepSand => Some(Self::StepSand),
            SoundId::StepGravel => Some(Self::StepGravel),
            SoundId::StepWater => Some(Self::StepWater),
            SoundId::ReaperHiss => Some(Self::ReaperHiss),
            SoundId::IronGolemAttack => Some(Self::IronGolemAttack),
            SoundId::DolphinJump => Some(Self::DolphinJump),
            SoundId::FishFlop => Some(Self::FishFlop),
            SoundId::BowShoot => Some(Self::BowShoot),
            SoundId::StepRetherrack => Some(Self::StepRetherrack),
            SoundId::FallenGuardianAttack => Some(Self::FallenGuardianAttack),
            _ => None,
        }
    }

    pub fn from_u8(value: u8) -> Option<Self> {
        match value {
            0 => Some(Self::Idle),
            1 => Some(Self::Hurt),
            2 => Some(Self::Death),
            3 => Some(Self::StepGrass),
            4 => Some(Self::StepDirt),
            5 => Some(Self::StepStone),
            6 => Some(Self::StepWood),
            7 => Some(Self::StepSand),
            8 => Some(Self::StepGravel),
            9 => Some(Self::StepWater),
            10 => Some(Self::ReaperHiss),
            11 => Some(Self::IronGolemAttack),
            12 => Some(Self::DolphinJump),
            13 => Some(Self::FishFlop),
            14 => Some(Self::BowShoot),
            15 => Some(Self::StepRetherrack),
            16 => Some(Self::FallenGuardianAttack),
            _ => None,
        }
    }

    pub fn sound(self, kind: MobKind) -> Option<SoundId> {
        match self {
            Self::Idle => kind.idle_sound(),
            Self::Hurt => Some(kind.hurt_sound()),
            Self::Death => Some(kind.death_sound()),
            Self::StepGrass => Some(SoundId::StepGrass),
            Self::StepDirt => Some(SoundId::StepDirt),
            Self::StepStone => Some(SoundId::StepStone),
            Self::StepWood => Some(SoundId::StepWood),
            Self::StepSand => Some(SoundId::StepSand),
            Self::StepGravel => Some(SoundId::StepGravel),
            Self::StepWater => Some(SoundId::StepWater),
            Self::ReaperHiss => Some(SoundId::ReaperHiss),
            Self::IronGolemAttack => Some(SoundId::IronGolemAttack),
            Self::DolphinJump => Some(SoundId::DolphinJump),
            Self::FishFlop => Some(SoundId::FishFlop),
            Self::BowShoot => Some(SoundId::BowShoot),
            Self::StepRetherrack => Some(SoundId::StepRetherrack),
            Self::FallenGuardianAttack => Some(SoundId::FallenGuardianAttack),
        }
    }
}
