//! IDX (EDMD) reading and writing. The sample files are written by hand: the ProSTEP examples
//! are not freely downloadable.

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use ticad_interop::idx::{Document, ItemCategory, MessageKind, Object};

const BASELINE: &str = include_str!("fixtures/idx/baseline.idx");
const PROPOSAL: &str = include_str!("fixtures/idx/proposal.idx");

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

#[test]
fn idx_xml_round_trip_baseline_and_proposal() {
    for sample in [BASELINE, PROPOSAL] {
        let document = read(sample);
        let written = document.write();
        let text = std::str::from_utf8(&written).unwrap();
        assert_eq!(canonical(sample), canonical(text), "{text}");
        let again = Document::read(&written).unwrap();
        assert_eq!(again, document);
        assert_eq!(again.write(), written);
    }

    let baseline = read(BASELINE);
    assert_eq!(baseline.kind(), Some(MessageKind::Baseline));
    assert_eq!(baseline.header.as_ref().unwrap().global_unit_length.as_deref(), Some("UNIT_MM"));
    let categories: Vec<_> = baseline.item_categories().into_iter().map(|(_, c)| c).collect();
    assert_eq!(
        categories,
        [
            Some(ItemCategory::KeepOut),
            Some(ItemCategory::BoardOutline),
            Some(ItemCategory::Component),
            Some(ItemCategory::Component)
        ]
    );
    let board = baseline.items().nth(1).unwrap();
    let id = board.identifier.as_ref().unwrap();
    assert_eq!((id.system_scope.as_deref(), id.number.as_deref()), (Some("ECAD"), Some("7f3a")));
    let placed = &baseline.items().nth(3).unwrap().instances[0];
    assert_eq!(placed.transformation.as_ref().unwrap().tx.as_ref().unwrap().value(), Some(12.7));
    let curves = baseline.objects.iter().find_map(|o| match &o.object {
        Object::CurveSet(c) => Some(c),
        _ => None,
    });
    assert_eq!(curves.unwrap().curves, ["L1"]);
    assert!(baseline.unknown_items().is_empty(), "{:?}", baseline.unknown_items());

    let proposal = read(PROPOSAL);
    assert_eq!(proposal.kind(), Some(MessageKind::ChangeProposal));
    let changes = &proposal.instructions[0].changes.as_ref().unwrap().changes;
    assert_eq!((changes[0].new_item.as_deref(), changes[0].previous_item.as_deref()), (Some("I10"), Some("I2")));
    assert_eq!(changes[1].deleted_instance.as_ref().unwrap().number.as_deref(), Some("J1"));
    assert_eq!(proposal.items().next().unwrap().shapes, ["K1", "K2"]);
}

#[test]
fn idx_edited_and_new_documents_are_written() {
    let mut document = read(BASELINE);
    let Object::Point(point) = &mut document.objects[0].object else { panic!() };
    point.x = Some(ticad_interop::idx::Number("4".into()));
    let header = document.header.as_mut().unwrap();
    header.creator_company = Some("Example".into());
    let written = document.write();
    assert_eq!(Document::read(&written).unwrap().header.unwrap().creator_company.as_deref(), Some("Example"));
    // A field set after reading goes where the schema order puts it.
    let text = String::from_utf8(written).unwrap();
    let at = |s: &str| text.find(s).unwrap();
    assert!(at("CreatorName") < at("CreatorCompany") && at("CreatorCompany") < at("CreatorSystem"));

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
        .replace("geometryType=\"BOARD_OUTLINE\"", "geometryType=\"HEATSINK_ZONE\"")
        .replace(
            "  </foundation:Body>",
            "<foundation:Widget id=\"W1\" xsi:type=\"pdm:EDMDWidget\"><pdm:Size>2</pdm:Size></foundation:Widget></foundation:Body>",
        );
    let document = read(&sample);
    let unknown: Vec<_> = document.unknown_items().into_iter().map(|u| (u.id.unwrap(), u.type_name)).collect();
    assert_eq!(
        unknown,
        [("W1".to_string(), "pdm:EDMDWidget".to_string()), ("I1".to_string(), "HEATSINK_ZONE".to_string())]
    );
    let written = document.write();
    assert_eq!(canonical(&sample), canonical(std::str::from_utf8(&written).unwrap()));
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
    let root = "<f:EDMDDataSet xmlns:f=\"http://www.prostep.org/EDMD/Foundation\">";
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
        format!("{root}{}{}{end}", "<f:a>".repeat(100_000), "</f:a>".repeat(100_000)),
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
