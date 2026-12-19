Concurrency
===========

ticad is built to use every core it is allowed. The :doc:`overview <../overview>` describes
the model as a whole and how each subsystem divides its work; these items are the mechanisms.

.. arch:: Thread model
   :id: ARCH_CORE_005
   :status: new
   :crates: ticad-core, ticad-engine, ticad-ui
   :satisfies: REQ_UI_281, REQ_UI_253, REQ_UI_293

   **Responsibility.** Say which thread does what, so that input is answered within 5 ms on
   a GPU whatever else is running, and so that no core sits idle during heavy work.

   **Interfaces.** Five kinds of thread, joined only by channels and by shared immutable
   snapshots:

   *UI thread* (one)
      Input, editor state, bounded queries on the latest snapshot, the frame and the
      present call. It never runs engine work and never waits on another thread.
   *Commit thread* (one per open board)
      Owns the ``Session``. Takes commands from a queue, applies each as one commit,
      publishes the new snapshot and its ``ChangeSet``. It is the only writer, so commits
      need no lock; it does no heavy computation itself but starts jobs and applies their
      results.
   *Worker pool* (one, shared by all boards; size set by the user)
      A work-stealing pool (rayon) that runs every job and every data-parallel kernel.
   *Service threads* (few, mostly idle)
      Network I/O for co-editing and the API, file watching, the recovery journal writer
      (append and sync of every commit), and one thread per running Python script. They
      block on the outside world so that workers, the commit thread and the UI thread
      never do.
   *GPU queues*
      Not CPU threads but a second place work runs: the render queue, fed by the UI thread,
      and a compute queue per device, fed by workers.

   **Design.** Today the GUI calls the engine on the UI thread and redraws continuously, and
   the kernels that already use rayon are called synchronously from there. The change is to
   make every such call a message. A command is sent to the commit thread and its reply
   arrives as an event; in the meantime the UI has already drawn its own feedback. Messages
   travel on lock-free channels; the "latest snapshot" is an atomically swapped pointer. No
   thread in this list ever holds a lock that another kind of thread may wait for.

.. arch:: Persistent board snapshots
   :id: ARCH_CORE_008
   :status: new
   :crates: ticad-model, ticad-core
   :satisfies: REQ_UI_194, REQ_UI_281, REQ_UI_293, REQ_UI_286

   **Responsibility.** Let any number of readers use the board while the writer changes it:
   renderer, DRC, connectivity, zone fill, route search, outputs, agents, scripts, extra
   views and network peers each hold a version that never changes under them.

   **Interfaces.** ``Snapshot { rev, board: Arc<Board>, index, connectivity, violations, .. }``;
   ``Session::snapshot() -> Arc<Snapshot>``; a published "latest" pointer readers load without
   blocking. Derived parts are filled in as the pipeline produces them, each tagged with the
   revision it is valid for.

   **Design.** ``Board`` becomes a persistent structure: each item kind lives in a chunked
   array (chunks of a few hundred items behind ``Arc``), and a commit copies only the chunks
   it touches and the short spine above them. A commit that moves one footprint on a
   200,000-track board copies a few kilobytes; every other chunk is shared with the previous
   version. The spatial index is tiled the same way, so its unchanged tiles are shared too.
   Consequences: a snapshot costs in proportion to the change; undo history, checkpoints and
   branches are old roots kept alive; a co-editing peer's confirmed and predicted boards
   (:need:`ARCH_NET_002`) differ by a few chunks; and a job started on revision *n* can
   finish on revision *n* while the user is at *n + 20*, its result then being rebased or
   discarded. Memory is reclaimed when the last reader of a version drops it; readers hold
   versions for one job at most, so stale versions do not accumulate.

