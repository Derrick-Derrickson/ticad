Overview
========

Goals
-----

ticad is a PCB layout program in which an AI agent is a user on the same terms as a person.
The architecture serves six goals:

#. **One set of commands for every user.** Whatever a person can do with the mouse, an agent
   can do through MCP or tl with the same parameters and the same effect, and the reverse.
#. **Immediate response.** On a GPU, input is answered within 5 ms on any board, and the
   canvas stays fluid while long operations run.
#. **Every core used.** Heavy work is divided across all the cores the user allows, with
   results identical to a serial run.
#. **Layout together.** Several people and agents edit one board at once, peer to peer.
#. **Rust and GPU throughout.** The board is rendered, and the heavy checks computed, with
   wgpu on any Vulkan 1.2 GPU; the same renderer draws for the window and for agents.
#. **A full board tool, reached by replacing KiCad piece by piece.** ticad reads and writes
   KiCad's files and keeps KiCad as a test oracle, so each subsystem can be checked against
   it as it is written.

Scope and standing decisions:

* PCB layout only. Schematics arrive as netlists; ticad has no schematic editor and talks
  to an external one only through a documented connector for cross-selection.
* No feature fetches or scrapes web pages. No logic specific to a vendor, fabricator or
  supplier is built in; such behaviour is configuration the user holds (as the output
  templates in ``ticad.toml`` already are).
* The model-facing interface (engine, MCP, tl) is stable: names and parameters that exist
  today keep working.
* The agent is the router. Auto-routing is one tool it can call, not a separate mode.
* Lengths are integer nanometres; every edit is a commit.
* Simulation is done in external tools; ticad exports to them and starts them, and
  contains no solver.
* Linux is the platform. Windows and macOS are kept possible and are not built or tested.
* The licence is GPL-3.0-or-later.

Quality attributes
------------------

The requirements that shape the structure, rather than add a feature to it:

.. list-table::
   :header-rows: 1
   :widths: 18 30 52

   * - Attribute
     - Requirement
     - How the architecture meets it
   * - Response time
     - :need:`REQ_UI_281`: visible response to every input within 5 ms on a GPU, including
       during long operations
     - The UI thread only handles input, editor state and presentation
       (:need:`ARCH_CORE_005`); everything else is a job on a pool that interaction
       pre-empts (:need:`ARCH_CORE_004`); overlays
       are drawn every frame over cached layer textures (:need:`ARCH_REND_002`,
       :need:`ARCH_REND_004`); latency is measured per event (:need:`ARCH_UI_001`)
   * - Multi-core use
     - :need:`REQ_UI_293`: full DRC, zone fill, connectivity rebuild and fabrication output
       at least 5 times faster on 8 cores than on 1. :need:`REQ_UI_294`: a user-set limit on
       worker threads
     - One writer, many readers on persistent snapshots (:need:`ARCH_CORE_008`); every heavy
       kernel divided into millisecond tasks on one work-stealing pool
       (:need:`ARCH_CORE_009`); a scheduler with classes, supersession and a thread limit
       (:need:`ARCH_CORE_004`); a scaling harness in CI (:need:`ARCH_CORE_010`)
   * - Large boards
     - :need:`REQ_UI_253`: 30 frames per second on a GPU with 20,000 components, 200,000
       track segments and 50 layers. :need:`REQ_RUL_151`: batch DRC of 100,000 objects in 10 s.
       :need:`REQ_RUL_150`: online DRC within 200 ms on 50,000 tracks
     - Instanced GPU primitives and per-layer texture caching; a spatial index shared by
       picking, routing and DRC (:need:`ARCH_GEOM_002`); a GPU broad phase for clearance
       (:need:`ARCH_DRC_001`); derived data updated from each commit's dirty areas
       (:need:`ARCH_CORE_003`); board versions that share storage
   * - Determinism
     - :need:`REQ_UI_243`: byte-identical files for an unchanged board.
       :need:`REQ_UI_259`: identical files on every platform
     - Integer nanometres in the model, with floats only in distance kernels and shaders; a
       lossless file tree rewritten only where items changed (:need:`ARCH_IO_001`); outputs
       generated from immutable snapshots with fixed ordering (:need:`ARCH_OUT_001`); parallel
       results identical to serial at any thread count (:need:`ARCH_CORE_009`)
   * - Agent parity
     - :need:`REQ_UI_277`, :need:`REQ_UI_278`: an MCP tool and a tl command for every
       command, with the same parameters. :need:`REQ_UI_236`: stable command identifiers
     - One command registry from which the menus, the palette, tl and the MCP tool list are
       all generated (:need:`ARCH_UI_003`); editor state that exists without a window
       (selection, view, appearance, tools) in ``ticad-edit``
   * - Undo and safety
     - :need:`REQ_UI_174`, :need:`REQ_UI_176`: every change undoable, one step per
       operation
     - A single mutation path, the commit (:need:`ARCH_CORE_001`); branches for trial work
       (:need:`ARCH_CORE_002`)
   * - Co-editing
     - :need:`REQ_UI_244`: peer to peer with no central server. :need:`REQ_UI_286`: own
       edits within the 5 ms limit. :need:`REQ_UI_287`: others' edits within 50 ms plus
       network latency. :need:`REQ_UI_288`: 8 users
     - Commits replicated in host order (:need:`ARCH_NET_001`); prediction and
       reconciliation (:need:`ARCH_NET_002`); QUIC with a reliable and an unreliable channel
       (:need:`ARCH_NET_003`, :need:`ARCH_NET_004`)
   * - Portability
     - :need:`REQ_UI_282`: Linux on any Vulkan 1.2 GPU. :need:`REQ_UI_258`:
       operating-system code behind a platform layer. :need:`REQ_UI_002`,
       :need:`REQ_UI_285`: software fallback, announced
     - wgpu and winit only, behind a platform layer (:need:`ARCH_PLAT_001`); Windows and
       macOS kept possible, never built or tested; a software Vulkan driver as fallback,
       shown at startup and in the status bar (:need:`ARCH_REND_001`)
   * - One rule model
     - :need:`REQ_RUL_001`: every rule in one model read by tools, router and DRC
     - A rules crate below routing, zone fill and checking (:need:`ARCH_RULE_001`,
       :need:`ARCH_RULE_002`)

