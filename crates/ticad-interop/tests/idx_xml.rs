//! IDX (EDMD) reading and writing. The files under `fixtures/idx` are written by hand after the
//! EDMD 4.0 XSD and validate against it. The public samples, exported by ECAD and MCAD tools,
//! are in `corpus/import/idx` (see its PROVENANCE.md).

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use ticad_interop::idx::{Document, ItemCategory, Measure, MessageKind, Object};

const BASELINE: &str = include_str!("fixtures/idx/baseline.idx");
const PROPOSAL: &str = include_str!("fixtures/idx/proposal.idx");
const PUBLIC_BASELINE: &str =
    include_str!("../../../corpus/import/idx/lcore_5/1674666597_Baseline_LCORE_5_6775_B.idx");
const PUBLIC_PROPOSAL: &str = include_str!("../../../corpus/import/idx/ft2/1551346421_ftx_r004.idx");

fn read(text: &str) -> Document {
    Document::read(text.as_bytes()).unwrap()
}

/// What makes two files the same XML: expanded names, attributes in any order (with `xsi:type`
/// values expanded too), child order and text. Prefixes, comments and indentation do not count.
/// Independent of the module's own XML layer.
fn canonical(xml: &str) -> Vec<String> {
    fn expanded(ns: ResolveResult<'_>, local: &[u8]) -> String {
        let uri = match ns {
            ResolveResult::Bound(n) => String::from_utf8_lossy(n.as_ref()).into_owned(),
            ResolveResult::Unbound => String::new(),
            ResolveResult::Unknown(p) => panic!("unknown prefix {p:?}"),
        };
        format!("{{{uri}}}{}", String::from_utf8_lossy(local))
    }
    fn flush(out: &mut Vec<String>, text: &mut String) {
        if !text.trim().is_empty() {
            out.push(format!("text {text:?}"));
        }
        text.clear();
    }
    let mut reader = NsReader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    let (mut out, mut text) = (Vec::new(), String::new());
    loop {
        match reader.read_event().unwrap() {
            Event::Start(e) => {
                flush(&mut out, &mut text);
                let (ns, local) = reader.resolver().resolve_element(e.name());
                let name = expanded(ns, local.as_ref());
                let mut attributes = Vec::new();
                for a in e.attributes().map(Result::unwrap) {
                    if a.key.as_ref() == b"xmlns" || a.key.as_ref().starts_with(b"xmlns:") {
                        continue;
                    }
                    let (ns, local) = reader.resolver().resolve_attribute(a.key);
                    let key = expanded(ns, local.as_ref());
                    let mut value = a.normalized_value(XmlVersion::Implicit1_0).unwrap().into_owned();
                    if key.ends_with("XMLSchema-instance}type") {
                        let q = quick_xml::name::QName(value.as_bytes());
                        let (ns, local) = reader.resolver().resolve_element(q);
                        value = expanded(ns, local.as_ref());
                    }
                    attributes.push(format!("{key}={value:?}"));
                }
                attributes.sort();
                out.push(format!("open {name} {attributes:?}"));
            }
            Event::End(_) => {
                flush(&mut out, &mut text);
                out.push("close".into());
            }
            Event::Text(t) => text.push_str(&t.xml_content(XmlVersion::Implicit1_0).unwrap()),
            Event::CData(t) => text.push_str(&t.xml_content(XmlVersion::Implicit1_0).unwrap()),
            Event::GeneralRef(r) => match r.resolve_char_ref().unwrap() {
                Some(c) => text.push(c),
                None => text.push_str(quick_xml::escape::resolve_predefined_entity(&r.decode().unwrap()).unwrap()),
            },
            Event::Eof => return out,
            _ => {}
        }
    }
}

/// The categories by item `id`, without the items that have none.
fn categories(document: &Document) -> Vec<(&str, ItemCategory)> {
    document.item_categories().into_iter().filter_map(|(item, c)| Some((item.id.as_deref()?, c?))).collect()
}