.. arch:: Job scheduler, priorities and thread limit
   :id: ARCH_CORE_004
   :status: new
   :crates: ticad-core
   :satisfies: REQ_UI_255, REQ_UI_256, REQ_RTE_156, REQ_RTE_157, REQ_UI_294, REQ_UI_281

   **Responsibility.** Decide what the worker pool runs next: long operations (load, batch
   DRC, fill all, auto-routing, outputs, import, an agent run), the derived-data pipeline
   after each commit, and the short searches interactive tools ask for; with progress,
   cancellation, supersession of stale work, and a user-set limit on threads.

   **Interfaces.** ``Jobs::spawn(class, key, snapshot, FnOnce(&JobCtx) -> Result)``;
   ``JobCtx::progress(done, total)``, ``JobCtx::cancelled()``, ``JobCtx::scope(..)`` to fan
   out onto the pool; the job list read by the status bar and the API; the preference
   ``performance.max_threads``, ``--threads N`` and ``TICAD_THREADS`` for headless use.

   **Design.**

   *Classes.* Four, in priority order: **interactive** (a result the user is waiting on
   within a frame or two: route preview search, drag legalisation, table contents for a
   panel), **pipeline** (derived data for the latest commit), **foreground** (a long
   operation the user started and is watching), **background** (autosave, library indexing,
   render-cache warming, history compaction).

   *Pre-emption.* Jobs are not pre-empted by the operating system but yield co-operatively.
   Every kernel splits its work into tasks of about a millisecond (a tile, a zone, a net, a
   layer); between tasks a job of a lower class checks whether a higher class is waiting
   and, if so, stops taking tasks until it is not. An interactive request therefore waits
   for at most one task, on at most all workers, before it has the whole pool.

   *Supersession.* A job carries a key (for example ``(board, "online-drc")``). Spawning a
   job with the key of a running one marks the old one cancelled; it stops at its next task
   boundary and its partial result is dropped or, where the stage allows, kept for the tiles
   whose inputs did not change. Stale work is therefore bounded by one task, not one job.

   *Thread limit.* The pool has ``max_threads`` workers; the default is the number of cores
   the process is allowed (its affinity mask and cgroup quota, not the machine's core
   count). The limit can be changed while running: the pool is rebuilt at the next idle
   moment. Workers run at a lower operating-system priority than the UI and commit threads,
   so on a machine also running other heavy computation ticad's interaction stays sharp and
   its background work takes what is left. GPU compute does not count against the limit; the
   software rasteriser's threads do.

   *Measuring the one-task bound.* ``ticad bench latency`` times every DRC and fill task in
   wall time while interactive jobs are started. Because workers run at reduced priority, a
   worker sharing a logical CPU with any normal-priority thread gets about a tenth of it, and
   a task of a millisecond or two of CPU then takes tens of milliseconds: time that belongs to
   the other thread, not to the task. The bench therefore runs its pool at the logical CPUs
   less two by default, leaving them to the threads outside the pool (the query loop that
   stands in for the UI thread, the engine thread) and to the other work a quiet machine still
   admits; ``--threads N`` sets any other size. Its bounds are absolute: no task over 50 ms,
   an interactive start within the longest task plus 5 ms, snapshot answers within 1 ms.

   *Progress and cancel.* Every job reports progress as tasks done over tasks known, which
   is what makes progress determinate; cancel sets the flag tasks check.

.. arch:: Parallel kernels and determinism
   :id: ARCH_CORE_009
   :status: partial
   :crates: ticad-core, ticad-geom, ticad-drc, ticad-zone, ticad-conn, ticad-route, ticad-render, ticad-fab
   :satisfies: REQ_UI_293, REQ_UI_297, REQ_UI_243, REQ_RTE_146, REQ_RUL_151

   **Responsibility.** The rules every parallel computation in ticad follows, so that using
   more cores changes how long a result takes and nothing else.

   **Interfaces.** ``par_tiles(snapshot, region, tile, f)``, ``par_items(slice, f)`` and
   ``par_reduce`` helpers over rayon that enforce the rules below; kernels use these and
   do not call the pool directly.

   **Design.** rayon is already used in DRC, zone fill, connectivity, the index build and
   route variants. The rules, some already followed, all to be enforced:

   #. **Partition by the data, never by the thread count.** Work is divided into tiles of a
       fixed size in board units, or into zones, nets, layers or files. The same board gives
       the same tasks on 1 core and on 64.
   #. **Tasks are pure.** A task reads the snapshot and writes only its own output. Anything
       shared and mutable (a cache, a counter, a list of results) is forbidden inside a
       task; shared lookups are computed before the fan-out and are read-only during it.
   #. **Merge in task order.** Outputs are collected by task index, then sorted by a stable
       key where one exists (violations by check, layer, position and item UUIDs). First
       finished is never first in the result.
   #. **No floating-point reductions across tasks.** Sums and minima taken over task
       results are over integers, or are folded in task order.
   #. **Pairs are owned once.** A check between two items in different tiles belongs to the
       tile of the lower-numbered item, so it is neither missed nor duplicated.
   #. **Scratch memory is per thread.** Each worker has a reusable arena for temporary
       polygons, candidate lists and paths; tasks allocate from it and reset it, so the
       global allocator is not a point of contention. Results are moved out, not shared.
   #. **No locks on the hot path.** The resolver's area-membership cache, today behind a
       read-write lock, becomes a table computed per snapshot before the fan-out.

   A serial run is the same code on a pool of one thread, so "identical to serial" is a
   property of the design and is also tested (:need:`ARCH_CORE_010`). The granularity of
   each subsystem is tabulated in the overview.

