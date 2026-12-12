//! Single adapter-selection path for rendering and compute.
//!
//! [`select`] picks an adapter (by name, hardware first, software fallback) and [`open`] creates
//! the device on it. Only default (Vulkan 1.2 guaranteed) features are requested, so the same
//! device serves rendering and compute and works on lavapipe.

/// Whether an adapter is real hardware or a CPU rasteriser (lavapipe, WARP, SwiftShader).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Hardware,
    Software,
}

impl std::fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            DeviceKind::Hardware => "hardware",
            DeviceKind::Software => "software",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub kind: DeviceKind,
    pub name: String,
    pub driver: String,
    pub driver_info: String,
    pub api: String,
}

impl DeviceInfo {
    /// Build a [`DeviceInfo`] from a [`wgpu::Adapter`], including the real graphics API version
    /// when the backend exposes it.
    pub fn from_adapter(adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        Self {
            kind: kind_of(&info),
            name: info.name,
            driver: info.driver,
            driver_info: info.driver_info,
            api: api_name_for_adapter(adapter, info.backend),
        }
    }

    /// Build a [`DeviceInfo`] with a specific [`DeviceKind`] and [`wgpu::Adapter`].
    pub fn with_kind_from_adapter(kind: DeviceKind, adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        Self {
            kind,
            name: info.name,
            driver: info.driver,
            driver_info: info.driver_info,
            api: api_name_for_adapter(adapter, info.backend),
        }
    }

    /// Build a [`DeviceInfo`] from a wgpu [`wgpu::AdapterInfo`].
    pub fn from_adapter_info(info: &wgpu::AdapterInfo) -> Self {
        Self {
            kind: kind_of(info),
            name: info.name.clone(),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
            api: api_name(info.backend).to_string(),
        }
    }

    /// Build a [`DeviceInfo`] with a specific [`DeviceKind`] and [`wgpu::AdapterInfo`].
    pub fn with_kind(kind: DeviceKind, info: &wgpu::AdapterInfo) -> Self {
        Self {
            kind,
            name: info.name.clone(),
            driver: info.driver.clone(),
            driver_info: info.driver_info.clone(),
            api: api_name(info.backend).to_string(),
        }
    }

    /// One-line summary of the adapter, driver, and graphics API for start-up and `--version --verbose`.
    pub fn summary(&self) -> String {
        let drv = match (self.driver.is_empty(), self.driver_info.is_empty()) {
            (false, false) => format!("{} ({})", self.driver, self.driver_info),
            (false, true) => self.driver.clone(),
            (true, false) => self.driver_info.clone(),
            (true, true) => "unknown".to_string(),
        };
        format!("{} ({}) | driver: {} | api: {}", self.name, self.kind, drv, self.api)
    }
}

/// Human-readable graphics API name for a wgpu backend (without version when no adapter is given).
pub fn api_name(backend: wgpu::Backend) -> &'static str {
    match backend {
        wgpu::Backend::Vulkan => "Vulkan",
        wgpu::Backend::Metal => "Metal",
        wgpu::Backend::Dx12 => "Direct3D 12",
        wgpu::Backend::Gl => "OpenGL",
        wgpu::Backend::BrowserWebGpu => "WebGPU",
        wgpu::Backend::Noop => "Noop",
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn vulkan_api_version(adapter: &wgpu::Adapter) -> Option<(u32, u32, u32)> {
    // SAFETY: `as_hal` only borrows the HAL adapter for the duration of the guard;
    // we only read its immutable physical device properties.
    let hal_adapter = unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }?;
    let v = hal_adapter.physical_device_capabilities().properties().api_version;
    Some(((v >> 22) & 0x7f, (v >> 12) & 0x3ff, v & 0xfff))
}

#[cfg(target_arch = "wasm32")]
fn vulkan_api_version(_adapter: &wgpu::Adapter) -> Option<(u32, u32, u32)> {
    None
}

fn is_vulkan_1_2_or_newer(version: (u32, u32, u32)) -> bool {
    (version.0, version.1) >= (1, 2)
}