fn round_trips(sample: &str) -> Document {
    let document = read(sample);
    let written = document.write();
    let text = std::str::from_utf8(&written).unwrap();
    assert_eq!(canonical(sample), canonical(text), "{text}");
    let again = Document::read(&written).unwrap();
    assert_eq!(again, document);
    assert_eq!(again.write(), written);
    document
}

#[test]
fn idx_xml_round_trip_baseline_and_proposal() {
    let baseline = round_trips(BASELINE);
    assert_eq!(baseline.kind(), Some(MessageKind::Baseline));
    assert_eq!(baseline.header.as_ref().unwrap().global_unit_length.as_deref(), Some("UNIT_MM"));
    use ItemCategory::*;
    assert_eq!(
        categories(&baseline),
        [
            ("BOARD", BoardOutline),
            ("BOARD-A", BoardOutline),
            ("CUTOUT", Cutout),
            ("HOLE", Hole),
            ("HOLE-A", Hole),
            ("KEEPOUT", KeepOut),
            ("KEEPIN", KeepIn),
            ("KEEPIN-A", KeepIn),
            ("PART", Component),
            ("PART-A", Component),
            ("COPPER", Copper),
            ("COPPER-A", Copper),
            ("BEND", BendArea),
        ]
    );
    assert!(baseline.unknown_items().is_empty(), "{:?}", baseline.unknown_items());
    let part = baseline.items().find(|i| i.id.as_deref() == Some("PART-A")).unwrap();
    let id = part.identifier.as_ref().unwrap();
    assert_eq!((id.system_scope.as_deref(), id.number.as_deref()), (Some("ECADSYSTEM"), Some("PART-A")));
    let placed = &part.instances[0];
    assert_eq!(placed.name.as_ref().unwrap().object_name.as_deref(), Some("U1"));
    assert_eq!(placed.transformation.as_ref().unwrap().tx.as_ref().and_then(Measure::number), Some(12.7));
    let (mut points, mut arcs, mut circles, mut curve_sets) = (0, 0, 0, 0);
    for object in &baseline.objects {
        match &object.object {
            Object::Point(p) => points += usize::from(p.x.as_ref().and_then(Measure::number).is_some()),
            Object::Arc(a) => arcs += usize::from(a.include_angle.as_ref().and_then(Measure::number) == Some(-90.0)),
            Object::Circle(c) => circles += usize::from(c.center.as_deref() == Some("P2") && c.diameter.is_some()),
            Object::CurveSet(c) => curve_sets += usize::from(c.upper_bound.is_some() && c.curves.len() == 1),
            _ => {}
        }
    }
    assert_eq!((points, arcs, circles, curve_sets), (3, 1, 1, 2));

    let proposal = round_trips(PROPOSAL);
    assert_eq!(proposal.kind(), Some(MessageKind::ChangeProposal));
    let changes = &proposal.instructions[0].changes[0].changes;
    // A change names its items by identifier, and the new one is in the body.
    let new = changes[0].new_item.as_ref().unwrap();
    assert_eq!(proposal.items().next().unwrap().identifier.as_ref(), Some(new));
    assert_eq!(changes[0].predecessor_item.as_ref().unwrap().sequence.as_deref(), Some("0"));
    assert_eq!(changes[1].deleted_instances[0].object_name.as_deref(), Some("J1"));

    // The public sample files.
    let count = |document: &Document, category| {
        document.item_categories().iter().filter(|(_, c)| *c == Some(category)).count()
    };
    let baseline = round_trips(PUBLIC_BASELINE);
    assert_eq!(baseline.kind(), Some(MessageKind::Baseline));
    assert_eq!(baseline.items().count(), 62);
    assert_eq!(
        [BoardOutline, Component, Copper, Cutout].map(|c| count(&baseline, c)),
        [1, 42, 1, 6]
    );
    assert_eq!(baseline.unknown_items(), []);

    let proposal = round_trips(PUBLIC_PROPOSAL);
    assert_eq!(proposal.kind(), Some(MessageKind::ChangeProposal));
    assert_eq!(proposal.items().count(), 26);
    // Its five mechanical parts have functional shapes, not features: each part and the assembly
    // that places it is a component.
    assert_eq!([BoardOutline, Component, BendArea].map(|c| count(&proposal, c)), [2, 10, 10]);
    assert_eq!(proposal.unknown_items(), []);
}

