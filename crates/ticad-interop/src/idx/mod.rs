//! IDX, the ProSTEP EDMD exchange files between PCB and mechanical CAD (ARCH_MCAD_001): typed
//! documents with a reader and a deterministic writer. Mapping to board objects is not done here.
//!
//! Every typed object keeps what it does not model (attributes, child elements and the order of
//! the children) in its [`Raw`] part, so reading and writing a file loses no element. Numbers stay
//! as the text in the file, so writing does not change them.

pub mod xml;

use std::collections::{HashMap, VecDeque};

pub use xml::{Element, IdxError, Namespace};

/// The part of an element that the typed structures do not model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Raw {
    /// Attributes other than `id`, such as `xsi:type`.
    pub attributes: Vec<(String, String)>,
    /// Child elements without a typed field.
    pub extra: Vec<Element>,
    /// Child names in the order read, which the writer follows.
    layout: Vec<String>,
}

impl Raw {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// The type name from `xsi:type` without prefix and `EDMD`, e.g. `CartesianPoint`.
    fn type_name(&self) -> Option<&str> {
        self.attribute("xsi:type").map(short_name)
    }
}

fn short_name(name: &str) -> &str {
    let local = name.rsplit(':').next().unwrap_or(name);
    local.strip_prefix("EDMD").unwrap_or(local)
}

/// A structure read from and written to one element.
trait Node: Default {
    fn read(&mut self, fields: &mut Fields);
    fn write(&self, out: &mut Out);
    fn raw(&self) -> &Raw;
    fn raw_mut(&mut self) -> &mut Raw;
}

/// The children of an element while typed fields are taken out of it.
struct Fields {
    name: String,
    raw: Raw,
    children: Vec<Option<Element>>,
    by_name: HashMap<String, Vec<usize>>,
}

fn is_plain(e: &Element) -> bool {
    e.attributes.is_empty() && e.children.is_empty()
}

/// The text of `<x><property:Value>text</property:Value></x>`.
fn is_measure(e: &Element) -> bool {
    e.attributes.is_empty()
        && matches!(e.children.as_slice(), [v] if v.name == "property:Value" && is_plain(v))
}

impl Fields {
    fn new(element: Element) -> Fields {
        let mut raw = Raw { attributes: element.attributes, ..Raw::default() };
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, child) in element.children.iter().enumerate() {
            by_name.entry(child.name.clone()).or_default().push(i);
            raw.layout.push(child.name.clone());
        }
        Fields { name: element.name, raw, by_name, children: element.children.into_iter().map(Some).collect() }
    }

    fn id(&mut self) -> Option<String> {
        self.attribute("id")
    }

    fn attribute(&mut self, name: &str) -> Option<String> {
        let at = self.raw.attributes.iter().position(|(n, _)| n == name)?;
        Some(self.raw.attributes.remove(at).1)
    }

    /// Take the first child called `name` if `fits` accepts it.
    fn take(&mut self, name: &str, fits: impl Fn(&Element) -> bool) -> Option<Element> {
        let at = *self.by_name.get(name)?.first()?;
        if !self.children[at].as_ref().is_some_and(fits) {
            return None;
        }
        self.children[at].take()
    }

    /// Take every child called `name`, or none if `fits` refuses one of them.
    fn take_all(&mut self, name: &str, fits: impl Fn(&Element) -> bool) -> Vec<Element> {
        let at = self.by_name.get(name).map(Vec::as_slice).unwrap_or_default();
        if !at.iter().all(|&i| self.children[i].as_ref().is_some_and(&fits)) {
            return Vec::new();
        }
        at.iter().filter_map(|&i| self.children[i].take()).collect()
    }

    fn text(&mut self, name: &str) -> Option<String> {
        self.take(name, is_plain).map(|e| e.text)
    }

    fn texts(&mut self, name: &str) -> Vec<String> {
        self.take_all(name, is_plain).into_iter().map(|e| e.text).collect()
    }

    fn measure(&mut self, name: &str) -> Option<Number> {
        self.take(name, is_measure).and_then(|mut e| e.children.pop()).map(|v| Number(v.text))
    }

    fn node<T: Node>(&mut self, name: &str) -> Option<T> {
        self.take(name, |e| e.text.is_empty()).map(read_node)
    }

    fn nodes<T: Node>(&mut self, name: &str) -> Vec<T> {
        self.take_all(name, |e| e.text.is_empty()).into_iter().map(read_node).collect()
    }

    fn finish(mut self) -> Raw {
        self.raw.extra = self.children.into_iter().flatten().collect();
        self.raw
    }
}