fn supports_vulkan_1_2(adapter: &wgpu::Adapter) -> bool {
    if adapter.get_info().backend != wgpu::Backend::Vulkan {
        return true;
    }
    match vulkan_api_version(adapter) {
        Some(v) => is_vulkan_1_2_or_newer(v),
        None => true,
    }
}

/// Human-readable graphics API name and version for `adapter` when available.
pub fn api_name_for_adapter(adapter: &wgpu::Adapter, backend: wgpu::Backend) -> String {
    if backend == wgpu::Backend::Vulkan
        && let Some((maj, min, patch)) = vulkan_api_version(adapter)
    {
        return format!("Vulkan {maj}.{min}.{patch}");
    }
    api_name(backend).to_string()
}

/// Features guaranteed by the Vulkan 1.2 core baseline (no optional extensions required).
pub const BASELINE_FEATURES: wgpu::Features = wgpu::Features::empty();

/// Limits guaranteed by the Vulkan 1.2 core baseline.
pub fn baseline_limits() -> wgpu::Limits {
    wgpu::Limits {
        max_texture_dimension_1d: 4096,
        max_texture_dimension_2d: 4096,
        max_texture_dimension_3d: 256,
        max_texture_array_layers: 256,
        max_bind_groups: 4,
        max_bind_groups_plus_vertex_buffers: 24,
        max_bindings_per_bind_group: 1000,
        max_dynamic_uniform_buffers_per_pipeline_layout: 8,
        max_dynamic_storage_buffers_per_pipeline_layout: 4,
        max_sampled_textures_per_shader_stage: 16,
        max_samplers_per_shader_stage: 16,
        max_storage_buffers_per_shader_stage: 4,
        max_storage_textures_per_shader_stage: 4,
        max_uniform_buffers_per_shader_stage: 12,
        max_uniform_buffer_binding_size: 16 << 10, // 16 KiB
        max_storage_buffer_binding_size: 128 << 20, // 128 MiB
        max_vertex_buffers: 8,
        max_buffer_size: 256 << 20, // 256 MiB
        max_vertex_attributes: 16,
        max_vertex_buffer_array_stride: 2048,
        max_inter_stage_shader_variables: 15,
        min_uniform_buffer_offset_alignment: 256,
        min_storage_buffer_offset_alignment: 256,
        max_color_attachments: 4,
        max_color_attachment_bytes_per_sample: 32,
        max_compute_workgroup_storage_size: 16384,
        max_compute_invocations_per_workgroup: 128,
        max_compute_workgroup_size_x: 128,
        max_compute_workgroup_size_y: 128,
        max_compute_workgroup_size_z: 64,
        max_compute_workgroups_per_dimension: 65535,
        ..wgpu::Limits::downlevel_defaults()
    }
}

/// Optional feature upgrade: enables only those features in `optional` that `adapter` actually supports.
pub fn checked_features(adapter: &wgpu::Adapter, optional: wgpu::Features) -> wgpu::Features {
    BASELINE_FEATURES | (optional & adapter.features())
}

/// Checked limit upgrades on top of [`baseline_limits`]: raises buffer and 2D texture limits to
/// what `adapter` supports without exceeding them.
pub fn checked_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let supported = adapter.limits();
    wgpu::Limits {
        max_buffer_size: supported.max_buffer_size,
        max_storage_buffer_binding_size: supported.max_storage_buffer_binding_size,
        max_texture_dimension_2d: supported.max_texture_dimension_2d,
        ..baseline_limits()
    }
}

/// Build a [`wgpu::DeviceDescriptor`] restricted to the Vulkan 1.2 core baseline, with optional
/// features enabled only when supported by `adapter`.
pub fn baseline_device_descriptor<'a>(
    label: Option<&'a str>,
    adapter: &wgpu::Adapter,
    optional_features: wgpu::Features,
) -> wgpu::DeviceDescriptor<'a> {
    wgpu::DeviceDescriptor {
        label,
        required_features: checked_features(adapter, optional_features),
        required_limits: checked_limits(adapter),
        ..Default::default()
    }
}

