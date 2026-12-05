//! Rustcraft native player skin format (`RCSK` v1), model variants, and content hashing.
//! Pure platform-agnostic module (zero `#[cfg]`, zero `unsafe`) used by both server validation and client rendering.

use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};

pub const SKIN_WIDTH: usize = 64;
pub const SKIN_HEIGHT: usize = 64;
pub const SKIN_LEGACY_HEIGHT: usize = 32;
pub const SKIN_RGBA_LEN: usize = SKIN_WIDTH * SKIN_HEIGHT * 4;

/// Maximum accepted raw PNG upload size (64 KiB) enforced before any allocation or decoding.
pub const MAX_SKIN_PNG_BYTES: usize = 65_536;
/// Maximum accepted normalized Rustcraft `RCSK` wire payload size (64 KiB).
pub const MAX_SKIN_WIRE_BYTES: usize = 65_536;

pub const SKIN_WIRE_MAGIC: &[u8; 4] = b"RCSK";
pub const SKIN_WIRE_VERSION: u8 = 1;
pub const SKIN_WIRE_HEADER_LEN: usize = 8;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum SkinModelVariant {
    /// Standard 4-pixel-wide arms (Steve).
    #[default]
    Classic = 0,
    /// Narrow 3-pixel-wide arms (Alex).
    Slim = 1,
}

impl SkinModelVariant {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Classic),
            1 => Some(Self::Slim),
            _ => None,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkinError {
    EmptyInput,
    PayloadTooLarge,
    InvalidMagic,
    UnsupportedVersion(u8),
    InvalidVariant(u8),
    MalformedHeader,
    UnsupportedDimensions { width: u32, height: u32 },
    UnsupportedFormat,
    InvalidChunk,
    BadChecksum,
    MissingPalette,
    InvalidPaletteIndex,
    DecompressionBomb,
    TruncatedData,
    TrailingGarbage,
    InvalidFilter,
    DecompressionFailed,
}

impl std::fmt::Display for SkinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "skin payload is empty"),
            Self::PayloadTooLarge => write!(f, "skin payload exceeds 64 KiB limit"),
            Self::InvalidMagic => write!(f, "invalid skin file signature"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported skin format version {v}"),
            Self::InvalidVariant(v) => write!(f, "invalid skin model variant {v}"),
            Self::MalformedHeader => write!(f, "malformed skin header"),
            Self::UnsupportedDimensions { width, height } => {
                write!(f, "unsupported skin dimensions {width}x{height} (expected 64x64 or 64x32)")
            }
            Self::UnsupportedFormat => write!(f, "unsupported PNG bit depth, color type, or interlacing"),
            Self::InvalidChunk => write!(f, "malformed PNG chunk structure"),
            Self::BadChecksum => write!(f, "invalid PNG chunk CRC32 checksum"),
            Self::MissingPalette => write!(f, "indexed PNG is missing PLTE palette"),
            Self::InvalidPaletteIndex => write!(f, "indexed PNG pixel references out-of-range palette entry"),
            Self::DecompressionBomb => write!(f, "decompressed skin payload exceeds expected size"),
            Self::TruncatedData => write!(f, "skin payload is truncated"),
            Self::TrailingGarbage => write!(f, "unexpected trailing data after end of skin stream"),
            Self::InvalidFilter => write!(f, "unsupported PNG scanline filter type"),
            Self::DecompressionFailed => write!(f, "failed to decompress zlib skin payload"),
        }
    }
}

impl std::error::Error for SkinError {}

/// Normalized, validated Rustcraft 64x64 RGBA8 player skin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustcraftSkin {
    pub variant: SkinModelVariant,
    pub rgba: Box<[u8; SKIN_RGBA_LEN]>,
    pub hash: [u8; 32],
}