fn read_node<T: Node>(element: Element) -> T {
    let mut fields = Fields::new(element);
    let mut node = T::default();
    node.read(&mut fields);
    *node.raw_mut() = fields.finish();
    node
}

/// Children in the order the schema lists the typed fields.
#[derive(Default)]
struct Out {
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
}

impl Out {
    fn id(&mut self, id: &Option<String>) {
        self.attribute("id", id);
    }

    fn attribute(&mut self, name: &str, value: &Option<String>) {
        if let Some(v) = value {
            self.attributes.push((name.into(), v.clone()));
        }
    }

    fn text(&mut self, name: &str, value: &Option<String>) {
        self.children.extend(value.iter().map(|v| Element::leaf(name, v.clone())));
    }

    fn texts(&mut self, name: &str, values: &[String]) {
        self.children.extend(values.iter().map(|v| Element::leaf(name, v.clone())));
    }

    fn measure(&mut self, name: &str, value: &Option<Number>) {
        if let Some(v) = value {
            let mut e = Element::new(name);
            e.children.push(Element::leaf("property:Value", v.0.clone()));
            self.children.push(e);
        }
    }

    fn node<T: Node>(&mut self, name: &str, value: &Option<T>) {
        self.children.extend(value.iter().map(|v| write_node(name, v)));
    }

    fn nodes<T: Node>(&mut self, name: &str, values: &[T]) {
        self.children.extend(values.iter().map(|v| write_node(name, v)));
    }
}

/// Put `children` in the order of `layout`. A child the layout does not name, such as a field set
/// after reading, goes after the one before it in `children`.
fn arrange(children: Vec<Element>, layout: &[String]) -> Vec<Element> {
    let mut places: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (i, name) in layout.iter().enumerate() {
        places.entry(name).or_default().push_back(i);
    }
    let mut last = None;
    let mut keyed: Vec<_> = children
        .into_iter()
        .map(|child| {
            let place = places.get_mut(child.name.as_str()).and_then(VecDeque::pop_front);
            let added = place.is_none();
            last = place.or(last);
            ((last, added), child)
        })
        .collect();
    keyed.sort_by_key(|(key, _)| *key);
    keyed.into_iter().map(|(_, child)| child).collect()
}

fn write_node<T: Node>(name: &str, node: &T) -> Element {
    let mut out = Out::default();
    node.write(&mut out);
    let raw = node.raw();
    out.attributes.extend(raw.attributes.iter().cloned());
    out.children.extend(raw.extra.iter().cloned());
    let children = arrange(out.children, &raw.layout);
    Element { name: name.into(), attributes: out.attributes, children, text: String::new() }
}

/// A number as written in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Number(pub String);

impl Number {
    /// The value, if the text is a finite number.
    pub fn value(&self) -> Option<f64> {
        self.0.trim().parse().ok().filter(|v: &f64| v.is_finite())
    }
}