Layers and components
---------------------

Dependencies point downwards only. A box names the crates in it; crates marked ``*`` do not
exist yet. ::

   +----------------------------------------------------------------------------------+
   | Front-ends                                                                       |
   |   ticad-ui (egui on wgpu)   ticad-mcp   ticad-dsl (tl, serve)   ticad-agent      |
   |   ticad-api*   ticad-script*   apps/ticad (command line)                         |
   +----------------------------------------------------------------------------------+
   | Editor state (headless)                                               ticad-edit*|
   |   command registry, selection, tools, snapping, view, appearance, preferences    |
   +----------------------------------------------------------------------------------+
   | Engine facade                                                        ticad-engine|
   |   one Engine per board: invoke(command) -> reply; board-building operations      |
   +----------------------------------------------------------------------------------+
   | Session                                                                ticad-core|
   |   commits, undo, checkpoints, change events, jobs, snapshots     ticad-collab*   |
   +----------------------------------------------------------------------------------+
   | Engines                                                                          |
   |   ticad-conn    ticad-drc     ticad-zone    ticad-route   ticad-signal*          |
   |   ticad-render  ticad-fab     ticad-plot*   ticad-doc*    ticad-3d*              |
   |   ticad-lib*    ticad-interop*              ticad-project*                       |
   +----------------------------------------------------------------------------------+
   | Rules                                                                ticad-rules*|
   +----------------------------------------------------------------------------------+
   | Foundation                                                                       |
   |   ticad-model (board, units)   ticad-geom (kernel, index)   ticad-sexpr (files)  |
   |   ticad-gpu (device, compute)                                                    |
   +----------------------------------------------------------------------------------+

   Test only: ticad-bridge (headless KiCad, the oracle)

Foundation
   What a board is and the geometry on it. No I/O beyond the file format, no threads of its
   own. See :doc:`items/model`.
Rules
   The rule model and the resolver that says which value applies to which objects. It sits
   below the engines so that routing, zone fill and checking share it. See
   :doc:`items/rules`.
Engines
   Each computes something from a board snapshot and returns a result or a list of
   operations: connectivity, checks, fills, routes, measurements, images, files. Engines do
   not call each other sideways except through the stated interfaces (the router calls the
   single-item check; the zone filler calls the resolver). See :doc:`items/copper`,
   :doc:`items/render`, :doc:`items/lib`, :doc:`items/io`, :doc:`items/out`.
