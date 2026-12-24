//! Solid-model kernel (ARCH_3D_002), with and without the `occt` feature.

use std::process::Command;

fn cargo_tree(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO"))
        .args(["tree", "--locked", "--prefix", "none", "--format", "{p} {f}"])
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo tree");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn headless_build_does_not_link_occt() {
    let has = |tree: &str, package: &str| {
        tree.lines()
            .any(|l| l.split_whitespace().next() == Some(package))
    };
    // Nothing in the workspace turns the feature on by default.
    let workspace = cargo_tree(&["--workspace", "--edges", "normal,build,dev"]);
    let ours: Vec<_> = workspace
        .lines()
        .filter(|l| l.starts_with("ticad-3d "))
        // The features follow the path.
        .filter_map(|l| l.split_once(") ").map(|(_, features)| features))
        .collect();
    assert!(workspace.lines().any(|l| l.starts_with("ticad-3d ")));
    assert!(ours.iter().all(|l| !l.contains("occt")), "{ours:?}");
    // The C++ shim, and with it the kernel libraries its build script names, needs the `cc`
    // build dependency, which only the feature brings in. (Other crates of the workspace have
    // C++ of their own, so only the direct build dependencies are looked at.)
    let direct = ["--package", "ticad-3d", "--edges", "build", "--depth", "1"];
    let plain = cargo_tree(&direct);
    assert!(!has(&plain, "cc"), "{plain}");
    let kernel = cargo_tree(&[&direct[..], &["--features", "occt"]].concat());
    assert!(has(&kernel, "cc"), "{kernel}");
}

#[cfg(not(feature = "occt"))]
mod absent {
    use std::sync::Arc;

    use ticad_3d::solid::{self, MeshCache, SolidError};
    use ticad_core::jobs::Jobs;

    #[test]
    fn kernel_absent_reports_clear_error() {
        assert!(!solid::available());
        let cube = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/unit_cube.step");
        let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let errors = [
            solid::load_model(cube).err(),
            solid::load_model("missing.iges").err(),
            solid::extrude(&square, &[], 0.0, 1.0).err(),
            MeshCache::new().load(cube, 0.1).err(),
        ];
        for error in errors {
            assert_eq!(error, Some(SolidError::Unsupported));
        }
        let text = SolidError::Unsupported.to_string();
        assert!(text.contains("built without solid-model support"), "{text}");

        let jobs = Jobs::new(1);
        let job = solid::load_mesh_job(&jobs, Arc::new(MeshCache::new()), cube.into(), 0.1);
        let result = job.recv().expect("delivered").expect("no panic");
        assert_eq!(result.err(), Some(SolidError::Unsupported));
    }
}

#[cfg(feature = "occt")]
mod kernel {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use ticad_3d::solid::{self, Mesh, MeshCache, Solid, SolidError};
    use ticad_core::jobs::Jobs;