impl std::fmt::Display for DeviceInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.kind)
    }
}

#[derive(Debug)]
pub struct DeviceError(pub String);
impl std::fmt::Display for DeviceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for DeviceError {}

/// `prefer` value that forces the software adapter.
pub const SOFTWARE: &str = "software";

/// Classify an adapter by its wgpu description.
pub fn kind_of(info: &wgpu::AdapterInfo) -> DeviceKind {
    if info.device_type == wgpu::DeviceType::Cpu {
        return DeviceKind::Software;
    }
    kind_of_name(&info.name)
}

/// Classify by adapter name, for callers that only hold the name.
pub fn kind_of_name(name: &str) -> DeviceKind {
    let n = name.to_lowercase();
    if ["llvmpipe", "lavapipe", "swiftshader", "software", "softpipe"].iter().any(|s| n.contains(s)) {
        DeviceKind::Software
    } else {
        DeviceKind::Hardware
    }
}

/// An adapter chosen by [`select`].
pub struct Selection {
    pub info: DeviceInfo,
    /// Cache identity: backend, vendor, device id, name and driver.
    key: String,
    pub adapter: wgpu::Adapter,
}

/// Serialises every driver call of this module: adapter enumeration, adapter requests and device
/// creation. Concurrent `vkGetPhysicalDeviceProperties2` from two threads crashes some drivers
/// (SIGSEGV in the driver's own code), so no thread may call into the driver while another does.
/// Not reentrant: never take it while holding it, and never call another function of this
/// module that takes it while it is held.
static DRIVER: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn driver() -> std::sync::MutexGuard<'static, ()> {
    DRIVER.lock().unwrap_or_else(|e| e.into_inner())
}

/// The adapter that each `prefer` value chose, keyed by its normalised text (empty for `None`).
/// Adapters do not change within a process, so a repeated selection needs no enumeration.
static CHOSEN: std::sync::Mutex<Vec<(String, wgpu::Adapter)>> = std::sync::Mutex::new(Vec::new());

/// One process-wide instance: creating and dropping instances concurrently crashes some
/// Vulkan drivers, and every device in the process then comes from the same loader state.
/// Callers hold [`driver`].
fn instance() -> &'static wgpu::Instance {
    static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
    INSTANCE.get_or_init(|| wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY), ..wgpu::InstanceDescriptor::new_without_display_handle() }))
}

/// Every adapter of the process, enumerated under [`driver`].
fn enumerate() -> Vec<wgpu::Adapter> {
    let _g = driver();
    pollster::block_on(instance().enumerate_adapters(wgpu::Backends::all()))
}

/// Every usable (Vulkan 1.2+) adapter of the process, deduplicated by physical GPU
/// ([`same_gpu`]), including both hardware GPUs and the software adapter when present.
pub fn enumerate_unique() -> Vec<wgpu::Adapter> {
    let mut out = Vec::new();
    let mut seen: Vec<wgpu::AdapterInfo> = Vec::new();
    for adapter in enumerate() {
        if !supports_vulkan_1_2(&adapter) {
            continue;
        }
        let info = adapter.get_info();
        if seen.iter().any(|s| same_gpu(s, &info)) {
            continue;
        }
        seen.push(info);
        out.push(adapter);
    }
    out
}

/// A [`Selection`] for an adapter whose description is already known.
fn selection_of(adapter: wgpu::Adapter) -> Selection {
    let i = adapter.get_info();
    let key = key_of(&i);
    Selection { info: DeviceInfo::from_adapter(&adapter), key, adapter }
}

