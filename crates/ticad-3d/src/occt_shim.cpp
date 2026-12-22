// C interface over the parts of OpenCASCADE that occt.rs uses. No exception leaves a function:
// a failure returns null or 0 and leaves a message in `err` (at least 512 bytes).

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <exception>
#include <stdexcept>
#include <vector>

#include <APIHeaderSection_MakeHeader.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakePolygon.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepBuilderAPI_Sewing.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepGProp.hxx>
#include <BRepLib.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepTools.hxx>
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <GProp_GProps.hxx>
#include <IGESControl_Reader.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <Message_PrinterOStream.hxx>
#include <Poly_Triangulation.hxx>
#include <STEPControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <Standard_Failure.hxx>
#include <StepData_StepModel.hxx>
#include <TCollection_HAsciiString.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Compound.hxx>

struct TkShape {
    TopoDS_Shape shape;
};

struct TkArrays {
    double* positions;
    size_t n_positions;
    uint32_t* triangles;
    size_t n_triangles;
};

namespace {

const size_t ERR_LEN = 512;

// The kernel prints progress to standard output, which belongs to the program's own protocols.
void quiet() {
    static const bool done = [] {
        Message::DefaultMessenger()->RemovePrinters(STANDARD_TYPE(Message_PrinterOStream));
        return true;
    }();
    (void)done;
}

template <class F>
bool guarded(char* err, F f) {
    try {
        quiet();
        f();
        return true;
    } catch (const Standard_Failure& e) {
        const char* text = e.GetMessageString();
        std::snprintf(err, ERR_LEN, "%s %s", e.DynamicType()->Name(), text ? text : "");
    } catch (const std::exception& e) {
        std::snprintf(err, ERR_LEN, "%s", e.what());
    } catch (...) {
        std::snprintf(err, ERR_LEN, "unknown kernel failure");
    }
    return false;
}

void require(bool ok, const char* what) {
    if (!ok) throw std::runtime_error(what);
}

// IGES files usually hold loose faces: join them into closed bodies where they close. Open
// shells and single faces beside those bodies are kept as they are.
TopoDS_Shape solids_from_faces(const TopoDS_Shape& shape) {
    if (TopExp_Explorer(shape, TopAbs_SOLID).More()) return shape;
    BRepBuilderAPI_Sewing sewing;
    sewing.Add(shape);
    sewing.Perform();
    const TopoDS_Shape sewn = sewing.SewedShape();
    if (sewn.IsNull()) return shape;
    TopoDS_Compound bodies;
    BRep_Builder builder;
    builder.MakeCompound(bodies);
    bool any = false;
    for (TopExp_Explorer it(sewn, TopAbs_SHELL); it.More(); it.Next()) {
        const TopoDS_Shell shell = TopoDS::Shell(it.Current());
        if (BRep_Tool::IsClosed(shell)) {
            TopoDS_Solid solid = BRepBuilderAPI_MakeSolid(shell).Solid();
            BRepLib::OrientClosedSolid(solid);
            builder.Add(bodies, solid);
            any = true;
        } else {
            builder.Add(bodies, shell);
        }
    }
    for (TopExp_Explorer it(sewn, TopAbs_FACE, TopAbs_SHELL); it.More(); it.Next()) {
        builder.Add(bodies, it.Current());
    }
    return any ? TopoDS_Shape(bodies) : sewn;
}

template <class Reader>
TopoDS_Shape read_with(const char* path) {
    Reader reader;
    require(reader.ReadFile(path) == IFSelect_RetDone, "not a readable model file");
    reader.TransferRoots();
    require(reader.NbShapes() > 0, "the file holds no shape");
    const TopoDS_Shape shape = reader.OneShape();
    require(!shape.IsNull() && TopExp_Explorer(shape, TopAbs_FACE).More(),
            "the file holds no surface");
    return shape;
}

void put_bounds(const TopoDS_Shape& shape, double* out) {
    Bnd_Box box;
    BRepBndLib::AddOptimal(shape, box, Standard_False, Standard_False);
    require(!box.IsVoid(), "the shape has no extent");
    box.SetGap(0.0);
    box.Get(out[0], out[1], out[2], out[3], out[4], out[5]);
}

}  // namespace