Session
   The only place a board is changed. See :doc:`items/core`.
Engine facade
   The stable interface: commands in, compact text and images out. See :doc:`items/api`
   and :doc:`items/edit`.
Editor state
   What a user is doing, as distinct from what the board is: selection, active tool, view,
   appearance. Headless, so it is the same for a person and an agent. See :doc:`items/ui`.
Front-ends
   Presentation and transport only. No front-end contains a capability the others lack.

Concurrency
-----------

ticad is designed around multi-core processors. Three ideas carry the design: one writer per
board and any number of readers on immutable snapshots; every heavy computation divided into
small independent tasks on one shared worker pool; and a scheduler that puts interaction
first, respects a user-set thread limit and discards work that has gone stale. The mechanisms
are the items in :doc:`items/concurrency`.

Thread model
~~~~~~~~~~~~

Today the GUI calls the engine on the UI thread and redraws continuously. The target::

    input event                                         frame presented
        |                                                     ^
        v                                                     |
   +------------------------------ UI thread (1) ------------------------------+
   | keymap -> command or tool input                                           |
   | editor state: selection, view, tool preview, appearance, peers' presence  |
   | bounded queries on the latest snapshot (pick, snap, single check)         |
   | draw: cached layer textures + overlay pass + chrome -> GPU render queue   |
   +------+-------------------------------------------------------^------------+
          | Command (id, params)                                  | latest Arc<Snapshot>,
          v                                                       | ChangeSet, job progress
   +------------------------ commit thread (1 per board) ----------------------+
   | the only writer: registry.invoke -> operations -> Session::apply          |
   | publish Snapshot + ChangeSet; start pipeline jobs; apply job results      |
   | host of a co-editing session: sequence and validate peers' commits        |
   +------+----------------------------^--------------------------^------------+
          | spawn(class, key, snapshot)| result / commit          | remote commits
          v                            |                          |
   +----------- worker pool (N = thread limit) ----------+  +--- service threads ---+
   | work-stealing (rayon); tasks of about 1 ms          |  | network (QUIC, API)   |
   | interactive > pipeline > foreground > background    |  | watcher, journal sync |
   | each task: read snapshot, write own output          |  | Python script threads |
   +------+----------------------------------------------+  +-----------------------+
          | compute passes, async read-back
          v
   +------------------------------ GPU queues ---------------------------------+
   | render queue (from the UI thread)    compute queue per device (workers)   |
   +---------------------------------------------------------------------------+

Threads share nothing mutable. They exchange messages on lock-free channels and read
snapshots through an atomically swapped pointer (:need:`ARCH_CORE_005`).

Snapshots: readers never block the writer
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

A snapshot is an immutable version of the board with the derived data valid for it. The
board is a persistent structure whose versions share every chunk a commit did not touch
(:need:`ARCH_CORE_008`), so taking a snapshot is a pointer copy and making a new version costs
in proportion to the edit. Every reader works on a snapshot: the renderer, DRC, connectivity,
zone fill, route search, output writers, agents, scripts, a second view, the transfer of the
board to a joining peer. The writer never waits for any of them and none of them ever sees a
half-applied commit. A reader that finishes on an old version hands its result to the commit
thread, which applies it if still valid, rebases it, or drops it.

How each subsystem uses the cores
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