/// A structure whose typed fields are each read and written by one [`Fields`] and [`Out`] method.
macro_rules! node {
    ($(#[$doc:meta])* $name:ident { $($(#[$fdoc:meta])* $field:ident: $ty:ty = $how:ident($xml:literal),)* }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Default, PartialEq, Eq)]
        pub struct $name {
            $($(#[$fdoc])* pub $field: $ty,)*
            pub raw: Raw,
        }

        impl Node for $name {
            fn read(&mut self, fields: &mut Fields) {
                $(self.$field = fields.$how($xml);)*
            }
            fn write(&self, out: &mut Out) {
                $(out.$how($xml, &self.$field);)*
            }
            fn raw(&self) -> &Raw {
                &self.raw
            }
            fn raw_mut(&mut self) -> &mut Raw {
                &mut self.raw
            }
        }
    };
}

node! {
    Header {
        description: Option<String> = text("foundation:Description"),
        creator_name: Option<String> = text("foundation:CreatorName"),
        creator_company: Option<String> = text("foundation:CreatorCompany"),
        creator_system: Option<String> = text("foundation:CreatorSystem"),
        post_processor: Option<String> = text("foundation:PostProcessor"),
        global_unit_length: Option<String> = text("foundation:GlobalUnitLength"),
        creation_date_time: Option<String> = text("foundation:CreationDateTime"),
        modified_date_time: Option<String> = text("foundation:ModifiedDateTime"),
    }
}

node! {
    /// The identifier that names an item across the messages of an exchange.
    Identifier {
        system_scope: Option<String> = text("foundation:SystemScope"),
        number: Option<String> = text("foundation:Number"),
        version: Option<String> = text("foundation:Version"),
        revision: Option<String> = text("foundation:Revision"),
        sequence: Option<String> = text("foundation:Sequence"),
    }
}

node! {
    PackageName {
        system_scope: Option<String> = text("foundation:SystemScope"),
        object_name: Option<String> = text("foundation:ObjectName"),
    }
}

node! {
    /// The placement of an item instance: a 2D matrix and a translation.
    Transformation {
        transformation_type: Option<String> = text("pdm:TransformationType"),
        xx: Option<String> = text("pdm:xx"),
        xy: Option<String> = text("pdm:xy"),
        yx: Option<String> = text("pdm:yx"),
        yy: Option<String> = text("pdm:yy"),
        tx: Option<Number> = measure("pdm:tx"),
        ty: Option<Number> = measure("pdm:ty"),
    }
}

node! {
    ItemInstance {
        id: Option<String> = attribute("id"),
        name: Option<String> = text("pdm:InstanceName"),
        /// The `id` of the item placed.
        item: Option<String> = text("pdm:Item"),
        transformation: Option<Transformation> = node("pdm:Transformation"),
    }
}

node! {
    Item {
        id: Option<String> = attribute("id"),
        geometry_type: Option<String> = attribute("geometryType"),
        name: Option<String> = text("foundation:Name"),
        item_type: Option<String> = text("pdm:ItemType"),
        identifier: Option<Identifier> = node("pdm:Identifier"),
        package_name: Option<PackageName> = node("pdm:PackageName"),
        instances: Vec<ItemInstance> = nodes("pdm:ItemInstance"),
        /// The `id`s of the features that give the item its shape.
        shapes: Vec<String> = texts("pdm:Shape"),
    }
}

node! {
    CartesianPoint {
        id: Option<String> = attribute("id"),
        x: Option<Number> = measure("d2:X"),
        y: Option<Number> = measure("d2:Y"),
    }
}

node! {
    PolyLine {
        id: Option<String> = attribute("id"),
        points: Vec<String> = texts("d2:Point"),
    }
}

node! {
    CircleCenter {
        id: Option<String> = attribute("id"),
        center: Option<String> = text("d2:CenterPoint"),
        diameter: Option<Number> = measure("d2:Diameter"),
    }
}

node! {
    Arc3Point {
        id: Option<String> = attribute("id"),
        start: Option<String> = text("d2:StartPoint"),
        mid: Option<String> = text("d2:MidPoint"),
        end: Option<String> = text("d2:EndPoint"),
    }
}

node! {
    CompositeCurve {
        id: Option<String> = attribute("id"),
        curves: Vec<String> = texts("d2:Curve"),
    }
}

node! {
    /// Curves with a height range.
    CurveSet {
        id: Option<String> = attribute("id"),
        shape_description_type: Option<String> = text("pdm:ShapeDescriptionType"),
        lower_bound: Option<Number> = measure("d2:LowerBound"),
        upper_bound: Option<Number> = measure("d2:UpperBound"),
        curves: Vec<String> = texts("d2:DetailedGeometricModelElement"),
    }
}

node! {
    ShapeElement {
        id: Option<String> = attribute("id"),
        element_type: Option<String> = text("pdm:ShapeElementType"),
        inverted: Option<String> = text("pdm:Inverted"),
        defining_shape: Option<String> = text("pdm:DefiningShape"),
    }
}

/// What a [`Feature`] is, from its element name or `xsi:type`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FeatureKind {
    #[default]
    Stratum,
    InterStratumFeature,
    KeepOut,
    KeepIn,
    AssemblyComponent,
    Bend,
}

impl FeatureKind {
    fn from_name(name: &str) -> Option<FeatureKind> {
        Some(match name {
            "Stratum" => FeatureKind::Stratum,
            "InterStratumFeature" => FeatureKind::InterStratumFeature,
            "KeepOut" => FeatureKind::KeepOut,
            "KeepIn" => FeatureKind::KeepIn,
            "AssemblyComponent" => FeatureKind::AssemblyComponent,
            "Bend" => FeatureKind::Bend,
            _ => return None,
        })
    }

    /// The element that says which sort of feature of this kind it is.
    fn purpose_name(self) -> &'static str {
        match self {
            FeatureKind::Stratum => "pdm:StratumType",
            FeatureKind::InterStratumFeature => "pdm:InterStratumFeatureType",
            FeatureKind::KeepOut | FeatureKind::KeepIn => "pdm:Purpose",
            FeatureKind::AssemblyComponent => "pdm:AssemblyComponentType",
            FeatureKind::Bend => "pdm:BendType",
        }
    }
}

/// A stratum, inter-stratum feature, keep-out, keep-in, component or bend.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feature {
    pub kind: FeatureKind,
    pub id: Option<String>,
    pub purpose: Option<String>,
    /// The `id`s of its shape elements.
    pub shape_elements: Vec<String>,
    pub raw: Raw,
}

