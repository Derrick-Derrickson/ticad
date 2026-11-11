Programmatic interfaces and agents
==================================

A user is a person or an agent. These are the ways in other than the mouse.

.. arch:: Engine facade
   :id: ARCH_API_001
   :status: exists
   :crates: ticad-engine
   :satisfies: REQ_UI_229, REQ_UI_236, REQ_UI_277, REQ_UI_278

   **Responsibility.** One object per open board that owns the session, the route in
   progress and the renderer, and exposes every capability as a method returning compact
   text and, where useful, an image. This is the stable, model-facing interface.

   **Interfaces.** ``Engine``; ``Reply { text, image, is_error }``; methods such as ``open``,
   ``info``, ``view``, ``probe``, ``route_begin``, ``place``, ``drc``, ``checkpoint``.

   **Design.** Exists; MCP, tl, the agent harness and the GUI are thin front-ends over it.
   The target keeps the method set and reply format stable and re-bases each method on a
   registry command (:need:`ARCH_UI_003`): ``Engine::invoke(id, params)`` is the general
   entry and the named methods remain as typed wrappers. The engine runs on the board's
   commit thread (:need:`ARCH_CORE_005`); callers hold a handle that sends commands and
   awaits replies.

.. arch:: tl command language
   :id: ARCH_API_002
   :status: exists
   :crates: ticad-dsl
   :satisfies: REQ_UI_199, REQ_UI_234, REQ_UI_235, REQ_UI_278

   **Responsibility.** A terse, line-oriented text language in which every command can be
   written, executed line by line as the text arrives.

   **Interfaces.** ``exec_line(engine, line) -> LineResult``; ``StreamExec::push(chunk)`` for
   streamed text; ``exec_script``; ``ticad exec BOARD SCRIPT`` and ``ticad send PORT`` from a
   shell.

   **Design.** Exists with short forms for routing, placement, zones, queries, checkpoints
   and DRC. Execution stops at the first line that needs attention (a rejection, an error, a
   query), which is what lets an agent's output be run while it is still being generated.
   The target adds the registry's long names: every command ID is accepted as a command name
   with its parameters in declared order or as ``name=value`` (UIG-139), generated from the
   registry so tl cannot fall behind the GUI. Short forms remain as aliases to keep agent
   scripts cheap in tokens.

.. arch:: MCP server
   :id: ARCH_API_003
   :status: exists
   :crates: ticad-mcp
   :satisfies: REQ_UI_226, REQ_UI_277

   **Responsibility.** Expose the commands as Model Context Protocol tools and the board as
   resources, over stdio or streamable HTTP.

   **Interfaces.** ``ticad mcp [BOARD] [--http ADDR]``; tools such as ``board_open``,
   ``view``, ``probe``, ``route_begin``, ``place``, ``drc``, ``exec`` (a tl script);
   resources ``ticad://board/summary``, ``rules``, ``netlist``.

   **Design.** Exists (rmcp), each tool a thin wrapper over an engine method with a typed
   argument struct. The target generates the tool list and argument schemas from the command
   registry, keeping the hand-written tools' names and parameters as they are today, so
   every command has a tool with the same parameters as its interactive form. Tool
   descriptions are the registry descriptions.

.. arch:: Inter-process API server
   :id: ARCH_API_004
   :status: partial
   :crates: ticad-dsl, ticad-api
   :satisfies: REQ_UI_226, REQ_UI_227, REQ_UI_228, REQ_UI_229, REQ_UI_230, REQ_UI_237

   **Responsibility.** Let another process drive and observe a running ticad, including its
   GUI: query and modify the board, read and set the selection and the view state, invoke any
   command by ID, group changes into one undoable commit, and learn the API version.

   **Interfaces.** A local socket carrying requests ``{id, command, params}`` and replies,
   plus subscriptions to change events; ``api.version``; ``commit.begin`` and ``commit.end``.

   **Design.** ``ticad serve PORT`` exists: tl over a loopback TCP socket against one
   engine, with ``@@rev`` and ``@@board`` requests that let the GUI's ``attach`` mode follow
   it, and the GUI can host the same server so that an outside process drives what the user
   sees. The target keeps tl as one encoding and adds a structured (JSON) encoding of the
   same registry commands. Because selection, view and appearance are headless editor state,
   they are reachable here without special cases.