.. arch:: Scaling and latency measurement
   :id: ARCH_CORE_010
   :status: partial
   :crates: ticad-agent, apps/ticad
   :satisfies: REQ_UI_293, REQ_UI_294, REQ_UI_296, REQ_UI_297, REQ_UI_281, REQ_RUL_150, REQ_RUL_151

   **Responsibility.** Prove the performance requirements: multi-core speed-up of the four
   named operations, identical results at every thread count and on CPU or GPU, and input
   latency under load; measured on the developer's own machine, only when it is quiet, and
   without disturbing anything else running on it.

   **Interfaces.** ``ticad bench scale BOARD [--threads 1,2,4,8]`` runs full DRC, full zone
   fill, a connectivity rebuild and fabrication output at each thread count and prints time,
   speed-up, and the serial fraction implied; ``--check`` exits non-zero below the required
   speed-up or if any result differs from the one-thread result; ``--wait-quiet [TIMEOUT]``
   and ``--quiet-cpu``, ``--quiet-gpu``, ``--quiet-run-queue``, ``--quiet-span``, ``--settle``, ``--require-gpu``, ``--quiet-attempts`` set the quiet-machine gate (the run-queue limit bounds foreign runnable threads; GPU load is taken from the per-process ``pmon`` reading, falling back to whole-GPU less own when ``pmon`` accounts for less than half of an over-limit reading or to whole-GPU when ``pmon`` is unavailable; a guarded run voids when any single quantity exceeds its limit for ``--quiet-span`` seconds in a row or its mean is at or over the limit, with default 0 meaning any over-limit sample voids; a void run is repeated at most ``--quiet-attempts`` times within the timeout, then reported not measured). The GUI's
   latency probe (:need:`ARCH_UI_001`) writes the same report format.

   **Design.** ``ticad bench`` exists for agent routing tasks and there are timing examples
   for DRC and rendering; the scaling harness is new. There are two kinds of check, run in
   different places.

   *Identity* (results byte-identical at 1, 2 and 8 threads, and between the CPU and GPU
   paths of a stage) does not depend on timing. It runs in CI on every push, on the ordinary
   hosted runner.

   *Timing* (at least 5 times faster on 8 cores than on 1 for each of the four operations
   on the largest reference board; the 5 ms input latency with the pool saturated) is only
   meaningful on an idle machine with enough cores, and there is no dedicated runner. The
   harness therefore gates itself: before measuring it samples the machine's total CPU
   utilisation and each GPU's utilisation, and starts only after both have stayed below a
   threshold for a settling period (by default under 10 per cent for 60 seconds). If the
   machine is busy it waits, up to the timeout, and then reports "not measured: machine
   busy" rather than a number; it re-samples between runs and discards and repeats a run
   during which outside load rose. It only ever observes: it reads the system's load
   counters, never signals, re-prioritises, pins or otherwise touches another process, and
   its own workers run at reduced priority like any ticad workers. Results are appended
   with the machine description to a log kept in the repository, which is the record that
   the bound is met; a release is not made without a recent passing entry.

   The report names the serial fraction of each operation because a 5 times speed-up on 8
   cores allows at most about 8.5 per cent of the one-core time to be serial; the harness
   is how the remaining serial stretches (file parsing, index merge, writing files) are
   found.

