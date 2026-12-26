//! IDX, the ProSTEP EDMD exchange files between PCB and mechanical CAD (ARCH_MCAD_001): typed
//! documents with a reader and a deterministic writer. Mapping to board objects is not done here.
//!
//! Element names follow the XSD files of the prostep ivip IDX 4.5 release (PSI 5). The names are
//! the same in the 3.0 to 4.0 namespaces, and a file keeps the namespaces it came with.
//!
//! Every typed object keeps what it does not model (attributes, child elements and the order of
//! the children) in its [`Raw`] part, so reading and writing a file loses no element. Numbers stay
//! as the text in the file, so writing does not change them.

pub mod xml;

use std::collections::{HashMap, HashSet, VecDeque};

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
        post_processor_version: Option<String> = text("foundation:PostProcessorVersion"),
        creator: Option<String> = text("foundation:Creator"),
        creation_date_time: Option<String> = text("foundation:CreationDateTime"),
        modified_date_time: Option<String> = text("foundation:ModifiedDateTime"),
        global_unit_length: Option<String> = text("foundation:GlobalUnitLength"),
    }
}

node! {
    /// A length or angle. The number stays as the text in the file.
    Measure {
        value: Option<String> = text("property:Value"),
        /// The `id` of the unit, where it is not the header's.
        unit: Option<String> = text("property:Unit"),
    }
}

impl Measure {
    pub fn new(value: impl Into<String>) -> Measure {
        Measure { value: Some(value.into()), ..Measure::default() }
    }

    /// The value, if the text is a finite number.
    pub fn number(&self) -> Option<f64> {
        self.value.as_deref()?.trim().parse().ok().filter(|v: &f64| v.is_finite())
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

impl Identifier {
    /// This method returns true if the five fields of the two identifiers are equal. Use it to find
    /// a change's item. The `==` operator also compares the description and name.
    pub fn same_as(&self, other: &Identifier) -> bool {
        self.system_scope == other.system_scope
            && self.number == other.number
            && self.version == other.version
            && self.revision == other.revision
            && self.sequence == other.sequence
    }
}

node! {
    /// The name of a package or an item instance.
    Name {
        system_scope: Option<String> = text("foundation:SystemScope"),
        object_name: Option<String> = text("foundation:ObjectName"),
    }
}

node! {
    /// The placement of an item instance: a matrix and a translation, in 2D or 3D.
    Transformation {
        transformation_type: Option<String> = text("pdm:TransformationType"),
        xx: Option<String> = text("pdm:xx"),
        xy: Option<String> = text("pdm:xy"),
        xz: Option<String> = text("pdm:xz"),
        yx: Option<String> = text("pdm:yx"),
        yy: Option<String> = text("pdm:yy"),
        yz: Option<String> = text("pdm:yz"),
        zx: Option<String> = text("pdm:zx"),
        zy: Option<String> = text("pdm:zy"),
        zz: Option<String> = text("pdm:zz"),
        tx: Option<Measure> = node("pdm:tx"),
        ty: Option<Measure> = node("pdm:ty"),
        tz: Option<Measure> = node("pdm:tz"),
    }
}

node! {
    ItemInstance {
        id: Option<String> = attribute("id"),
        name: Option<Name> = node("pdm:InstanceName"),
        transformation: Option<Transformation> = node("pdm:Transformation"),
        /// The `id` of the item placed.
        item: Option<String> = text("pdm:Item"),
    }
}

node! {
    Item {
        id: Option<String> = attribute("id"),
        name: Option<String> = text("foundation:Name"),
        description: Option<String> = text("foundation:Description"),
        item_type: Option<String> = text("pdm:ItemType"),
        identifier: Option<Identifier> = node("pdm:Identifier"),
        package_name: Option<Name> = node("pdm:PackageName"),
        instances: Vec<ItemInstance> = nodes("pdm:ItemInstance"),
        /// The `id`s of the features or shape elements that give the item its shape.
        shapes: Vec<String> = texts("pdm:Shape"),
        reference_name: Option<String> = text("pdm:ReferenceName"),
        /// The layer or surface the item is placed on.
        assemble_to_name: Option<String> = text("pdm:AssembleToName"),
    }
}

/// The value of a simple user property of `raw`, by its key.
fn user_property<'a>(raw: &'a Raw, key: &str) -> Option<&'a str> {
    fn child<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
        e.children.iter().find(|c| c.name == name)
    }
    raw.extra.iter().filter(|e| e.name == "foundation:UserProperty").find_map(|p| {
        let name = child(child(p, "property:Key")?, "foundation:ObjectName")?;
        (name.text.trim() == key).then_some(child(p, "property:Value")?.text.trim())
    })
}

