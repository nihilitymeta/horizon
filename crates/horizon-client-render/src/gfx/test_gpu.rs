//! The GPU tests' `wgpu::Instance` and adapters.

use std::{
    cell::RefCell,
    sync::{Mutex, MutexGuard},
};

static GPU_TEST: Mutex<()> = Mutex::new(());

thread_local! {
    /// The GPU lock this test thread holds until the test ends. A test may ask for the lock more
    /// than once (and `instance` asks on its behalf), so the real guard lives here and `lock` hands
    /// out a marker. Rust runs each test on its own thread, so it releases at the end of that test.
    static HELD: RefCell<Option<MutexGuard<'static, ()>>> = const { RefCell::new(None) };
}

/// A test's hold on the GPU. Binding it is enough; the guard lives until the test thread ends.
pub(crate) struct GpuGuard;

/// Serialize an entire GPU test, including driver initialization and teardown.
///
/// Binding this guard before creating any GPU objects keeps a test's driver work from overlapping
/// another test's. `instance` also takes it, so a helper that forgets still cannot run two drivers at
/// once. Locals drop before the guard, including during unwinding; one guard also covers tests
/// opening several devices.
pub(crate) fn lock() -> GpuGuard {
    HELD.with(|held| {
        if held.borrow().is_none() {
            let guard = GPU_TEST.lock().unwrap_or_else(|poison| poison.into_inner());
            *held.borrow_mut() = Some(guard);
        }
    });
    GpuGuard
}

#[cfg(test)]
/// Default setup for tests that skip when either the adapter or device is unavailable.
/// The caller must hold [`lock`] until every returned object and GPU resource drops.
pub(crate) fn optional_device() -> Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let instance = instance();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
    Some((adapter, device, queue))
}

#[cfg(test)]
/// Find an adapter, reporting an unavailable adapter without hiding other failures.
pub(crate) fn adapter() -> Option<wgpu::Adapter> {
    let instance = instance();
    let adapter = match pollster::block_on(instance.request_adapter(&Default::default())) {
        Ok(adapter) => adapter,
        Err(error @ wgpu::RequestAdapterError::NotFound { .. }) => {
            eprintln!("skipped: no adapter: {error}");
            return None;
        }
        Err(error) => panic!("GPU test adapter request failed: {error}"),
    };
    Some(adapter)
}

#[cfg(test)]
/// Check format usages before constructing a pipeline that needs them.
pub(crate) fn supports_texture_usage(
    adapter: &wgpu::Adapter,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> bool {
    if adapter
        .get_texture_format_features(format)
        .allowed_usages
        .contains(usage)
    {
        return true;
    }
    let info = adapter.get_info();
    eprintln!(
        "skipped: {} / {:?} lacks {format:?} {usage:?}",
        info.name, info.backend
    );
    false
}

#[cfg(test)]
/// Naga's GLSL writer cannot lower depth textureLoad (no downlevel flag describes it).
pub(crate) fn supports_depth_load(adapter: &wgpu::Adapter) -> bool {
    let info = adapter.get_info();
    if info.backend != wgpu::Backend::Gl {
        return true;
    }
    eprintln!(
        "skipped: {} / {:?} lacks depth textureLoad in GLSL",
        info.name, info.backend
    );
    false
}

#[cfg(test)]
/// Once capabilities are checked, device errors must fail rather than skip.
pub(crate) fn device(adapter: &wgpu::Adapter) -> (wgpu::Device, wgpu::Queue) {
    pollster::block_on(adapter.request_device(&Default::default()))
        .expect("GPU test device creation failed")
}

#[cfg(test)]
/// A new instance for one GPU test. On Windows it opens Vulkan and DirectX 12,
/// not OpenGL: WGL instances made and dropped from many test threads at once
/// deadlocked NVIDIA's driver, and the render tests hung most runs (#5238).
/// The game runs there on Vulkan or DirectX 12 unless neither works.
/// `WGPU_BACKEND` and the other `WGPU_*` variables still apply, as in the game.
pub(crate) fn instance() -> wgpu::Instance {
    let _ = lock();
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    if cfg!(windows) {
        descriptor.backends = wgpu::Backends::PRIMARY;
    }
    wgpu::Instance::new(descriptor.with_env())
}

/// The adapters players' shaders compile for, those this machine has: Vulkan,
/// and DirectX 12 with each of its compilers, with names for the tests' output.
/// Players' DirectX 12 compiles with FXC, part of Windows, and with DXC
/// (`dxcompiler.dll`, beside the game in the Windows x64 zip) on integrated
/// GPUs (`gfx/dx12_compiler.rs`); the two compile some shaders differently.
#[cfg(test)]
pub(crate) fn each_adapter() -> impl Iterator<Item = (wgpu::Adapter, &'static str)> {
    let _ = lock();
    [
        (wgpu::Backends::VULKAN, Default::default(), "Vulkan"),
        (
            wgpu::Backends::DX12,
            wgpu::Dx12Compiler::Fxc,
            "DirectX 12, FXC",
        ),
        (
            wgpu::Backends::DX12,
            wgpu::Dx12Compiler::default_dynamic_dxc(),
            "DirectX 12, DXC",
        ),
    ]
    .into_iter()
    .filter_map(|(backends, compiler, name)| {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        desc.backend_options.dx12.shader_compiler = compiler;
        // Optimized as in a release build: wgpu's `DEBUG`, on in debug builds,
        // compiles DirectX 12 shaders without optimization, and hid FXC's
        // dropped test of #16168.
        desc.flags.remove(wgpu::InstanceFlags::DEBUG);
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).ok()?;
        Some((adapter, name))
    })
}
