//! Native WebGL2 (OpenGL ES 3.0) renderer context and initialization for WASM.
//! Delegates terrain, portal, entity, post-FX, and HUD passes to `passes.rs`.

pub mod chunks;
pub mod entities;
#[cfg(target_arch = "wasm32")]
pub mod passes;
#[cfg(target_arch = "wasm32")]
pub mod shaders;
#[cfg(target_arch = "wasm32")]
pub mod textures;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::JsCast;
#[cfg(target_arch = "wasm32")]
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as GL, WebGlBuffer, WebGlProgram, WebGlTexture,
    WebGlUniformLocation, WebGlVertexArrayObject,
};

#[cfg(target_arch = "wasm32")]
use crate::app::RustCraftApp;
#[cfg(target_arch = "wasm32")]
use crate::features::rendering::atlas::TextureAtlas;

#[cfg(target_arch = "wasm32")]
use chunks::WebGlChunkPool;
#[cfg(target_arch = "wasm32")]
use entities::{WebGlEntityBatch, WebGlEntityDrawer};

#[cfg(target_arch = "wasm32")]
pub(super) struct TerrainLocs {
    pub view_proj: Option<WebGlUniformLocation>,
    pub sky_bot: Option<WebGlUniformLocation>,
    pub daylight: Option<WebGlUniformLocation>,
    pub brightness: Option<WebGlUniformLocation>,
    pub y_offset: Option<WebGlUniformLocation>,
    pub textures: Option<WebGlUniformLocation>,
    pub camera_fog: Option<WebGlUniformLocation>,
    pub fog_color: Option<WebGlUniformLocation>,
    pub clip_plane: Option<WebGlUniformLocation>,
}