.. list-table::
   :header-rows: 1
   :widths: 16 30 30 24

   * - Subsystem
     - Unit of parallel work
     - Incremental form
     - Today
   * - Spatial index
     - Layer, then tile; tiles built independently and shared between versions
     - Only tiles under a commit's dirty rectangles are rebuilt
     - Built in parallel in full; zone-fill part reused between rebuilds
   * - DRC
     - (check, tile): each pairwise check over fixed-size tiles of each layer, a pair
       belonging to the tile of its lower-numbered item; per-net checks by net; the
       clearance broad phase on the GPU (:need:`ARCH_REND_006`)
     - Only tiles under dirty rectangles and only nets touched; cached violations kept
       elsewhere
     - Parallel over index cells; GPU broad phase; incremental by dirty rectangle
   * - Zone fill
     - (zone, layer) for the boolean work, in priority waves so a zone sees the
       higher-priority fills it must avoid; large zones split into strips that are
       unioned in a fixed order
     - Only zones whose area meets the dirty rectangles
     - Parallel over zones; always all zones
   * - Connectivity and ratsnest
     - Net: nets are independent by definition (clusters, then spanning tree, per net);
       shorts between nets come from DRC's pair pass
     - Only nets touched by the commit
     - Parallel per net for the ratsnest; computed in full
   * - Lengths and screening analyses
     - Net, or matched group
     - Only nets touched
     - New
   * - Route search
     - Variant (alternative routes for one connection, evaluated at once on branches);
       connection, for connections whose search windows do not overlap; clearance-map
       rasterisation by layer and tile
     - The clearance map is patched under dirty rectangles
     - Variants in parallel; finishing router serial across connections
   * - Rendering preparation
     - (layer, tile): tessellation and instance-buffer building; text outlines per string
     - Only buffers of tiles under dirty rectangles are rebuilt and re-uploaded
     - Scene built serially in full
   * - Fabrication outputs
     - File: one layer, drill span or report per task; within a large layer, tiles
       serialised to text in parallel and concatenated in tile order
     - Unchanged files are detected by content hash and not rewritten
     - Serial
   * - 3D
     - Model file (load and mesh); layer (extrusion); body pair (collision). Built as
       background-class jobs after load and kept warm
     - Only layers and components that changed, patched from each commit
     - New
   * - Import, export and load
     - Parsing split at top-level nodes of the file, items built in parallel, numbered in
       file order; on import, one task per source layer or library entry
     - Not applicable
     - Serial
   * - Library indexing
     - Footprint file
     - Only files whose modification time or hash changed
     - New

Full work is the incremental form applied to every tile, so there is one code path. The
task size is chosen so that a task takes about a millisecond on the largest reference board:
small enough for prompt cancellation and even load, large enough that scheduling overhead is
negligible.

Stale work
~~~~~~~~~~

Work is keyed by what it is for. When a newer commit makes a running pipeline stage out of
date, the stage is superseded: it stops at its next task boundary, keeps the results of
tiles whose inputs did not change, and continues from the union of the dirty areas. While
the user drags, only the latest position's work survives. A foreground job (a batch DRC the
user asked for on revision *n*) is not superseded by later edits; it completes for revision
*n* and says so. Cancel from the user works the same way and takes effect within one task
(:need:`ARCH_CORE_004`).

Scheduling, priorities and the thread limit
~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~

* **The UI thread is outside the pool** and runs at normal priority; workers run at reduced
  priority. Whatever the pool is doing, an input event is handled, state updated, overlays
  drawn and the frame presented without waiting for it: that is how the 5 ms requirement
  holds while a long operation runs.
* **Four job classes** share the pool: interactive, pipeline, foreground, background. A
  lower class yields between tasks whenever a higher one is waiting, so an interactive
  request waits for at most one task.
* **The thread limit** (:need:`REQ_UI_294`) is the pool's size. It defaults to the cores the
  process is permitted to use and can be changed while ticad runs, and set for headless
  commands. On a machine shared with other heavy computation, the limit and the reduced
  worker priority together keep ticad from taking cores it should not; it does not pin
  threads to cores, leaving placement to the operating system.
* **GPU work** is queued, not waited for. The UI thread submits the frame; workers submit
  compute passes and collect results when the device signals completion.
* **Blocking belongs to service threads.** Sockets, file watching, Python and the recovery
  journal's disk syncs run there, so a slow network, script or disk never occupies a worker
  or delays a commit.

Determinism
~~~~~~~~~~~

Parallel results are identical to serial results, bit for bit. Work is partitioned by the
data and never by the number of threads; tasks are pure functions of the snapshot; results
are merged in task order and then sorted by a stable key; nothing is accumulated in
floating point across tasks (:need:`ARCH_CORE_009`). So fabrication outputs and saved files
are byte-identical at any thread count, DRC violations come in the same order, and zone
fills have the same vertices. Co-editing depends on this: peers recompute derived data
separately and must agree.

Contention
~~~~~~~~~~

There is no global lock and no lock on any hot path. The board is immutable to readers;
caches needed during a fan-out are computed before it and read-only during it; each worker
has its own scratch arena, so tasks rarely touch the global allocator; results are moved
through channels, not shared. The one serial resource is the commit thread, and it only
applies operations, which takes microseconds per commit.

