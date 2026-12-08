//! Zero-overhead on-demand GPU frame capture for F2 screenshots, save-slot thumbnails, and profiler server.
//! Allocates and maps a staging buffer ONLY on frames where a capture was explicitly requested.

/// Reads back a GPU texture (`Bgra8Unorm` or `Rgba8Unorm`, with `COPY_SRC`) into `0x00RRGGBB` pixels.
pub(super) fn readback_texture_xrgb(
    device: &::wgpu::Device,
    queue: &::wgpu::Queue,
    texture: &::wgpu::Texture,
    width: u32,
    height: u32,
    format: ::wgpu::TextureFormat,
) -> Option<Vec<u32>> {
    if width == 0 || height == 0 {
        return None;
    }
    let unpadded_row = width * 4;
    let align = ::wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_row = unpadded_row.div_ceil(align) * align;
    let buf_size = (padded_row as u64) * (height as u64);

    let staging = device.create_buffer(&::wgpu::BufferDescriptor {
        label: Some("RustCraft on-demand screenshot staging"),
        size: buf_size,
        usage: ::wgpu::BufferUsages::COPY_DST | ::wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut enc = device.create_command_encoder(&::wgpu::CommandEncoderDescriptor {
        label: Some("RustCraft on-demand screenshot copy"),
    });
    enc.copy_texture_to_buffer(
        ::wgpu::ImageCopyTexture {
            texture,
            mip_level: 0,
            origin: ::wgpu::Origin3d::ZERO,
            aspect: ::wgpu::TextureAspect::All,
        },
        ::wgpu::ImageCopyBuffer {
            buffer: &staging,
            layout: ::wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some(padded_row),
                rows_per_image: Some(height),
            },
        },
        ::wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(enc.finish()));

    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(::wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(::wgpu::Maintain::Wait);
    rx.recv().ok()?.ok()?;

    let mapped = slice.get_mapped_range();
    let is_bgra = matches!(
        format,
        ::wgpu::TextureFormat::Bgra8Unorm | ::wgpu::TextureFormat::Bgra8UnormSrgb
    );
    let mut out = Vec::with_capacity((width as usize) * (height as usize));
    for y in 0..(height as usize) {
        let row_start = y * (padded_row as usize);
        let row = &mapped[row_start..row_start + (unpadded_row as usize)];
        if is_bgra {
            for px in row.chunks_exact(4) {
                let b = px[0] as u32;
                let g = px[1] as u32;
                let r = px[2] as u32;
                out.push((r << 16) | (g << 8) | b);
            }
        } else {
            for px in row.chunks_exact(4) {
                let r = px[0] as u32;
                let g = px[1] as u32;
                let b = px[2] as u32;
                out.push((r << 16) | (g << 8) | b);
            }
        }
    }
    drop(mapped);
    staging.unmap();
    Some(out)
}
