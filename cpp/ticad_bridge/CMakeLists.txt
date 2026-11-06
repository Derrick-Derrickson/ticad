# ticad_bridge: headless pcbnew behind a C ABI, linked like KiCad's own qa_pcbnew.
add_library( ticad_bridge SHARED ticad_bridge.cpp )

add_dependencies( ticad_bridge pcbnew )

target_compile_definitions( ticad_bridge PRIVATE PCBNEW )

target_include_directories( ticad_bridge PRIVATE BEFORE ${INC_BEFORE} )
target_include_directories( ticad_bridge PRIVATE
    ${CMAKE_SOURCE_DIR}
    ${CMAKE_SOURCE_DIR}/include
    ${CMAKE_SOURCE_DIR}/common
    ${CMAKE_SOURCE_DIR}/pcbnew
    ${CMAKE_SOURCE_DIR}/pcbnew/router
    ${CMAKE_SOURCE_DIR}/pcbnew/tools
    ${CMAKE_SOURCE_DIR}/pcbnew/dialogs
    ${CMAKE_SOURCE_DIR}/polygon
    ${CMAKE_SOURCE_DIR}/common/geometry
    ${INC_AFTER}
)

target_link_libraries( ticad_bridge
    pcbnew_kiface_objects
    3d-viewer
    connectivity
    pcbcommon
    pnsrouter
    gal
    common
    gal
    scripting
    dxflib_qcad
    tinyspline_lib
    nanosvg
    idf3
    markdown_lib
    ${PCBNEW_IO_LIBRARIES}
    ${wxWidgets_LIBRARIES}
    ${PYTHON_LIBRARIES}
    Boost::headers
    ${PCBNEW_EXTRA_LIBS}
)
