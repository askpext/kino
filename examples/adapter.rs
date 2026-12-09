fn main() -> anyhow::Result<()> {
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let mut result = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await;
        if result.is_err() {
            result = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    ..Default::default()
                })
                .await;
        }
        let adapter = result?;
        let (_device, _queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default())
            .await?;
        println!("{:?}", adapter.get_info());
        Ok(())
    })
}