/// A logical value such as `pdm:Accept`: text, or a `Value` child in any namespace.
fn logic(e: &Element) -> Option<bool> {
    let value = e.children.iter().find(|c| c.name == "Value" || c.name.ends_with(":Value"));
    match value.unwrap_or(e).text.trim() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

impl Item {
    /// The `GeometryType` attribute. The XSD spells it so, and the implementation guidelines
    /// `geometryType`.
    pub fn geometry_type(&self) -> Option<&str> {
        self.raw.attribute("GeometryType").or_else(|| self.raw.attribute("geometryType"))
    }

    /// In a response, whether the change to this item or one of its instances was accepted.
    pub fn accepted(&self) -> Option<bool> {
        let raws = std::iter::once(&self.raw).chain(self.instances.iter().map(|i| &i.raw));
        raws.flat_map(|r| &r.extra).filter(|e| e.name == "pdm:Accept").find_map(logic)
    }

    /// Whether this is an item of a clearance message.
    fn has_clearance_state(&self) -> bool {
        let raws = std::iter::once(&self.raw).chain(self.instances.iter().map(|i| &i.raw));
        raws.flat_map(|r| &r.extra).any(|e| e.name == "pdm:ClearanceState")
    }
}

node! {
    CartesianPoint {
        id: Option<String> = attribute("id"),
        x: Option<Measure> = node("d2:X"),
        y: Option<Measure> = node("d2:Y"),
        z: Option<Measure> = node("d2:Z"),
    }
}

node! {
    PolyLine {
        id: Option<String> = attribute("id"),
        /// The width, for a line that is not a closed polygon.
        thickness: Option<Measure> = node("d2:Thickness"),
        points: Vec<String> = texts("d2:Point"),
    }
}

node! {
    CircleCenter {
        id: Option<String> = attribute("id"),
        center: Option<String> = text("d2:Center"),
        diameter: Option<Measure> = node("d2:Diameter"),
    }
}

node! {
    /// An arc between two points.
    Arc {
        id: Option<String> = attribute("id"),
        start: Option<String> = text("d2:StartPoint"),
        end: Option<String> = text("d2:EndPoint"),
        include_angle: Option<Measure> = node("d2:IncludeAngle"),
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
        lower_bound: Option<Measure> = node("d2:LowerBound"),
        upper_bound: Option<Measure> = node("d2:UpperBound"),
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

    /// The element that says which sort of feature of this kind it is. A bend's `BendType` is a
    /// structure and stays unmodelled.
    fn purpose_name(self) -> Option<&'static str> {
        Some(match self {
            FeatureKind::Stratum => "pdm:StratumType",
            FeatureKind::InterStratumFeature => "pdm:InterStratumFeatureType",
            FeatureKind::KeepOut | FeatureKind::KeepIn => "pdm:Purpose",
            FeatureKind::AssemblyComponent => "pdm:AssemblyComponentType",
            FeatureKind::Bend => return None,
        })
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
    /// A stratum's `StratumSurfaceDesignation`.
    pub surface: Option<String>,
    pub raw: Raw,
}

impl Node for Feature {
    fn read(&mut self, fields: &mut Fields) {
        let kind = fields.raw.type_name().and_then(FeatureKind::from_name);
        self.kind = kind.or_else(|| FeatureKind::from_name(short_name(&fields.name))).unwrap_or_default();
        self.id = fields.id();
        self.shape_elements = fields.texts("pdm:ShapeElement");
        self.purpose = self.kind.purpose_name().and_then(|name| fields.text(name));
        if self.kind == FeatureKind::Stratum {
            self.surface = fields.text("pdm:StratumSurfaceDesignation");
        }
    }
    fn write(&self, out: &mut Out) {
        out.id(&self.id);
        out.texts("pdm:ShapeElement", &self.shape_elements);
        if let Some(name) = self.kind.purpose_name() {
            out.text(name, &self.purpose);
        }
        out.text("pdm:StratumSurfaceDesignation", &self.surface);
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
    Arc(Arc),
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
            "Arc" => Object::Arc(read_node(element)),
            "CompositeCurve" => Object::CompositeCurve(read_node(element)),
            "CurveSet2d" => Object::CurveSet(read_node(element)),
            "ShapeElement" => Object::ShapeElement(read_node(element)),
            "Item" => Object::Item(Box::new(read_node(element))),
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
    /// One entry of a change proposal or a response: a `Change`, or a transaction that holds
    /// several in `changes`.
    Change {
        id: Option<String> = attribute("id"),
        actor: Option<String> = text("computational:Actor"),
        /// The identifier of the item as proposed, which is in the body.
        new_item: Option<Identifier> = node("computational:NewItem"),
        /// The identifier of the item it replaces.
        predecessor_item: Option<Identifier> = node("computational:PredecessorItem"),
        deleted_instances: Vec<Name> = nodes("computational:DeletedInstanceName"),
        changes: Vec<Change> = nodes("computational:Change"),
    }
}

node! {
    ProcessInstruction {
        id: Option<String> = attribute("id"),
        actor: Option<String> = text("computational:Actor"),
        changes: Vec<Change> = nodes("computational:Changes"),
    }
}

/// The sort of message. A response and a clearance are `SendChanges` messages whose items carry
/// `pdm:Accept` or `pdm:ClearanceState`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageKind {
    Baseline,
    ChangeProposal,
    Response,
    Clearance,
    /// Another instruction type, by its `xsi:type` without prefix and `EDMD`.
    Unknown(String),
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

/// Geometry types of the XSD that are none of the categories.
const OTHER_GEOMETRY_TYPES: [&str; 9] = [
    "PLACEMENT_GROUP_AREA",
    "OTHER_OUTLINE",
    "BOARD_AREA_FLEXIBLE",
    "BOARD_AREA_RIGID",
    "BOARD_AREA_STIFFENER",
    "SOLDERMASK",
    "SILKSCREEN",
    "LAYER_",
    "PADSTACK",
];

fn category_of_geometry_type(name: &str) -> Option<ItemCategory> {
    Some(match name {
        "BOARD_OUTLINE" => ItemCategory::BoardOutline,
        "VIA" | "FILLED_VIA" => ItemCategory::Hole,
        "COMPONENT" | "COMPONENT_MECHANICAL" => ItemCategory::Component,
        "COPPER_PAD" | "COPPER_TRACE" | "COPPER_AREA" => ItemCategory::Copper,
        "BEND" => ItemCategory::BendArea,
        // The XSD and the guidelines spell the endings differently (`HOLE_NON_PLATED`,
        // `HOLE_NONPLATED`, `KEEPOUT_AREA_ROUTE`, `KEEPOUT_AREA_ROUTING`).
        _ if name.starts_with("HOLE_") => ItemCategory::Hole,
        _ if name.starts_with("KEEPOUT_AREA_") => ItemCategory::KeepOut,
        _ if name.starts_with("KEEPIN_AREA_") => ItemCategory::KeepIn,
        _ => return None,
    })
}

fn is_known_geometry_type(name: &str) -> bool {
    category_of_geometry_type(name).is_some()
        || OTHER_GEOMETRY_TYPES.iter().any(|t| *t == name || (t.ends_with('_') && name.starts_with(t)))
}

/// `on_layer` says whether the item is placed on a named layer, which tells the copper of a layer
/// from the board itself: both are design-layer strata.
fn category_of_feature(feature: &Feature, on_layer: bool) -> Option<ItemCategory> {
    let purpose = feature.purpose.as_deref().map(str::trim);
    match feature.kind {
        FeatureKind::KeepOut => Some(ItemCategory::KeepOut),
        FeatureKind::KeepIn => Some(ItemCategory::KeepIn),
        FeatureKind::AssemblyComponent => Some(ItemCategory::Component),
        FeatureKind::Bend => Some(ItemCategory::BendArea),
        FeatureKind::Stratum if purpose != Some("DesignLayerStratum") => None,
        FeatureKind::Stratum => Some(match feature.surface.as_deref().map(str::trim) {
            Some("PrimarySurface") if !on_layer => ItemCategory::BoardOutline,
            _ => ItemCategory::Copper,
        }),
        // In the guidelines a plated cut-out is a plated hole.
        FeatureKind::InterStratumFeature => match purpose? {
            "Cutout" | "MilledCutout" | "BoardCutout" | "PartiallyPlatedCutout" | "CutoutEdgeSegment"
            | "PlatedCutoutEdgeSegment" | "PhysicalConnectivityInterruptingCutout" => Some(ItemCategory::Cutout),
            "Via" | "FilledVia" | "PlatedCutout" | "PlatedPassage" | "UnsupportedPassage"
            | "PlatedInterStratumFeature" | "ComponentTerminationPassage" => Some(ItemCategory::Hole),
            "MechanicalComponent" | "CustomElectroMechanicalComponent" => Some(ItemCategory::Component),
            _ => None,
        },
    }
}

/// Whether the XSD names the feature's type, so that an item with this shape is not unknown even
/// where it is none of the categories.
fn is_known_feature(feature: &Feature) -> bool {
    let purpose = feature.purpose.as_deref().map(str::trim);
    match feature.kind {
        FeatureKind::Stratum => matches!(purpose, Some("DesignLayerStratum" | "DocumentationLayerStratum")),
        FeatureKind::InterStratumFeature => {
            purpose == Some("StratumFeatureTemplateComponent") || category_of_feature(feature, false).is_some()
        }
        _ => true,
    }
}

/// The values of the XSD's `EDMDFunctionalItemShapeType`.
const FUNCTIONAL_SHAPE_TYPES: [&str; 6] =
    ["RigidArea", "FlexibleArea", "Stiffener", "UserArea", "PlacementGroupArea", "MechanicalItem"];

/// The function a `FunctionalItemShape` states, `None` for any other body object.
fn functional_shape_type(e: &Element) -> Option<&str> {
    if short_name(e.attribute("xsi:type").unwrap_or(&e.name)) != "FunctionalItemShape" {
        return None;
    }
    let stated = e.children.iter().find(|c| short_name(&c.name) == "FunctionalItemShapeType")?;
    Some(stated.text.trim())
}

/// Body objects of the XSD that have no typed structure here.
const OTHER_BODY_TYPES: [&str; 46] = [
    "3DMasterModelType",
    "3DModel",
    "AngleProperty",
    "Annotation",
    "BSplineCurve",
    "Circle3Point",
    "Ellipse",
    "ExternalGeometricModel",
    "ExternalSource",
    "FunctionalItemShape",
    "GeneralClassification",
    "History",
    "HistoryEntry",
    "HistoryEntryAddComment",
    "HistoryEntryAddItemInstance",
    "HistoryEntryChangeAcceptance",
    "HistoryEntryChangeItemInstance",
    "HistoryEntryChangeOwnership",
    "Hyperbola",
    "ItemConstraint",
    "Line",
    "Material",
    "NonFeatureItemShape",
    "OffsetCurve",
    "Organisation",
    "Parabola",
    "Person",
    "PointOnCurveDistance",
    "PointOnCurveIntersection",
    "RoleInOrganisation",
    "RoleOnItem",
    "RoleOnItemInstance",
    "SimpleText",
    "StratumTechnology",
    "System",
    "TrimmedCurve",
    "UnitAmperage",
    "UnitCapacitance",
    "UnitLength",
    "UnitPower",
    "UnitResistance",
    "UnitSurface",
    "UnitVoltage",
    "UnitVolume",
    "UnitWeight",
    "UnitWork",
];

/// An item or body object of a type the reader does not know.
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
    /// An empty document that declares the EDMD 4.0 namespaces.
    pub fn new() -> Document {
        let edmd = |prefix: &str, name: &str| (prefix.to_string(), format!("http://www.prostep.org/ecad-mcad/edmd/4.0/{name}"));
        Document {
            namespaces: vec![
                edmd("foundation", "foundation"),
                edmd("pdm", "pdm"),
                edmd("d2", "geometry.d2"),
                edmd("property", "property"),
                edmd("computational", "computational"),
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
        let name = self.instructions.first()?.raw.type_name().unwrap_or_default();
        Some(match name {
            "ProcessInstructionSendInformation" => MessageKind::Baseline,
            "ProcessInstructionSendChanges" if self.items().any(Item::has_clearance_state) => MessageKind::Clearance,
            "ProcessInstructionSendChanges" if self.items().any(|i| i.accepted().is_some()) => MessageKind::Response,
            "ProcessInstructionSendChanges" => MessageKind::ChangeProposal,
            _ => MessageKind::Unknown(name.to_string()),
        })
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.objects.iter().filter_map(|o| match &o.object {
            Object::Item(item) => Some(&**item),
            _ => None,
        })
    }

    /// The category of every item, in file order. A geometry type decides where there is one,
    /// then a `TYPE` user property, the item's features, what an assembly places and the assembly
    /// that places the item. `None` is an item that is none of these things, such as a layer, or
    /// one of an unknown type.
    pub fn item_categories(&self) -> Vec<(&Item, Option<ItemCategory>)> {
        // References may be padded with spaces.
        let by_id: HashMap<&str, &Object> =
            self.objects.iter().filter_map(|o| Some((o.id()?.trim(), &o.object))).collect();
        let items: Vec<&Item> = self.items().collect();
        let item_at: HashMap<&str, usize> =
            items.iter().enumerate().filter_map(|(at, i)| Some((i.id.as_deref()?.trim(), at))).collect();
        let placed: Vec<Vec<usize>> = items
            .iter()
            .map(|item| {
                item.instances.iter().filter_map(|i| item_at.get(i.item.as_deref()?.trim()).copied()).collect()
            })
            .collect();
        let mut parents = vec![Vec::new(); items.len()];
        for (parent, children) in placed.iter().enumerate() {
            for &child in children {
                parents[child].push(parent);
            }
        }
        let on_layer = |item: &Item| item.assemble_to_name.as_deref().is_some_and(|n| !n.trim().is_empty());
        // What the item says without its features.
        let stated: Vec<Option<ItemCategory>> = items
            .iter()
            .map(|item| {
                if let Some(name) = item.geometry_type() {
                    return category_of_geometry_type(name);
                }
                let raws = std::iter::once(&item.raw).chain(item.instances.iter().map(|i| &i.raw));
                raws.filter_map(|r| user_property(r, "TYPE"))
                    .any(|t| t == "BOARDOUTLINE" || t == "BOARD_OUTLINE")
                    .then_some(ItemCategory::BoardOutline)
            })
            .collect();
        let own: Vec<Option<ItemCategory>> = items
            .iter()
            .enumerate()
            .map(|(at, item)| {
                if item.geometry_type().is_some() || stated[at].is_some() {
                    return stated[at];
                }
                let layer = on_layer(item) || parents[at].iter().any(|&p| on_layer(items[p]));
                item.shapes.iter().find_map(|id| match by_id.get(id.trim()) {
                    Some(Object::Feature(f)) => category_of_feature(f, layer),
                    Some(Object::Other(e)) if functional_shape_type(e) == Some("MechanicalItem") => {
                        Some(ItemCategory::Component)
                    }
                    _ => None,
                })
            })
            .collect();
        items
            .iter()
            .enumerate()
            .map(|(at, &item)| {
                let category = own[at].or_else(|| {
                    if item.geometry_type().is_some() {
                        return None;
                    }
                    // An assembly of like things is one of them; a board of layers is not.
                    let first = placed[at].first().and_then(|&c| own[c]);
                    if first.is_some() && placed[at].iter().all(|&c| own[c] == first) {
                        return first;
                    }
                    parents[at].iter().find_map(|&p| stated[p])
                });
                (item, category)
            })
            .collect()
    }

    /// The items and body objects whose type is not known: a body object that the XSD does not
    /// name, an item with an unknown geometry type, or a shaped item that has neither a category
    /// nor a feature or functional shape of a known type. All are kept and written back.
    pub fn unknown_items(&self) -> Vec<UnknownItem> {
        let others = self.objects.iter().filter_map(|o| match &o.object {
            Object::Other(e) => {
                let full = e.attribute("xsi:type").unwrap_or(&e.name);
                (!OTHER_BODY_TYPES.contains(&short_name(full)))
                    .then(|| UnknownItem { id: e.attribute("id").map(str::to_string), type_name: full.to_string() })
            }
            _ => None,
        });
        let known: HashSet<&str> = self
            .objects
            .iter()
            .filter_map(|o| match &o.object {
                Object::Feature(f) if is_known_feature(f) => Some(f.id.as_deref()?.trim()),
                Object::Other(e) if functional_shape_type(e).is_some_and(|t| FUNCTIONAL_SHAPE_TYPES.contains(&t)) => {
                    Some(e.attribute("id")?.trim())
                }
                _ => None,
            })
            .collect();
        let items = self.item_categories().into_iter().filter_map(|(item, category)| {
            let type_name = match item.geometry_type() {
                Some(name) if !is_known_geometry_type(name) => name,
                Some(_) => return None,
                None if category.is_none()
                    && !item.shapes.is_empty()
                    && !item.shapes.iter().any(|id| known.contains(id.trim())) =>
                {
                    item.raw.attribute("xsi:type").unwrap_or("Item")
                }
                None => return None,
            };
            Some(UnknownItem { id: item.id.clone(), type_name: type_name.to_string() })
        });
        others.chain(items).collect()
    }
}