impl Node for Feature {
    fn read(&mut self, fields: &mut Fields) {
        let kind = fields.raw.type_name().and_then(FeatureKind::from_name);
        self.kind = kind.or_else(|| FeatureKind::from_name(short_name(&fields.name))).unwrap_or_default();
        self.id = fields.id();
        self.purpose = fields.text(self.kind.purpose_name());
        self.shape_elements = fields.texts("pdm:ShapeElement");
    }
    fn write(&self, out: &mut Out) {
        out.id(&self.id);
        out.text(self.kind.purpose_name(), &self.purpose);
        out.texts("pdm:ShapeElement", &self.shape_elements);
    }
    fn raw(&self) -> &Raw {
        &self.raw
    }
    fn raw_mut(&mut self) -> &mut Raw {
        &mut self.raw
    }
}

/// The body objects of a document. Each is paired with its element name in [`BodyObject`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Object {
    Point(CartesianPoint),
    PolyLine(PolyLine),
    Circle(CircleCenter),
    Arc(Arc3Point),
    CompositeCurve(CompositeCurve),
    CurveSet(CurveSet),
    ShapeElement(ShapeElement),
    Feature(Feature),
    Item(Box<Item>),
    /// A type without a typed structure, kept as read.
    Other(Element),
}

/// One child of the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyObject {
    /// The element name, such as `foundation:Item`.
    pub tag: String,
    pub object: Object,
}

impl BodyObject {
    fn read(element: Element) -> BodyObject {
        let tag = element.name.clone();
        let type_name = element.attribute("xsi:type").map_or_else(|| short_name(&tag), short_name);
        let object = match type_name {
            _ if !element.text.is_empty() => Object::Other(element),
            "CartesianPoint" => Object::Point(read_node(element)),
            "PolyLine" => Object::PolyLine(read_node(element)),
            "CircleCenter" => Object::Circle(read_node(element)),
            "Arc3Point" => Object::Arc(read_node(element)),
            "CompositeCurve" => Object::CompositeCurve(read_node(element)),
            "CurveSet2d" => Object::CurveSet(read_node(element)),
            "ShapeElement" => Object::ShapeElement(read_node(element)),
            "Item" | "ItemSingle" | "ItemAssembly" => Object::Item(Box::new(read_node(element))),
            name if FeatureKind::from_name(name).is_some() => Object::Feature(read_node(element)),
            _ => Object::Other(element),
        };
        BodyObject { tag, object }
    }

    fn write(&self) -> Element {
        let tag = &self.tag;
        match &self.object {
            Object::Point(o) => write_node(tag, o),
            Object::PolyLine(o) => write_node(tag, o),
            Object::Circle(o) => write_node(tag, o),
            Object::Arc(o) => write_node(tag, o),
            Object::CompositeCurve(o) => write_node(tag, o),
            Object::CurveSet(o) => write_node(tag, o),
            Object::ShapeElement(o) => write_node(tag, o),
            Object::Feature(o) => write_node(tag, o),
            Object::Item(o) => write_node(tag, o.as_ref()),
            Object::Other(e) => e.clone(),
        }
    }

    pub fn id(&self) -> Option<&str> {
        match &self.object {
            Object::Point(o) => o.id.as_deref(),
            Object::PolyLine(o) => o.id.as_deref(),
            Object::Circle(o) => o.id.as_deref(),
            Object::Arc(o) => o.id.as_deref(),
            Object::CompositeCurve(o) => o.id.as_deref(),
            Object::CurveSet(o) => o.id.as_deref(),
            Object::ShapeElement(o) => o.id.as_deref(),
            Object::Feature(o) => o.id.as_deref(),
            Object::Item(o) => o.id.as_deref(),
            Object::Other(e) => e.attribute("id"),
        }
    }
}