.. arch:: Embedded Python and plugins
   :id: ARCH_API_005
   :status: new
   :crates: ticad-script
   :satisfies: REQ_UI_224, REQ_UI_225, REQ_UI_231, REQ_UI_232, REQ_UI_233, REQ_RUL_186, REQ_OUT_041

   **Responsibility.** Run user code inside ticad: an embedded Python interpreter with read
   and write access to every board object, each script transaction one undo step; plugins
   that register commands with names, icons, shortcuts, toolbar and menu entries, reloadable
   without a restart; a package manager for plugins and content; and scripted reports and
   installable exporters.

   **Interfaces.** A ``ticad`` Python module: ``ticad.board`` (items through the property
   table of :need:`ARCH_EDIT_004`), ``ticad.invoke(id, **params)``, ``ticad.tl("...")``,
   ``with ticad.commit("name"):`` for a transaction, ``@ticad.command(...)`` to register a
   command. ``script.run FILE``; a Python console panel.

   **Design.** CPython embedded through pyo3. The same ``ticad`` module is importable from
   an ordinary Python process, where it talks to a running ticad over the inter-process API
   (:need:`ARCH_API_004`), so a script runs unchanged inside or outside.

   *Threads.* Python never runs on the UI thread or on a worker of the job pool. Each
   running script has its own script thread, and a script is a job: it shows progress and
   can be cancelled (an interrupt is raised in the interpreter). Every call from Python into
   ticad releases the global interpreter lock for its duration, so a script that starts a
   DRC or a zone fill uses all the cores the thread limit allows while it waits; Rust
   workers never take the lock. With the standard interpreter, two scripts take turns at
   Python code but not at engine work. Where a free-threaded CPython build (3.13 or later)
   is installed, ticad uses it and scripts run in parallel. Code that Python registers
   (a command handler, a generator, a report) is always called on a script thread, so a
   Python handler cannot stall the canvas or the commit thread: it reads a snapshot and
   returns operations, which are applied as one commit.

   *Relation to tl.* tl is the command language: one line, one command, cheap in tokens,
   executed as it streams, and what the console echoes. Python is for what tl deliberately
   lacks: variables, loops, conditions, libraries and new commands. They meet at the command
   registry: ``ticad.invoke`` and a tl line call the same handler, and a command registered
   from Python has a tl form and an MCP tool like any other. Package repositories are index
   files at locations the user configures.

.. arch:: Agent harness
   :id: ARCH_API_006
   :status: exists
   :crates: ticad-agent, ticad-ui
   :satisfies: REQ_UI_277, REQ_UI_278, REQ_RTE_153, REQ_RTE_156, REQ_RTE_157, REQ_RTE_158

   **Responsibility.** Run a language model as a user of ticad: give it the goal and the
   board summary, execute the tl it writes while the response streams, return results and
   images as the next turn, and let a person watch, then accept or discard the work.

   **Interfaces.** ``Agent::new(model, config, engine, goal).run(engine, log)``; ``trait
   Model`` (the Anthropic API client, and a scripted model for tests); ``ticad agent``; the
   GUI's agent panel; ``ticad bench`` for measuring agents on routing tasks.

   **Design.** Exists. The agent has no private interface: it uses the same commands as a
   person, which is why command parity across GUI, tl and MCP is an architectural rule rather
   than a feature. The agent is the router: it draws routes itself and calls the autorouter
   as one tool among others. In the GUI an agent run is a job on a branch, with progress and
   cancel like any long operation, and accepting it is a single commit.

.. arch:: Command-line interface
   :id: ARCH_API_007
   :status: partial
   :crates: apps/ticad
   :satisfies: REQ_UI_235, REQ_RUL_167, REQ_RUL_168, REQ_LIB_088, REQ_LIB_089, REQ_LIB_182, REQ_OUT_154,
      REQ_OUT_155

   **Responsibility.** Everything that makes sense without a window, from a shell: scripted
   edits, DRC with a report and an exit status, each export and whole output jobs, imports,
   and library operations.

   **Interfaces.** The ``ticad`` binary's subcommands: today ``mcp``, ``exec``, ``serve``,
   ``send``, ``info``, ``drc``, ``view``, ``fab``, ``new``, ``netlist``, ``place``,
   ``outline``, ``agent``, ``bench``, ``gui``; to add
   ``job``, ``import``, ``lib``, and ``ticad run COMMAND_ID [params]`` for any registry
   command.

   **Design.** A subcommand opens an engine, invokes commands and exits; none needs a
   display or a GPU unless it renders. Exit status is non-zero when a command fails or, for
   ``drc``, when violations at or above the chosen severity remain.