#[cfg(target_arch = "wasm32")]
impl TerrainLocs {
    fn query(gl: &GL, prog: &WebGlProgram) -> Self {
        Self {
            view_proj: gl.get_uniform_location(prog, "u_view_proj"),
            sky_bot: gl.get_uniform_location(prog, "u_sky_bot"),
            daylight: gl.get_uniform_location(prog, "u_daylight"),
            brightness: gl.get_uniform_location(prog, "u_brightness"),
            y_offset: gl.get_uniform_location(prog, "u_y_offset"),
            textures: gl.get_uniform_location(prog, "u_textures"),
            camera_fog: gl.get_uniform_location(prog, "u_camera_fog"),
            fog_color: gl.get_uniform_location(prog, "u_fog_color"),
            clip_plane: gl.get_uniform_location(prog, "u_clip_plane"),
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub struct WebGl2Renderer {
    pub(super) gl: GL,
    pub(super) width: usize,
    pub(super) height: usize,
    gpu_name: String,
    vendor_name: String,

    pub(super) terrain_opaque: (WebGlProgram, TerrainLocs),
    pub(super) terrain_cutout: (WebGlProgram, TerrainLocs),
    pub(super) terrain_trans: (WebGlProgram, TerrainLocs),

    pub(super) sky_prog: WebGlProgram,
    pub(super) sky_inv_vp: Option<WebGlUniformLocation>,
    pub(super) sky_top: Option<WebGlUniformLocation>,
    pub(super) sky_bot: Option<WebGlUniformLocation>,
    pub(super) sky_sun: Option<WebGlUniformLocation>,
    pub(super) sky_moon: Option<WebGlUniformLocation>,

    pub(super) entity_prog: WebGlProgram,
    pub(super) ent_vp: Option<WebGlUniformLocation>,
    pub(super) ent_tex: Option<WebGlUniformLocation>,
    pub(super) ent_cam_fog: Option<WebGlUniformLocation>,
    pub(super) ent_fog_col: Option<WebGlUniformLocation>,

    pub(super) portal_mask_prog: WebGlProgram,
    pub(super) portal_mask_vp: Option<WebGlUniformLocation>,
    pub(super) portal_depth_clear_prog: WebGlProgram,
    pub(super) portal_jelly_prog: WebGlProgram,
    pub(super) portal_jelly_tex_loc: Option<WebGlUniformLocation>,
    pub(super) portal_jelly_params_loc: Option<WebGlUniformLocation>,

    pub(super) postfx_prog: WebGlProgram,
    pub(super) postfx_p0: Option<WebGlUniformLocation>,
    pub(super) postfx_p1: Option<WebGlUniformLocation>,

    pub(super) biome_prog: WebGlProgram,
    pub(super) biome_col: Option<WebGlUniformLocation>,

    pub(super) hud_prog: WebGlProgram,
    pub(super) hud_tex_loc: Option<WebGlUniformLocation>,

    pub(super) atlas_tex: WebGlTexture,
    pub(super) hud_tex: WebGlTexture,
    pub(super) portal_copy_tex: WebGlTexture,
    pub(super) fullscreen_vao: WebGlVertexArrayObject,
    pub(super) portal_vao: WebGlVertexArrayObject,
    pub(super) portal_vbo: WebGlBuffer,

    pub(super) chunks: WebGlChunkPool,
    pub(super) entity_batch: WebGlEntityBatch,
    pub(super) entity_drawer: WebGlEntityDrawer,

    synced_textures_ver: u64,
    synced_mesh_ver: u64,
}

#[cfg(target_arch = "wasm32")]
impl WebGl2Renderer {
    pub fn new(
        canvas: &HtmlCanvasElement,
        atlas: &TextureAtlas,
        width: usize,
        height: usize,
    ) -> Result<Self, String> {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"alpha".into(), &false.into());
        let _ = js_sys::Reflect::set(&opts, &"depth".into(), &true.into());
        let _ = js_sys::Reflect::set(&opts, &"stencil".into(), &true.into());
        let _ = js_sys::Reflect::set(&opts, &"antialias".into(), &false.into());
        let _ = js_sys::Reflect::set(
            &opts,
            &"powerPreference".into(),
            &"high-performance".into(),
        );

        let ctx_obj = canvas
            .get_context_with_context_options("webgl2", &opts)
            .map_err(|e| format!("Failed to acquire WebGL2 context: {e:?}"))?
            .ok_or_else(|| "WebGL2 context unavailable on this browser/GPU".to_owned())?;
        let gl: GL = ctx_obj
            .dyn_into::<GL>()
            .map_err(|_| "Context is not a WebGL2RenderingContext".to_owned())?;

        let (gpu_name, vendor_name) = query_gpu_info(&gl);

        let p_opaque = shaders::compile_program(&gl, shaders::TERRAIN_VERT, shaders::TERRAIN_OPAQUE_FRAG)?;
        let p_cutout = shaders::compile_program(&gl, shaders::TERRAIN_VERT, shaders::TERRAIN_CUTOUT_FRAG)?;
        let p_trans = shaders::compile_program(&gl, shaders::TERRAIN_VERT, shaders::TERRAIN_TRANS_FRAG)?;
        let l_opaque = TerrainLocs::query(&gl, &p_opaque);
        let l_cutout = TerrainLocs::query(&gl, &p_cutout);
        let l_trans = TerrainLocs::query(&gl, &p_trans);

        let sky_prog = shaders::compile_program(&gl, shaders::SKY_VERT, shaders::SKY_FRAG)?;
        let sky_inv_vp = gl.get_uniform_location(&sky_prog, "u_inv_view_proj");
        let sky_top = gl.get_uniform_location(&sky_prog, "u_sky_top");
        let sky_bot = gl.get_uniform_location(&sky_prog, "u_sky_bot");
        let sky_sun = gl.get_uniform_location(&sky_prog, "u_sun_dir");
        let sky_moon = gl.get_uniform_location(&sky_prog, "u_moon_dir");

        let entity_prog = shaders::compile_program(&gl, shaders::ENTITY_VERT, shaders::ENTITY_FRAG)?;
        let ent_vp = gl.get_uniform_location(&entity_prog, "u_view_proj");
        let ent_tex = gl.get_uniform_location(&entity_prog, "u_textures");
        let ent_cam_fog = gl.get_uniform_location(&entity_prog, "u_camera_fog");
        let ent_fog_col = gl.get_uniform_location(&entity_prog, "u_fog_color");

        let portal_mask_prog =
            shaders::compile_program(&gl, shaders::PORTAL_MASK_VERT, shaders::PORTAL_MASK_FRAG)?;
        let portal_mask_vp = gl.get_uniform_location(&portal_mask_prog, "u_view_proj");
        let portal_depth_clear_prog =
            shaders::compile_program(&gl, shaders::FULLSCREEN_VERT, shaders::PORTAL_MASK_FRAG)?;
        let portal_jelly_prog =
            shaders::compile_program(&gl, shaders::FULLSCREEN_VERT, shaders::PORTAL_JELLY_FRAG)?;
        let portal_jelly_tex_loc = gl.get_uniform_location(&portal_jelly_prog, "u_portal_tex");
        let portal_jelly_params_loc = gl.get_uniform_location(&portal_jelly_prog, "u_params");

        let postfx_prog = shaders::compile_program(&gl, shaders::FULLSCREEN_VERT, shaders::POSTFX_FRAG)?;
        let postfx_p0 = gl.get_uniform_location(&postfx_prog, "u_params0");
        let postfx_p1 = gl.get_uniform_location(&postfx_prog, "u_params1");

        let biome_prog = shaders::compile_program(&gl, shaders::FULLSCREEN_VERT, shaders::BIOME_TINT_FRAG)?;
        let biome_col = gl.get_uniform_location(&biome_prog, "u_color");

        let hud_prog = shaders::compile_program(&gl, shaders::FULLSCREEN_VERT, shaders::HUD_FRAG)?;
        let hud_tex_loc = gl.get_uniform_location(&hud_prog, "u_hud_tex");

        let atlas_tex = textures::create_texture_array(&gl, atlas)?;
        let hud_tex = textures::create_hud_texture(&gl, width, height)?;
        let portal_copy_tex = textures::create_portal_copy_texture(&gl, width, height)?;

        let fullscreen_vao = gl
            .create_vertex_array()
            .ok_or_else(|| "Failed to create fullscreen VAO".to_owned())?;
        let portal_vao = gl
            .create_vertex_array()
            .ok_or_else(|| "Failed to create portal VAO".to_owned())?;
        let portal_vbo = gl
            .create_buffer()
            .ok_or_else(|| "Failed to create portal VBO".to_owned())?;
        gl.bind_vertex_array(Some(&portal_vao));
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&portal_vbo));
        let empty = [0u8; 6 * 12];
        gl.buffer_data_with_u8_array(GL::ARRAY_BUFFER, &empty, GL::DYNAMIC_DRAW);
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 3, GL::FLOAT, false, 12, 0);
        gl.bind_vertex_array(None);

