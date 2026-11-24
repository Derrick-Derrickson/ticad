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

/// One process-wide instance: creating and dropping instances concurrently crashes some
/// Vulkan drivers, and every device in the process then comes from the same loader state.
fn instance() -> &'static wgpu::Instance {
    static INSTANCE: std::sync::OnceLock<wgpu::Instance> = std::sync::OnceLock::new();
    INSTANCE.get_or_init(|| wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY), ..wgpu::InstanceDescriptor::new_without_display_handle() }))
}

/// Choose an adapter. `prefer` is `Some("software")` to force the CPU adapter, any other
/// `Some(text)` for the first adapter whose name contains it (case-insensitive), or `None`
/// for the best hardware adapter. When nothing hardware is usable the software adapter is
/// used; when no adapter exists at all the error says so. A name that matches no adapter is
/// an error (a typo must not silently pick another GPU).
pub fn select(prefer: Option<&str>) -> Result<Selection, DeviceError> {
    pollster::block_on(select_async(prefer))
}

async fn select_async(prefer: Option<&str>) -> Result<Selection, DeviceError> {
    let inst = instance();
    let want = prefer.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    let force_soft = want.as_deref() == Some(SOFTWARE);
    let mut adapter = None;
    if let Some(w) = &want {
        let all = inst.enumerate_adapters(wgpu::Backends::all()).await;
        adapter = if force_soft {
            all.into_iter().find(|a| kind_of(&a.get_info()) == DeviceKind::Software)
        } else {
            all.into_iter().find(|a| a.get_info().name.to_lowercase().contains(w.as_str()))
        };
    }
    if want.is_some() && adapter.is_none() && !force_soft {
        let names: Vec<String> = inst.enumerate_adapters(wgpu::Backends::all()).await.iter().map(|a| a.get_info().name).collect();
        return Err(DeviceError(format!("no graphics adapter matches \"{}\"; available: {}", prefer.unwrap_or(""), names.join(", "))));
    }
    if adapter.is_none() && !force_soft {
        adapter = inst.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, ..Default::default() }).await.ok();
    }
    if adapter.is_none() {
        adapter = inst.request_adapter(&wgpu::RequestAdapterOptions { force_fallback_adapter: true, ..Default::default() }).await.ok();
    }
    let adapter = adapter.ok_or_else(|| {
        DeviceError(match prefer {
            Some(p) => format!("no graphics adapter available (wanted \"{p}\"); install a Vulkan driver or lavapipe (mesa-vulkan-drivers)"),
            None => "no graphics adapter available; install a Vulkan driver or lavapipe (mesa-vulkan-drivers)".to_string(),
        })
    })?;
    let i = adapter.get_info();
    let key = key_of(&i);
    Ok(Selection { info: DeviceInfo { kind: kind_of(&i), name: i.name.clone() }, key, adapter })
}

/// Cache identity of an adapter: backend, vendor, device id, name and driver.
pub fn key_of(i: &wgpu::AdapterInfo) -> String {
    format!("{:?}/{:04x}:{:04x}/{}/{}", i.backend, i.vendor, i.device, i.name, i.driver_info)
}

/// Every hardware adapter whose key is not `exclude_key`, each opened on its own device
/// (not cached: the GPU pool opens them once at start). Adapters whose device cannot be
/// created are skipped.
pub fn open_other_hardware(exclude_key: &str) -> Vec<(wgpu::Device, wgpu::Queue, DeviceInfo)> {
    let all = pollster::block_on(instance().enumerate_adapters(wgpu::Backends::all()));
    all.into_iter()
        .filter(|a| {
            let i = a.get_info();
            kind_of(&i) == DeviceKind::Hardware && key_of(&i) != exclude_key
        })
        .filter_map(|adapter| {
            let i = adapter.get_info();
            let sel = Selection { info: DeviceInfo { kind: DeviceKind::Hardware, name: i.name.clone() }, key: key_of(&i), adapter };
            create(sel).ok()
        })
        .collect()
}

type Opened = (wgpu::Device, wgpu::Queue, DeviceInfo);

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
    static OPEN: std::sync::Mutex<Vec<(String, Opened)>> = std::sync::Mutex::new(Vec::new());
    let mut sel = select(prefer)?;
    let mut cache = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if let Some((_, o)) = cache.iter().find(|(k, _)| *k == sel.key) {
            return Ok(o.clone());
        }
        let key = sel.key.clone();
        let hardware = sel.info.kind == DeviceKind::Hardware;
        match create(sel) {
            Ok(o) => {
                cache.push((key, o.clone()));
                return Ok(o);
            }
            Err(e) if prefer.is_none() && hardware => match select(Some(SOFTWARE)) {
                Ok(soft) => {
                    *FALLBACK_REASON.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.0);
                    sel = soft;
                }
                Err(_) => return Err(e),
            },
            Err(e) => return Err(e),
        }
    }
}

fn create(sel: Selection) -> Result<Opened, DeviceError> {
    let lim = sel.adapter.limits();
    let (d, q) = pollster::block_on(sel.adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("ticad"),
        required_limits: wgpu::Limits { max_buffer_size: lim.max_buffer_size, max_storage_buffer_binding_size: lim.max_storage_buffer_binding_size, ..wgpu::Limits::default() },
        ..Default::default()
    }))
    .map_err(|e| DeviceError(format!("device on {}: {e}", sel.info.name)))?;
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
    fn open_shares_one_device_per_adapter() {
        let Ok((d1, _, i1)) = open(None) else {
            assert!(std::env::var("TICAD_ALLOW_NO_ADAPTER").is_ok(), "no graphics adapter");
            return;
        };
        let (d2, _, i2) = open(Some(&i1.name)).expect("by name");
        assert_eq!(i1, i2);
        assert!(d1 == d2, "same adapter must give the same device");
    }
}