Measurement
~~~~~~~~~~~

:need:`REQ_UI_293` requires full DRC, full zone fill, a connectivity rebuild and fabrication
output to run at least 5 times faster on 8 cores than on 1. A scaling harness
(:need:`ARCH_CORE_010`) runs these four at 1, 2, 4 and 8 threads on the largest reference
board, reports speed-up and implied serial fraction, checks that every result is identical
to the one-thread result, and fails below the bound. Identity checks run in CI on every
push. Timing is measured on the development machine, and only when it is quiet: the harness
waits until CPU and GPU load have stayed low for a settling period, reports "not measured"
if they do not, and never touches another process. Input latency is measured the same way,
with ticad's own pool saturated. A 5 times speed-up on 8 cores leaves room for only about 8.5 per cent serial
time, which is why loading, index merging and file writing are parallelised too and not
only the obvious kernels.

A commit, end to end
~~~~~~~~~~~~~~~~~~~~

#. A front-end invokes a command by ID with parameters (from a menu, a shortcut, a tool
   step, a tl line, an MCP call, a Python script or a remote peer).
#. On the commit thread the handler computes a list of operations, starting a job first if
   that needs real computation, and the session applies them as one commit, recording the
   inverse operations for undo and the dirty rectangles. The commit is handed to the journal
   writer, which makes it durable on disk within a second without anyone waiting for it.
#. The session publishes the new snapshot and a ``ChangeSet``. Pipeline jobs start: the
   spatial index, then, in parallel, connectivity for the nets touched, online DRC over the
   dirty tiles, refill of the zones they meet, render buffers and the 3D scene (kept current
   in the background so that switching to 3D never waits); then generated objects and tables
   that depend on what changed.
#. Each stage publishes its result into the latest snapshot. A newer commit supersedes a
   stage still running.
#. The UI thread picks up the snapshot at its next frame; panels that list items refresh
   from jobs.

Agents, scripts and other processes enter at step 1 through the same registry, so their
edits appear on a watching person's canvas like any others. Long agent runs and auto-routing
work on a branch and land as a single commit when accepted.

2D and 3D as one view
---------------------

The 3D view is the 2D view tilted, not a second viewer (:need:`ARCH_3D_001`). One camera
model serves both (:need:`ARCH_UI_005`): a target on the board, a distance, yaw, pitch and a
projection, of which 2D is the top-down orthographic limit. The 3D scene is built from the
same snapshot and tessellation as the 2D buffers and is kept current in the background, so
it is ready before it is asked for. Switching interpolates the camera and the projection
over at most 400 ms, starting from a 3D frame that matches the 2D picture exactly, and can
be interrupted by any input. Selection, highlighting and the cross-section plane live in
editor state, outside either view, so they are simply still there. The transition runs on
the UI thread from data already on the GPU; it starts no engine work and waits for none.

Co-editing
----------

Several users edit one board in real time, peer to peer: one ticad hosts and is
authoritative, the others connect to it directly over QUIC, and there is no central server
(:doc:`items/collab`). ::

     peer A                         host                          peer B
   predicted = confirmed + pending   |                               |
       |--- Commit(base 41) -------->| validate, seq 42, apply       |
       |<-- Accepted(42) ------------|--- Accepted(42) ------------->| apply to confirmed,
       | pending -> confirmed        |                               | replay own pending
       |                             |                               |
       |=== presence datagrams ====>(relay by interest)=============>| pointers, selections,
       |<============================================================| routes in progress

* **The commit is the replication unit.** The same small, invertible, UUID-keyed operation
  lists that give undo give replication; the host puts them in one order.
* **Prediction and reconciliation.** A user's own edit is applied locally at once and sent;
  when the host's ordered stream arrives, the peer rolls its unconfirmed edits back, applies
  the stream and replays them, as a game client does. Rejected edits are undone visibly.
* **Two channels.** Commits travel on an ordered reliable stream. Pointers, selections,
  active tools and routes in progress are ephemeral and travel as unreliable datagrams,
  latest wins.
* **Each peer computes its own derived data** on its own cores; determinism makes them
  agree.
* **Undo is per user**, and an agent is a peer like any other.
* **Encrypted and by invitation**: TLS 1.3 in QUIC, keys pinned through the invitation.
* **Join by snapshot plus deltas; rejoin by replay or, after a long absence, by the
  three-way board merge.** A host that leaves hands over to a successor.

