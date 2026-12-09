Project requests
================

Requirements stated for ticad directly, as given. Each is rewritten to the :doc:`guide` in the
requirements that cite it (``Was: USR_<NNN>``); vague terms are made verifiable there.

.. list-table::
   :header-rows: 1
   :widths: 10, 55, 35

   * - ID
     - Request (Tom, 2026-11-11)
     - Requirements
   * - USR_001
     - All user performable commands shall have a MCP and TCL equivalent, with the same level
       of functionality and granularity.
     - :need:`REQ_UI_277`, :need:`REQ_UI_278` (TCL read as tl, ticad's command language)
   * - USR_002
     - All functions shall be searchable with a VS Code style search function.
     - :need:`REQ_UI_198`
   * - USR_003
     - The user interface shall react in less than 5 ms to any user input.
     - :need:`REQ_UI_281`
   * - USR_004
     - The user interface shall be modern and well laid out.
     - :need:`REQ_UI_280` (made verifiable as conformance to a UI design guide, to be written, based on the KDE Human Interface Guidelines)
   * - USR_005
     - The user interface shall allow power users to rapidly work.
     - :need:`REQ_UI_263`, :need:`REQ_UI_279`
   * - USR_006
     - The user interface shall allow any function to be mapped to any keyboard shortcut.
     - :need:`REQ_UI_201`
   * - USR_007
     - The outputs shall natively support outputs required for EM simulation software
       packages.
     - :need:`REQ_OUT_037`, :need:`REQ_OUT_191`, :need:`REQ_OUT_192`
   * - USR_008
     - The software shall be compatible with any modern GPU, running in Linux.
     - :need:`REQ_UI_282` ("modern" made verifiable as a Vulkan 1.2 driver)

Answers to the UI design guide's open questions (Tom, 2026-11-11):

.. list-table::
   :header-rows: 1
   :widths: 10, 55, 35

   * - ID
     - Request
     - Requirements
   * - USR_009
     - 5 ms is there to make it feel snappy, reactive, fast: not taking forever to react and
       then suddenly responding while you're mid-click.
     - :need:`REQ_UI_281` (Detail: the limit is a maximum)
   * - USR_010
     - Layer colours should follow industry standard, but can be changed, and there should be a
       colour-blind mode or preset.
     - :need:`REQ_UI_283`, :need:`REQ_UI_265`
   * - USR_011
     - Yes to tl long names.
     - :need:`REQ_UI_278` (Detail)
   * - USR_012
     - Yes, shortcut presets for all other packages.
     - :need:`REQ_UI_284`

Answers on the architecture review (Tom, 2026-11-11):

.. list-table::
   :header-rows: 1
   :widths: 10, 55, 35

   * - ID
     - Request
     - Requirements
   * - USR_013
     - I do care about making use of multicore processors, so threading needs a lot of focus.
     - :need:`REQ_UI_293`, :need:`REQ_UI_294`
   * - USR_014
     - I hate Lua; Python is preferred if possible.
     - :need:`REQ_UI_224`
   * - USR_015
     - The design should keep Windows and macOS possible, but not build or test for them.
     - :need:`REQ_UI_258`
   * - USR_016
     - Software render fallback should exist and reaction-time requirements do not apply;
       however it should be obvious on startup if it has fallen back to that.
     - :need:`REQ_UI_002`, :need:`REQ_UI_285`, :need:`REQ_UI_281`, :need:`REQ_UI_253`
   * - USR_017
     - Schematic requirements can go; it's layout only. Maybe an external connector for a
       schematic program so cross-selection can be done.
     - :need:`REQ_LIB_166`, :need:`REQ_LIB_167`; removed REQ_LIB_153, REQ_LIB_164,
       REQ_LIB_165, REQ_BRD_127, REQ_BRD_128 (they assumed an integrated schematic tool)
   * - USR_018
     - Multi-user is important. Native, almost video-game-level net code allowing multiple
       people to lay out a board. It should be peer-to-peer, and users can connect to a host
       and work on the board.
     - :need:`REQ_UI_244`, :need:`REQ_UI_245`, :need:`REQ_UI_247`, :need:`REQ_UI_286` to
       :need:`REQ_UI_290`
   * - USR_019
     - Native Git integration is a requirement, with diff, branching, merges and so on.
     - :need:`REQ_UI_240`, :need:`REQ_UI_291`, :need:`REQ_UI_292`, :need:`REQ_RUL_203`
   * - USR_020
     - Simulations should be provided by making the export to an external tool seamless.
     - :need:`REQ_RUL_191`, :need:`REQ_RUL_193`, :need:`REQ_RUL_195`, :need:`REQ_RUL_196`,
       :need:`REQ_RUL_219`

Answers on the revised architecture (Tom, 2026-11-11):

.. list-table::
   :header-rows: 1
   :widths: 10, 55, 35

   * - ID
     - Request
     - Requirements
   * - USR_021
     - Undo is fine (per-user undo while co-editing, refused when someone else has since
       changed the same objects).
     - :need:`REQ_UI_295`
   * - USR_022
     - System Python is fine.
     - :need:`REQ_UI_224`
   * - USR_023
     - Yes, remove that requirement (design partitioning, overlapped by co-editing and Git).
     - removed REQ_UI_246
   * - USR_024
     - Leave that to the simulator (no import of simulation results).
     - :need:`REQ_RUL_141`
   * - USR_025
     - lavapipe is fine (for the software renderer).
     - :need:`REQ_UI_002`
   * - USR_026
     - Drop Parasolid.
     - :need:`REQ_LIB_139`
   * - USR_027
     - Negative layers removed entirely.
     - removed REQ_RTE_134, REQ_OUT_017
   * - USR_028
     - Have we recorded the requirement for all high-compute tasks to take advantage of the
       GPU? DRC, zone, rebuild and so on.
     - :need:`REQ_UI_296`, :need:`REQ_UI_297`
   * - USR_029
     - Multi-GPU (using more than one GPU when present).
     - :need:`REQ_UI_298`

Decisions on the project plan (Tom, 2026-11-12):

.. list-table::
   :header-rows: 1
   :widths: 10, 55, 35

   * - ID
     - Request
     - Requirements
   * - USR_030
     - Yes, support wire bonds.
     - :need:`REQ_RUL_220`, :need:`REQ_RUL_144`
   * - USR_031
     - DWG can go.
     - :need:`REQ_BRD_012`; removed REQ_OUT_052
   * - USR_032
     - Update should check GitHub for new releases.
     - :need:`REQ_UI_272`
   * - USR_033
     - Crash reports to GitHub if possible.
     - :need:`REQ_UI_274`
   * - USR_034
     - Measure performance when the machine is quiet.
     - :need:`REQ_UI_293` (plan: measurements run only when the machine is quiet)
   * - USR_035
     - 3D and 3D cross-section are very important; a seamless transition between 2D and 3D
       views is a must.
     - :need:`REQ_UI_299`, :need:`REQ_BRD_054`
   * - USR_036
     - Crash-proof saves are a must: if the software crashes mid-track and the user has not
       saved in a while, all is kept and no work is lost, like the continuous saving of word
       processors.
     - :need:`REQ_UI_180`, :need:`REQ_UI_181`
   * - USR_037
     - (2026-12-09) Altium round trip: a schematic drawn in Altium Designer is laid out in
       ticad and the board is exported back to Altium.
     - :need:`REQ_LIB_169`, :need:`REQ_LIB_172`, :need:`REQ_LIB_190`, :need:`REQ_LIB_191`
