//! World generator presets, village structure variants, and biome definitions (`Biome`).
//! Provides color tint filters and snow/precipitation flags without platform branching.

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum WorldGeneratorType {
    #[default]
    Default = 0,
    Superflat = 1,
    Void = 2,
}

pub type WorldType = WorldGeneratorType;

impl WorldGeneratorType {
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "DEFAULT",
            Self::Superflat => "SUPERFLAT",
            Self::Void => "VOID",
        }
    }

    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Superflat,
            2 => Self::Void,
            _ => Self::Default,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VillageComponent {
    CenterWell,
    Cottage,
    Blacksmith,
    Farm,
    Library,
    Watchtower,
    Market,
    Tavern,
    LargeHouse,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Biome {
    DeepOcean = 0, Ocean = 1, SnowyTaiga = 2, SnowyTundra = 3, AutumnForest = 4, Forest = 5, CherryGrove = 6,
    Plains = 7, Swamp = 8, Savanna = 9, Desert = 10, Mountain = 11, Jungle = 12, Badlands = 13, DarkForest = 14,
    Taiga = 15, BirchForest = 16, IceSpikes = 17, MushroomIsland = 18, Meadow = 19, JaggedPeaks = 20,
    FrozenPeaks = 21, SnowySlopes = 22, River = 23, FrozenRiver = 24, Beach = 25, ColdBeach = 26, StoneBeach = 27,
    SunflowerPlains = 28, FlowerForest = 29, MegaTaiga = 30, JungleEdge = 31, SavannaPlateau = 32,
    Mesa = 33, MesaPlateau = 34, MesaPlateauForest = 35, MesaBryce = 36,
    AlpinePeaks = 37, Amplified = 38, MountainForest = 39,
}

impl Biome {
    pub fn name(self) -> &'static str {
        match self {
            Self::DeepOcean => "DEEP OCEAN", Self::Ocean => "OCEAN", Self::MushroomIsland => "MUSHROOM ISLAND",
            Self::IceSpikes => "ICE SPIKES", Self::SnowyTaiga => "SNOWY TAIGA", Self::SnowyTundra => "SNOWY TUNDRA",
            Self::Taiga => "TAIGA", Self::Desert => "DESERT", Self::Badlands => "BADLANDS",
            Self::Savanna => "SAVANNA", Self::Jungle => "JUNGLE", Self::Swamp => "SWAMP",
            Self::Meadow => "MEADOW", Self::Plains => "PLAINS", Self::BirchForest => "BIRCH FOREST",
            Self::Forest => "FOREST", Self::DarkForest => "DARK FOREST", Self::AutumnForest => "AUTUMN FOREST",
            Self::CherryGrove => "CHERRY GROVE", Self::Mountain => "MOUNTAINS", Self::JaggedPeaks => "JAGGED PEAKS",
            Self::FrozenPeaks => "FROZEN PEAKS", Self::SnowySlopes => "SNOWY SLOPES",
            Self::River => "RIVER", Self::FrozenRiver => "FROZEN RIVER",
            Self::Beach => "BEACH", Self::ColdBeach => "COLD BEACH", Self::StoneBeach => "STONE BEACH",
            Self::SunflowerPlains => "SUNFLOWER PLAINS", Self::FlowerForest => "FLOWER FOREST",
            Self::MegaTaiga => "MEGA TAIGA", Self::JungleEdge => "JUNGLE EDGE",
            Self::SavannaPlateau => "SAVANNA PLATEAU", Self::Mesa => "MESA", Self::MesaPlateau => "MESA PLATEAU",
            Self::MesaPlateauForest => "MESA PLATEAU FOREST", Self::MesaBryce => "MESA BRYCE",
            Self::AlpinePeaks => "ALPINE PEAKS", Self::Amplified => "AMPLIFIED",
            Self::MountainForest => "MOUNTAIN FOREST",
        }
    }

    #[inline]
    pub fn color_filter(self) -> [f32; 3] {
        match self {
            Self::DeepOcean => [0.88, 0.97, 1.12], Self::Ocean => [0.92, 1.02, 1.08],
            Self::SnowyTaiga => [0.92, 0.98, 1.08], Self::SnowyTundra => [0.93, 1.00, 1.11],
            Self::AutumnForest => [1.11, 1.01, 0.89], Self::Forest => [0.97, 1.04, 0.97],
            Self::CherryGrove => [1.08, 0.97, 1.04], Self::Plains => [1.01, 1.03, 0.98],
            Self::Swamp => [0.94, 1.03, 0.86], Self::Savanna => [1.07, 1.04, 0.91],
            Self::Desert => [1.10, 1.03, 0.89], Self::Mountain => [0.97, 1.00, 1.04],
            Self::Jungle => [0.95, 1.08, 0.94], Self::Badlands => [1.12, 0.98, 0.90],
            Self::DarkForest => [0.91, 0.96, 0.93], Self::Taiga => [0.96, 1.02, 1.02],
            Self::BirchForest => [1.02, 1.06, 0.99], Self::IceSpikes => [0.90, 1.03, 1.14],
            Self::MushroomIsland => [1.05, 0.96, 1.08], Self::Meadow => [1.04, 1.05, 0.98],
            Self::JaggedPeaks => [0.95, 0.97, 1.05], Self::FrozenPeaks => [0.89, 1.01, 1.13],
            Self::SnowySlopes => [0.95, 1.01, 1.08],
            Self::River => [0.86, 1.02, 1.12], Self::FrozenRiver => [0.88, 1.03, 1.15],
            Self::Beach => [1.08, 1.06, 0.94], Self::ColdBeach => [0.93, 1.01, 1.10],
            Self::StoneBeach => [0.99, 1.00, 1.04], Self::SunflowerPlains => [1.08, 1.08, 0.91],
            Self::FlowerForest => [1.07, 1.06, 1.00], Self::MegaTaiga => [0.95, 1.00, 0.98],
            Self::JungleEdge => [0.98, 1.06, 0.95], Self::SavannaPlateau => [1.08, 1.03, 0.89],
            Self::Mesa => [1.11, 0.98, 0.89], Self::MesaPlateau => [1.12, 0.99, 0.91], Self::MesaPlateauForest => [1.09, 0.99, 0.92],
            Self::MesaBryce => [1.14, 0.96, 0.87],
            Self::AlpinePeaks => [0.93, 0.99, 1.09],
            Self::Amplified => [0.99, 1.05, 1.03],
            Self::MountainForest => [0.95, 1.03, 0.99],
        }
    }

    #[inline]
    pub fn has_snow(self) -> bool {
        matches!(self, Self::SnowyTaiga | Self::SnowyTundra | Self::IceSpikes | Self::FrozenPeaks | Self::SnowySlopes | Self::JaggedPeaks | Self::FrozenRiver | Self::ColdBeach | Self::AlpinePeaks)
    }

    #[inline]
    pub fn has_precipitation(self) -> bool {
        !matches!(self, Self::Desert | Self::Badlands | Self::Savanna | Self::SavannaPlateau | Self::Mesa | Self::MesaPlateau | Self::MesaPlateauForest | Self::MesaBryce)
    }

    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(id: u8) -> Self {
        match id {
            0 => Self::DeepOcean,
            1 => Self::Ocean,
            2 => Self::SnowyTaiga,
            3 => Self::SnowyTundra,
            4 => Self::AutumnForest,
            5 => Self::Forest,
            6 => Self::CherryGrove,
            7 => Self::Plains,
            8 => Self::Swamp,
            9 => Self::Savanna,
            10 => Self::Desert,
            11 => Self::Mountain,
            12 => Self::Jungle,
            13 => Self::Badlands,
            14 => Self::DarkForest,
            15 => Self::Taiga,
            16 => Self::BirchForest,
            17 => Self::IceSpikes,
            18 => Self::MushroomIsland,
            19 => Self::Meadow,
            20 => Self::JaggedPeaks,
            21 => Self::FrozenPeaks,
            22 => Self::SnowySlopes,
            23 => Self::River,
            24 => Self::FrozenRiver,
            25 => Self::Beach,
            26 => Self::ColdBeach,
            27 => Self::StoneBeach,
            28 => Self::SunflowerPlains,
            29 => Self::FlowerForest,
            30 => Self::MegaTaiga,
            31 => Self::JungleEdge,
            32 => Self::SavannaPlateau,
            33 => Self::Mesa,
            34 => Self::MesaPlateau,
            35 => Self::MesaPlateauForest,
            36 => Self::MesaBryce,
            37 => Self::AlpinePeaks,
            38 => Self::Amplified,
            39 => Self::MountainForest,
            _ => Self::Plains,
        }
    }

    /// Canonical PascalCase identifier matching the `Biome` enum variant name.
    pub const fn enum_name(self) -> &'static str {
        match self {
            Self::DeepOcean => "DeepOcean",
            Self::Ocean => "Ocean",
            Self::SnowyTaiga => "SnowyTaiga",
            Self::SnowyTundra => "SnowyTundra",
            Self::AutumnForest => "AutumnForest",
            Self::Forest => "Forest",
            Self::CherryGrove => "CherryGrove",
            Self::Plains => "Plains",
            Self::Swamp => "Swamp",
            Self::Savanna => "Savanna",
            Self::Desert => "Desert",
            Self::Mountain => "Mountain",
            Self::Jungle => "Jungle",
            Self::Badlands => "Badlands",
            Self::DarkForest => "DarkForest",
            Self::Taiga => "Taiga",
            Self::BirchForest => "BirchForest",
            Self::IceSpikes => "IceSpikes",
            Self::MushroomIsland => "MushroomIsland",
            Self::Meadow => "Meadow",
            Self::JaggedPeaks => "JaggedPeaks",
            Self::FrozenPeaks => "FrozenPeaks",
            Self::SnowySlopes => "SnowySlopes",
            Self::River => "River",
            Self::FrozenRiver => "FrozenRiver",
            Self::Beach => "Beach",
            Self::ColdBeach => "ColdBeach",
            Self::StoneBeach => "StoneBeach",
            Self::SunflowerPlains => "SunflowerPlains",
            Self::FlowerForest => "FlowerForest",
            Self::MegaTaiga => "MegaTaiga",
            Self::JungleEdge => "JungleEdge",
            Self::SavannaPlateau => "SavannaPlateau",
            Self::Mesa => "Mesa",
            Self::MesaPlateau => "MesaPlateau",
            Self::MesaPlateauForest => "MesaPlateauForest",
            Self::MesaBryce => "MesaBryce",
            Self::AlpinePeaks => "AlpinePeaks",
            Self::Amplified => "Amplified",
            Self::MountainForest => "MountainForest",
        }
    }

    /// Parses a biome name case-insensitively, accepting PascalCase (`BirchForest`),
    /// snake_case (`birch_forest`), kebab-case (`birch-forest`), or spaced names (`Birch Forest`).
    pub fn from_name(raw: &str) -> Option<Self> {
        let normalized: String = raw
            .chars()
            .filter(|c| !matches!(c, ' ' | '_' | '-'))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        match normalized.as_str() {
            "deepocean" => Some(Self::DeepOcean),
            "ocean" => Some(Self::Ocean),
            "snowytaiga" => Some(Self::SnowyTaiga),
            "snowytundra" => Some(Self::SnowyTundra),
            "autumnforest" => Some(Self::AutumnForest),
            "forest" => Some(Self::Forest),
            "cherrygrove" => Some(Self::CherryGrove),
            "plains" => Some(Self::Plains),
            "swamp" => Some(Self::Swamp),
            "savanna" => Some(Self::Savanna),
            "desert" => Some(Self::Desert),
            "mountain" | "mountains" => Some(Self::Mountain),
            "jungle" => Some(Self::Jungle),
            "badlands" => Some(Self::Badlands),
            "darkforest" => Some(Self::DarkForest),
            "taiga" => Some(Self::Taiga),
            "birchforest" => Some(Self::BirchForest),
            "icespikes" => Some(Self::IceSpikes),
            "mushroomisland" => Some(Self::MushroomIsland),
            "meadow" => Some(Self::Meadow),
            "jaggedpeaks" => Some(Self::JaggedPeaks),
            "frozenpeaks" => Some(Self::FrozenPeaks),
            "snowyslopes" => Some(Self::SnowySlopes),
            "river" => Some(Self::River),
            "frozenriver" => Some(Self::FrozenRiver),
            "beach" => Some(Self::Beach),
            "coldbeach" => Some(Self::ColdBeach),
            "stonebeach" => Some(Self::StoneBeach),
            "sunflowerplains" => Some(Self::SunflowerPlains),
            "flowerforest" => Some(Self::FlowerForest),
            "megataiga" => Some(Self::MegaTaiga),
            "jungleedge" => Some(Self::JungleEdge),
            "savannaplateau" => Some(Self::SavannaPlateau),
            "mesa" => Some(Self::Mesa),
            "mesaplateau" => Some(Self::MesaPlateau),
            "mesaplateauforest" => Some(Self::MesaPlateauForest),
            "mesabryce" => Some(Self::MesaBryce),
            "alpinepeaks" | "highmountains" => Some(Self::AlpinePeaks),
            "amplified" => Some(Self::Amplified),
            "mountainforest" | "forestedmountains" => Some(Self::MountainForest),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Biome;

    #[test]
    fn biome_u8_roundtrip_covers_all_variants() {
        for id in 0..=39u8 {
            let biome = Biome::from_u8(id);
            assert_eq!(biome.to_u8(), id);
            assert_eq!(Biome::from_name(biome.enum_name()), Some(biome));
            assert_eq!(Biome::from_name(biome.name()), Some(biome));
        }
        assert_eq!(Biome::from_u8(255), Biome::Plains);
        assert_eq!(Biome::from_name("birch_forest"), Some(Biome::BirchForest));
        assert_eq!(Biome::from_name("dark-forest"), Some(Biome::DarkForest));
        assert_eq!(Biome::from_name("NotARealBiome"), None);
    }
}