impl RustcraftSkin {
    /// Builds a normalized `RustcraftSkin` from a 64x64 RGBA8 pixel buffer and computes its SHA-256 hash.
    pub fn from_rgba(variant: SkinModelVariant, rgba: Box<[u8; SKIN_RGBA_LEN]>) -> Self {
        let mut hasher = Sha256::new();
        hasher.update([SKIN_WIRE_VERSION, variant.to_u8()]);
        hasher.update(&rgba[..]);
        let digest = hasher.finalize();
        let mut hash = [0u8; 32];
        hash.copy_from_slice(&digest);
        Self {
            variant,
            rgba,
            hash,
        }
    }

    /// Samples an RGBA texel at pixel coordinate `(x, y)` inside the 64x64 skin sheet.
    #[inline(always)]
    pub fn sample_rgba(&self, x: usize, y: usize) -> [u8; 4] {
        let cx = x.min(SKIN_WIDTH - 1);
        let cy = y.min(SKIN_HEIGHT - 1);
        let idx = (cy * SKIN_WIDTH + cx) * 4;
        [
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        ]
    }

    /// Encodes the skin into Rustcraft's compact versioned binary format (`RCSK` v1 + zlib RGBA8).
    pub fn encode_wire(&self) -> Result<Vec<u8>, SkinError> {
        let mut out = Vec::with_capacity(4096);
        out.extend_from_slice(SKIN_WIRE_MAGIC);
        out.push(SKIN_WIRE_VERSION);
        out.push(self.variant.to_u8());
        out.push(0);
        out.push(0);
        let mut encoder = ZlibEncoder::new(out, Compression::default());
        encoder
            .write_all(&self.rgba[..])
            .map_err(|_| SkinError::DecompressionFailed)?;
        let finished = encoder
            .finish()
            .map_err(|_| SkinError::DecompressionFailed)?;
        if finished.len() > MAX_SKIN_WIRE_BYTES {
            return Err(SkinError::PayloadTooLarge);
        }
        Ok(finished)
    }

    /// Strictly validates and decodes a Rustcraft `RCSK` v1 binary skin payload.
    /// Enforces size caps before allocating and bounds zlib expansion to prevent OOM bombs.
    pub fn decode_wire(bytes: &[u8]) -> Result<Self, SkinError> {
        if bytes.is_empty() {
            return Err(SkinError::EmptyInput);
        }
        if bytes.len() > MAX_SKIN_WIRE_BYTES {
            return Err(SkinError::PayloadTooLarge);
        }
        if bytes.len() < SKIN_WIRE_HEADER_LEN {
            return Err(SkinError::MalformedHeader);
        }
        if &bytes[0..4] != SKIN_WIRE_MAGIC {
            return Err(SkinError::InvalidMagic);
        }
        let version = bytes[4];
        if version != SKIN_WIRE_VERSION {
            return Err(SkinError::UnsupportedVersion(version));
        }
        let variant = SkinModelVariant::from_u8(bytes[5]).ok_or(SkinError::InvalidVariant(bytes[5]))?;
        if bytes[6] != 0 || bytes[7] != 0 {
            return Err(SkinError::MalformedHeader);
        }

        let compressed = &bytes[SKIN_WIRE_HEADER_LEN..];
        let mut decoder = ZlibDecoder::new(compressed).take((SKIN_RGBA_LEN + 1) as u64);
        let mut raw = Vec::with_capacity(SKIN_RGBA_LEN);
        decoder
            .read_to_end(&mut raw)
            .map_err(|_| SkinError::DecompressionFailed)?;
        if raw.len() > SKIN_RGBA_LEN {
            return Err(SkinError::DecompressionBomb);
        }
        if raw.len() < SKIN_RGBA_LEN {
            return Err(SkinError::TruncatedData);
        }
        let mut inner = decoder.into_inner();
        let consumed = inner.total_in() as usize;
        if consumed < compressed.len() {
            return Err(SkinError::TrailingGarbage);
        }
        let mut trailing_probe = [0u8; 1];
        if matches!(inner.read(&mut trailing_probe), Ok(n) if n > 0) {
            return Err(SkinError::DecompressionBomb);
        }

        let mut rgba = Box::new([0u8; SKIN_RGBA_LEN]);
        rgba.copy_from_slice(&raw);
        Ok(Self::from_rgba(variant, rgba))
    }
}