/// Choose an adapter. `prefer` is `Some("software")` to force the CPU adapter, `Some(key)`
/// matching [`physical_key`] (e.g. `pci:0000:01:00.0`), `Some(name)` for an exact
/// case-insensitive name match (falling back to the first adapter whose name contains it),
/// or `None` for the best hardware adapter. When nothing hardware is usable the software
/// adapter is used; when no adapter exists at all the error says so. A name that matches no
/// adapter is an error (a typo must not silently pick another GPU).
pub fn select(prefer: Option<&str>) -> Result<Selection, DeviceError> {
    let _g = driver();
    let key = prefer.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).unwrap_or_default();
    let cached = CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(k, _)| *k == key).map(|(_, a)| a.clone());
    if let Some(adapter) = cached {
        return Ok(selection_of(adapter));
    }
    let sel = pollster::block_on(select_async(prefer))?;
    CHOSEN.lock().unwrap_or_else(|e| e.into_inner()).push((key, sel.adapter.clone()));
    Ok(sel)
}

async fn select_async(prefer: Option<&str>) -> Result<Selection, DeviceError> {
    let inst = instance();
    let want = prefer.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    let force_soft = want.as_deref() == Some(SOFTWARE);
    let mut adapter = None;
    if let Some(w) = &want {
        let all: Vec<wgpu::Adapter> = inst.enumerate_adapters(wgpu::Backends::all()).await.into_iter().filter(supports_vulkan_1_2).collect();
        adapter = if force_soft {
            all.into_iter().find(|a| kind_of(&a.get_info()) == DeviceKind::Software)
        } else {
            all.iter()
                .find(|a| physical_key(&a.get_info()).to_lowercase() == *w)
                .or_else(|| all.iter().find(|a| a.get_info().name.to_lowercase() == *w))
                .or_else(|| all.iter().find(|a| a.get_info().name.to_lowercase().contains(w.as_str())))
                .cloned()
        };
    }
    if want.is_some() && adapter.is_none() && !force_soft {
        let names: Vec<String> = inst
            .enumerate_adapters(wgpu::Backends::all())
            .await
            .into_iter()
            .filter(supports_vulkan_1_2)
            .map(|a| a.get_info().name)
            .collect();
        if !names.is_empty() {
            return Err(DeviceError(format!("no graphics adapter matches \"{}\"; available: {}", prefer.unwrap_or(""), names.join(", "))));
        }
        return Err(DeviceError(format!(
            "no graphics adapter with Vulkan 1.2 support available (wanted \"{}\"); install a Vulkan 1.2 driver or lavapipe (mesa-vulkan-drivers)",
            prefer.unwrap_or("")
        )));
    }
    if adapter.is_none() && !force_soft {
        adapter = inst
            .request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() })
            .await
            .ok()
            .filter(supports_vulkan_1_2);
        if adapter.is_none() {
            adapter = inst
                .enumerate_adapters(wgpu::Backends::all())
                .await
                .into_iter()
                .filter(supports_vulkan_1_2)
                .find(|a| kind_of(&a.get_info()) == DeviceKind::Hardware);
        }
    }
    if adapter.is_none() {
        adapter = inst
            .request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: true, ..Default::default() })
            .await
            .ok()
            .filter(supports_vulkan_1_2);
        if adapter.is_none() {
            adapter = inst
                .enumerate_adapters(wgpu::Backends::all())
                .await
                .into_iter()
                .filter(supports_vulkan_1_2)
                .find(|a| kind_of(&a.get_info()) == DeviceKind::Software);
        }
    }
    let adapter = adapter.ok_or_else(|| {
        DeviceError(match prefer {
            Some(p) => format!("no graphics adapter with Vulkan 1.2 support available (wanted \"{p}\"); install a Vulkan 1.2 driver or lavapipe (mesa-vulkan-drivers)"),
            None => "no graphics adapter with Vulkan 1.2 support available; install a Vulkan 1.2 driver or lavapipe (mesa-vulkan-drivers)".to_string(),
        })
    })?;
    Ok(selection_of(adapter))
}

/// Cache identity of an adapter: backend, physical GPU key, name and driver.
pub fn key_of(i: &wgpu::AdapterInfo) -> String {
    format!("{:?}/{}/{}/{}", i.backend, physical_key(i), i.name, i.driver_info)
}