        let entity_drawer = WebGlEntityDrawer::new(&gl)?;

        Ok(Self {
            gl,
            width,
            height,
            gpu_name,
            vendor_name,
            terrain_opaque: (p_opaque, l_opaque),
            terrain_cutout: (p_cutout, l_cutout),
            terrain_trans: (p_trans, l_trans),
            sky_prog,
            sky_inv_vp,
            sky_top,
            sky_bot,
            sky_sun,
            sky_moon,
            entity_prog,
            ent_vp,
            ent_tex,
            ent_cam_fog,
            ent_fog_col,
            portal_mask_prog,
            portal_mask_vp,
            portal_depth_clear_prog,
            portal_jelly_prog,
            portal_jelly_tex_loc,
            portal_jelly_params_loc,
            postfx_prog,
            postfx_p0,
            postfx_p1,
            biome_prog,
            biome_col,
            hud_prog,
            hud_tex_loc,
            atlas_tex,
            hud_tex,
            portal_copy_tex,
            fullscreen_vao,
            portal_vao,
            portal_vbo,
            chunks: WebGlChunkPool::new(),
            entity_batch: WebGlEntityBatch::default(),
            entity_drawer,
            synced_textures_ver: 0,
            synced_mesh_ver: 0,
        })
    }

    pub fn gpu_name(&self) -> String {
        self.gpu_name.clone()
    }

    pub fn vendor_name(&self) -> String {
        self.vendor_name.clone()
    }

    pub fn render_frame(&mut self, app: &mut RustCraftApp, rgba_scratch: &mut [u8]) {
        if app.renderer.textures_version != self.synced_textures_ver {
            let _ = textures::update_texture_array(&self.gl, &self.atlas_tex, &app.renderer.textures);
            self.synced_textures_ver = app.renderer.textures_version;
        }
        if app.renderer.mesh_cache_version != self.synced_mesh_ver {
            self.chunks.clear(&self.gl);
            self.synced_mesh_ver = app.renderer.mesh_cache_version;
        }

        self.gl.viewport(0, 0, self.width as i32, self.height as i32);

        if app.uses_live_3d_scene() {
            self.render_3d_scene_and_hud(app, rgba_scratch);
        } else {
            self.gl.disable(GL::DEPTH_TEST);
            self.gl.disable(GL::STENCIL_TEST);
            self.gl.disable(GL::CULL_FACE);
            self.gl.disable(GL::BLEND);
            textures::upload_hud_texture(
                &self.gl,
                &self.hud_tex,
                app.pixel_buffer(),
                self.width,
                self.height,
                true,
                rgba_scratch,
            );
            self.draw_hud_quad();
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn query_gpu_info(gl: &GL) -> (String, String) {
    if let Ok(Some(ext)) = gl.get_extension("WEBGL_debug_renderer_info") {
        let renderer_enum = js_sys::Reflect::get(&ext, &"UNMASKED_RENDERER_WEBGL".into())
            .ok()
            .and_then(|v| v.as_f64())
            .map(|n| n as u32);
        let vendor_enum = js_sys::Reflect::get(&ext, &"UNMASKED_VENDOR_WEBGL".into())
            .ok()
            .and_then(|v| v.as_f64())
            .map(|n| n as u32);
        let gpu = renderer_enum
            .and_then(|code| gl.get_parameter(code).ok())
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty());
        let vendor = vendor_enum
            .and_then(|code| gl.get_parameter(code).ok())
            .and_then(|v| v.as_string())
            .filter(|s| !s.is_empty());
        if let (Some(g), Some(v)) = (gpu, vendor) {
            return (g, v);
        }
    }

    let gpu = gl
        .get_parameter(GL::RENDERER)
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| "WebGL2 GPU".to_owned());
    let vendor = gl
        .get_parameter(GL::VENDOR)
        .ok()
        .and_then(|v| v.as_string())
        .unwrap_or_else(|| "WebGL2".to_owned());
    (gpu, vendor)
}