#[test]
fn idx_functional_shapes_of_the_schema_are_known() {
    let typed = |kind: &str| {
        let shape = format!(
            "<foundation:FunctionalItemShape id=\"FS\"><pdm:FunctionalItemShapeType>{kind}\
             </pdm:FunctionalItemShapeType></foundation:FunctionalItemShape>\
             <foundation:Item id=\"M\"><pdm:ItemType>single</pdm:ItemType><pdm:Shape>FS</pdm:Shape>\
             </foundation:Item></foundation:Body>"
        );
        let document = read(&BASELINE.replace("</foundation:Body>", &shape));
        let category = document.item_categories().into_iter().find(|(i, _)| i.id.as_deref() == Some("M")).unwrap().1;
        (category, document.unknown_items().iter().any(|u| u.id.as_deref() == Some("M")))
    };
    assert_eq!(typed("MechanicalItem"), (Some(ItemCategory::Component), false));
    assert_eq!(typed("Stiffener"), (None, false));
    assert_eq!(typed("Widget"), (None, true));
}

#[test]
fn idx_response_and_clearance_messages_are_told_apart() {
    let with = |annotation: &str| {
        let sample =
            PROPOSAL.replace("<p:ItemType>assembly</p:ItemType>", &format!("<p:ItemType>assembly</p:ItemType>{annotation}"));
        round_trips(&sample)
    };
    for (value, accepted) in [("true", true), ("<q:Value>false</q:Value>", false)] {
        let response = with(&format!("<p:Accept>{value}</p:Accept>"));
        assert_eq!(response.kind(), Some(MessageKind::Response));
        assert_eq!(response.items().next().unwrap().accepted(), Some(accepted));
    }
    let clearance = with("<p:ClearanceState><p:StateName/><p:Accept>true</p:Accept></p:ClearanceState>");
    assert_eq!(clearance.kind(), Some(MessageKind::Clearance));
}

#[test]
fn idx_namespaces_of_other_versions_and_vendors_do_not_hide_fields() {
    // An older version with other prefixes, a foreign namespace that claims an EDMD prefix and
    // the `3dpart` prefix of an official sample.
    let sample = BASELINE
        .replace("edmd/4.0/", "edmd/3.0/")
        .replace("d2:", "g:")
        .replace("xmlns:d2=", "xmlns:g=")
        .replace("xmlns:xsi=", "xmlns:3dpart=\"http://www.prostep.org/ecad-mcad/edmd/3.0/3dpart\" xmlns:xsi=")
        .replace("<foundation:Header ", "<foundation:Header xmlns:d2=\"urn:example:vendor\" d2:note=\"a &quot;b&quot;&#10;c\" ");
    let document = round_trips(&sample);
    assert_eq!(categories(&document), categories(&read(BASELINE)));
    let points = document.objects.iter().filter(|o| matches!(&o.object, Object::Point(p) if p.x.is_some()));
    assert_eq!(points.count(), 3);
    // The guidelines' spelling of the geometry type.
    let lower = read(&BASELINE.replace("GeometryType=", "geometryType="));
    assert_eq!(categories(&lower), categories(&read(BASELINE)));
}

#[test]
fn idx_edited_and_new_documents_are_written() {
    let mut document = read(BASELINE);
    let point = document.objects.iter_mut().find_map(|o| match &mut o.object {
        Object::Point(p) => Some(p),
        _ => None,
    });
    point.unwrap().x.as_mut().unwrap().value = Some("4".into());
    let header = document.header.as_mut().unwrap();
    header.creator = Some("someone".into());
    let written = document.write();
    assert_eq!(Document::read(&written).unwrap().header.unwrap().creator.as_deref(), Some("someone"));
    // A field set after reading goes where the schema order puts it.
    let text = String::from_utf8(written).unwrap();
    let at = |s: &str| text.find(s).unwrap();
    assert!(at("PostProcessorVersion>") < at("Creator>") && at("Creator>") < at("CreationDateTime>"));

    let mut new = Document::new();
    new.header = document.header;
    new.objects = document.objects;
    new.instructions = document.instructions;
    let read_back = Document::read(&new.write()).unwrap();
    assert_eq!(read_back.objects, new.objects);
    assert_eq!(read_back.kind(), Some(MessageKind::Baseline));
}

