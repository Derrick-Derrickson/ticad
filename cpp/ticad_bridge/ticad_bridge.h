/* ticad_bridge: a narrow C ABI over headless KiCad (pcbnew).
 * All structured results are JSON strings owned by the caller (free with tk_free).
 * Coordinates are integer nanometres.  GPL-3.0-or-later. */
#pragma once
#if defined(_WIN32)
#define TK_API __declspec(dllexport)
#else
#define TK_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct tk_board tk_board;

/* One-time headless init (wx console app, settings, pcbnew settings). 0 = ok. */
TK_API int tk_init(void);

/* Load a .kicad_pcb (+ sibling .kicad_pro / .kicad_dru). NULL on failure; *err set (tk_free). */
TK_API tk_board* tk_open(const char* path, char** err);
TK_API void tk_close(tk_board* b);

/* Run KiCad's full DRC. JSON: {"violations":[{type,severity,message,pos:[x,y],layer,items:[uuid..]}],
 *  "unconnected":N} */
TK_API char* tk_drc(tk_board* b, int refill_zones);

/* Resolve the clearance constraint between two items (by uuid) on a layer and measure them.
 * JSON: {"rule":name,"min":nm,"actual":nm,"collides":bool} */
TK_API char* tk_clearance(tk_board* b, const char* uuid_a, const char* uuid_b, const char* layer);

/* Refill all zones. 0 = ok. */
TK_API int tk_fill_zones(tk_board* b);

/* Save in KiCad format. 0 = ok. */
TK_API int tk_save(tk_board* b, const char* path, char** err);

/* Board summary JSON: counts, layers, nets. */
TK_API char* tk_info(tk_board* b);

TK_API void tk_free(char* s);

#ifdef __cplusplus
}
#endif
