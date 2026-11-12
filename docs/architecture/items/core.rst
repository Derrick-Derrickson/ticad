Session and commits
===================

How a board is edited and how edits reach everything derived from the board. How the work is
spread over threads is in :doc:`concurrency`; how commits travel between users is in
:doc:`collab`.

.. arch:: Session, commits and undo
   :id: ARCH_CORE_001
   :status: partial
   :crates: ticad-core
   :satisfies: REQ_UI_174, REQ_UI_175, REQ_UI_176, REQ_UI_177, REQ_UI_178, REQ_UI_295, REQ_RTE_158

   **Responsibility.** Own the board being edited. Every change is a *commit*: a group of
   operations applied together, undone together and reported together.

   **Interfaces.** ``Session::apply(Vec<Op>)``, ``undo``, ``redo``, ``history``, ``rev``.
   ``ops::apply`` returns the inverse operation, which is what the undo stack stores.

   **Design.** Exists: ``Op`` covers tracks, vias, footprint placement, net assignment and
   zone fills; structural edits (netlist import, outline, zones, net classes) go through
   ``Session::restructure`` with a whole-tree replacement. The target extends ``Op`` to a
   generic add, remove and modify over every item kind and the design settings, so that all
   edits are invertible operations, the history can be listed and jumped through, its depth
   can be limited, and a commit can be replicated to other peers (:need:`ARCH_NET_001`). One
   command is one commit (UIG-065), whoever issued it. Undo is per user: each user's stack
   holds that user's commits, and undoing one issues a new commit of the inverse operations,
   which is checked like any other and refused if someone else has since changed the same
   objects. With one user this is ordinary undo. Operations have one serialised form, used to
   replicate commits to peers and to write the recovery journal: every commit is handed to
   the journal writer as it is applied (:need:`ARCH_IO_006`), without the commit thread
   waiting for the disk.

.. arch:: Checkpoints and branches
   :id: ARCH_CORE_002
   :status: exists
   :crates: ticad-core, ticad-engine
   :satisfies: REQ_UI_178, REQ_RTE_158, REQ_RUL_203

   **Responsibility.** Named snapshots of the board that the user can return to, compare
   against, or use as a branch to try work and then accept or discard it.

   **Interfaces.** ``Session::checkpoint(name)``, ``restore(name)``, ``checkpoint_board``;
   engine ``diff`` (:need:`ARCH_IO_009`); tl ``ck``, ``rs``, ``diff``; MCP ``checkpoint``,
   ``restore``, ``diff``.

   **Design.** A checkpoint is a board value. With shared storage between board versions
   (:need:`ARCH_CORE_008`) it costs only what has changed since. Accepting a branch (an
   auto-route run, an agent run) lands as a single commit on the main history, which is what
   makes a whole run one undo step.

.. arch:: Change events and derived data
   :id: ARCH_CORE_003
   :status: partial
   :crates: ticad-core, ticad-engine
   :satisfies: REQ_BRD_052, REQ_BRD_053, REQ_BRD_106, REQ_RTE_062, REQ_RTE_100, REQ_RTE_143, REQ_RUL_101,
      REQ_RUL_104, REQ_RUL_150

   **Responsibility.** After each commit, tell every consumer what changed and bring derived
   data up to date: the spatial index, connectivity and ratsnest, online DRC, zone fills
   marked out of date or refilled, generated objects, generated tables, render buffers, and
   panel contents.

   **Interfaces.** ``ChangeSet { rev, items added/removed/modified, dirty rectangles per
   layer, settings changed }`` published on a channel; ``Session::dirty_since(rev)``.
   Consumers subscribe and keep the revision they are valid for.

   **Design.** The session already records a dirty rectangle per revision, and the engine's
   DRC uses it to re-check only edited areas, keeping cached results elsewhere. The target
   makes this a pipeline with a fixed order (index, then connectivity, then DRC and zones,
   then generated objects) run as jobs (:need:`ARCH_CORE_004`). Stages that do not depend on
   each other (DRC, zone refill, render buffers) run at the same time. Each stage is
   restartable: a newer commit supersedes a stage that has not finished, and the stage
   restarts from the union of the dirty areas. The same pipeline runs on every peer of a
   co-editing session, on that peer's own cores.

.. arch:: Board integrity check and repair
   :id: ARCH_CORE_007
   :status: partial
   :crates: ticad-model, ticad-core
   :satisfies: REQ_UI_187, REQ_UI_188, REQ_LIB_059

   **Responsibility.** Detect and repair inconsistent data in a board or a library:
   duplicate UUIDs, items on missing layers, orphaned nets or group members.

   **Interfaces.** ``check_integrity(board) -> Vec<Finding>``; ``repair(findings) ->
   Vec<Op>`` so that a repair is an ordinary undoable commit.

   **Design.** Duplicate UUIDs are already repaired at load (``read::dedup_uuids``) and
   reported in ``Session::notes``. The check becomes explicit, covers the other cases, and
   runs on demand as well as at load.

.. arch:: Platform layer
   :id: ARCH_PLAT_001
   :status: partial
   :crates: ticad-ui, ticad-gpu, apps/ticad
   :satisfies: REQ_UI_258, REQ_UI_259, REQ_UI_282

   **Responsibility.** Keep everything that differs between operating systems in one place,
   so that ticad can be built for Windows and macOS without changes elsewhere: windowing, GPU
   back-end selection, configuration and cache directories, file watching, the clipboard,
   desktop notifications, printing, thread priorities and network sockets.

   **Interfaces.** winit for windows and input; wgpu for graphics (Vulkan on Linux; Metal and
   Direct3D 12 are wgpu back-ends that need no ticad code); a small ``platform`` module for
   directories and desktop services.

   **Design.** Linux on any Vulkan 1.2 driver is the only platform built and tested; CI runs
   the GPU tests on Mesa's software Vulkan driver. Windows and macOS are kept possible and
   nothing more: no build, no test, no packaging. The rule that keeps them possible is
   checked in CI by a lint: no crate other than the ``platform`` module, winit and wgpu may
   name an operating-system API or use ``cfg(target_os)``. Board files contain no
   platform-dependent bytes (:need:`ARCH_IO_001`).

