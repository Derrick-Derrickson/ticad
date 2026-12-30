//! The 3D mode of the board view: `view3d.open`, `view3d.preset`, `view3d.orbit`, `view3d.zoom`
//! and `view3d.fit` (T4.088, REQ_LIB_120, ARCH_3D_001). View state only: no commit.
//!
//! The camera is kept with the view's other state, so each view of a board has its own. Any of
//! the commands that moves the camera opens the 3D view first, from what the 2D view shows.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::view::{ViewState, ViewportSize};
use crate::view_fit::{board_outline_bounds, fit_margin_from_prefs};
use crate::view_zoom::ViewHandle;
use ticad_3d::{Camera, Preset, View2d};
use ticad_core::Snapshot;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

/// Zoom step of `view3d.zoom` when no factor is given.
const ZOOM_STEP: f64 = 1.25;
/// Azimuth turn when neither angle is given, degrees.
const ORBIT_STEP: f64 = 15.0;

impl From<&ViewState> for View2d {
    fn from(v: &ViewState) -> View2d {
        View2d { center: v.center, nm_per_px: v.nm_per_px, rotation_deg: v.rotation_deg, mirrored: v.mirrored }
    }
}

impl From<View2d> for ViewState {
    fn from(v: View2d) -> ViewState {
        ViewState { center: v.center, nm_per_px: v.nm_per_px, rotation_deg: v.rotation_deg, mirrored: v.mirrored }
    }
}

impl ViewHandle {
    /// The camera of the 3D view; `None` while the view is in 2D.
    pub fn camera3d(&self) -> Option<Camera> {
        self.0.lock().unwrap().camera3d
    }

    /// Leaves the 3D view. The 2D view is as it was.
    pub fn close_3d(&self) {
        let mut guard = self.0.lock().unwrap();
        if guard.camera3d.take().is_some() {
            guard.rev = guard.rev.saturating_add(1);
        }
    }

    /// Changes the 3D camera, first opening the 3D view at what the 2D view shows. Returns the
    /// camera and the view's revision.
    pub fn move_camera3d(&self, f: impl FnOnce(&mut Camera, (f64, f64))) -> (Camera, u64) {
        let mut guard = self.0.lock().unwrap();
        let ViewportSize { width, height } = guard.viewport;
        let before = guard.camera3d;
        let mut camera = before.unwrap_or_else(|| Camera::from_view2d(&View2d::from(&guard.state), (width, height)));
        f(&mut camera, (width, height));
        if before != Some(camera) {
            guard.camera3d = Some(camera);
            guard.rev = guard.rev.saturating_add(1);
        }
        (camera, guard.rev)
    }
}

/// The box of the board outline and its thickness, world mm.
pub fn board_box(snapshot: &Snapshot) -> Option<([f64; 3], [f64; 3])> {
    let r = board_outline_bounds(snapshot).unwrap_or_else(|| snapshot.board.bbox());
    (r.min.x <= r.max.x && r.min.y <= r.max.y).then(|| {
        let mm = |v: i64| v as f64 / 1e6;
        (
            [mm(r.min.x), -mm(r.max.y), 0.0],
            [mm(r.max.x), -mm(r.min.y), mm(snapshot.board.thickness())],
        )
    })
}

fn pose(camera: &Camera) -> String {
    format!("3D view: azimuth {:.1}, elevation {:.1}", camera.azimuth_deg, camera.elevation_deg)
}

fn spec(id: &str, title: &str, description: &str, menu: &str, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = vec!["3d".into(), "view".into(), "camera".into()];
    s.menu = Some(menu.into());
    s.example = Some(example.into());
    s.read_only = true;
    s
}

type Run = Box<dyn Fn(&Snapshot, &ViewHandle, &Params) -> Reply + Send + Sync>;

/// Register `command`, which needs an open board.
fn add(r: &mut Registry, command: CommandSpec, run: Run) -> Result<(), String> {
    let view = r.view();
    let id = command.id.clone();
    r.register(
        command,
        Box::new(move |e: &mut Engine, p| match e.snapshot() {
            Ok(snapshot) => run(&snapshot, &view, p),
            Err(_) => Reply::error(format!("{id}: no board is open")),
        }),
    )
}