node! {
    /// One entry of a change proposal or a response.
    Change {
        id: Option<String> = attribute("id"),
        /// The `id` of the item as it is proposed.
        new_item: Option<String> = text("computational:NewItem"),
        /// The `id` of the item it replaces.
        previous_item: Option<String> = text("computational:PreviousItem"),
        deleted_instance: Option<Identifier> = node("computational:DeletedInstanceName"),
        /// In a response, whether the change was accepted.
        accept: Option<String> = text("computational:Accept"),
    }
}

node! {
    Changes {
        changes: Vec<Change> = nodes("computational:Change"),
    }
}

node! {
    ProcessInstruction {
        id: Option<String> = attribute("id"),
        changes: Option<Changes> = node("computational:Changes"),
    }
}

/// The sort of message, from the type of its process instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageKind {
    Baseline,
    ChangeProposal,
    Response,
    Clearance,
    /// Another instruction type, by its `xsi:type` without prefix.
    Unknown(String),
}

impl ProcessInstruction {
    pub fn kind(&self) -> MessageKind {
        let name = self.raw.type_name().unwrap_or_default();
        match name {
            "ProcessInstructionSendInformation" => MessageKind::Baseline,
            "ProcessInstructionSendChanges" => MessageKind::ChangeProposal,
            "ProcessInstructionSendResponse" => MessageKind::Response,
            "ProcessInstructionSendClearance" => MessageKind::Clearance,
            _ => MessageKind::Unknown(name.to_string()),
        }
    }
}

/// What an item stands for on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemCategory {
    BoardOutline,
    Cutout,
    Hole,
    KeepOut,
    KeepIn,
    Component,
    Copper,
    BendArea,
}

fn category_of_geometry_type(name: &str) -> Option<ItemCategory> {
    Some(match name {
        "BOARD_OUTLINE" => ItemCategory::BoardOutline,
        "CUTOUT" => ItemCategory::Cutout,
        "VIA" | "HOLE_PLATED" | "HOLE_NON_PLATED" => ItemCategory::Hole,
        "COMPONENT" | "COMPONENT_MECHANICAL" => ItemCategory::Component,
        "FILLEDAREA" => ItemCategory::Copper,
        "BEND" => ItemCategory::BendArea,
        _ if name.starts_with("KEEPOUT_AREA_") => ItemCategory::KeepOut,
        _ if name.starts_with("KEEPIN_AREA_") => ItemCategory::KeepIn,
        _ => return None,
    })
}

fn category_of_feature(feature: &Feature) -> Option<ItemCategory> {
    let purpose = feature.purpose.as_deref();
    match feature.kind {
        FeatureKind::KeepOut => Some(ItemCategory::KeepOut),
        FeatureKind::KeepIn => Some(ItemCategory::KeepIn),
        FeatureKind::AssemblyComponent => Some(ItemCategory::Component),
        FeatureKind::Bend => Some(ItemCategory::BendArea),
        FeatureKind::Stratum => (purpose == Some("DesignLayerStratum")).then_some(ItemCategory::Copper),
        FeatureKind::InterStratumFeature => match purpose? {
            "Cutout" | "PlatedCutout" => Some(ItemCategory::Cutout),
            "Via" | "PlatedPassthrough" | "NonPlatedPassthrough" => Some(ItemCategory::Hole),
            _ => None,
        },
    }
}

/// An item or body object the reader cannot place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownItem {
    pub id: Option<String>,
    /// The geometry type, `xsi:type` or element name that was not recognised.
    pub type_name: String,
}

/// One IDX file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    /// Prefix and URI of each namespace, declared on the root element.
    pub namespaces: Vec<Namespace>,
    pub header: Option<Header>,
    /// The body objects in file order.
    pub objects: Vec<BodyObject>,
    pub instructions: Vec<ProcessInstruction>,
    /// The unmodelled part of the root element.
    pub raw: Raw,
    /// The unmodelled part of the body element.
    pub body_raw: Raw,
}

const ROOT: &str = "foundation:EDMDDataSet";
const HEADER: &str = "foundation:Header";
const BODY: &str = "foundation:Body";
const INSTRUCTION: &str = "foundation:ProcessInstruction";

impl Document {
    /// An empty document that declares the EDMD namespaces.
    pub fn new() -> Document {
        let edmd = |prefix: &str, name: &str| (prefix.to_string(), format!("http://www.prostep.org/EDMD/{name}"));
        Document {
            namespaces: vec![
                edmd("foundation", "Foundation"),
                edmd("pdm", "PDM"),
                edmd("d2", "2D"),
                edmd("property", "Property"),
                edmd("computational", "Computational"),
                ("xsi".into(), "http://www.w3.org/2001/XMLSchema-instance".into()),
            ],
            ..Document::default()
        }
    }

