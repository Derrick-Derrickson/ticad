// ticad_bridge: headless KiCad behind a C ABI. Modelled on KiCad's own QA harness
// (qa/tests/pcbnew/test_module.cpp, qa/pcbnew_utils/board_test_utils.cpp) and the kicad-cli
// DRC job (pcbnew/pcbnew_jobs_handler.cpp).

#include "ticad_bridge.h"

#include <board.h>
#include <board_commit.h>
#include <board_design_settings.h>
#include <drc/drc_engine.h>
#include <drc/drc_item.h>
#include <footprint.h>
#include <kiplatform/app.h>
#include <pad.h>
#include <pcb_track.h>
#include <pgm_base.h>
#include <pcbnew_settings.h>
#include <settings/settings_manager.h>
#include <zone.h>
#include <zone_filler.h>
#include <connectivity/connectivity_data.h>
#include <pcb_io/kicad_sexpr/pcb_io_kicad_sexpr.h>
#include <richio.h>
#include <project.h>
#include <reporter.h>
#include <lset.h>
#include <length_delay_calculation/length_delay_calculation.h>

#include <wx/app.h>
#include <wx/filename.h>
#include <wx/init.h>

#include <cstring>
#include <memory>
#include <sstream>
#include <string>

namespace
{
struct TICAD_PGM : public PGM_BASE
{
    void MacOpenFile( const wxString& ) override {}
};

std::string esc( const wxString& s )
{
    std::string in = s.ToStdString( wxConvUTF8 );
    std::string out;
    out.reserve( in.size() + 8 );
    for( unsigned char c : in )
    {
        switch( c )
        {
        case '"': out += "\\\""; break;
        case '\\': out += "\\\\"; break;
        case '\n': out += "\\n"; break;
        case '\r': out += "\\r"; break;
        case '\t': out += "\\t"; break;
        default:
            if( c < 0x20 )
            {
                char buf[8];
                snprintf( buf, sizeof buf, "\\u%04x", c );
                out += buf;
            }
            else
                out += (char) c;
        }
    }
    return out;
}

char* dup( const std::string& s )
{
    char* p = (char*) malloc( s.size() + 1 );
    memcpy( p, s.c_str(), s.size() + 1 );
    return p;
}

bool g_init = false;
} // namespace

struct tk_board
{
    std::unique_ptr<BOARD> board;
    wxString               path;
};

extern "C" int tk_init( void )
{
    if( g_init )
        return 0;

    if( !wxGetEnv( wxT( "KICAD_CONFIG_HOME" ), nullptr ) )
    {
        // Keep ticad from touching the user's KiCad config.
        wxString dir = wxFileName::GetTempDir() + wxT( "/ticad-kicad-config" );
        wxFileName::Mkdir( dir, wxS_DIR_DEFAULT, wxPATH_MKDIR_FULL );
        wxSetEnv( wxT( "KICAD_CONFIG_HOME" ), dir );
    }

    SetPgm( new TICAD_PGM() );
    KIPLATFORM::APP::Init();
    wxApp::SetInstance( new wxAppConsole );

    int   argc = 1;
    char  arg0[] = "ticad";
    char* argv[] = { arg0, nullptr };

    if( !wxInitialize( argc, argv ) )
        return 1;

    Pgm().InitPgm( true, true, true );
    Pgm().GetSettingsManager().RegisterSettings( new PCBNEW_SETTINGS, false );
    Pgm().GetSettingsManager().Load();
    g_init = true;
    return 0;
}

extern "C" tk_board* tk_open( const char* path, char** err )
{
    if( tk_init() != 0 )
    {
        if( err )
            *err = dup( "headless KiCad init failed" );
        return nullptr;
    }

    wxFileName fn( wxString::FromUTF8( path ) );
    wxFileName pro( fn );
    pro.SetExt( wxT( "kicad_pro" ) );
    wxFileName dru( fn );
    dru.SetExt( wxT( "kicad_dru" ) );

    SETTINGS_MANAGER& mgr = Pgm().GetSettingsManager();

    if( pro.Exists() )
        mgr.LoadProject( pro.GetFullPath() );
    else
        mgr.LoadProject( wxEmptyString );

    std::unique_ptr<BOARD> brd;

    try
    {
        PCB_IO_KICAD_SEXPR io;
        brd.reset( io.LoadBoard( fn.GetFullPath(), nullptr, nullptr, nullptr ) );
    }
    catch( const IO_ERROR& ioe )
    {
        if( err )
            *err = dup( ioe.What().ToStdString() );
        return nullptr;
    }

    if( !brd )
    {
        if( err )
            *err = dup( "board failed to load" );
        return nullptr;
    }

    brd->SetProject( &mgr.Prj() );
    brd->SetFileName( fn.GetFullPath() );

    auto drc = std::make_shared<DRC_ENGINE>( brd.get(), &brd->GetDesignSettings() );
    drc->InitEngine( dru.Exists() ? dru : wxFileName() );
    brd->GetDesignSettings().m_DRCEngine = drc;

    brd->BuildListOfNets();
    brd->BuildConnectivity();
    brd->GetLengthCalculation()->SynchronizeTuningProfileProperties();

    auto* tb = new tk_board;
    tb->board = std::move( brd );
    tb->path = fn.GetFullPath();
    return tb;
}

