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