Version control
---------------

Git is built in (:need:`ARCH_IO_007`), on ordinary repositories. What makes it work on
boards is in the foundations: text files written deterministically, stable object UUIDs,
and loading any commit's board without a checkout. Two boards are compared object by object
(:need:`ARCH_IO_009`), from the commit graph or anywhere else. Merges, rebases and stash
applications that touch a board use the three-way board merge (:need:`ARCH_IO_010`), which
applies non-conflicting changes object by object and shows each conflict on the canvas; the
same merge is installed as a Git merge driver for command-line use.

Persistence and file formats
----------------------------

.. list-table::
   :header-rows: 1
   :widths: 26 30 44

   * - Data
     - Format
     - Notes
   * - Board
     - ``.kicad_pcb`` (text, s-expressions)
     - Lossless: unknown content is preserved, unchanged items are not rewritten, output is
       formatted as KiCad formats it. :need:`ARCH_IO_001`
   * - Footprints and libraries
     - ``.kicad_mod`` in ``.pretty`` directories; ``fp-lib-table``
     - Same reader and writer as the board. :need:`ARCH_LIB_001`
   * - Design settings
     - ``.kicad_pro`` (JSON), ``.kicad_dru`` (rule text), ``ticad.toml``
     - Stored with the design. ``ticad.toml`` holds what KiCad's files have no place for:
       output definitions, output jobs, capability profiles in use. :need:`ARCH_IO_002`,
       :need:`ARCH_RULE_003`, :need:`ARCH_OUT_009`
   * - User preferences
     - TOML in the user's configuration directory
     - Keymaps, themes, workspace layouts, profiles. Never stored with a design.
       :need:`ARCH_UI_012`
   * - Recovery and history
     - An append-only, synced journal of commits and in-progress tool state beside the
       board, replayed after a crash and compacted on save; history as compressed board
       text
     - :need:`ARCH_IO_006`
   * - Manufacturing outputs
     - Gerber X2 and X3, Excellon, ODB++, IPC-2581, IPC-D-356, PDF, SVG, DXF, CSV and others
     - Generated from a snapshot; deterministic. :doc:`items/out`
   * - Exchange
     - Other tools' boards and libraries, netlists, DSN and SES, IDF, IDX, STEP
     - :need:`ARCH_IO_003`, :need:`ARCH_IO_005`, :need:`ARCH_IO_008`, :need:`ARCH_MCAD_001`

Everything ticad stores is text, so that designs diff and merge under version control. The
in-memory model is the source of truth while a board is open; a file is written from a
snapshot by a job and never blocks editing.

Extension and scripting
-----------------------

There are four ways to extend or automate ticad, all ending at the command registry:

tl
   For agents and for people at the command line: terse, streamed, one command per line.
   :need:`ARCH_API_002`
MCP
   For agents using tool calls. :need:`ARCH_API_003`
Inter-process API
   For programs in any language driving a running ticad, including its GUI.
   :need:`ARCH_API_004`
Embedded Python and plugins
   For code that runs inside ticad and adds commands, generators, exporters and reports.
   Python runs on script threads, never on the UI thread or the worker pool, and releases
   the interpreter lock whenever it calls into ticad. tl is for issuing commands; Python is
   for the logic around them. :need:`ARCH_API_005`

Because a plugin's command is a registry entry, it gains a menu location, a shortcut, a tl
form and an MCP tool without further work. Data-only extension needs no code: output
templates, output jobs, capability profiles, keymaps, themes and footprint generator tables
are files.

Today's crates and the target
-----------------------------

Where things live today and where the items above would put them. The division into crates
is a working arrangement, not part of the architecture's commitments; it can change without
affecting any item's responsibility or interfaces.