#[test]
fn idx_reader_reports_unknown_item_types() {
    let sample = BASELINE
        .replace("GeometryType=\"HOLE_NON_PLATED\"", "GeometryType=\"HEATSINK_ZONE\"")
        .replace(
            "  </foundation:Body>",
            "<foundation:Widget id=\"W1\" xsi:type=\"pdm:EDMDWidget\"><pdm:Size>2</pdm:Size></foundation:Widget></foundation:Body>",
        );
    let document = round_trips(&sample);
    let unknown: Vec<_> = document.unknown_items().into_iter().map(|u| (u.id.unwrap(), u.type_name)).collect();
    // The single item is a bare shape, so without its assembly's type it is unknown too.
    let expected = [("W1", "pdm:EDMDWidget"), ("HOLE", "pdm:EDMDItem"), ("HOLE-A", "HEATSINK_ZONE")];
    assert_eq!(unknown, expected.map(|(id, t)| (id.to_string(), t.to_string())));
    // Types of the XSD that are not board items are not unknown.
    let layer = BASELINE.replace("GeometryType=\"HOLE_NON_PLATED\"", "GeometryType=\"LAYER_DIELECTRIC\"");
    assert!(read(&layer).unknown_items().iter().all(|u| u.id.as_deref() != Some("HOLE-A")));
    // Neither are body objects of the XSD without a typed structure.
    let names = [
        "HistoryEntryAddComment",
        "HistoryEntryAddItemInstance",
        "HistoryEntryChangeAcceptance",
        "HistoryEntryChangeItemInstance",
        "HistoryEntryChangeOwnership",
        "UnitCapacitance",
        "UnitSurface",
        "UnitVolume",
    ];
    let objects: String =
        names.iter().map(|n| format!("<foundation:{n} id=\"{n}\" xsi:type=\"pdm:EDMD{n}\"/>")).collect();
    let more = BASELINE.replace("  </foundation:Body>", &format!("{objects}</foundation:Body>"));
    assert_eq!(round_trips(&more).unknown_items(), []);
}

#[test]
fn idx_feature_types_of_the_schema_are_categorised_or_known() {
    use ItemCategory::*;
    // The milled cut-out feature of the baseline is the shape of `CUTOUT`.
    let typed = |name: &str| {
        let feature = format!("<pdm:InterStratumFeatureType>{name}</pdm:InterStratumFeatureType>");
        let sample = BASELINE.replace("<pdm:InterStratumFeatureType>MilledCutout</pdm:InterStratumFeatureType>", &feature);
        assert!(sample.contains(&feature));
        sample
    };
    for (name, category) in [
        ("UnsupportedPassage", Some(Hole)),
        ("PlatedInterStratumFeature", Some(Hole)),
        ("CutoutEdgeSegment", Some(Cutout)),
        ("PlatedCutoutEdgeSegment", Some(Cutout)),
        ("CustomElectroMechanicalComponent", Some(Component)),
        ("StratumFeatureTemplateComponent", None),
    ] {
        let document = read(&typed(name));
        let found = document.item_categories().into_iter().find(|(i, _)| i.id.as_deref() == Some("CUTOUT"));
        assert_eq!(found.unwrap().1, category, "{name}");
        assert_eq!(document.unknown_items(), [], "{name}");
    }
    let unknown = read(&typed("Widget")).unknown_items();
    assert!(unknown.iter().any(|u| u.id.as_deref() == Some("CUTOUT")), "{unknown:?}");
    // A documentation layer is none of the categories, but its type is known.
    let documentation = BASELINE.replace("DesignLayerStratum", "DocumentationLayerStratum");
    assert_eq!(read(&documentation).unknown_items(), []);
}

