//! GPU device pool built at start-up from all available Vulkan adapters (ARCH_REND_001, ARCH_REND_006).
//!
//! Hardware adapters are ordered deterministically before software adapters (lavapipe / llvmpipe).
//! When multiple hardware GPUs are present, one renders and the others run compute; when only one
//! adapter (or only a software adapter) is present, compute shares that device.

use crate::device::{self, DeviceError, DeviceInfo, DeviceKind, Opened};
use crate::gate::FrameGate;
use crate::queue::ComputeQueue;
use std::sync::Arc;

/// Metadata for one enumerated, deduplicated graphics adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterEntry {
    pub info: DeviceInfo,
    pub key: String,
    pub physical_key: String,
}

fn kind_rank(kind: DeviceKind) -> u8 {
    match kind {
        DeviceKind::Hardware => 0,
        DeviceKind::Software => 1,
    }
}

fn device_type_rank(ty: wgpu::DeviceType) -> u8 {
    match ty {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    }
}

fn sort_key(adapter: &wgpu::Adapter) -> (u8, u8, String, String, String) {
    let raw = adapter.get_info();
    let kind = device::kind_of(&raw);
    (
        kind_rank(kind),
        device_type_rank(raw.device_type),
        device::physical_key(&raw),
        raw.name.clone(),
        device::key_of(&raw),
    )
}

/// What the planner needs to know about an adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterDesc {
    pub name: String,
    /// Physical key (`pci:0000:01:00.0`), the stable identity a preference may name.
    pub key: String,
    pub hardware: bool,
}

impl AdapterDesc {
    pub fn from_entry(e: &AdapterEntry) -> Self {
        AdapterDesc { name: e.info.name.clone(), key: e.physical_key.clone(), hardware: e.info.kind == DeviceKind::Hardware }
    }
}

/// What an adapter does in the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Draws the window only.
    Render,
    /// Takes compute work only.
    Compute,
    /// One adapter doing both (compute is then submitted in slices between frames).
    RenderAndCompute,
    /// Present but not used.
    Unused,
}

/// Which adapter renders and which compute, as indices into the adapter list given to
/// [`plan_layout`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub render: usize,
    /// The compute adapters in list order. Never contains `render` unless `shared`.
    pub compute: Vec<usize>,
    /// Compute shares the render adapter (one adapter, or no other usable one).
    pub shared: bool,
}

impl Layout {
    pub fn role(&self, adapter: usize) -> Role {
        let compute = self.compute.contains(&adapter);
        match (adapter == self.render, compute) {
            (true, true) => Role::RenderAndCompute,
            (true, false) => Role::Render,
            (false, true) => Role::Compute,
            (false, false) => Role::Unused,
        }
    }
}

/// Why a layout could not be planned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayoutError {
    NoAdapter,
    /// `gpu.render_adapter` names no adapter (a typo must not silently pick another GPU).
    UnknownRenderAdapter(String),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutError::NoAdapter => f.write_str("no graphics adapter available"),
            LayoutError::UnknownRenderAdapter(w) => write!(f, "no graphics adapter matches \"{w}\""),
        }
    }
}

impl std::error::Error for LayoutError {}

/// The adapter a preference value names: physical key, else exact name, else a name containing
/// the text (all case-insensitive), the same order [`device::select`] uses.
pub fn find_adapter(adapters: &[AdapterDesc], want: &str) -> Option<usize> {
    let w = want.trim().to_lowercase();
    if w.is_empty() {
        return None;
    }
    adapters
        .iter()
        .position(|a| a.key.to_lowercase() == w)
        .or_else(|| adapters.iter().position(|a| a.name.to_lowercase() == w))
        .or_else(|| adapters.iter().position(|a| a.name.to_lowercase().contains(&w)))
}

/// Decide which adapter renders and which compute (REQ_UI_298).
///
/// Render: `render_pref` when set, else `display` (the adapter driving the display), else the first
/// hardware adapter, else the first. Compute goes only to the others: the adapters `compute_prefs`
/// name (unknown names are ignored), or with none left, every other hardware adapter when the
/// render adapter is hardware. With nothing else to use, compute shares the render adapter.
pub fn plan_layout(adapters: &[AdapterDesc], display: Option<usize>, render_pref: &str, compute_prefs: &[String]) -> Result<Layout, LayoutError> {
    if adapters.is_empty() {
        return Err(LayoutError::NoAdapter);
    }
    let render = if render_pref.trim().is_empty() {
        display.filter(|&d| d < adapters.len()).or_else(|| adapters.iter().position(|a| a.hardware)).unwrap_or(0)
    } else {
        find_adapter(adapters, render_pref).ok_or_else(|| LayoutError::UnknownRenderAdapter(render_pref.trim().to_string()))?
    };
    let mut compute: Vec<usize> = Vec::new();
    for want in compute_prefs {
        if let Some(i) = find_adapter(adapters, want)
            && i != render
            && !compute.contains(&i)
        {
            compute.push(i);
        }
    }
    compute.sort_unstable();
    if compute.is_empty() && adapters[render].hardware {
        compute = (0..adapters.len()).filter(|&i| i != render && adapters[i].hardware).collect();
    }
    let shared = compute.is_empty();
    if shared {
        compute.push(render);
    }
    Ok(Layout { render, compute, shared })
}