.. list-table:: Existing crates (about 18,500 lines)
   :header-rows: 1
   :widths: 16 40 44

   * - Crate
     - Today
     - Change
   * - ``ticad-model``
     - Board model in integer nanometres, layers, units, stroke text, board reader
     - Chunked storage shared between versions; layer stack, padstacks, variants, rule
       areas, annotation and generated objects
   * - ``ticad-sexpr``
     - Lossless s-expression reader and writer, KiCad formatting
     - None planned
   * - ``ticad-geom``
     - Distance kernels; ``CopperIndex`` per-layer grid
     - Polygon booleans move in from ``ticad-zone``; the index covers all item kinds and
       updates incrementally
   * - ``ticad-conn``
     - Connectivity (union-find) and ratsnest (spanning tree), computed in full
     - Incremental per net; dynamic ratsnest
   * - ``ticad-drc``
     - Clearance, shorts, edge, sizes, holes, unconnected, starved thermals, silkscreen;
       rule language and resolver; parity-tested against KiCad
     - Rules and resolver move to ``ticad-rules``; a check registry; the remaining check
       families; waivers and reports
   * - ``ticad-zone``
     - Zone fill with Clipper2, parallel
     - Refill of affected zones only; hatch; out-of-date stamps
   * - ``ticad-route``
     - Route mode, A* autorouter, push-and-shove, finishing router with rip-up
     - Corner styles, drag, optimiser, differential pairs, tuning, fanout, via structures
   * - ``ticad-engine``
     - ``Engine`` facade; netlist import, placement table, outline, zones, net classes,
       silkscreen references; incremental DRC cache
     - Methods re-based on registry commands; runs on its own thread; operations become
       invertible ``Op`` values instead of whole-tree replacement
   * - ``ticad-core``
     - ``Session``: operations, undo and redo, checkpoints, dirty rectangles, lossless save
     - Generic operations over all item kinds; change events; commit thread; job
       scheduler; persistent snapshots
   * - ``ticad-dsl``
     - tl executor, streaming execution, ``serve`` socket
     - Long command names generated from the registry; the socket grows into the
       inter-process API
   * - ``ticad-mcp``
     - MCP server over stdio and HTTP, hand-written tools
     - Tool list generated from the registry; existing names kept
   * - ``ticad-agent``
     - Streaming agent loop, tool-call agent, benchmark
     - Runs as a job on a branch in the GUI
   * - ``ticad-render``
     - Scene builder, wgpu pipeline, offscreen views with token budgets, CPU overlays
     - Incremental buffers, layer texture cache, appearance as a parameter, one overlay
       display list
   * - ``ticad-gpu``
     - Compute device; capsule broad phase for DRC
     - A compute queue per device fed by workers; clearance-map rasterisation
   * - ``ticad-ui``
     - winit and egui window, canvas, fixed panels, tl console, agent pane, live serve,
       attach and watch
     - Presentation only: docking workspace, panels, theme tokens, latency probe. Logic moves
       to ``ticad-edit``. The gap list in the design guide is the detailed plan
   * - ``ticad-fab``
     - Gerber X2, Excellon, placement CSV, template-driven BOM and placement outputs, Gerber
       reader
     - Generator interface; a shared fabrication model; the remaining formats
   * - ``ticad-bridge``
     - Loads a headless KiCad library at run time for DRC, clearance and zone-fill
       comparison
     - Stays test-only; never a run-time dependency

.. list-table:: New crates
   :header-rows: 1
   :widths: 16 84

   * - Crate
     - Holds
   * - ``ticad-edit``
     - Headless editor state: command registry, keymap, selection, tools, snapping, view and
       appearance state, queries, preferences
   * - ``ticad-rules``
     - Rule model, scope language, resolver, rule files, validation (split out of
       ``ticad-drc``)
   * - ``ticad-signal``
     - Lengths and delays, impedance models, screening analyses, simulation export,
       calculators
   * - ``ticad-lib``
     - Library tables, library kinds, footprint and padstack editing support, generators,
       synchronisation, managed-library clients
   * - ``ticad-3d``
     - 3D scene, viewer rendering, solid-model kernel binding, 3D export
   * - ``ticad-interop``
     - Importers and exporters for other tools' boards and libraries, graphics import,
       netlist formats, IDF and IDX
   * - ``ticad-project``
     - Project and settings files, history and recovery, Git, board merge, output jobs and
       releases
   * - ``ticad-plot``
     - Vector plot back-ends (PDF, SVG, DXF, PostScript) and printing
   * - ``ticad-doc``
     - Drawing and panel documents
   * - ``ticad-api``
     - Structured inter-process API server
   * - ``ticad-script``
     - Embedded Python (pyo3), the ``ticad`` Python module, plugin loading, package
       management
   * - ``ticad-collab``
     - Peer-to-peer co-editing: host sequencing, prediction, QUIC transport, presence

Verification
------------

