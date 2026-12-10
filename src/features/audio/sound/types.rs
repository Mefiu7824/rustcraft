//! Identyfikatory efektów dźwiękowych (`SoundId`), kategorie głośności (`SoundCategory`) i bufor próbki (`SoundSample`).

use std::sync::Arc;

use crate::features::blocks::BlockId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundCategory {
    Master,
    Sfx,
    Music,
    Ambient,
    Ui,
}

impl SoundCategory {
    pub const ALL: [SoundCategory; 5] = [
        SoundCategory::Master,
        SoundCategory::Sfx,
        SoundCategory::Music,
        SoundCategory::Ambient,
        SoundCategory::Ui,
    ];

    #[inline(always)]
    pub fn name(&self) -> &'static str {
        match self {
            SoundCategory::Master => "Master",
            SoundCategory::Sfx => "SFX",
            SoundCategory::Music => "Music",
            SoundCategory::Ambient => "Ambient",
            SoundCategory::Ui => "UI",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SoundId {
    StepGrass,
    StepDirt,
    StepStone,
    StepWood,
    StepSand,
    StepGravel,
    StepWater,
    DigGrass,
    DigDirt,
    DigStone,
    DigWood,
    DigSand,
    BreakGrass,
    BreakDirt,
    BreakStone,
    BreakWood,
    BreakGlass,
    BreakSand,
    PlaceGrass,
    PlaceDirt,
    PlaceStone,
    PlaceWood,
    PlaceSand,
    PlaceGeneric,
    PlayerJump,
    PlayerLand,
    PlayerHurt,
    PlayerSplash,
    PlayerEat,
    ItemPop,
    UiClick,
    UiHover,
    ChestOpen,
    ChestClose,
    DoorOpen,
    DoorClose,
    Explosion,
    PigIdle,
    PigHurt,
    PigDeath,
    CowIdle,
    CowHurt,
    CowDeath,
    ChickenIdle,
    ChickenHurt,
    ChickenDeath,
    ZombieIdle,
    ZombieHurt,
    ZombieDeath,
    SkeletonIdle,
    SkeletonHurt,
    SkeletonDeath,
    ReaperHiss,
    ReaperHurt,
    ReaperDeath,
    SheepIdle,
    SheepHurt,
    SheepDeath,
    SheepShear,
    VillagerIdle,
    VillagerHurt,
    VillagerDeath,
    VillagerTrade,
    VillagerNo,
    IronGolemIdle,
    IronGolemHurt,
    IronGolemDeath,
    IronGolemAttack,
    FishFlop,
    DolphinIdle,
    DolphinHurt,
    DolphinDeath,
    DolphinJump,
    FishingCast,
    FishingReel,
    FishCatch,
    AmbientWind,
    AmbientCave,
    AmbientWater,
    AmbientLeaves,
    AmbientCaveRocks,
    StepWoodCreak,
    AmbientDesertSand,
    Rain,
    ThunderClose,
    ThunderDistant,
    BowShoot,
    BowHit,
    ShieldBlock,
    ArmorEquip,
    SpiderIdle,
    SpiderHurt,
    SpiderDeath,
    ToolBreak,
    StepRetherrack,
    DigRetherrack,
    BreakRetherrack,
    LavaBubble,
    AmbientRetherRumble,
    AmbientRetherWind,
    AmbientRetherCrackle,
    AmbientRetherWhisper,
    FallenGuardianIdle,
    FallenGuardianHurt,
    FallenGuardianDeath,
    FallenGuardianAttack,
    PortalTravel,
    PortalIgnite,
}

impl SoundId {
    #[inline(always)]
    pub fn category(&self) -> SoundCategory {
        match self {
            SoundId::UiClick | SoundId::UiHover => SoundCategory::Ui,
            SoundId::AmbientWind
            | SoundId::AmbientCave
            | SoundId::AmbientWater
            | SoundId::AmbientLeaves
            | SoundId::AmbientCaveRocks
            | SoundId::AmbientDesertSand
            | SoundId::LavaBubble
            | SoundId::AmbientRetherRumble
            | SoundId::AmbientRetherWind
            | SoundId::AmbientRetherCrackle
            | SoundId::AmbientRetherWhisper
            | SoundId::Rain
            | SoundId::ThunderClose
            | SoundId::ThunderDistant => SoundCategory::Ambient,
            _ => SoundCategory::Sfx,
        }
    }

    #[inline]
    pub fn from_block_step(block: BlockId) -> Self {
        if block.is_wool() || block.is_leaves() {
            return SoundId::StepGrass;
        }
        if block.is_wood() || block.is_planks() {
            return SoundId::StepWood;
        }
        match block {
            BlockId::Retherrack => SoundId::StepRetherrack,
            BlockId::Grass => SoundId::StepGrass,
            BlockId::Dirt | BlockId::Mud | BlockId::Clay => SoundId::StepDirt,
            BlockId::Gravel => SoundId::StepGravel,
            BlockId::Stone
            | BlockId::DarkStone
            | BlockId::BlackStone
            | BlockId::Bedrock
            | BlockId::CoalOre
            | BlockId::IronOre
            | BlockId::GoldOre
            | BlockId::Furnace
            | BlockId::FurnaceLit
            | BlockId::IronBlock
            | BlockId::IronBars
            | BlockId::GoldBlock
            | BlockId::CoalBlock => SoundId::StepStone,
            BlockId::CraftingTable
            | BlockId::Chest
            | BlockId::Door
            | BlockId::DoorOpen
            | BlockId::Bookshelf
            | BlockId::WoodenStairs
            | BlockId::WoodenSlab
            | BlockId::SpruceStairs
            | BlockId::SpruceSlab
            | BlockId::JungleStairs
            | BlockId::JungleSlab
            | BlockId::BirchStairs
            | BlockId::BirchSlab => SoundId::StepWood,
            BlockId::Sand | BlockId::SoulSand => SoundId::StepSand,
            BlockId::Water => SoundId::StepWater,
            _ => SoundId::StepStone,
        }
    }

    #[inline]
    pub fn from_block_dig(block: BlockId) -> Self {
        if block.is_wool() || block.is_leaves() {
            return SoundId::DigGrass;
        }
        if block.is_wood() || block.is_planks() {
            return SoundId::DigWood;
        }
        match block {
            BlockId::Retherrack => SoundId::DigRetherrack,
            BlockId::Grass => SoundId::DigGrass,
            BlockId::Dirt | BlockId::Mud | BlockId::Clay | BlockId::Gravel => SoundId::DigDirt,
            BlockId::CraftingTable
            | BlockId::Chest
            | BlockId::Door
            | BlockId::DoorOpen
            | BlockId::Bookshelf
            | BlockId::WoodenStairs
            | BlockId::WoodenSlab
            | BlockId::SpruceStairs
            | BlockId::SpruceSlab
            | BlockId::JungleStairs
            | BlockId::JungleSlab
            | BlockId::BirchStairs
            | BlockId::BirchSlab => SoundId::DigWood,
            BlockId::Glass => SoundId::BreakGlass,
            BlockId::Sand | BlockId::SoulSand => SoundId::DigSand,
            _ => SoundId::DigStone,
        }
    }

    #[inline]
    pub fn from_block_break(block: BlockId) -> Self {
        if block.is_wool() || block.is_leaves() {
            return SoundId::BreakGrass;
        }
        if block.is_wood() || block.is_planks() {
            return SoundId::BreakWood;
        }
        match block {
            BlockId::Retherrack => SoundId::BreakRetherrack,
            BlockId::Grass => SoundId::BreakGrass,
            BlockId::Dirt | BlockId::Mud | BlockId::Clay | BlockId::Gravel => SoundId::BreakDirt,
            BlockId::CraftingTable
            | BlockId::Chest
            | BlockId::Door
            | BlockId::DoorOpen
            | BlockId::Bookshelf
            | BlockId::WoodenStairs
            | BlockId::WoodenSlab
            | BlockId::SpruceStairs
            | BlockId::SpruceSlab
            | BlockId::JungleStairs
            | BlockId::JungleSlab
            | BlockId::BirchStairs
            | BlockId::BirchSlab => SoundId::BreakWood,
            BlockId::Glass => SoundId::BreakGlass,
            BlockId::Sand | BlockId::SoulSand => SoundId::BreakSand,
            _ => SoundId::BreakStone,
        }
    }

    #[inline]
    pub fn from_block_place(block: BlockId) -> Self {
        if block.is_wool() || block.is_leaves() {
            return SoundId::PlaceGrass;
        }
        if block.is_wood() || block.is_planks() {
            return SoundId::PlaceWood;
        }
        match block {
            BlockId::Retherrack => SoundId::StepRetherrack,
            BlockId::Grass => SoundId::PlaceGrass,
            BlockId::Dirt | BlockId::Mud | BlockId::Clay | BlockId::Gravel => SoundId::PlaceDirt,
            BlockId::CraftingTable
            | BlockId::Chest
            | BlockId::Door
            | BlockId::Bookshelf
            | BlockId::WoodenStairs
            | BlockId::WoodenSlab
            | BlockId::SpruceStairs
            | BlockId::SpruceSlab
            | BlockId::JungleStairs
            | BlockId::JungleSlab
            | BlockId::BirchStairs
            | BlockId::BirchSlab => SoundId::PlaceWood,
            BlockId::Sand | BlockId::SoulSand => SoundId::PlaceSand,
            _ => SoundId::PlaceStone,
        }
    }

    pub fn from_script_name(name: &str) -> Self {
        let key: String = name
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match key.as_str() {
            "stepgrass" | "blockgrassstep" => SoundId::StepGrass,
            "stepdirt" | "stepgravel" => SoundId::StepDirt,
            "stepstone" | "blockstonestep" => SoundId::StepStone,
            "stepwood" | "blockwoodstep" => SoundId::StepWood,
            "stepsand" => SoundId::StepSand,
            "stepwater" => SoundId::StepWater,
            "stepwoodcreak" => SoundId::StepWoodCreak,
            "diggrass" => SoundId::DigGrass,
            "digdirt" => SoundId::DigDirt,
            "digstone" => SoundId::DigStone,
            "digwood" => SoundId::DigWood,
            "digsand" => SoundId::DigSand,
            "breakgrass" | "blockgrassbreak" => SoundId::BreakGrass,
            "breakdirt" => SoundId::BreakDirt,
            "breakstone" | "blockstonebreak" => SoundId::BreakStone,
            "breakwood" | "blockwoodbreak" => SoundId::BreakWood,
            "breakglass" | "blockglassbreak" => SoundId::BreakGlass,
            "breaksand" => SoundId::BreakSand,
            "placegrass" => SoundId::PlaceGrass,
            "placedirt" => SoundId::PlaceDirt,
            "placestone" | "blockstoneplace" => SoundId::PlaceStone,
            "placewood" | "blockwoodplace" => SoundId::PlaceWood,
            "placesand" => SoundId::PlaceSand,
            "placegeneric" => SoundId::PlaceGeneric,
            "playerjump" | "jump" => SoundId::PlayerJump,
            "playerland" | "land" | "fall" => SoundId::PlayerLand,
            "playerhurt" | "entityplayerhurt" | "hurt" => SoundId::PlayerHurt,
            "playersplash" | "splash" => SoundId::PlayerSplash,
            "playereat" | "eat" | "entitygenericeat" => SoundId::PlayerEat,
            "itempop" | "itempickup" | "pickup" | "entityitempickup" => SoundId::ItemPop,
            "uiclick" | "click" | "entityexperienceorbpickup" | "levelup" | "orb" => {
                SoundId::UiClick
            }
            "uihover" | "hover" => SoundId::UiHover,
            "chestopen" | "blockchestopen" => SoundId::ChestOpen,
            "chestclose" | "blockchestclose" => SoundId::ChestClose,
            "dooropen" | "blockwoodendooropen" => SoundId::DoorOpen,
            "doorclose" | "blockwoodendoorclose" => SoundId::DoorClose,
            "explosion" | "explode" | "entitygenericexplode" => SoundId::Explosion,
            "pigidle" => SoundId::PigIdle,
            "pighurt" => SoundId::PigHurt,
            "pigdeath" => SoundId::PigDeath,
            "cowidle" => SoundId::CowIdle,
            "cowhurt" => SoundId::CowHurt,
            "cowdeath" => SoundId::CowDeath,
            "chickenidle" => SoundId::ChickenIdle,
            "chickenhurt" => SoundId::ChickenHurt,
            "chickendeath" => SoundId::ChickenDeath,
            "zombieidle" => SoundId::ZombieIdle,
            "zombiehurt" => SoundId::ZombieHurt,
            "zombiedeath" => SoundId::ZombieDeath,
            "skeletonidle" => SoundId::SkeletonIdle,
            "skeletonhurt" => SoundId::SkeletonHurt,
            "skeletondeath" => SoundId::SkeletonDeath,
            "reaperhiss" | "hiss" => SoundId::ReaperHiss,
            "reaperhurt" => SoundId::ReaperHurt,
            "reaperdeath" => SoundId::ReaperDeath,
            "sheepidle" => SoundId::SheepIdle,
            "sheephurt" => SoundId::SheepHurt,
            "sheepdeath" => SoundId::SheepDeath,
            "sheepshear" => SoundId::SheepShear,
            "villageridle" | "villageryes" | "entityvillagerambient" => SoundId::VillagerIdle,
            "villagerhurt" => SoundId::VillagerHurt,
            "villagerdeath" => SoundId::VillagerDeath,
            "villagertrade" | "trade" => SoundId::VillagerTrade,
            "villagerno" => SoundId::VillagerNo,
            "irongolemidle" => SoundId::IronGolemIdle,
            "irongolemhurt" => SoundId::IronGolemHurt,
            "irongolemdeath" => SoundId::IronGolemDeath,
            "irongolemattack" => SoundId::IronGolemAttack,
            "fishflop" => SoundId::FishFlop,
            "dolphinidle" => SoundId::DolphinIdle,
            "dolphinhurt" => SoundId::DolphinHurt,
            "dolphindeath" => SoundId::DolphinDeath,
            "dolphinjump" => SoundId::DolphinJump,
            "fishingcast" => SoundId::FishingCast,
            "fishingreel" => SoundId::FishingReel,
            "fishcatch" => SoundId::FishCatch,
            "ambientwind" | "wind" => SoundId::AmbientWind,
            "ambientcave" | "cave" => SoundId::AmbientCave,
            "ambientwater" => SoundId::AmbientWater,
            "ambientleaves" => SoundId::AmbientLeaves,
            "ambientcaverocks" => SoundId::AmbientCaveRocks,
            "ambientdesertsand" => SoundId::AmbientDesertSand,
            "rain" => SoundId::Rain,
            "thunderclose" | "thunder" | "lightning" => SoundId::ThunderClose,
            "thunderdistant" => SoundId::ThunderDistant,
            "bowshoot" | "entityarrowshoot" | "shoot" => SoundId::BowShoot,
            "bowhit" | "entityarrowhit" | "hit" => SoundId::BowHit,
            "shieldblock" | "block" => SoundId::ShieldBlock,
            "armorequip" | "equip" => SoundId::ArmorEquip,
            "spideridle" => SoundId::SpiderIdle,
            "spiderhurt" => SoundId::SpiderHurt,
            "spiderdeath" => SoundId::SpiderDeath,
            "toolbreak" => SoundId::ToolBreak,
            "stepretherrack" => SoundId::StepRetherrack,
            "digretherrack" => SoundId::DigRetherrack,
            "breakretherrack" => SoundId::BreakRetherrack,
            "lavabubble" | "lava" => SoundId::LavaBubble,
            "ambientretherrumble" => SoundId::AmbientRetherRumble,
            "ambientretherwind" => SoundId::AmbientRetherWind,
            "ambientrethercrackle" => SoundId::AmbientRetherCrackle,
            "ambientretherwhisper" => SoundId::AmbientRetherWhisper,
            "fallenguardianidle" => SoundId::FallenGuardianIdle,
            "fallenguardianhurt" => SoundId::FallenGuardianHurt,
            "fallenguardiandeath" => SoundId::FallenGuardianDeath,
            "fallenguardianattack" => SoundId::FallenGuardianAttack,
            "portaltravel" | "portal" | "portalwhoosh" => SoundId::PortalTravel,
            "portalignite" | "portalcreate" | "portalopen" => SoundId::PortalIgnite,
            _ => SoundId::UiClick,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SoundSample {
    pub data: Arc<[f32]>,
    pub sample_rate: u32,
    pub channels: u16,
}

impl SoundSample {
    pub fn new(data: Vec<f32>, sample_rate: u32, channels: u16) -> Self {
        Self {
            data: data.into(),
            sample_rate,
            channels: channels.max(1),
        }
    }

    #[inline]
    pub fn duration_seconds(&self) -> f32 {
        if self.sample_rate == 0 || self.channels == 0 {
            0.0
        } else {
            (self.data.len() / self.channels as usize) as f32 / self.sample_rate as f32
        }
    }
}
