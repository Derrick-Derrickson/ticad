use ticad_3d::mesh::{Material, Mesh};
use ticad_3d::vrml::{self, KICAD_SCALE, LoadOptions, ModelError};
use ticad_3d::x3d;

/// A unit quad in red and a half-transparent triangle one unit above it.
const WRL: &str = r#"#VRML V2.0 utf8
# a comment with { braces
Shape {
  appearance Appearance { material DEF RED Material { diffuseColor 1 0 0 } }
  geometry IndexedFaceSet {
    creaseAngle 0.5
    coord DEF PTS Coordinate { point [ 0 0 0, 1 0 0, 1 1 0, 0 1 0 ] }
    coordIndex [ 0, 1, 2, 3, -1 ]
  }
}
Transform {
  translation 0 0 1
  children [
    Shape {
      appearance Appearance { material Material { diffuseColor 0 0 1 transparency 0.5 } }
      geometry IndexedFaceSet { coord USE PTS coordIndex [ 0 1 2 ] }
    }
  ]
}
"#;

const X3D: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE X3D PUBLIC "ISO//Web3D//DTD X3D 3.0//EN" "http://www.web3d.org/specifications/x3d-3.0.dtd">
<X3D version="3.0">
  <head><meta name="title" content="twin"/></head>
  <Scene>
    <Shape>
      <Appearance><Material DEF="RED" diffuseColor="1 0 0"/></Appearance>
      <IndexedFaceSet creaseAngle="0.5" coordIndex="0, 1, 2, 3, -1">
        <Coordinate DEF="PTS" point="0 0 0, 1 0 0, 1 1 0, 0 1 0"/>
      </IndexedFaceSet>
    </Shape>
    <Transform translation="0 0 1">
      <Shape>
        <Appearance><Material diffuseColor="0 0 1" transparency="0.5"/></Appearance>
        <IndexedFaceSet coordIndex="0 1 2"><Coordinate USE="PTS"></Coordinate></IndexedFaceSet>
      </Shape>
    </Transform>
  </Scene>
</X3D>
"#;

fn wrl(body: &str) -> Result<Mesh, ModelError> {
    vrml::load(format!("#VRML V2.0 utf8\n{body}").as_bytes(), &LoadOptions::default())
}

fn x3(body: &str) -> Result<Mesh, ModelError> {
    x3d::load(format!("<X3D><Scene>\n{body}\n</Scene></X3D>").as_bytes(), &LoadOptions::default())
}

#[test]
fn vrml_indexed_face_set_loads_with_materials() {
    let mesh = vrml::load(WRL.as_bytes(), &LoadOptions::default()).unwrap();
    let quad = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
    assert_eq!(mesh.positions[..4], quad);
    assert_eq!(mesh.positions[4..], [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]]);
    assert_eq!(mesh.triangles, [[0, 1, 2], [0, 2, 3], [4, 5, 6]]);
    assert_eq!(
        mesh.materials,
        [
            Material { diffuse: [1.0, 0.0, 0.0], transparency: 0.0 },
            Material { diffuse: [0.0, 0.0, 1.0], transparency: 0.5 },
        ]
    );
    assert_eq!(mesh.triangle_materials, [0, 0, 1]);

    let scaled = vrml::load(WRL.as_bytes(), &LoadOptions { scale: KICAD_SCALE }).unwrap();
    assert_eq!(scaled.positions[2], [2.54, 2.54, 0.0]);
    assert_eq!(scaled.positions[4], [0.0, 0.0, 2.54]);
}

#[test]
fn x3d_loads_same_mesh_as_vrml_twin() {
    for scale in [1.0, KICAD_SCALE] {
        let options = LoadOptions { scale };
        let from_wrl = vrml::load(WRL.as_bytes(), &options).unwrap();
        let from_x3d = x3d::load(X3D.as_bytes(), &options).unwrap();
        assert_eq!(from_x3d, from_wrl);
        assert_eq!(from_x3d, x3d::load(X3D.as_bytes(), &options).unwrap());
    }
}

#[test]
fn malformed_model_reports_error_with_line() {
    let line = |r: Result<Mesh, ModelError>| r.unwrap_err().line;
    // Line 1 of the VRML cases is the header.
    assert_eq!(line(wrl("Shape {\n geometry IndexedFaceSet {\n coord Coordinate { point [ 0 0 x ] } } }")), 4);
    assert_eq!(line(wrl("Shape {\n\n")), 4);
    assert_eq!(line(wrl("\nGroup { children [ USE NOPE ] }")), 3);
    let bad_index = "Shape { geometry IndexedFaceSet { coord Coordinate { point [0 0 0] }\ncoordIndex [0 1 2] } }";
    assert_eq!(line(wrl(bad_index)), 3);
    assert_eq!(line(wrl("Transform {\n translation 1 2 }\n")), 3);
    assert_eq!(line(vrml::load(b"#VRML V1.0 ascii", &LoadOptions::default())), 1);

    assert_eq!(line(x3("<Shape>\n</Group>")), 3);
    assert_eq!(line(x3("<Shape>\n<Coordinate point=\"0 nan 0\"/></Shape>")), 3);
    assert_eq!(line(x3("<Group USE=\"NOPE\"/>")), 2);
    assert_eq!(line(x3d::load(b"<X3D>\n<Scene>\n", &LoadOptions::default())), 3);
    let message = wrl("PROTO P [] {}").unwrap_err().to_string();
    assert_eq!(message, "line 2: PROTO is not supported");
}