* **KiCad as oracle.** CI builds the corpus from KiCad's demo boards and compares ticad with
  ``kicad-cli`` item by item for DRC and byte for byte for placement files; file round trips
  and zone fills are compared in tests. Each new check or writer is added with its
  comparison.
* **Command parity.** A generated test runs every registry command through the GUI path, tl
  and MCP and requires the same resulting board (UIG-065).
* **Latency.** Per-event input-to-present times are recorded on the reference boards with
  the worker pool saturated, under the same quiet-machine gate; on a hardware GPU the maximum must be within 5 ms (UIG-106).
* **Scaling and determinism.** CI checks that results are identical at every thread count.
  The scaling harness checks the 5 times bound on 8 cores on a quiet machine: it waits for
  low CPU and GPU load over a settling period and does not interfere with other processes.
* **Co-editing.** Sessions of 8 scripted peers over a link with injected delay, loss and
  disconnection must converge to identical boards within the latency bounds.
* **Traceability.** ``scripts/arch_coverage.py`` requires every requirement to be allocated
  to an architecture item and every allocation to name a real requirement.

Open points
-----------

Decided by the owner:

* **OpenCASCADE** is used for solid models (:need:`REQ_LIB_137` to :need:`REQ_LIB_140`),
  confined to ``ticad-3d`` behind a Cargo feature; it is C++ and LGPL, the one exception to
  Rust throughout.
* **Parasolid** is dropped from :need:`REQ_LIB_139`; STEP serves the same tools.
* **Negative plane layers** are removed entirely: copper is always positive geometry and
  every layer is plotted in positive polarity.
* **Reaching a host** behind address translation without a mapping is out of scope;
  co-editing needs a host the peers can reach (LAN, IPv6, VPN or a forwarded port).
* **Per-user undo** while co-editing is required (:need:`REQ_UI_295`).
* **Python** is the system's CPython installation (:need:`REQ_UI_224`).
* **Design partitioning** is removed; claims, offline work and Git branches cover it.
* **Simulation results** stay in the external simulator; ticad exports limits with the
  model (:need:`REQ_RUL_141`) and does not import results.
* **Software renderer** is lavapipe or another system software Vulkan driver
  (:need:`REQ_UI_002`).

Still open:

* **Scaling bound.** :need:`REQ_UI_293` (5 times on 8 cores) allows about 8.5 per cent
  serial time. It is achievable for DRC and zone fill, which are dominated by independent
  geometry. It is demanding for a connectivity rebuild, where the spatial index build and
  the merge of clusters are the natural serial parts, and for fabrication output on a board
  with few layers, where there are fewer large files than cores and the speed-up must come
  from splitting work within a file. Zone priority chains also limit fill parallelism.
  The bound is measured on the development machine when it is quiet
  (:need:`ARCH_CORE_010`), so a busy machine delays the measurement rather than failing it.
* **Remote edit latency and derived data.** :need:`REQ_UI_287` (50 ms plus network latency)
  is met for the edit itself. DRC markers and zone refill for that edit follow on the
  receiving peer's own pipeline and are not within the 50 ms.
* **Offline edits.** :need:`REQ_UI_290`: edits made while disconnected are kept and shown,
  but those that conflict with others' work need the user's decision in the merge.
* **Windows and macOS.** :need:`REQ_UI_258` is met by confinement and a lint, with no build
  or test; first builds there will need some work inside the platform layer.
* **Network features.** Two have a fixed address, the ticad GitHub repository: the release
  check (:need:`REQ_UI_272`, on by default, can be turned off) and the crash report
  (:need:`REQ_UI_274`, which sends nothing itself: with consent it opens a pre-filled issue
  that the user reviews and submits). :need:`REQ_UI_233`, :need:`REQ_UI_275`,
  :need:`REQ_LIB_092`, :need:`REQ_LIB_104` and :need:`REQ_OUT_076` still need endpoints
  someone runs; they are user-configured addresses with documented schemas and no built-in
  vendor, and usage data has no destination until one is configured and the user opts in.
* **Managed libraries.** :need:`REQ_LIB_091` to :need:`REQ_LIB_099` are met by a client
  interface and a Git-repository implementation; permissions come from the Git host.
* **Shortcut presets.** :need:`REQ_UI_284`: the presets for the commercial tools must be
  compiled from their documentation.