    /// Read an IDX file. Any input gives a document or an error.
    pub fn read(input: &[u8]) -> Result<Document, IdxError> {
        let (namespaces, root) = xml::parse(input)?;
        if root.name != ROOT {
            return Err(IdxError { line: 1, message: format!("{} is not an EDMD data set", root.name) });
        }
        if !root.text.trim().is_empty() {
            return Err(IdxError { line: 1, message: "text in place of the data set".into() });
        }
        let mut fields = Fields::new(root);
        let header = fields.node("foundation:Header");
        let mut body_raw = Raw::default();
        let mut objects = Vec::new();
        if let Some(body) = fields.take(BODY, |e| e.text.is_empty()) {
            body_raw.attributes = body.attributes;
            objects = body.children.into_iter().map(BodyObject::read).collect();
        }
        let instructions = fields.nodes(INSTRUCTION);
        Ok(Document { namespaces, header, objects, instructions, raw: fields.finish(), body_raw })
    }

    /// Write the file. Equal documents give equal bytes.
    pub fn write(&self) -> Vec<u8> {
        let mut out = Out::default();
        out.node(HEADER, &self.header);
        // A body read from the file stays, even with nothing in it.
        if !self.objects.is_empty() || self.raw.layout.iter().any(|n| n == BODY) {
            let mut body = Element::new(BODY);
            body.attributes = self.body_raw.attributes.clone();
            body.children = self.objects.iter().map(BodyObject::write).collect();
            // A second body, or one holding text, is among the unmodelled elements.
            if !body.children.is_empty() || !self.raw.extra.iter().any(|e| e.name == BODY) {
                out.children.push(body);
            }
        }
        out.nodes(INSTRUCTION, &self.instructions);
        out.children.extend(self.raw.extra.iter().cloned());
        let root = Element {
            name: ROOT.into(),
            attributes: self.raw.attributes.clone(),
            children: arrange(out.children, &self.raw.layout),
            text: String::new(),
        };
        xml::write(&self.namespaces, &root)
    }

    /// The sort of message, from the first process instruction.
    pub fn kind(&self) -> Option<MessageKind> {
        self.instructions.first().map(ProcessInstruction::kind)
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.objects.iter().filter_map(|o| match &o.object {
            Object::Item(item) => Some(&**item),
            _ => None,
        })
    }

    fn by_id(&self) -> HashMap<&str, &Object> {
        self.objects.iter().filter_map(|o| Some((o.id()?, &o.object))).collect()
    }

    /// The category of every item, in file order. `None` is an item of an unknown type.
    pub fn item_categories(&self) -> Vec<(&Item, Option<ItemCategory>)> {
        let by_id = self.by_id();
        let from_shapes = |item: &Item| {
            item.shapes.iter().find_map(|id| match by_id.get(id.as_str()) {
                Some(Object::Feature(f)) => category_of_feature(f),
                _ => None,
            })
        };
        // A geometry type decides; without one the item's features do, and an assembly takes
        // the category of what it places.
        let own = |item: &Item| match &item.geometry_type {
            Some(name) => category_of_geometry_type(name),
            None => from_shapes(item),
        };
        self.items()
            .map(|item| {
                let category = own(item).or_else(|| {
                    if item.geometry_type.is_some() || !item.shapes.is_empty() {
                        return None;
                    }
                    item.instances.iter().find_map(|i| match by_id.get(i.item.as_deref()?) {
                        Some(Object::Item(placed)) => own(placed),
                        _ => None,
                    })
                });
                (item, category)
            })
            .collect()
    }

    /// The items and body objects whose type is not known. They are kept and written back.
    pub fn unknown_items(&self) -> Vec<UnknownItem> {
        let others = self.objects.iter().filter_map(|o| match &o.object {
            Object::Other(e) => Some(UnknownItem {
                id: e.attribute("id").map(str::to_string),
                type_name: e.attribute("xsi:type").unwrap_or(&e.name).to_string(),
            }),
            _ => None,
        });
        let items = self.item_categories().into_iter().filter(|(_, c)| c.is_none()).map(|(item, _)| UnknownItem {
            id: item.id.clone(),
            type_name: item
                .geometry_type
                .as_deref()
                .or(item.raw.attribute("xsi:type"))
                .unwrap_or("Item")
                .to_string(),
        });
        others.chain(items).collect()
    }
}