/// Whether two adapter reports describe the same physical GPU, whichever backend reported them
/// (Vulkan and DX12 each list the same card). The PCI bus address tells identical cards apart;
/// without one, vendor, device id and name are compared.
pub fn same_gpu(a: &wgpu::AdapterInfo, b: &wgpu::AdapterInfo) -> bool {
    physical_key(a) == physical_key(b)
}

/// Identity of the physical GPU behind an adapter, independent of the backend.
pub fn physical_key(i: &wgpu::AdapterInfo) -> String {
    let bus = i.device_pci_bus_id.trim().to_lowercase();
    if bus.is_empty() {
        format!("{:04x}:{:04x}:{}", i.vendor, i.device, i.name)
    } else {
        format!("pci:{bus}")
    }
}

/// Every hardware adapter that is a different physical GPU from `render`, each opened on its own
/// device (not cached: the GPU pool opens them once at start). One entry per physical GPU, so a
/// card that several backends list is opened once. Adapters whose device cannot be created are
/// skipped.
pub fn open_other_hardware(render: &wgpu::AdapterInfo) -> Vec<Opened> {
    let all = enumerate();
    let mut seen: Vec<wgpu::AdapterInfo> = vec![render.clone()];
    let mut out = Vec::new();
    for adapter in all {
        if !supports_vulkan_1_2(&adapter) {
            continue;
        }
        let i = adapter.get_info();
        if kind_of(&i) != DeviceKind::Hardware || seen.iter().any(|s| same_gpu(s, &i)) {
            continue;
        }
        let sel = Selection { info: DeviceInfo::with_kind_from_adapter(DeviceKind::Hardware, &adapter), key: key_of(&i), adapter };
        if let Ok(opened) = create(sel) {
            seen.push(i);
            out.push(opened);
        }
    }
    out
}

/// An opened device: device, queue and what was opened.
pub type Opened = (wgpu::Device, wgpu::Queue, DeviceInfo);