    fn data(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
    }

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let dir = std::env::temp_dir().join(format!("ticad-3d-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Temp(dir)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Signed volume of a closed mesh: positive when the triangles face outwards.
    fn mesh_volume(mesh: &Mesh) -> f64 {
        mesh.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "{a} != {b}");
    }

    fn square(x: f64, y: f64, side: f64) -> Vec<[f64; 2]> {
        vec![[x, y], [x + side, y], [x + side, y + side], [x, y + side]]
    }

    fn cube(x: f64, side: f64) -> Solid {
        solid::extrude(&square(x, 0.0, side), &[], 0.0, side).unwrap()
    }

    #[test]
    fn kernel_loads_step_and_meshes() {
        assert!(solid::available());
        let model = solid::load_model(data("unit_cube.step")).unwrap();
        let mesh = solid::mesh(&model, 0.01).unwrap();
        assert_eq!(mesh.triangles.len(), 12);
        assert_eq!(mesh.triangle_materials.len(), 12);
        close(mesh_volume(&mesh), 1.0);
        close(solid::volume(&model).unwrap(), 1.0);
        let bounds = solid::bounding_box(&model).unwrap();
        for axis in 0..3 {
            close(bounds.min[axis], 0.0);
            close(bounds.max[axis], 1.0);
        }
        let faces = solid::faces(&model).unwrap();
        assert_eq!(faces.len(), 6);
        for face in faces {
            close(face.area, 1.0);
        }
    }

    #[test]
    fn kernel_intersect_reports_overlap_volume() {
        let a = cube(0.0, 2.0);
        let overlap = solid::intersect(&a, &cube(1.5, 2.0)).unwrap().expect("overlap");
        close(overlap.volume, 2.0);
        close(overlap.bounds.min[0], 1.5);
        close(overlap.bounds.max[0], 2.0);
        close(solid::volume(&overlap.solid).unwrap(), 2.0);
        // Touching faces and separate bodies do not intersect.
        assert!(solid::intersect(&a, &cube(2.0, 2.0)).unwrap().is_none());
        assert!(solid::intersect(&a, &cube(5.0, 2.0)).unwrap().is_none());
    }

    #[test]
    fn extrusion_and_boolean_operations() {
        // A hole, both rings given clockwise.
        let mut outline = square(0.0, 0.0, 4.0);
        outline.reverse();
        let mut hole = square(1.0, 1.0, 2.0);
        hole.reverse();
        let frame = solid::extrude(&outline, &[hole], 1.0, 0.5).unwrap();
        close(solid::volume(&frame).unwrap(), 6.0);
        close(mesh_volume(&solid::mesh(&frame, 0.01).unwrap()), 6.0);
        close(solid::bounding_box(&frame).unwrap().min[2], 1.0);

        let (a, b) = (cube(0.0, 2.0), cube(1.0, 2.0));
        close(solid::volume(&solid::union(&a, &b).unwrap()).unwrap(), 12.0);
        close(solid::volume(&solid::subtract(&a, &b).unwrap()).unwrap(), 4.0);

        let bow = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]];
        assert!(solid::extrude(&bow, &[], 0.0, 1.0).is_err());
        let outside = square(10.0, 10.0, 1.0);
        assert!(solid::extrude(&square(0.0, 0.0, 1.0), &[outside], 0.0, 1.0).is_err());
        let overlapping = [square(1.0, 1.0, 2.0), square(2.0, 2.0, 2.0)];
        assert!(solid::extrude(&square(0.0, 0.0, 5.0), &overlapping, 0.0, 1.0).is_err());
        let nested = [square(1.0, 1.0, 3.0), square(2.0, 2.0, 1.0)];
        assert!(solid::extrude(&square(0.0, 0.0, 5.0), &nested, 0.0, 1.0).is_err());
        assert!(matches!(
            solid::extrude(&square(0.0, 0.0, 1.0), &[], 0.0, 0.0),
            Err(SolidError::Invalid(_))
        ));
        assert!(matches!(solid::mesh(&a, 0.0), Err(SolidError::Invalid(_))));
    }

    #[test]
    fn step_writing_round_trips() {
        let temp = Temp::new("write");
        let path = temp.0.join("cube.stp");
        solid::write_step(&cube(0.0, 3.0), &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("1970-01-01T00:00:00"));
        let back = solid::load_model(&path).unwrap();
        close(solid::volume(&back).unwrap(), 27.0);
        assert!(solid::write_step(&back, temp.0.join("no/such/dir.step")).is_err());
    }

    #[test]
    fn compressed_step_and_iges_load() {
        for name in ["unit_cube.stpz", "unit_cube.igs"] {
            let model = solid::load_model(data(name)).unwrap();
            close(solid::volume(&model).unwrap(), 1.0);
            assert_eq!(solid::mesh(&model, 0.01).unwrap().triangles.len(), 12, "{name}");
        }
    }

    #[test]
    fn model_units_become_millimetres() {
        let temp = Temp::new("units");
        let path = temp.0.join("metre_cube.step");
        let millimetres = std::fs::read_to_string(data("unit_cube.step")).unwrap();
        let metres = millimetres.replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT($,.METRE.)");
        assert_ne!(metres, millimetres);
        std::fs::write(&path, metres).unwrap();
        let model = solid::load_model(&path).unwrap();
        let bounds = solid::bounding_box(&model).unwrap();
        for axis in 0..3 {
            close(bounds.max[axis] - bounds.min[axis], 1000.0);
        }
    }

    #[test]
    fn iges_surfaces_beside_a_closed_body_are_kept() {
        // A unit cube as six loose faces, and one more square face apart from it.
        let model = solid::load_model(data("cube_and_face.igs")).unwrap();
        close(solid::volume(&model).unwrap(), 1.0);
        assert_eq!(solid::faces(&model).unwrap().len(), 7);
        assert_eq!(solid::mesh(&model, 0.01).unwrap().triangles.len(), 14);
    }

    #[test]
    fn bad_files_are_reported() {
        let temp = Temp::new("bad");
        for name in ["junk.step", "junk.igs", "junk.stpz"] {
            let path = temp.0.join(name);
            std::fs::write(&path, b"not a model\n").unwrap();
            let error = solid::load_model(&path).err().expect(name);
            assert!(matches!(error, SolidError::Read { .. }), "{name}: {error}");
        }
        assert!(matches!(
            solid::load_model(temp.0.join("missing.step")),
            Err(SolidError::Read { .. })
        ));
        assert!(matches!(
            solid::load_model(temp.0.join("model.wrl")),
            Err(SolidError::UnknownFormat(_))
        ));
    }

    #[test]
    fn meshes_are_cached_by_content_and_loaded_on_a_job() {
        let temp = Temp::new("cache");
        let (first, second) = (temp.0.join("a.step"), temp.0.join("b.step"));
        std::fs::copy(data("unit_cube.step"), &first).unwrap();
        std::fs::copy(data("unit_cube.step"), &second).unwrap();
        let cache = Arc::new(MeshCache::new());
        let jobs = Jobs::new(2);
        let load = |path: &Path| {
            solid::load_mesh_job(&jobs, cache.clone(), path.to_owned(), 0.01)
                .recv()
                .expect("delivered")
                .expect("no panic")
                .unwrap()
        };
        let a = load(&first);
        assert!(Arc::ptr_eq(&a, &load(&second)), "same content, same mesh");
        solid::write_step(&cube(0.0, 2.0), &first).unwrap();
        let changed = load(&first);
        assert!(!Arc::ptr_eq(&a, &changed));
        close(mesh_volume(&changed), 8.0);
    }
}
