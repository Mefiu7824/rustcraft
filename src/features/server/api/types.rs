//! Bazowe typy natywnego API serwera (`OwnerId`, `EventPriority`, `ListenerHandle`, `RegionShape`, `RegionFlags`).
//! Bez zależności od VM skryptowego ani `#[cfg]`.

use crate::core::math::{IVec3, Vec3};

/// Maksymalna głębokość rekurencyjnego wywoływania zdarzeń/komend skryptowych w `ServerCore`.
pub const MAX_SCRIPT_DEPTH: u8 = 8;

/// Identyfikator właściciela (pluginu, skryptu lub podsystemu), umożliwiający czysty hot-reload i unload.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct OwnerId(pub u32);

impl OwnerId {
    /// Właściciel zarezerwowany dla wbudowanego rdzenia silnika.
    pub const CORE: Self = Self(0);
}

/// Priorytet wywołania listenera w `EventBus` (od `Lowest` do `Highest`; `Monitor` jest wyłącznie do odczytu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum EventPriority {
    Lowest = 0,
    Low = 1,
    #[default]
    Normal = 2,
    High = 3,
    Highest = 4,
    /// Wywoływany na końcu; nie może mutować zdarzenia ani zmieniać jego anulowania.
    Monitor = 5,
}

/// Unikalny uchwyt zarejestrowanego listenera zdarzeń.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ListenerHandle(pub u64);

/// Kształt przestrzenny chronionego lub skryptowanego regionu świata.
#[derive(Clone, Debug, PartialEq)]
pub enum RegionShape {
    /// Prostopadłościan o włącznych granicach blokowych `[min, max]`.
    Aabb { min: IVec3, max: IVec3 },
    /// Sfera wyśrodkowana w `center` o promieniu `radius` (w blokach).
    Sphere { center: Vec3, radius: f32 },
}

impl RegionShape {
    /// Tworzy znormalizowany `Aabb` niezależnie od kolejności współrzędnych `a` i `b`.
    pub fn aabb(a: IVec3, b: IVec3) -> Self {
        Self::Aabb {
            min: IVec3::new(a.x.min(b.x), a.y.min(b.y), a.z.min(b.z)),
            max: IVec3::new(a.x.max(b.x), a.y.max(b.y), a.z.max(b.z)),
        }
    }

    /// Tworzy `Sphere` o nieujemnym, skończonym promieniu.
    pub fn sphere(center: Vec3, radius: f32) -> Self {
        let r = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        Self::Sphere { center, radius: r }
    }

    /// Zwraca `true`, jeśli punkt świata (np. pozycja gracza) leży wewnątrz regionu.
    pub fn contains_point(&self, pos: Vec3) -> bool {
        match *self {
            Self::Aabb { min, max } => {
                let bx = pos.x.floor() as i32;
                let by = pos.y.floor() as i32;
                let bz = pos.z.floor() as i32;
                bx >= min.x
                    && bx <= max.x
                    && by >= min.y
                    && by <= max.y
                    && bz >= min.z
                    && bz <= max.z
            }
            Self::Sphere { center, radius } => {
                (pos - center).length_sq() <= radius * radius
            }
        }
    }

    /// Zwraca `true`, jeśli współrzędna bloku `pos` leży wewnątrz regionu.
    pub fn contains_block(&self, pos: IVec3) -> bool {
        match *self {
            Self::Aabb { min, max } => {
                pos.x >= min.x
                    && pos.x <= max.x
                    && pos.y >= min.y
                    && pos.y <= max.y
                    && pos.z >= min.z
                    && pos.z <= max.z
            }
            Self::Sphere { center, radius } => {
                let block_center = Vec3::new(
                    pos.x as f32 + 0.5,
                    pos.y as f32 + 0.5,
                    pos.z as f32 + 0.5,
                );
                (block_center - center).length_sq() <= radius * radius
            }
        }
    }

    /// Zwraca zakres chunków `(min_cx, max_cx, min_cz, max_cz)` przecinanych przez region.
    pub fn chunk_bounds(&self) -> (i32, i32, i32, i32) {
        match *self {
            Self::Aabb { min, max } => (min.x >> 4, max.x >> 4, min.z >> 4, max.z >> 4),
            Self::Sphere { center, radius } => {
                let min_x = (center.x - radius).floor() as i32;
                let max_x = (center.x + radius).ceil() as i32;
                let min_z = (center.z - radius).floor() as i32;
                let max_z = (center.z + radius).ceil() as i32;
                (min_x >> 4, max_x >> 4, min_z >> 4, max_z >> 4)
            }
        }
    }
}

/// Flagi reguł rozgrywki dla regionu (`None` = dziedzicz ustawienie domyślne serwera).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegionFlags {
    pub pvp: Option<bool>,
    pub build: Option<bool>,
    pub break_blocks: Option<bool>,
    pub interact: Option<bool>,
    pub fall_damage: Option<bool>,
    pub hunger: Option<bool>,
}

impl RegionFlags {
    /// Łączy flagi dwóch nachodzących regionów — `Some(false)` ma zawsze pierwszeństwo (najbardziej restrykcyjna wygrywa).
    pub fn merge_restrictive(&mut self, other: &Self) {
        fn merge_opt(dst: &mut Option<bool>, src: Option<bool>) {
            match (*dst, src) {
                (Some(false), _) | (_, Some(false)) => *dst = Some(false),
                (None, Some(true)) => *dst = Some(true),
                _ => {}
            }
        }
        merge_opt(&mut self.pvp, other.pvp);
        merge_opt(&mut self.build, other.build);
        merge_opt(&mut self.break_blocks, other.break_blocks);
        merge_opt(&mut self.interact, other.interact);
        merge_opt(&mut self.fall_damage, other.fall_damage);
        merge_opt(&mut self.hunger, other.hunger);
    }
}