static FALLBACK_REASON: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Why the last automatic selection fell back to the software adapter after a hardware adapter
/// was found but could not create a device (driver error), for the user-facing notice.
pub fn fallback_reason() -> Option<String> {
    FALLBACK_REASON.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Select an adapter and create the device and queue on it. Limits are raised to what the
/// adapter offers for buffer sizes; no optional features are requested. Devices are cached
/// per adapter (backend, vendor, device id, name, driver), so rendering and compute that
/// resolve to the same adapter share one device and queue. With no explicit choice, a hardware
/// adapter whose device cannot be created falls back to the software adapter; an explicitly
/// named adapter returns its error.
pub fn open(prefer: Option<&str>) -> Result<Opened, DeviceError> {
    open_selection(select(prefer)?, prefer.is_none())
}

/// Create the device for an adapter chosen by [`select`]. With `allow_fallback`, a hardware
/// adapter whose device cannot be created falls back to the software adapter.
pub fn open_selection(mut sel: Selection, allow_fallback: bool) -> Result<Opened, DeviceError> {
    static OPEN: std::sync::Mutex<Vec<(String, Opened)>> = std::sync::Mutex::new(Vec::new());
    let mut cache = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut fell_back: Option<String> = None;
    loop {
        if let Some((_, o)) = cache.iter().find(|(k, _)| *k == sel.key) {
            *FALLBACK_REASON.lock().unwrap_or_else(|e| e.into_inner()) = fell_back;
            return Ok(o.clone());
        }
        let key = sel.key.clone();
        let hardware = sel.info.kind == DeviceKind::Hardware;
        match create(sel) {
            Ok(o) => {
                cache.push((key, o.clone()));
                *FALLBACK_REASON.lock().unwrap_or_else(|e| e.into_inner()) = fell_back;
                return Ok(o);
            }
            Err(e) if allow_fallback && hardware => match select(Some(SOFTWARE)) {
                Ok(soft) => {
                    fell_back = Some(e.0);
                    sel = soft;
                }
                Err(_) => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
}

fn create(sel: Selection) -> Result<Opened, DeviceError> {
    let _g = driver();
    let desc = baseline_device_descriptor(Some("ticad"), &sel.adapter, wgpu::Features::empty());
    let (d, q) = pollster::block_on(sel.adapter.request_device(&desc))
        .map_err(|e| DeviceError(format!("device on {} (requires Vulkan 1.2 baseline): {e}", sel.info.name)))?;
    Ok((d, q, sel.info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_select_by_name() {
        let Ok(first) = select(None) else {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter (set TICAD_ALLOW_NO_ADAPTER=1 to skip)");
            return;
        };
        let again = select(Some(&first.info.name)).expect("by name");
        assert_eq!(again.info.name, first.info.name);
        let upper = select(Some(&first.info.name.to_uppercase())).expect("case-insensitive");
        assert_eq!(upper.info.name, first.info.name);
        if let Ok(sw) = select(Some(SOFTWARE)) {
            assert_eq!(sw.info.kind, DeviceKind::Software);
        }
        assert!(select(Some("no such adapter name xyz")).is_err());
        assert_eq!(kind_of_name("llvmpipe (LLVM 21.1.8, 256 bits)"), DeviceKind::Software);
        assert_eq!(kind_of_name("NVIDIA GeForce RTX 4070"), DeviceKind::Hardware);
    }

    #[test]
    fn key_of_distinguishes_pci_bus_ids() {
        let a = wgpu::AdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Ti".into(),
            vendor: 0x10de,
            device: 0x2782,
            device_type: wgpu::DeviceType::DiscreteGpu,
            device_pci_bus_id: "0000:01:00.0".into(),
            driver: "NVIDIA".into(),
            driver_info: "550.0".into(),
            backend: wgpu::Backend::Vulkan,
            subgroup_min_size: 32,
            subgroup_max_size: 32,
            transient_saves_memory: Some(false),
            limit_bucket: None,
        };
        let mut b = a.clone();
        b.device_pci_bus_id = "0000:02:00.0".into();
        assert_ne!(key_of(&a), key_of(&b));
        assert_ne!(physical_key(&a), physical_key(&b));
        assert_eq!(physical_key(&a), "pci:0000:01:00.0");
    }

    #[test]
    fn open_shares_one_device_per_adapter() {
        let Ok((d1, _, i1)) = open(None) else {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter");
            return;
        };
        let (d2, _, i2) = open(Some(&i1.name)).expect("by name");
        assert_eq!(i1, i2);
        assert!(d1 == d2, "same adapter must give the same device");
    }

    #[test]
    fn baseline_limits_within_vulkan_1_2_minimums() {
        let limits = baseline_limits();
        // Must never exceed WebGPU conservative defaults.
        assert!(
            limits.check_limits(&wgpu::Limits::default()),
            "baseline_limits() must not exceed wgpu::Limits::default()"
        );
        // Vulkan 1.2 core required minimums (Table "Required Limits" in the Vulkan 1.2 spec)
        // for fields where Vulkan 1.2 is stricter than wgpu::Limits::default() or critical for rendering/compute.
        assert!(limits.max_texture_dimension_1d <= 4096);
        assert!(limits.max_texture_dimension_2d <= 4096);
        assert!(limits.max_texture_dimension_3d <= 256);
        assert!(limits.max_texture_array_layers <= 256);
        assert!(limits.max_bind_groups <= 4);
        assert!(limits.max_storage_buffers_per_shader_stage <= 4);
        assert!(limits.max_storage_textures_per_shader_stage <= 4);
        assert!(limits.max_sampled_textures_per_shader_stage <= 16);
        assert!(limits.max_samplers_per_shader_stage <= 16);
        assert!(limits.max_uniform_buffers_per_shader_stage <= 12);
        assert!(limits.max_uniform_buffer_binding_size <= 16 << 10);
        assert!(limits.max_storage_buffer_binding_size <= 128 << 20);
        assert!(limits.max_compute_workgroup_storage_size <= 16384);
        assert!(limits.max_compute_invocations_per_workgroup <= 128);
        assert!(limits.max_compute_workgroup_size_x <= 128);
        assert!(limits.max_compute_workgroup_size_y <= 128);
        assert!(limits.max_compute_workgroup_size_z <= 64);
        assert!(limits.max_color_attachments <= 4);
    }

    #[test]
    fn vulkan_1_2_version_check_rejects_older_versions() {
        assert!(!is_vulkan_1_2_or_newer((1, 0, 0)));
        assert!(!is_vulkan_1_2_or_newer((1, 1, 200)));
        assert!(is_vulkan_1_2_or_newer((1, 2, 0)));
        assert!(is_vulkan_1_2_or_newer((1, 3, 277)));
        assert!(is_vulkan_1_2_or_newer((2, 0, 0)));
    }

    #[test]
    fn vulkan_adapter_reports_api_version() {
        let Ok(sel) = select(None) else {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter");
            return;
        };
        if sel.adapter.get_info().backend == wgpu::Backend::Vulkan {
            let ver = sel
                .info
                .api
                .strip_prefix("Vulkan ")
                .expect("Vulkan adapter api must start with 'Vulkan <version>'");
            let parts: Vec<&str> = ver.split('.').collect();
            assert_eq!(parts.len(), 3, "expected major.minor.patch, got {ver:?}");
            for part in parts {
                assert!(part.parse::<u32>().is_ok(), "non-numeric version part in {ver:?}");
            }
        }
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    fn adapter(backend: wgpu::Backend, vendor: u32, device: u32, name: &str, bus: &str) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.into(),
            vendor,
            device,
            device_pci_bus_id: bus.into(),
            backend,
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, backend)
        }
    }

    #[test]
    fn same_gpu_under_two_backends_is_one_gpu() {
        let vk = adapter(wgpu::Backend::Vulkan, 0x10de, 0x2782, "NVIDIA GeForce RTX 4070 Ti", "0000:01:00.0");
        let dx = adapter(wgpu::Backend::Dx12, 0x10de, 0x2782, "NVIDIA GeForce RTX 4070 Ti", "0000:01:00.0");
        assert_ne!(key_of(&vk), key_of(&dx), "the cache key still tells backends apart");
        assert!(same_gpu(&vk, &dx), "one card listed by Vulkan and DX12 is one GPU");
    }

    #[test]
    fn identical_cards_are_told_apart_by_bus_address() {
        let a = adapter(wgpu::Backend::Vulkan, 0x10de, 0x2684, "NVIDIA GeForce RTX 4090", "0000:01:00.0");
        let b = adapter(wgpu::Backend::Vulkan, 0x10de, 0x2684, "NVIDIA GeForce RTX 4090", "0000:41:00.0");
        assert!(!same_gpu(&a, &b), "two cards of one model on different buses are two GPUs");
    }

    #[test]
    fn without_bus_address_vendor_device_and_name_identify_the_gpu() {
        let vk = adapter(wgpu::Backend::Vulkan, 0x10de, 0x2782, "NVIDIA GeForce RTX 4070", "");
        let dx = adapter(wgpu::Backend::Dx12, 0x10de, 0x2782, "NVIDIA GeForce RTX 4070", "");
        let other = adapter(wgpu::Backend::Vulkan, 0x10de, 0x2786, "NVIDIA GeForce RTX 4070 Ti", "");
        assert!(same_gpu(&vk, &dx));
        assert!(!same_gpu(&vk, &other), "different device ids are different GPUs");
    }

    #[test]
    fn fallback_reason_clears_on_direct_open() {
        let Ok(_) = open(Some(SOFTWARE)) else {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no software adapter");
            return;
        };
        *FALLBACK_REASON.lock().unwrap_or_else(|e| e.into_inner()) = Some("stale driver error".into());
        open(Some(SOFTWARE)).expect("software adapter opens directly");
        assert_eq!(fallback_reason(), None, "direct open must clear stale fallback reason");
    }
}
