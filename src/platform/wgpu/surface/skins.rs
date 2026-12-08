//! 64x64 `D2Array` GPU skin & armor sheet cache (`GpuSkinCache`) for `WgpuSurfaceRenderer`.
//! Preloads the 4 procedural armor sheets (`0..4`) and LRU-caches up to 60 custom player/NPC skins.

use std::collections::HashMap;

use crate::features::player::{RustcraftSkin, SkinModelVariant, SKIN_HEIGHT, SKIN_WIDTH};
use crate::features::rendering::gpu_batch::{armor_material_layer, ARMOR_SHEET_LAYERS};
use crate::features::rendering::{armor_overlay_skin, ArmorMaterial};

pub(super) const SKIN_ARRAY_LAYERS: u32 = 64;

pub(super) struct GpuSkinCache {
    texture: ::wgpu::Texture,
    view: ::wgpu::TextureView,
    hash_to_layer: HashMap<[u8; 32], (u32, u64)>,
    layer_to_hash: [Option<[u8; 32]>; SKIN_ARRAY_LAYERS as usize],
    access_tick: u64,
}

impl GpuSkinCache {
    pub(super) fn new(device: &::wgpu::Device, queue: &::wgpu::Queue) -> Self {
        let texture = device.create_texture(&::wgpu::TextureDescriptor {
            label: Some("RustCraft 64x64 skin & armor array"),
            size: ::wgpu::Extent3d {
                width: SKIN_WIDTH as u32,
                height: SKIN_HEIGHT as u32,
                depth_or_array_layers: SKIN_ARRAY_LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: ::wgpu::TextureDimension::D2,
            format: ::wgpu::TextureFormat::Rgba8Unorm,
            usage: ::wgpu::TextureUsages::TEXTURE_BINDING | ::wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&::wgpu::TextureViewDescriptor {
            dimension: Some(::wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });

        for mat in [
            ArmorMaterial::Leather,
            ArmorMaterial::Iron,
            ArmorMaterial::Gold,
            ArmorMaterial::Diamond,
        ] {
            let sheet = armor_overlay_skin(mat);
            Self::upload_layer(queue, &texture, armor_material_layer(mat), &sheet.rgba[..]);
        }

        Self {
            texture,
            view,
            hash_to_layer: HashMap::with_capacity(64),
            layer_to_hash: [None; SKIN_ARRAY_LAYERS as usize],
            access_tick: 0,
        }
    }

    #[inline(always)]
    pub(super) fn view(&self) -> &::wgpu::TextureView {
        &self.view
    }

    fn upload_layer(
        queue: &::wgpu::Queue,
        texture: &::wgpu::Texture,
        layer: u32,
        rgba: &[u8],
    ) {
        queue.write_texture(
            ::wgpu::ImageCopyTexture {
                texture,
                mip_level: 0,
                origin: ::wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: ::wgpu::TextureAspect::All,
            },
            rgba,
            ::wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some((SKIN_WIDTH * 4) as u32),
                rows_per_image: Some(SKIN_HEIGHT as u32),
            },
            ::wgpu::Extent3d {
                width: SKIN_WIDTH as u32,
                height: SKIN_HEIGHT as u32,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Resolves a `RustcraftSkin` to its `(layer_index, variant)` in `skin_textures`, uploading once on cache miss.
    pub(super) fn resolve(
        &mut self,
        queue: &::wgpu::Queue,
        skin: Option<&RustcraftSkin>,
    ) -> Option<(u32, SkinModelVariant)> {
        let skin = skin?;
        self.access_tick = self.access_tick.wrapping_add(1);
        let tick = self.access_tick;

        if let Some(entry) = self.hash_to_layer.get_mut(&skin.hash) {
            entry.1 = tick;
            return Some((entry.0, skin.variant));
        }

        // Find first free layer in `ARMOR_SHEET_LAYERS..SKIN_ARRAY_LAYERS`, or evict least-recently-used.
        let mut chosen_layer = ARMOR_SHEET_LAYERS;
        let mut oldest_tick = u64::MAX;
        let mut found_free = false;
        for layer in ARMOR_SHEET_LAYERS..SKIN_ARRAY_LAYERS {
            match self.layer_to_hash[layer as usize] {
                None => {
                    chosen_layer = layer;
                    found_free = true;
                    break;
                }
                Some(h) => {
                    let t = self.hash_to_layer.get(&h).map_or(0, |&(_, t)| t);
                    if t < oldest_tick {
                        oldest_tick = t;
                        chosen_layer = layer;
                    }
                }
            }
        }
        if !found_free {
            if let Some(old_hash) = self.layer_to_hash[chosen_layer as usize].take() {
                self.hash_to_layer.remove(&old_hash);
            }
        }

        Self::upload_layer(queue, &self.texture, chosen_layer, &skin.rgba[..]);
        self.layer_to_hash[chosen_layer as usize] = Some(skin.hash);
        self.hash_to_layer.insert(skin.hash, (chosen_layer, tick));
        Some((chosen_layer, skin.variant))
    }
}
