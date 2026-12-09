//! WebGL2 `TEXTURE_2D_ARRAY` mipmapped block atlas and 2D HUD/UI texture uploads.

use web_sys::{WebGl2RenderingContext as GL, WebGlTexture};

use crate::features::rendering::atlas::{
    downsample_texels_rgba, texel_to_rgba8, TextureAtlas, TextureId, BUILTIN_TEXTURE_COUNT,
    CUSTOM_TEXTURE_LAYERS, TEX_SIZE,
};

const TEXTURE_LAYER_COUNT: u32 = (BUILTIN_TEXTURE_COUNT as u32) + CUSTOM_TEXTURE_LAYERS;
const MIP_LEVELS: i32 = 5;

pub fn create_texture_array(gl: &GL, atlas: &TextureAtlas) -> Result<WebGlTexture, String> {
    let tex = gl
        .create_texture()
        .ok_or_else(|| "Failed to create WebGL2 texture array".to_owned())?;
    gl.bind_texture(GL::TEXTURE_2D_ARRAY, Some(&tex));
    gl.tex_storage_3d(
        GL::TEXTURE_2D_ARRAY,
        MIP_LEVELS,
        GL::RGBA8,
        TEX_SIZE as i32,
        TEX_SIZE as i32,
        TEXTURE_LAYER_COUNT as i32,
    );
    gl.tex_parameteri(
        GL::TEXTURE_2D_ARRAY,
        GL::TEXTURE_MIN_FILTER,
        GL::NEAREST_MIPMAP_LINEAR as i32,
    );
    gl.tex_parameteri(GL::TEXTURE_2D_ARRAY, GL::TEXTURE_MAG_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D_ARRAY, GL::TEXTURE_WRAP_S, GL::REPEAT as i32);
    gl.tex_parameteri(GL::TEXTURE_2D_ARRAY, GL::TEXTURE_WRAP_T, GL::REPEAT as i32);

    update_texture_array(gl, &tex, atlas)?;
    Ok(tex)
}

pub fn update_texture_array(
    gl: &GL,
    tex: &WebGlTexture,
    atlas: &TextureAtlas,
) -> Result<(), String> {
    gl.bind_texture(GL::TEXTURE_2D_ARRAY, Some(tex));
    for layer in 0..TEXTURE_LAYER_COUNT {
        let base = &atlas.get(TextureId::from_layer(layer)).texels;
        let mut level_rgba: Vec<[u8; 4]> = base.iter().copied().map(texel_to_rgba8).collect();
        let mut size = TEX_SIZE;
        for mip in 0..MIP_LEVELS {
            let bytes: Vec<u8> = level_rgba.iter().flat_map(|c| *c).collect();
            gl.tex_sub_image_3d_with_opt_u8_array(
                GL::TEXTURE_2D_ARRAY,
                mip,
                0,
                0,
                layer as i32,
                size as i32,
                size as i32,
                1,
                GL::RGBA,
                GL::UNSIGNED_BYTE,
                Some(&bytes),
            )
            .map_err(|e| format!("tex_sub_image_3d failed at layer {layer} mip {mip}: {e:?}"))?;

            if mip + 1 < MIP_LEVELS {
                level_rgba = downsample_texels_rgba(&level_rgba, size);
                size /= 2;
            }
        }
    }
    Ok(())
}

pub fn create_hud_texture(gl: &GL, width: usize, height: usize) -> Result<WebGlTexture, String> {
    let tex = gl
        .create_texture()
        .ok_or_else(|| "Failed to create WebGL2 HUD texture".to_owned())?;
    gl.bind_texture(GL::TEXTURE_2D, Some(&tex));
    gl.tex_storage_2d(GL::TEXTURE_2D, 1, GL::RGBA8, width as i32, height as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MIN_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MAG_FILTER, GL::NEAREST as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_S, GL::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_T, GL::CLAMP_TO_EDGE as i32);
    Ok(tex)
}

pub fn create_portal_copy_texture(
    gl: &GL,
    width: usize,
    height: usize,
) -> Result<WebGlTexture, String> {
    let tex = gl
        .create_texture()
        .ok_or_else(|| "Failed to create WebGL2 portal copy texture".to_owned())?;
    gl.bind_texture(GL::TEXTURE_2D, Some(&tex));
    gl.tex_storage_2d(GL::TEXTURE_2D, 1, GL::RGBA8, width as i32, height as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MIN_FILTER, GL::LINEAR as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_MAG_FILTER, GL::LINEAR as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_S, GL::CLAMP_TO_EDGE as i32);
    gl.tex_parameteri(GL::TEXTURE_2D, GL::TEXTURE_WRAP_T, GL::CLAMP_TO_EDGE as i32);
    Ok(tex)
}

pub fn upload_hud_texture(
    gl: &GL,
    tex: &WebGlTexture,
    pixels: &[u32],
    width: usize,
    height: usize,
    opaque_2d: bool,
    rgba_scratch: &mut [u8],
) {
    if opaque_2d {
        for (&p, dst) in pixels.iter().zip(rgba_scratch.chunks_exact_mut(4)) {
            dst[0] = ((p >> 16) & 0xFF) as u8;
            dst[1] = ((p >> 8) & 0xFF) as u8;
            dst[2] = (p & 0xFF) as u8;
            dst[3] = 255;
        }
    } else {
        for (&p, dst) in pixels.iter().zip(rgba_scratch.chunks_exact_mut(4)) {
            dst[0] = ((p >> 16) & 0xFF) as u8;
            dst[1] = ((p >> 8) & 0xFF) as u8;
            dst[2] = (p & 0xFF) as u8;
            dst[3] = ((p >> 24) & 0xFF) as u8;
        }
    }

    gl.bind_texture(GL::TEXTURE_2D, Some(tex));
    let _ = gl.tex_sub_image_2d_with_i32_and_i32_and_u32_and_type_and_opt_u8_array(
        GL::TEXTURE_2D,
        0,
        0,
        0,
        width as i32,
        height as i32,
        GL::RGBA,
        GL::UNSIGNED_BYTE,
        Some(rgba_scratch),
    );
}