/// Read `input`; whatever is accepted must be written as a file that reads back the same.
fn check(input: &[u8]) {
    if let Ok(document) = Document::read(input) {
        let _ = (document.unknown_items(), document.kind());
        let written = document.write();
        let again = Document::read(&written)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&written)));
        assert_eq!(again.write(), written, "{}", String::from_utf8_lossy(input));
    }
}

#[test]
fn idx_reader_never_panics_on_malformed_xml() {
    let root = "<f:EDMDDataSet xmlns:f=\"http://www.prostep.org/ecad-mcad/edmd/4.0/foundation\">";
    let end = "</f:EDMDDataSet>";
    let refused = [
        String::new(),
        "plain text".into(),
        "<a/>".into(),
        root.into(),
        format!("{root}{end}{root}{end}"),
        format!("{root}<f:Header></f:Body>{end}"),
        format!("{root}<x:Header/>{end}"),
        format!("{root}text<f:Header/>{end}"),
        format!("{root}text{end}"),
        format!("{root}&undefined;{end}"),
        format!("{root}<f:Header a=\"&undefined;\"/>{end}"),
        format!("{root}<f:Header a=\"1\" a=\"2\"/>{end}"),
        format!("{root}&#0;{end}"),
        // It would be written back with an undeclared prefix.
        format!("{root}<f:Header xmlns:a=\"http://www.w3.org/XML/1998/namespace\" a:b=\"1\"/>{end}"),
        format!("{root}{}{}{end}", "<f:a>".repeat(100_000), "</f:a>".repeat(100_000)),
        format!("{root}<f:Header {}/>{end}", (0..100_000).map(|i| format!("a{i}=\"\" ")).collect::<String>()),
        // Entity expansion: a DTD is refused outright.
        format!("<!DOCTYPE d [<!ENTITY a \"aaaa\"><!ENTITY b \"&a;&a;\">]>{root}&b;{end}"),
        format!("<!DOCTYPE d SYSTEM \"file:///etc/passwd\">{root}{end}"),
    ];
    for input in &refused {
        assert!(Document::read(input.as_bytes()).is_err(), "accepted {:.200}", input);
    }
    assert!(Document::read(&[0xff, 0xfe, 0x3c, 0x00]).is_err());

    // Odd but complete files, then every truncation and many damaged copies of the samples.
    for input in ["", "<f:Body>x</f:Body>", "<f:Body/><f:Body/>", "<f:Header>x</f:Header>", "<f:Body><a b=\"1\"/></f:Body>"] {
        check(format!("{root}{input}{end}").as_bytes());
    }
    let fragments: [&[u8]; 14] =
        [b"<", b">", b"/", b"&", b"\"", b":", b"=", b" xmlns=\"u\"", b"<a>", b"</a>", b"&#13;", b"<!DOCTYPE x>", b"\xff", b"x"];
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |n: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % n as u64) as usize
    };
    for sample in [BASELINE.as_bytes(), PROPOSAL.as_bytes()] {
        for cut in 0..sample.len() {
            check(&sample[..cut]);
        }
        for _ in 0..4000 {
            let mut damaged = sample.to_vec();
            for _ in 0..1 + random(3) {
                let at = random(damaged.len());
                let to = (at + random(12)).min(damaged.len());
                let new = if random(4) == 0 { &b""[..] } else { fragments[random(fragments.len())] };
                damaged.splice(at..to, new.iter().copied());
            }
            check(&damaged);
        }
    }
}

#[test]
fn idx_change_finds_its_item_by_identifier() {
    // As in the examples of the guidelines, the change describes the identifiers it names, so they
    // are not equal to the item's.
    let sample = PROPOSAL.replace("<NewItem>", "<NewItem><f:Description>The changed version</f:Description>");
    assert_ne!(sample, PROPOSAL);
    let proposal = round_trips(&sample);
    let item = proposal.items().next().unwrap().identifier.as_ref().unwrap();
    let change = &proposal.instructions[0].changes[0].changes[0];
    let (new, old) = (change.new_item.as_ref().unwrap(), change.predecessor_item.as_ref().unwrap());
    assert_ne!(new, item);
    assert!(new.same_as(item));
    // The predecessor differs in its sequence only.
    assert!(!old.same_as(item));
}
