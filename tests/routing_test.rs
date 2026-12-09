mod fixtures;
use kino::{engine::Engine, gpu};
#[test]
fn adapter_override_real_encoder_and_single_decode_pipe() -> anyhow::Result<()> {
    let f = fixtures::fixture()?;
    let mut engine = Engine::with_options(None, Some("0"), Some("libx264"))?;
    assert_eq!(engine.gpu.selected_adapter, 0);
    assert_eq!(engine.info()["selectedEncoder"], "libx264");
    assert!(!engine.info()["adapters"].as_array().unwrap().is_empty());
    for n in 0..48 {
        engine.frame(&f.timeline, n * 1000 / 12, 1.0, false)?;
    }
    assert_eq!(
        engine.codec.decoder_spawns, 1,
        "Sequential rendering must reuse its streaming pipe"
    );
    assert!(Engine::with_options(None, Some("not-a-real-adapter"), Some("libx264")).is_err());
    assert!(kino::codec::ffmpeg_pipe::FfmpegBackend::select_encoders("not-an-encoder").is_err());
    let mut discrete = engine.gpu.adapter_info.clone();
    let mut integrated = discrete.clone();
    discrete.device_type = wgpu::DeviceType::DiscreteGpu;
    integrated.device_type = wgpu::DeviceType::IntegratedGpu;
    assert!(gpu::rank(&discrete) < gpu::rank(&integrated));
    Ok(())
}
