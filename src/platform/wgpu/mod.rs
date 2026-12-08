//! Hardware WGPU (Vulkan / DX12 / Metal / OpenGL) offscreen world renderer backend.
//! Compiled only on targets with WGPU support (desktop + Android).

mod init;
mod pipelines;
mod render;
mod shaders;
#[cfg(not(target_os = "android"))]
pub mod surface;
mod targets;
mod textures;
mod types;
mod upload;

#[cfg(test)]
pub(crate) mod tests;

#[cfg(not(target_os = "android"))]
pub use surface::WgpuSurfaceRenderer;
pub use types::{TEXTURE_LAYER_COUNT, VulkanContext};
