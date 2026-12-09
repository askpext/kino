pub mod compositor;
pub use compositor::{Gpu, LayerInput};

pub fn adapter_json(index: usize, info: &wgpu::AdapterInfo) -> serde_json::Value {
    serde_json::json!({"index":index,"name":info.name,"vendor":info.vendor,"device":info.device,"deviceType":format!("{:?}",info.device_type),"backend":format!("{:?}",info.backend)})
}
pub fn rank(info: &wgpu::AdapterInfo) -> (u8, u8, String) {
    let device = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Cpu => 3,
        _ => 4,
    };
    let backend = match info.backend {
        wgpu::Backend::Vulkan => 0,
        wgpu::Backend::Dx12 => 1,
        wgpu::Backend::Metal => 2,
        _ => 3,
    };
    (device, backend, info.name.clone())
}
pub async fn enumerate(instance: &wgpu::Instance) -> Vec<wgpu::Adapter> {
    let mut adapters = instance.enumerate_adapters(wgpu::Backends::all()).await;
    adapters.sort_by_key(|a| {
        let i = a.get_info();
        (
            i.name.clone(),
            i.vendor,
            i.device,
            format!("{:?}", i.backend),
        )
    });
    adapters
}
pub fn devices() -> serde_json::Value {
    pollster::block_on(async {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapters = enumerate(&instance).await;
        serde_json::json!({"adapters":adapters.iter().enumerate().map(|(n,a)|adapter_json(n,&a.get_info())).collect::<Vec<_>>()})
    })
}