extern "C" void tk_close( tk_board* b )
{
    if( !b )
        return;
    b->board->SetProject( nullptr );
    delete b;
}

extern "C" char* tk_drc( tk_board* b, int refill_zones )
{
    BOARD* brd = b->board.get();

    if( refill_zones )
        tk_fill_zones( b );

    std::shared_ptr<DRC_ENGINE> drc = brd->GetDesignSettings().m_DRCEngine;
    std::ostringstream          out;
    out << "{\"violations\":[";
    bool first = true;

    drc->SetViolationHandler(
            [&]( const std::shared_ptr<DRC_ITEM>& item, const VECTOR2I& pos, int layer,
                 const std::function<void( PCB_MARKER* )>& )
            {
                if( !first )
                    out << ",";
                first = false;
                out << "{\"type\":\"" << esc( item->GetSettingsKey() ) << "\",\"message\":\""
                    << esc( item->GetErrorMessage( false ) ) << "\",\"pos\":[" << pos.x << ","
                    << pos.y << "],\"layer\":\""
                    << ( layer >= 0 ? esc( LSET::Name( (PCB_LAYER_ID) layer ) ) : std::string() )
                    << "\",\"items\":[";
                bool f2 = true;
                for( const KIID& id : { item->GetMainItemID(), item->GetAuxItemID() } )
                {
                    if( id == niluuid )
                        continue;
                    if( !f2 )
                        out << ",";
                    f2 = false;
                    out << "\"" << esc( id.AsString() ) << "\"";
                }
                out << "]}";
            } );

    drc->RunTests( EDA_UNITS::MM, false, false );
    drc->ClearViolationHandler();

    out << "],\"unconnected\":" << brd->GetConnectivity()->GetUnconnectedCount( false ) << "}";
    return dup( out.str() );
}

extern "C" char* tk_clearance( tk_board* b, const char* uuid_a, const char* uuid_b, const char* layer )
{
    BOARD*      brd = b->board.get();
    BOARD_ITEM* a = brd->ResolveItem( KIID( wxString::FromUTF8( uuid_a ) ), true );
    BOARD_ITEM* c = brd->ResolveItem( KIID( wxString::FromUTF8( uuid_b ) ), true );

    if( !a || !c )
        return dup( "{\"error\":\"item not found\"}" );

    wxString lname = wxString::FromUTF8( layer );
    int      lid = LSET::NameToLayer( lname );
    PCB_LAYER_ID l = lid >= 0 ? (PCB_LAYER_ID) lid : F_Cu;

    std::shared_ptr<DRC_ENGINE> drc = brd->GetDesignSettings().m_DRCEngine;
    DRC_CONSTRAINT c1 = drc->EvalRules( CLEARANCE_CONSTRAINT, a, c, l );

    std::shared_ptr<SHAPE> sa = a->GetEffectiveShape( l );
    std::shared_ptr<SHAPE> sc = c->GetEffectiveShape( l );
    int  actual = 0;
    bool collides = sa->Collide( sc.get(), c1.GetValue().Min(), &actual );

    std::ostringstream out;
    out << "{\"rule\":\"" << esc( c1.GetName() ) << "\",\"min\":" << c1.GetValue().Min()
        << ",\"actual\":" << ( collides ? actual : -1 ) << ",\"collides\":" << ( collides ? "true" : "false" )
        << "}";
    return dup( out.str() );
}

extern "C" int tk_fill_zones( tk_board* b )
{
    BOARD*             brd = b->board.get();
    std::vector<ZONE*> zones;

    for( ZONE* z : brd->Zones() )
        zones.push_back( z );

    ZONE_FILLER filler( brd, nullptr );
    bool        ok = filler.Fill( zones );
    brd->BuildConnectivity();
    return ok ? 0 : 1;
}

extern "C" int tk_save( tk_board* b, const char* path, char** err )
{
    try
    {
        PCB_IO_KICAD_SEXPR io;
        io.SaveBoard( wxString::FromUTF8( path ), b->board.get(), nullptr );
    }
    catch( const IO_ERROR& ioe )
    {
        if( err )
            *err = dup( ioe.What().ToStdString() );
        return 1;
    }
    return 0;
}

extern "C" char* tk_info( tk_board* b )
{
    BOARD*             brd = b->board.get();
    std::ostringstream out;
    out << "{\"footprints\":" << brd->Footprints().size() << ",\"tracks\":" << brd->Tracks().size()
        << ",\"zones\":" << brd->Zones().size() << ",\"nets\":" << brd->GetNetCount()
        << ",\"copper_layers\":" << brd->GetCopperLayerCount() << "}";
    return dup( out.str() );
}

extern "C" void tk_free( char* s )
{
    free( s );
}