/// The index of the compute device to give the next job: the least loaded device that is not
/// lost, the lowest index on a tie (so the choice is the same on every run).
pub fn least_loaded(loads: &[usize], lost: &[bool]) -> Option<usize> {
    (0..loads.len()).filter(|&i| !lost.get(i).copied().unwrap_or(false)).min_by_key(|&i| (loads[i], i))
}

/// One line of the adapter list on the performance settings page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterLine {
    pub name: String,
    pub role: Role,
}

/// Every adapter by name with the role the current preferences give it, in the order of
/// [`GpuPool::enumerate_adapters`]. `display` is the adapter the window is on. An unusable render
/// preference shows every adapter as unused.
pub fn describe_adapters(adapters: &[AdapterDesc], display: Option<usize>, render_pref: &str, compute_prefs: &[String]) -> Vec<AdapterLine> {
    let layout = plan_layout(adapters, display, render_pref, compute_prefs).ok();
    adapters
        .iter()
        .enumerate()
        .map(|(i, a)| AdapterLine { name: a.name.clone(), role: layout.as_ref().map_or(Role::Unused, |l| l.role(i)) })
        .collect()
}

/// The adapter preferences the process runs with (`gpu.render_adapter`, `gpu.compute_adapters`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterPrefs {
    pub render: String,
    pub compute: Vec<String>,
}

static PREFS: std::sync::Mutex<(u64, Option<AdapterPrefs>)> = std::sync::Mutex::new((0, None));

/// Set the adapter preferences. Returns true when they changed; the generation then advances, so
/// holders of a pool ([`prefs_generation`]) rebuild it on next use: a compute adapter change
/// applies without a restart. The render adapter is fixed once the window exists, so a change
/// to it needs a restart (the UI says so).
pub fn set_adapter_prefs(prefs: AdapterPrefs) -> bool {
    let mut g = PREFS.lock().unwrap_or_else(|e| e.into_inner());
    if g.1.as_ref() == Some(&prefs) {
        return false;
    }
    g.0 += 1;
    g.1 = Some(prefs);
    true
}

/// The preferences last set (empty before the first call).
pub fn adapter_prefs() -> AdapterPrefs {
    PREFS.lock().unwrap_or_else(|e| e.into_inner()).1.clone().unwrap_or_default()
}

/// Advances every time [`set_adapter_prefs`] changes the preferences.
pub fn prefs_generation() -> u64 {
    PREFS.lock().unwrap_or_else(|e| e.into_inner()).0
}

