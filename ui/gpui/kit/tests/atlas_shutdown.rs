#![cfg(target_os = "linux")]

use gpui_renderer_wgpu::{WgpuAtlas, wgpu};
use std::sync::Arc;

#[test]
#[ignore = "requires a surfaceless EGL adapter"]
fn atlas_drop_releases_device_before_egl_exit() -> Result<(), Box<dyn std::error::Error>> {
    let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
    options.backends = wgpu::Backends::GL;
    let instance = wgpu::Instance::new(options);
    let adapter = gpui::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = gpui::block_on(adapter.request_device(&Default::default()))?;
    let device = Arc::new(device);
    let queue = Arc::new(queue);
    for _ in 0..32 {
        let atlas = WgpuAtlas::new(device.clone(), queue.clone(), wgpu::TextureFormat::Rgba8Unorm);
        atlas.schedule_reclaim_poll();
        atlas.schedule_reclaim_poll();
        drop(atlas);
        assert_eq!(Arc::strong_count(&device), 1);
        assert_eq!(Arc::strong_count(&queue), 1);
    }
    Ok(())
}