/// Register the `view3d.*` commands.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let prefs = r.prefs();

    let mut open = spec(
        "view3d.open",
        "3D View",
        "Show the board view in 3D, or return it to 2D.",
        "View/3D View",
        "view3d.open",
    );
    open.params = vec![ParamSpec::optional("state", ParamType::Text, Value::Text("on".into()))
        .doc("on, off (back to 2D) or toggle.")];
    add(
        r,
        open,
        Box::new(|_, view, p| {
            let on = match p.str("state").unwrap_or("on").trim() {
                "on" => true,
                "off" => false,
                "toggle" => view.camera3d().is_none(),
                other => return Reply::error(format!("view3d.open: state '{other}' is not on, off or toggle")),
            };
            if on {
                view.move_camera3d(|_, _| {});
                Reply::text("3D view on").with_indicator("View: 3D")
            } else {
                view.close_3d();
                Reply::text("3D view off").with_indicator("View: 2D")
            }
        }),
    )?;

    let mut preset = spec(
        "view3d.preset",
        "3D Preset View",
        "Look at the board in 3D from a preset direction, or frame it.",
        "View/3D View",
        "view3d.preset top",
    );
    preset.params = vec![ParamSpec::optional("name", ParamType::Text, Value::Text("isometric".into()))
        .doc("top, bottom, front, back, left, right, isometric or fit.")];
    let margin = prefs.clone();
    add(
        r,
        preset,
        Box::new(move |snapshot, view, p| {
            let name = p.str("name").unwrap_or("isometric").trim();
            let Some(preset) = Preset::parse(name) else {
                let names: Vec<&str> = Preset::ALL.iter().map(|p| p.name()).collect();
                return Reply::error(format!("view3d.preset: unknown view '{name}' (one of: {})", names.join(", ")));
            };
            let (camera, _) = view.move_camera3d(|camera, viewport| {
                camera.set_preset(preset);
                if preset == Preset::Fit
                    && let Some((lo, hi)) = board_box(snapshot)
                {
                    camera.fit(lo, hi, viewport, fit_margin_from_prefs(&margin));
                }
            });
            Reply::text(pose(&camera))
        }),
    )?;

    let mut orbit = spec(
        "view3d.orbit",
        "Orbit 3D View",
        "Turn the 3D camera about the point it looks at; an angle left out is no turn, and with neither the azimuth turns 15 degrees.",
        "View/3D View",
        "view3d.orbit azimuth=15 elevation=-10",
    );
    orbit.params = vec![
        ParamSpec::optional_keep("azimuth", ParamType::Angle)
            .unit("deg")
            .doc("Turn about the board's normal; 0 if left out, 15 if both angles are left out."),
        ParamSpec::optional_keep("elevation", ParamType::Angle)
            .unit("deg")
            .doc("Tilt towards a view from above (positive) or below; 0 if left out."),
    ];
    add(
        r,
        orbit,
        Box::new(|_, view, p| {
            let turn = |name: &str| match p.0.get(name) {
                Some(Value::Angle(v) | Value::Num(v)) => Some(*v),
                _ => None,
            };
            let (azimuth, elevation) = match (turn("azimuth"), turn("elevation")) {
                (None, None) => (ORBIT_STEP, 0.0),
                (azimuth, elevation) => (azimuth.unwrap_or(0.0), elevation.unwrap_or(0.0)),
            };
            let (camera, _) = view.move_camera3d(|camera, _| camera.orbit(azimuth, elevation));
            Reply::text(pose(&camera))
        }),
    )?;

    let mut zoom = spec(
        "view3d.zoom",
        "Zoom 3D View",
        "Zoom the 3D view about its centre.",
        "View/3D View",
        "view3d.zoom 1.25",
    );
    zoom.params = vec![ParamSpec::optional("factor", ParamType::Num, Value::Num(ZOOM_STEP))
        .doc("Above 1 zooms in, below 1 zooms out.")];
    add(
        r,
        zoom,
        Box::new(|_, view, p| {
            let factor = p.num("factor").unwrap_or(ZOOM_STEP);
            if !(factor.is_finite() && factor > 0.0) {
                return Reply::error("view3d.zoom: the factor must be above 0");
            }
            view.move_camera3d(|camera, viewport| camera.zoom(factor, viewport));
            Reply::text(format!("3D view: zoomed by {factor}"))
        }),
    )?;

    let fit = spec(
        "view3d.fit",
        "Fit 3D View",
        "Frame the whole board in the 3D view.",
        "View/3D View",
        "view3d.fit",
    );
    add(
        r,
        fit,
        Box::new(move |snapshot, view, _| {
            let Some((lo, hi)) = board_box(snapshot) else {
                return Reply::error("view3d.fit: the board is empty");
            };
            let margin = fit_margin_from_prefs(&prefs);
            let (camera, _) = view.move_camera3d(|camera, viewport| camera.fit(lo, hi, viewport, margin));
            Reply::text(pose(&camera))
        }),
    )?;

    Ok(())
}
