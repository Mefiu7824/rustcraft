//! WGPU frame rendering: chunk sorting, 4-pass render, compute post-process, and async readback.

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::core::math::{Mat4, Vec3};
use crate::features::meshing::Triangle;
use crate::features::rendering::chunk_spawn_y_offset;
use crate::features::world::PortalRenderView;

use super::types::{Globals, GpuChunk, VulkanContext};

#[inline]
fn chunk_y_offset(
    chunk_anim: bool,
    total_time: f32,
    spawn_times: &HashMap<(i32, i32), f32>,
    key: &(i32, i32),
) -> f32 {
    if !chunk_anim || spawn_times.is_empty() {
        return 0.0;
    }
    match spawn_times.get(key) {
        Some(&spawn_time) => chunk_spawn_y_offset(true, total_time, spawn_time),
        None => 0.0,
    }
}

fn mat4_cols(m: &Mat4) -> [[f32; 4]; 4] {
    [
        [m.m[0], m.m[1], m.m[2], m.m[3]],
        [m.m[4], m.m[5], m.m[6], m.m[7]],
        [m.m[8], m.m[9], m.m[10], m.m[11]],
        [m.m[12], m.m[13], m.m[14], m.m[15]],
    ]
}

fn collect_draw_lists<'a>(
    chunk_buffers: &'a HashMap<(i32, i32), GpuChunk>,
    visible_keys: &[(i32, i32)],
    camera: Vec3,
    chunk_anim: bool,
    total_time: f32,
    chunk_spawn_times: &HashMap<(i32, i32), f32>,
    all_offsets: &mut Vec<f32>,
) -> (
    Vec<(&'a GpuChunk, u32)>,
    Vec<(&'a GpuChunk, u32)>,
    Vec<(&'a GpuChunk, u32)>,
) {
    let cam_x_i = camera.x.floor() as i64;
    let cam_z_i = camera.z.floor() as i64;
    let mut culled: Vec<((i32, i32), i64)> = visible_keys
        .iter()
        .copied()
        .map(|(cx, cz)| {
            let dx = (cx as i64 * 16 + 8) - cam_x_i;
            let dz = (cz as i64 * 16 + 8) - cam_z_i;
            ((cx, cz), dx * dx + dz * dz)
        })
        .collect();
    culled.sort_unstable_by_key(|&(_, d)| d);

    let mut opaque = Vec::with_capacity(culled.len());
    let mut cutout = Vec::with_capacity(culled.len() / 2);
    let mut trans = Vec::with_capacity(culled.len() / 4);

    // DLACZEGO: Index 0 in `all_offsets` is always 0.0; all settled chunks reuse index 0 so the
    // instance buffer stays tiny even when 4,000+ chunks are visible at render distance 32-64.
    for &(key, _) in &culled {
        if let Some(chunk) = chunk_buffers.get(&key) {
            if chunk.opaque_count == 0 && chunk.cutout_count == 0 {
                continue;
            }
            let y_offset = chunk_y_offset(chunk_anim, total_time, chunk_spawn_times, &key);
            let idx = if y_offset == 0.0 {
                0
            } else {
                let i = all_offsets.len() as u32;
                all_offsets.push(y_offset);
                i
            };
            if chunk.opaque_count > 0 {
                opaque.push((chunk, idx));
            }
            if chunk.cutout_count > 0 {
                cutout.push((chunk, idx));
            }
        }
    }

    for &(key, _) in culled.iter().rev() {
        if let Some(chunk) = chunk_buffers.get(&key) {
            if chunk.transparent_count > 0 {
                let y_offset = chunk_y_offset(chunk_anim, total_time, chunk_spawn_times, &key);
                let idx = if y_offset == 0.0 {
                    0
                } else {
                    let i = all_offsets.len() as u32;
                    all_offsets.push(y_offset);
                    i
                };
                trans.push((chunk, idx));
            }
        }
    }

    (opaque, cutout, trans)
}

impl VulkanContext {
    /// Returns the short lowercase name of the active WGPU backend (`"vulkan"`, `"opengl"`, etc.).
    #[inline(always)]
    pub fn backend_name(&self) -> &'static str {
        match self.backend {
            ::wgpu::Backend::Vulkan => "vulkan",
            ::wgpu::Backend::Gl => "opengl",
            ::wgpu::Backend::Dx12 => "dx12",
            ::wgpu::Backend::Metal => "metal",
            _ => "gpu",
        }
    }

    /// Returns `(adapter_name, driver_info, backend_version)` strings for diagnostics/HUD.
    #[inline(always)]
    pub fn gpu_info(&self) -> (&str, &str, &str) {
        (&self.gpu_name, &self.driver_info, &self.backend_version)
    }

    /// Renders visible chunks + procedural sky + stencil portals on GPU and copies color/depth readback into CPU slices.
    /// Consumes newly uploaded CPU meshes from `mesh_cache` / `portal_mesh_cache` and returns their `(key, tri_count)` lists.
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    pub fn render_world(
        &mut self,
        mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        unloaded_keys: &[(i32, i32)],
        visible_keys: &[(i32, i32)],
        view_proj: &Mat4,
        camera: Vec3,
        pitch: f32,
        render_distance: i32,
        fog_enabled: bool,
        chunk_anim: bool,
        total_time: f32,
        chunk_spawn_times: &HashMap<(i32, i32), f32>,
        daylight: f32,
        brightness: f32,
        day_fraction: f32,
        sun_dir: Vec3,
        sky_colors: ([f32; 3], [f32; 3], [f32; 3]),
        is_rether: bool,
        portal_views: &[PortalRenderView],
        portal_mesh_cache: &mut HashMap<(i32, i32), Vec<Triangle>>,
        portal_unloaded_keys: &[(i32, i32)],
        portal_visible_keys: &[(i32, i32)],
        portal_chunk_spawn_times: &HashMap<(i32, i32), f32>,
        portal_entity_tris: &[Vec<Triangle>; 2],
        out_pixels: &mut [u32],
        out_depths: &mut [f32],
    ) -> (Vec<((i32, i32), u32)>, Vec<((i32, i32), u32)>) {
        let current_slot = self.frame_index % 2;
        let prev_slot = (self.frame_index + 1) % 2;

        if self.frame_index > 1 {
            let slice_prev = self.readback[prev_slot].slice(..);
            let depth_slice_prev = self.depth_readback[prev_slot].slice(..);

            self.device.poll(::wgpu::Maintain::Wait);

            if self.readback_ready[prev_slot].load(Ordering::Acquire)
                && self.depth_readback_ready[prev_slot].load(Ordering::Acquire)
            {
                let mapped_color = slice_prev.get_mapped_range();
                let mapped_depth = depth_slice_prev.get_mapped_range();

                out_pixels.copy_from_slice(bytemuck::cast_slice(&mapped_color));
                out_depths.copy_from_slice(bytemuck::cast_slice(&mapped_depth));

                drop(mapped_color);
                drop(mapped_depth);
                self.readback[prev_slot].unmap();
                self.depth_readback[prev_slot].unmap();
                self.readback_ready[prev_slot].store(false, Ordering::Release);
                self.depth_readback_ready[prev_slot].store(false, Ordering::Release);
            }
        }

        let uploaded_main = self.upload_dirty_chunks(mesh_cache, unloaded_keys, camera);
        let uploaded_portal = if !portal_views.is_empty() || !portal_unloaded_keys.is_empty() {
            let portal_cam = portal_views
                .first()
                .map_or(camera, |pv| pv.virtual_camera_pos);
            let uploaded = self.upload_portal_dirty_chunks(
                portal_mesh_cache,
                portal_unloaded_keys,
                portal_cam,
            );
            if !portal_views.is_empty() {
                self.upload_portal_entity_tris(portal_entity_tris);
            }
            uploaded
        } else {
            Vec::new()
        };

        let max_fog_dist = if fog_enabled {
            (render_distance as f32 * 16.0).max(32.0)
        } else {
            0.0
        };

        let inv_view_proj_mat = view_proj.inverse().unwrap_or_else(Mat4::identity);
        let moon_dir = -sun_dir;

        let globals = Globals {
            view_proj: mat4_cols(view_proj),
            inv_view_proj: mat4_cols(&inv_view_proj_mat),
            camera_position: [camera.x, camera.y, camera.z, 1.0],
            camera_pitch: [
                pitch,
                if fog_enabled { 1.0 } else { 0.0 },
                max_fog_dist,
                daylight,
            ],
            sky_top: [
                sky_colors.0[0],
                sky_colors.0[1],
                sky_colors.0[2],
                day_fraction,
            ],
            sky_bot: [
                sky_colors.1[0],
                sky_colors.1[1],
                sky_colors.1[2],
                if is_rether { 1.0 } else { 0.0 },
            ],
            fog_color: [
                sky_colors.2[0],
                sky_colors.2[1],
                sky_colors.2[2],
                brightness,
            ],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
            moon_dir: [moon_dir.x, moon_dir.y, moon_dir.z, 0.0],
            clip_plane: [0.0, 0.0, 0.0, 1.0],
        };
        self.queue
            .write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));

        let active_portals = portal_views.len().min(2);
        let mut all_offsets = Vec::with_capacity(64);
        // DLACZEGO: Instance index 0 is reserved for y_offset = 0.0 (used by settled chunks & portal entities).
        all_offsets.push(0.0);
        let (opaque_draws, cutout_draws, trans_draws) = collect_draw_lists(
            &self.chunk_buffers,
            visible_keys,
            camera,
            chunk_anim,
            total_time,
            chunk_spawn_times,
            &mut all_offsets,
        );

        let mut portal_draw_sets = Vec::with_capacity(active_portals);
        for (p_idx, pv) in portal_views.iter().take(2).enumerate() {
            let vp_mat = Mat4 {
                m: [
                    pv.virtual_view_proj[0][0],
                    pv.virtual_view_proj[0][1],
                    pv.virtual_view_proj[0][2],
                    pv.virtual_view_proj[0][3],
                    pv.virtual_view_proj[1][0],
                    pv.virtual_view_proj[1][1],
                    pv.virtual_view_proj[1][2],
                    pv.virtual_view_proj[1][3],
                    pv.virtual_view_proj[2][0],
                    pv.virtual_view_proj[2][1],
                    pv.virtual_view_proj[2][2],
                    pv.virtual_view_proj[2][3],
                    pv.virtual_view_proj[3][0],
                    pv.virtual_view_proj[3][1],
                    pv.virtual_view_proj[3][2],
                    pv.virtual_view_proj[3][3],
                ],
            };
            let inv_vp = vp_mat.inverse().unwrap_or_else(Mat4::identity);
            let p_globals = Globals {
                view_proj: pv.virtual_view_proj,
                inv_view_proj: mat4_cols(&inv_vp),
                camera_position: [
                    pv.virtual_camera_pos.x,
                    pv.virtual_camera_pos.y,
                    pv.virtual_camera_pos.z,
                    1.0,
                ],
                camera_pitch: [
                    pitch,
                    if fog_enabled { 1.0 } else { 0.0 },
                    max_fog_dist,
                    pv.dst_daylight,
                ],
                sky_top: [
                    pv.dst_sky_colors.0[0],
                    pv.dst_sky_colors.0[1],
                    pv.dst_sky_colors.0[2],
                    day_fraction,
                ],
                sky_bot: [
                    pv.dst_sky_colors.1[0],
                    pv.dst_sky_colors.1[1],
                    pv.dst_sky_colors.1[2],
                    if pv.dst_is_rether { 1.0 } else { 0.0 },
                ],
                fog_color: [
                    pv.dst_sky_colors.2[0],
                    pv.dst_sky_colors.2[1],
                    pv.dst_sky_colors.2[2],
                    brightness,
                ],
                sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, 0.0],
                moon_dir: [moon_dir.x, moon_dir.y, moon_dir.z, 0.0],
                clip_plane: pv.clip_plane,
            };
            self.queue.write_buffer(
                &self.portal_globals_buffers[p_idx],
                0,
                bytemuck::bytes_of(&p_globals),
            );

            let q = pv.quad_verts;
            let quad_verts: [[f32; 3]; 6] = [
                [q[0].x, q[0].y, q[0].z],
                [q[1].x, q[1].y, q[1].z],
                [q[2].x, q[2].y, q[2].z],
                [q[0].x, q[0].y, q[0].z],
                [q[2].x, q[2].y, q[2].z],
                [q[3].x, q[3].y, q[3].z],
            ];
            self.queue.write_buffer(
                &self.portal_quad_buffers[p_idx],
                0,
                bytemuck::cast_slice(&quad_verts),
            );

            let draws = collect_draw_lists(
                &self.portal_chunk_buffers,
                portal_visible_keys,
                pv.virtual_camera_pos,
                chunk_anim,
                total_time,
                portal_chunk_spawn_times,
                &mut all_offsets,
            );
            portal_draw_sets.push((p_idx, draws));
        }

        if !all_offsets.is_empty() {
            if all_offsets.len() > self.instance_capacity {
                let new_capacity = all_offsets.len().next_power_of_two();
                self.instance_buffer = self.device.create_buffer(&::wgpu::BufferDescriptor {
                    label: Some("RustCraft chunk instance buffer"),
                    size: (new_capacity * size_of::<f32>()) as u64,
                    usage: ::wgpu::BufferUsages::VERTEX | ::wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.instance_capacity = new_capacity;
            }
            self.queue
                .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(&all_offsets));
        }

        let mut encoder = self
            .device
            .create_command_encoder(&::wgpu::CommandEncoderDescriptor {
                label: Some("RustCraft Vulkan frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&::wgpu::RenderPassDescriptor {
                label: Some("RustCraft world pass"),
                color_attachments: &[
                    Some(::wgpu::RenderPassColorAttachment {
                        view: &self.target_view,
                        resolve_target: None,
                        ops: ::wgpu::Operations {
                            load: ::wgpu::LoadOp::Clear(::wgpu::Color::BLACK),
                            store: ::wgpu::StoreOp::Store,
                        },
                    }),
                    Some(::wgpu::RenderPassColorAttachment {
                        view: &self.linear_depth_view,
                        resolve_target: None,
                        ops: ::wgpu::Operations {
                            load: ::wgpu::LoadOp::Clear(::wgpu::Color {
                                r: 1e9,
                                g: 0.0,
                                b: 0.0,
                                a: 0.0,
                            }),
                            store: ::wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(::wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(1.0),
                        store: ::wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(::wgpu::Operations {
                        load: ::wgpu::LoadOp::Clear(0),
                        store: ::wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // Main world 4-pass render
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for &(chunk, idx) in &opaque_draws {
                if let Some(ref buf) = chunk.opaque {
                    if (idx as usize) < self.instance_capacity {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..chunk.opaque_count, idx..(idx + 1));
                    }
                }
            }

            pass.set_pipeline(&self.cutout_pipeline);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for &(chunk, idx) in &cutout_draws {
                if let Some(ref buf) = chunk.cutout {
                    if (idx as usize) < self.instance_capacity {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..chunk.cutout_count, idx..(idx + 1));
                    }
                }
            }

            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);

            pass.set_pipeline(&self.transparent_pipeline);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for &(chunk, idx) in &trans_draws {
                if let Some(ref buf) = chunk.transparent {
                    if (idx as usize) < self.instance_capacity {
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..chunk.transparent_count, idx..(idx + 1));
                    }
                }
            }

            // Seamless stencil portal passes
            for (p_idx, (p_opaque, p_cutout, p_trans)) in portal_draw_sets {
                let stencil_ref = (p_idx + 1) as u32;
                pass.set_stencil_reference(stencil_ref);

                // 1. Mark portal quad pixels in stencil where visible against main depth
                pass.set_pipeline(&self.portal_mask_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.portal_quad_buffers[p_idx].slice(..));
                pass.draw(0..6, 0..1);

                // 2. Reset depth to 1.0 inside stenciled portal region
                pass.set_pipeline(&self.portal_depth_clear_pipeline);
                pass.set_bind_group(0, &self.portal_bind_groups[p_idx], &[]);
                pass.draw(0..3, 0..1);

                // 3. Render destination dimension into stencil == stencil_ref
                pass.set_pipeline(&self.portal_pipeline);
                pass.set_bind_group(0, &self.portal_bind_groups[p_idx], &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for &(chunk, idx) in &p_opaque {
                    if let Some(ref buf) = chunk.opaque {
                        if (idx as usize) < self.instance_capacity {
                            pass.set_vertex_buffer(0, buf.slice(..));
                            pass.draw(0..chunk.opaque_count, idx..(idx + 1));
                        }
                    }
                }
                let (ref ent_buf, _, ent_count) = self.portal_entity_buffers[p_idx];
                if ent_count > 0 {
                    pass.set_vertex_buffer(0, ent_buf.slice(..));
                    pass.draw(0..ent_count, 0..1);
                }

                pass.set_pipeline(&self.portal_cutout_pipeline);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for &(chunk, idx) in &p_cutout {
                    if let Some(ref buf) = chunk.cutout {
                        if (idx as usize) < self.instance_capacity {
                            pass.set_vertex_buffer(0, buf.slice(..));
                            pass.draw(0..chunk.cutout_count, idx..(idx + 1));
                        }
                    }
                }

                pass.set_pipeline(&self.portal_sky_pipeline);
                pass.set_bind_group(0, &self.portal_bind_groups[p_idx], &[]);
                pass.draw(0..3, 0..1);

                pass.set_pipeline(&self.portal_transparent_pipeline);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for &(chunk, idx) in &p_trans {
                    if let Some(ref buf) = chunk.transparent {
                        if (idx as usize) < self.instance_capacity {
                            pass.set_vertex_buffer(0, buf.slice(..));
                            pass.draw(0..chunk.transparent_count, idx..(idx + 1));
                        }
                    }
                }

                // 4. Restore portal quad linear depth so main-dimension entities behind the portal are occluded.
                pass.set_pipeline(&self.portal_depth_restore_pipeline);
                pass.set_bind_group(0, &self.bind_group, &[]);
                pass.set_vertex_buffer(0, self.portal_quad_buffers[p_idx].slice(..));
                pass.draw(0..6, 0..1);
            }
        }

        {
            let mut cpass = encoder.begin_compute_pass(&::wgpu::ComputePassDescriptor {
                label: Some("RustCraft Post Process"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(&self.post_pipeline);
            cpass.set_bind_group(0, &self.post_bind_group[current_slot], &[]);
            cpass.dispatch_workgroups((self.width + 15) / 16, (self.height + 15) / 16, 1);
        }

        let buffer_size = (self.width * self.height * 4) as ::wgpu::BufferAddress;
        encoder.copy_buffer_to_buffer(
            &self.color_ssbo[current_slot],
            0,
            &self.readback[current_slot],
            0,
            buffer_size,
        );
        encoder.copy_buffer_to_buffer(
            &self.depth_ssbo[current_slot],
            0,
            &self.depth_readback[current_slot],
            0,
            buffer_size,
        );

        self.queue.submit(Some(encoder.finish()));

        let slice_curr = self.readback[current_slot].slice(..);
        let depth_slice_curr = self.depth_readback[current_slot].slice(..);
        self.readback_ready[current_slot].store(false, Ordering::Release);
        self.depth_readback_ready[current_slot].store(false, Ordering::Release);
        let color_ready = Arc::clone(&self.readback_ready[current_slot]);
        slice_curr.map_async(::wgpu::MapMode::Read, move |result| {
            if result.is_ok() {
                color_ready.store(true, Ordering::Release);
            }
        });
        let depth_ready = Arc::clone(&self.depth_readback_ready[current_slot]);
        depth_slice_curr.map_async(::wgpu::MapMode::Read, move |result| {
            if result.is_ok() {
                depth_ready.store(true, Ordering::Release);
            }
        });

        if self.frame_index == 0 {
            self.device.poll(::wgpu::Maintain::Wait);
        }
        if self.frame_index == 0
            && self.readback_ready[current_slot].load(Ordering::Acquire)
            && self.depth_readback_ready[current_slot].load(Ordering::Acquire)
        {
            self.device.poll(::wgpu::Maintain::Wait);
            let mapped_color = slice_curr.get_mapped_range();
            let mapped_depth = depth_slice_curr.get_mapped_range();

            out_pixels.copy_from_slice(bytemuck::cast_slice(&mapped_color));
            out_depths.copy_from_slice(bytemuck::cast_slice(&mapped_depth));

            drop(mapped_color);
            drop(mapped_depth);
            self.readback[current_slot].unmap();
            self.depth_readback[current_slot].unmap();
            self.readback_ready[current_slot].store(false, Ordering::Release);
            self.depth_readback_ready[current_slot].store(false, Ordering::Release);
        }

        self.frame_index += 1;
        (uploaded_main, uploaded_portal)
    }
}