#[test]
fn hostile_models_are_rejected_without_unbounded_work() {
    let deep = "Group { children ".repeat(100_000);
    assert!(wrl(&deep).unwrap_err().message.contains("deeply"));
    assert!(x3(&"<Group>".repeat(100_000)).unwrap_err().message.contains("deeply"));

    // Each level uses the one before twice: 2^40 visits if expanded.
    let mut bomb = String::from("DEF N0 Group {}\n");
    for i in 1..40 {
        bomb.push_str(&format!("DEF N{i} Group {{ children [ USE N{0} USE N{0} ] }}\n", i - 1));
    }
    assert!(wrl(&bomb).unwrap_err().message.contains("too complex"));

    // A flat USE chain is deeper than any written nesting.
    let mut chain = String::from("DEF N0 Group {}\n");
    for i in 1..1000 {
        chain.push_str(&format!("DEF N{i} Group {{ children USE N{} }}\n", i - 1));
    }
    assert!(wrl(&chain).unwrap_err().message.contains("deeply"));

    // Many children and no coordinates, used many times: the search itself must be counted.
    let children = "USE G ".repeat(20_000);
    let uses = "USE S ".repeat(20_000);
    let wide = format!(
        "DEF S Shape {{ geometry IndexedFaceSet {{ x [ DEF G Group {{}} {children}] }} }}\nGroup {{ children [ {uses}] }}"
    );
    assert!(wrl(&wide).unwrap_err().message.contains("too complex"));

    // One face that fans into more triangles than a mesh may hold.
    let face = "0 ".repeat((4 << 20) + 3);
    let fan = format!("Shape {{ geometry IndexedFaceSet {{ coord Coordinate {{ point [0 0 0] }} coordIndex [{face}] }} }}");
    assert!(wrl(&fan).unwrap_err().message.contains("too many triangles"));

    // A node cannot use itself.
    assert!(wrl("DEF A Group { children USE A }").is_err());
    assert!(vrml::load(WRL.as_bytes(), &LoadOptions { scale: f64::NAN }).is_err());

    // Truncation anywhere gives a result, never a panic.
    for end in 0..WRL.len() {
        let _ = vrml::load(&WRL.as_bytes()[..end], &LoadOptions::default());
    }
    for end in 0..X3D.len() {
        let _ = x3d::load(&X3D.as_bytes()[..end], &LoadOptions::default());
    }
}

#[test]
fn skipped_content_does_not_stop_a_load() {
    let shape = "Shape { geometry IndexedFaceSet { coord Coordinate { point [0 0 0, 1 0 0, 0 1 0] } coordIndex [0 1 2] } }";
    // An SFImage field holds hexadecimal values.
    let textured = wrl(&format!("PixelTexture {{ image 2 1 3 0xFF0000 0x00FF00 }}\n{shape}")).unwrap();
    assert_eq!(textured.triangles.len(), 1);
    // A carriage return alone ends a comment.
    assert_eq!(wrl(&format!("# note\r{shape}")).unwrap().triangles.len(), 1);
}

#[test]
fn transforms_winding_and_concave_faces() {
    let shape = "Shape { geometry IndexedFaceSet { coord Coordinate { point [1 0 0, 2 0 0, 1 1 0] } coordIndex [0 1 2] } }";
    let turned = wrl(&format!("Transform {{ rotation 0 0 1 1.5707963267948966 children {shape} }}")).unwrap();
    assert!((turned.positions[0][1] - 1.0).abs() < 1e-12 && turned.positions[0][0].abs() < 1e-12);
    let mirrored = wrl(&format!("Transform {{ scale -1 1 1 children {shape} }}")).unwrap();
    assert_eq!(mirrored.triangles, [[0, 2, 1]]);
    assert!(wrl(&format!("Switch {{ choice [ {shape} ] }}")).unwrap().triangles.is_empty());

    // An L shape, concave at (1, 1), started where a fan would leave the outline.
    let mesh = wrl("Shape { geometry IndexedFaceSet { convex FALSE coordIndex [0 1 2 3 4 5]
        coord Coordinate { point [2 1 0, 1 1 0, 1 2 0, 0 2 0, 0 0 0, 2 0 0] } } }")
    .unwrap();
    let area: f64 = mesh
        .triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| mesh.positions[i as usize]);
            let twice = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            assert!(twice > 0.0);
            twice / 2.0
        })
        .sum();
    assert_eq!((mesh.triangles.len(), area), (4, 3.0));

    let set = x3("<Shape><IndexedTriangleSet index=\"0 1 2\"><Coordinate point=\"0 0 0 1 0 0 0 1 0\"/></IndexedTriangleSet></Shape>");
    assert_eq!(set.unwrap().triangles, [[0, 1, 2]]);
}