extern "C" {

TkShape* tk_read(const char* path, int iges, char* err) {
    TkShape* out = nullptr;
    guarded(err, [&] {
        const TopoDS_Shape shape = iges ? solids_from_faces(read_with<IGESControl_Reader>(path))
                                        : read_with<STEPControl_Reader>(path);
        out = new TkShape{shape};
    });
    return out;
}

void tk_free(TkShape* shape) { delete shape; }

TkShape* tk_extrude(const double* points, const size_t* ring_lengths, size_t n_rings, double z0,
                    double height, char* err) {
    TkShape* out = nullptr;
    guarded(err, [&] {
        std::vector<TopoDS_Wire> wires;
        for (size_t r = 0; r < n_rings; ++r) {
            BRepBuilderAPI_MakePolygon polygon;
            for (size_t i = 0; i < ring_lengths[r]; ++i, points += 2) {
                polygon.Add(gp_Pnt(points[0], points[1], z0));
            }
            polygon.Close();
            require(polygon.IsDone(), "a ring is degenerate");
            wires.push_back(polygon.Wire());
        }
        BRepBuilderAPI_MakeFace face(wires.at(0), Standard_True);
        for (size_t r = 1; r < wires.size(); ++r) face.Add(wires[r]);
        require(face.IsDone(), "the rings do not bound a face");
        const TopoDS_Shape prism =
            BRepPrimAPI_MakePrism(face.Face(), gp_Vec(0.0, 0.0, height)).Shape();
        require(BRepCheck_Analyzer(prism).IsValid(),
                "the rings cross each other or themselves, or a hole is outside the outline");
        out = new TkShape{prism};
    });
    return out;
}

TkShape* tk_boolean(const TkShape* a, const TkShape* b, int op, char* err) {
    TkShape* out = nullptr;
    guarded(err, [&] {
        auto run = [&](auto&& operation) {
            require(operation.IsDone() && !operation.HasErrors(), "boolean operation failed");
            out = new TkShape{operation.Shape()};
        };
        if (op == 0) {
            run(BRepAlgoAPI_Fuse(a->shape, b->shape));
        } else if (op == 1) {
            run(BRepAlgoAPI_Cut(a->shape, b->shape));
        } else {
            run(BRepAlgoAPI_Common(a->shape, b->shape));
        }
    });
    return out;
}

void tk_mesh_free(TkArrays* arrays) {
    std::free(arrays->positions);
    std::free(arrays->triangles);
    arrays->positions = nullptr;
    arrays->triangles = nullptr;
}

int tk_mesh(const TkShape* shape, double tolerance, TkArrays* out, char* err) {
    return guarded(err, [&] {
        // A triangulation left by a finer request would otherwise be reused.
        BRepTools::Clean(shape->shape);
        BRepMesh_IncrementalMesh mesher(shape->shape, tolerance);
        std::vector<double> positions;
        std::vector<uint32_t> triangles;
        for (TopExp_Explorer it(shape->shape, TopAbs_FACE); it.More(); it.Next()) {
            const TopoDS_Face face = TopoDS::Face(it.Current());
            TopLoc_Location location;
            const Handle(Poly_Triangulation) t = BRep_Tool::Triangulation(face, location);
            require(!t.IsNull(), "a face could not be meshed");
            const gp_Trsf transform = location.Transformation();
            const bool flip = (face.Orientation() == TopAbs_REVERSED) != transform.IsNegative();
            const size_t base = positions.size() / 3;
            require(base + t->NbNodes() <= UINT32_MAX, "too many vertices");
            for (int i = 1; i <= t->NbNodes(); ++i) {
                const gp_Pnt p = t->Node(i).Transformed(transform);
                positions.insert(positions.end(), {p.X(), p.Y(), p.Z()});
            }
            for (int i = 1; i <= t->NbTriangles(); ++i) {
                int a, b, c;
                t->Triangle(i).Get(a, b, c);
                if (flip) std::swap(b, c);
                for (int v : {a, b, c}) {
                    triangles.push_back(static_cast<uint32_t>(base + v - 1));
                }
            }
        }
        require(!triangles.empty(), "the shape has no surface to mesh");
        out->n_positions = positions.size() / 3;
        out->n_triangles = triangles.size() / 3;
        out->positions = static_cast<double*>(std::malloc(positions.size() * sizeof(double)));
        out->triangles = static_cast<uint32_t*>(std::malloc(triangles.size() * sizeof(uint32_t)));
        if (!out->positions || !out->triangles) {
            tk_mesh_free(out);
            require(false, "out of memory");
        }
        std::copy(positions.begin(), positions.end(), out->positions);
        std::copy(triangles.begin(), triangles.end(), out->triangles);
    });
}

int tk_bounds(const TkShape* shape, double* out, char* err) {
    return guarded(err, [&] { put_bounds(shape->shape, out); });
}

int tk_volume(const TkShape* shape, double* out, char* err) {
    return guarded(err, [&] {
        *out = 0.0;
        for (TopExp_Explorer it(shape->shape, TopAbs_SOLID); it.More(); it.Next()) {
            GProp_GProps props;
            BRepGProp::VolumeProperties(it.Current(), props);
            *out += std::fabs(props.Mass());
        }
    });
}

int tk_face_count(const TkShape* shape, size_t* out, char* err) {
    return guarded(err, [&] {
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, faces);
        *out = faces.Extent();
    });
}

// Ten values per face: area, centroid, then the bounds.
int tk_faces(const TkShape* shape, double* out, size_t n, char* err) {
    return guarded(err, [&] {
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, faces);
        require(static_cast<size_t>(faces.Extent()) == n, "the face count changed");
        for (int i = 1; i <= faces.Extent(); ++i, out += 10) {
            GProp_GProps props;
            BRepGProp::SurfaceProperties(faces(i), props);
            const gp_Pnt c = props.CentreOfMass();
            out[0] = props.Mass();
            out[1] = c.X();
            out[2] = c.Y();
            out[3] = c.Z();
            put_bounds(faces(i), out + 4);
        }
    });
}

int tk_write_step(const TkShape* shape, const char* path, char* err) {
    return guarded(err, [&] {
        STEPControl_Writer writer;
        require(writer.Transfer(shape->shape, STEPControl_AsIs) == IFSelect_RetDone,
                "the shape cannot be written as STEP");
        APIHeaderSection_MakeHeader header(writer.Model());
        header.SetTimeStamp(new TCollection_HAsciiString("1970-01-01T00:00:00"));
        require(writer.Write(path) == IFSelect_RetDone, "cannot write the STEP file");
    });
}

}  // extern "C"