/// Open the compute devices for a render adapter: every adapter the plan gives compute, opened
/// once each. Empty when compute shares the render device.
pub fn open_compute_others(render: &wgpu::AdapterInfo, render_kind: DeviceKind, compute_prefs: &[String]) -> Vec<Opened> {
    let entries = GpuPool::enumerate_adapters();
    let mut descs: Vec<AdapterDesc> = entries.iter().map(AdapterDesc::from_entry).collect();
    // A software render device on a machine whose enumeration lists it under another key still
    // counts as the render adapter by name; one that is not listed gets its own entry.
    let display = entries.iter().position(|e| e.physical_key == device::physical_key(render));
    let display = display.unwrap_or_else(|| {
        descs.push(AdapterDesc { name: render.name.clone(), key: device::physical_key(render), hardware: render_kind == DeviceKind::Hardware });
        descs.len() - 1
    });
    let Ok(layout) = plan_layout(&descs, Some(display), "", compute_prefs) else { return Vec::new() };
    if layout.shared {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in layout.compute {
        let Some(entry) = entries.get(i) else { continue };
        if let Ok(sel) = device::select(Some(&entry.physical_key))
            && let Ok(opened) = device::open_selection(sel, false)
        {
            out.push(opened);
        }
    }
    out
}

/// The devices of the process: one for rendering, and the compute queues.
pub struct GpuPool {
    /// The render device (the UI thread submits the render pass on it).
    pub render: wgpu::Device,
    pub render_queue: wgpu::Queue,
    pub render_info: DeviceInfo,
    /// Compute queues. One entry on the render device when there is one GPU; one per other
    /// hardware adapter when there are several.
    pub compute: Vec<Arc<ComputeQueue>>,
    /// What each entry of `compute` runs on, in the same order.
    pub compute_info: Vec<DeviceInfo>,
}

impl GpuPool {
    /// Enumerate all usable (Vulkan 1.2+) adapters in deterministic order, with software adapters last.
    pub fn enumerate_adapters() -> Vec<AdapterEntry> {
        let mut adapters = device::enumerate_unique();
        adapters.sort_by_cached_key(sort_key);
        adapters
            .into_iter()
            .map(|a| {
                let raw = a.get_info();
                AdapterEntry {
                    info: DeviceInfo::from_adapter(&a),
                    key: device::key_of(&raw),
                    physical_key: device::physical_key(&raw),
                }
            })
            .collect()
    }

    /// Select the render device, then the compute devices: every other hardware GPU, each once.
    pub fn open() -> Result<GpuPool, DeviceError> {
        Self::open_with_prefs(None, &[])
    }

    /// Open the pool using optional adapter preference overrides (`gpu.render_adapter` and
    /// `gpu.compute_adapters`). Empty strings / slices fall back to automatic selection.
    pub fn open_with_prefs(render_adapter: Option<&str>, compute_adapters: &[String]) -> Result<GpuPool, DeviceError> {
        let render_pref = render_adapter.map(str::trim).filter(|s| !s.is_empty());
        let sel = device::select(render_pref)?;
        let render_adapter_info = sel.adapter.get_info();
        let (render, render_queue, render_info) = device::open_selection(sel, render_pref.is_none())?;
        let explicit = compute_adapters.iter().any(|s| !s.trim().is_empty());
        // Automatic compute (every other hardware GPU) only runs beside a hardware renderer; an
        // explicit `gpu.compute_adapters` list is honoured whatever renders.
        let others = if explicit || render_info.kind == DeviceKind::Hardware {
            open_compute_others(&render_adapter_info, render_info.kind, compute_adapters)
        } else {
            Vec::new()
        };
        Ok(GpuPool::from_devices((render, render_queue, render_info), others))
    }

    /// Build the pool from already opened devices. Any entry in `others` that is the render
    /// device itself is dropped; with no other device, compute runs on the render device.
    pub fn from_devices(render: Opened, others: Vec<Opened>) -> GpuPool {
        let (render_dev, render_queue, render_info) = render;
        let others: Vec<Opened> = others.into_iter().filter(|(d, _, _)| *d != render_dev).collect();
        let (compute, compute_info) = if others.is_empty() {
            let shared = ComputeQueue::for_device(&render_dev, &render_queue);
            // Compute on the render device goes in slices between the window's frames.
            shared.set_frame_gate(FrameGate::global());
            (vec![shared], vec![render_info.clone()])
        } else {
            let queues = others
                .iter()
                .map(|(d, q, _)| {
                    let cq = ComputeQueue::for_device(d, q);
                    // A compute-only device that is lost leaves the pool; its work goes elsewhere.
                    let flag = cq.lost_flag();
                    d.set_device_lost_callback(move |reason, _| {
                        if reason != wgpu::DeviceLostReason::Destroyed {
                            flag.store(true, std::sync::atomic::Ordering::Release);
                        }
                    });
                    cq
                })
                .collect();
            (queues, others.iter().map(|(_, _, i)| i.clone()).collect())
        };
        GpuPool { render: render_dev, render_queue, render_info, compute, compute_info }
    }

    /// Whether compute runs on the render device (one adapter): compute is then submitted in
    /// slices between frames.
    pub fn shares_render_device(&self) -> bool {
        self.compute.iter().any(|q| *q.device() == self.render)
    }

    /// The compute queues still in the pool: a lost device is removed.
    pub fn active_compute(&self) -> Vec<&Arc<ComputeQueue>> {
        self.compute.iter().filter(|q| !q.is_lost()).collect()
    }

    /// The compute queue with the least work queued, the earliest on a tie; `None` when every
    /// compute device was lost.
    pub fn least_loaded(&self) -> Option<&Arc<ComputeQueue>> {
        let loads: Vec<usize> = self.compute.iter().map(|q| q.load()).collect();
        let lost: Vec<bool> = self.compute.iter().map(|q| q.is_lost()).collect();
        least_loaded(&loads, &lost).map(|i| &self.compute[i])
    }

    /// Names of the compute devices still in the pool.
    pub fn compute_names(&self) -> Vec<String> {
        self.compute.iter().zip(&self.compute_info).filter(|(q, _)| !q.is_lost()).map(|(_, i)| i.name.clone()).collect()
    }

    /// Primary compute queue for stages that run on a single device.
    pub fn primary_compute(&self) -> Option<&Arc<ComputeQueue>> {
        self.compute.iter().find(|q| !q.is_lost())
    }
}
