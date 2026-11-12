## Stage 5: Completion and polish

**Goal.** Turn the complete editor of stages 1 to 4 into a package a stranger can install and
use: the last 23 requirements (project manager, help and onboarding, screen-reader labels, plugin
package manager, update notification, opt-in crash and usage reporting, database-backed
libraries, part search providers, supplier data in the BOM, version-control status in the
project tree, and the six whole-application requirements that grow with every stage: every
string translatable, every command by keyboard, MCP and tl for every command, every screen to
the guide, shortcut presets over all commands), then a conformance review of every
screen against all 140 UI guide rules, an accessibility pass, performance hardening on the
largest reference boards, a text review, user documentation, Linux packaging and the release.

**Entry condition.** `python3 scripts/stage_gate.py 4` passes. The registry, docking workspace,
preferences, library tables, plugin loading, BOM outputs, managed libraries, the latency probe
and the scaling harness all exist; this stage uses them and does not re-plan them.

**Exit condition.** `python3 scripts/stage_gate.py 5` reports all 1,221 requirements as pass;
the UIG conformance matrix has no open cell; the performance numbers hold on the RTX 4070 Ti/4070
machine; the release candidate installs and runs on a clean machine. The full list is under
*Gate*.

**Rules for the network features.** Every outbound request ticad makes on its own behalf goes
through one gate (T5.001) and is logged where the user can read it. Two features have a built-in
address, the ticad GitHub repository (one build constant, from the package metadata): the
release check, which is on by default, reads the repository's releases at most once a day and
is turned off by REQ_UI_273; and the crash report, which sends nothing itself: after a crash,
and only when the user agrees after reading the whole report, ticad opens a pre-filled issue in
the user's browser. The repository is private at present, so the release check must treat "not
reachable" (no network, not found, forbidden, rate limited) as a quiet no-result: no message,
no retry before the next day, one line in the request log. Usage data stays off with an empty
endpoint by default. Every other endpoint (package repositories, component databases, part
providers) is configured by the user or the packager and speaks a schema documented under
`docs/user/reference/schemas/`; the source tree holds no built-in supplier, service or vendor
connector, and nothing is read by scraping web pages (ARCH_LIB_006). Tests use loopback servers
only and never contact GitHub.

**Where earlier-stage files are named.** Review, text and performance tasks fix code written in
stages 1 to 4, whose module names are fixed by those stages. Such tasks name the screens or
subsystems they own; the screen catalogue (T5.018) maps each screen ID to its source module, and
a task changes only the modules of its own screens. New files of this stage are named exactly.

**Main risks.**

- *The review finds more than a small task can fix.* A review task fixes what fits its size and
  files each remaining finding in `docs/release/findings.csv` with the rule, the screen and a
  proposed fix; the orchestrator turns each into a further S task of the same form in the next
  wave. The gate requires the file to have no open row.
- *The 5 ms maximum fails on rare events.* The limit is a maximum, not a percentile, so one slow
  frame fails it. Measurement runs come first (wave 4), fixes second (wave 5), confirmation last
  (wave 6), each on the hardware GPU and on lavapipe.
- *The GPU machine is shared with the owner's CFD jobs.* Every performance run uses the
  quiet-machine wait of stage 1: it waits until CPU load and GPU utilisation have stayed below
  the thresholds for the settling period, never stops or re-prioritises other processes, and is
  repeated when foreign load made it void; a void or not-measured run is not accepted as a pass
  or as a fail.
- *Network features leak a request or a vendor.* One gate, one lint, and a test that runs the
  whole UI suite with a recording proxy and expects, in the default configuration, the daily
  release check to the ticad GitHub repository and nothing else, and nothing at all once update
  notification is turned off.
- *Late fixes break earlier tests.* Every merge runs the tests of stages 1 to 4; the last wave
  changes no behaviour, only documents and release files.

### Wave 1

Foundations of the stage: the request gate, the headless half of each feature, the documented
schemas, and the tooling the polish waves need.

#### T5.001 Outbound request gate [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015, ARCH_PLAT_001
- Depends on: none
- Files: crates/ticad-fetch/ (new crate: lib.rs, feature.rs, log.rs, testserver.rs);
  scripts/net_lint.py (new)
- Do: Create ticad-fetch, the only place ticad makes outbound HTTP requests on its own behalf.
  `fetch(feature, request)` takes a `Feature` (UpdateCheck, UsageData, PackageRepository,
  ComponentDatabase, PartProvider) and refuses with a typed error unless the preference that enables
  that feature is on and an endpoint is configured. The only built-in endpoint is the releases
  address of the ticad GitHub repository for UpdateCheck, one constant taken from the package
  metadata; crash reporting makes no request (it opens the browser through the platform layer), so
  it is not a feature of the gate. A reply of not found, forbidden or rate limited, a timeout and a
  failed connection are all the typed result `Unreachable`, which callers treat as no result.
  Requests run as jobs on the worker pool with a timeout and cancellation, never on the UI thread.
  Each request is appended to a local request log (time, feature, host, bytes) that the user can
  read. A `testserver` module (test builds only) serves canned replies on loopback and records what
  it received. `net_lint.py` fails CI if any other crate opens an HTTP client; the co-editing
  transport, the MCP and API servers and the agent's model connection are the listed exceptions.
- Tests: gate_refuses_when_feature_disabled; gate_refuses_without_endpoint; gate_logs_every_request;
  gate_request_is_cancellable; net_lint_finds_stray_client (a fixture crate with a direct client is
  reported); gate_maps_404_403_429_timeout_and_refused_connection_to_unreachable;
  only_built_in_endpoint_is_the_release_address.
- Review focus: the release address of the ticad repository is the only default endpoint in the
  source, in one place; no request path that bypasses the feature check; TLS certificate checking is
  on; the UI thread never blocks on a request (UIG-107); the exception list of the lint is minimal
  and justified.

#### T5.002 Network and data-collection preference keys [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_012, ARCH_UI_015
- Depends on: none
- Files: crates/ticad-edit/src/prefs_network.rs (new); crates/ticad-edit/tests/prefs_network.rs
  (new)
- Do: Add the user preference keys the stage's features read: `updates.notify` (on by default),
  `updates.notify_plugins`, `updates.include_prereleases`, `usage.send` (off by default),
  `usage.endpoint` (empty by default), `packages.repositories`, `parts.providers`, `help.docs_root`.
  The release address and the issue address of the ticad GitHub repository are build constants, not
  preferences; a packager's build option sets the default of `updates.notify` to off. There is no
  preference that sends crash reports automatically: a crash report leaves the machine only by the
  user's action after each crash. Secrets (provider tokens) are stored through the desktop secret
  service or named by an environment variable, never written to a project or preference file. These
  are user preferences, not design settings: nothing here travels with a project. The keys are
  registered in the stage 2 preferences schema (`Prefs`, one `register` function), so the generated
  Configure ticad dialog shows them.
- Tests: network_prefs_defaults (update notification on, usage data off with an empty endpoint, no
  repositories or providers); packager_option_turns_update_default_off;
  secrets_never_serialised_to_prefs_file; network_prefs_round_trip.
- Review focus: defaults; no key stored in the project; keys are registry properties so tl and MCP
  can read and set them.

#### T5.003 Project file inventory [S]
- Requirements: REQ_UI_238
- Architecture: ARCH_UI_015, ARCH_IO_002
- Depends on: none
- Files: crates/ticad-project/src/inventory.rs (new); crates/ticad-project/tests/inventory.rs (new)
- Do: On top of `Project::open(dir)`, add `Project::inventory()`: the project's related files
  grouped as boards, rules, libraries (project library table entries and local library folders),
  output jobs and generated outputs, and other files, each with path, kind and whether it is
  open or modified. The inventory updates from the existing file watcher. Add the registry
  commands `project.files` (list) and `project.open_file PATH`.
- Tests: req_ui_238_inventory_groups_board_rules_libraries_outputs (a fixture project yields the
  four groups with the right files); req_ui_238_inventory_updates_on_file_change;
  project_files_same_through_tl_and_mcp.
- Review focus: the inventory is computed off the UI thread; paths are relative to the project;
  a project with a KiCad project file and no `ticad.toml` still lists correctly.

#### T5.004 Recent projects store [S]
- Requirements: REQ_UI_239
- Architecture: ARCH_UI_015
- Depends on: none
- Files: crates/ticad-project/src/recent.rs (new); crates/ticad-project/tests/recent.rs (new)
- Do: A recent-projects list in the user state directory: most recent first, no duplicates, a
  fixed maximum (20), entries whose path no longer exists kept but marked missing. Opening or
  saving a project updates it. Commands `project.recent` (list), `project.open_recent N` and
  `project.clear_recent`. Today's GUI has no such list; this is new.
- Tests: req_ui_239_recent_lists_opened_projects_most_recent_first;
  req_ui_239_recent_survives_restart; recent_marks_missing_paths; recent_is_capped_and_deduplicated.
- Review focus: concurrent ticad processes do not corrupt the file (atomic replace); the list is
  user state, not preferences, so exporting preferences does not leak paths.

#### T5.005 Help page resolver and help commands [S]
- Requirements: REQ_UI_267
- Architecture: ARCH_UI_015, ARCH_UI_003
- Depends on: none
- Files: crates/ticad-edit/src/help.rs (new); crates/ticad-edit/tests/help.rs (new)
- Do: Give every registry command, panel and dialog entry a `help_page` (default: derived from
  its ID, for example `reference/commands/route.single.html`). `help.open [ID]` resolves the
  page under the installed documentation root (`share/doc/ticad/html`, or `help.docs_root`) and
  asks the desktop to open it; `help.contents` opens the guide's first page. The documentation is
  local, so help needs no network. A missing page falls back to the guide's index with a message
  naming the missing page.
- Tests: req_ui_267_help_open_resolves_command_page; req_ui_267_help_open_resolves_dialog_page;
  help_missing_page_falls_back_with_message (the desktop opener is a recorded fake).
- Review focus: no URL to a remote site; the opener goes through the platform module; IDs with
  odd characters cannot escape the documentation root.

#### T5.006 Project template catalogue and bundled templates [S]
- Requirements: REQ_UI_269
- Architecture: ARCH_UI_015, ARCH_IO_002
- Depends on: none
- Files: crates/ticad-project/src/template_catalogue.rs (new); share/templates/ (new: two-layer,
  four-layer, six-layer, each with board, rules and `template.toml`);
  crates/ticad-project/tests/template_catalogue.rs (new)
- Do: A catalogue over the bundled template directory and the user's template directory: name,
  description, layer count, preview image. `project.templates` lists them and `project.new DIR
  template=NAME` creates a project through the existing `new_from_template`. Ship three plain
  templates (2, 4 and 6 layers) whose rules name no manufacturer.
- Tests: req_ui_269_templates_listed_from_bundled_and_user_dirs;
  req_ui_269_new_project_from_each_bundled_template_opens_with_zero_drc_errors.
- Review focus: templates are vendor-neutral; a user template shadows a bundled one of the same name
  predictably; the bundled directory is never written to.

#### T5.007 Sample designs [S]
- Requirements: REQ_UI_270
- Architecture: ARCH_UI_015
- Depends on: none
- Files: share/samples/ (new: three projects with their generating tl scripts);
  crates/ticad-project/src/samples.rs (new); crates/ticad-project/tests/samples.rs (new)
- Do: Ship three sample projects made for ticad and released under ticad's licence: a small
  two-layer board, a four-layer board with planes and differential pairs, and a board with variants
  and a full output job. Each is produced by a tl script kept beside it, so it can be rebuilt.
  `samples.list` and `samples.open NAME [DIR]` copy the sample to a user directory and open the
  copy, because the installed files are read-only.
- Tests: req_ui_270_each_sample_opens_with_zero_drc_errors;
  req_ui_270_sample_opens_as_writable_copy; samples_rebuild_from_scripts_identically.
- Review focus: licence and provenance of every file (no third-party board copied in); the samples
  exercise different features; no corpus board is modified.

#### T5.008 First-run tour model [S]
- Requirements: REQ_UI_271
- Architecture: ARCH_UI_015
- Depends on: none
- Files: crates/ticad-edit/src/tour.rs (new); crates/ticad-edit/tests/tour.rs (new)
- Do: The tour as data: an ordered list of steps, each naming a panel or region ID, a title, two
  sentences of text and an optional command the user is invited to try (pan, zoom, open the
  palette). State machine: offered on first launch, next, back, skip, finished; the first-run flag
  is user state. Commands `help.tour` (start again at any time) and `help.tour_skip`.
- Tests: req_ui_271_tour_offered_on_first_launch_only;
  req_ui_271_tour_covers_main_panels_and_navigation (every default panel of the layout and pan, zoom
  and palette have a step); tour_steps_reference_existing_ids.
- Review focus: the tour is offered, not forced; a step whose panel the user has closed is skipped,
  not an error; text follows UIG-118 to UIG-127.

#### T5.009 Bug report command [S]
- Requirements: REQ_UI_276
- Architecture: ARCH_UI_015
- Depends on: none
- Files: crates/ticad-edit/src/bug_report.rs (new); crates/ticad-edit/tests/bug_report.rs (new)
- Do: `help.report_bug` builds the version block (ticad version and commit, build date, OS and
  kernel, GPU adapter, driver and back-end, CPU count, UI scale, loaded plugins with versions)
  and opens the project's issue form in the desktop browser with the block pre-filled, and
  copies the same text to the clipboard. `help.version_info` returns the block as text for tl,
  MCP and `ticad --version --verbose`. ticad itself sends nothing: the browser does.
- Tests: req_ui_276_report_bug_opens_form_prefilled_with_version_info (recorded opener; the URL
  body contains version, commit, OS and GPU); version_info_contains_no_paths_or_user_names.
- Review focus: no board content, file path, host name or user name in the block; the block is
  URL-encoded correctly and short enough for a URL; the issue address is one build constant.

#### T5.010 Crash capture to a local file [S]
- Requirements: REQ_UI_274
- Architecture: ARCH_UI_015
- Depends on: none
- Files: apps/ticad/src/crash.rs (new); apps/ticad/tests/crash.rs (new);
  docs/user/reference/schemas/crash-report.md (new)
- Do: A panic hook and fatal-signal handler that write a crash record (ticad version and commit,
  platform block, thread name, backtrace, the last 50 command IDs without parameters; no board
  content, path or name) to the user state directory and nothing else. The record's JSON schema and
  its readable text form are documented. Nothing is sent or opened in this task; the hook must not
  interfere with the recovery journal, which is what restores the board.
- Tests: req_ui_274_crash_writes_local_record_and_sends_nothing (a child process panics; the record
  exists and the loopback server saw no request); crash_record_matches_documented_schema;
  crash_record_has_no_paths_or_parameters.
- Review focus: the handler is async-signal-safe where it must be; a panic on a worker thread is
  captured too; recovery of the board still works after a crash.

#### T5.011 Usage data recorder [S]
- Requirements: REQ_UI_275
- Architecture: ARCH_UI_015
- Depends on: none
- Files: crates/ticad-edit/src/usage.rs (new); crates/ticad-edit/tests/usage.rs (new);
  docs/user/reference/schemas/usage-data.md (new)
- Do: When and only when `usage.send` is on, count command invocations by command ID and origin
  (GUI, tl, MCP, agent) per day, with the ticad version and a random installation ID that the user
  can reset. No parameters, file names, net names, board sizes or timings of individual actions.
  `usage.show` returns exactly what would be sent. With the preference off nothing is recorded at
  all.
- Tests: req_ui_275_nothing_recorded_while_opted_out; req_ui_275_record_holds_only_ids_and_counts;
  usage_record_matches_documented_schema; usage_installation_id_resets.
- Review focus: anonymity: nothing that identifies a person, machine or design; recording costs no
  measurable time on the commit path.

#### T5.012 Release list reader and version comparison [S]
- Requirements: REQ_UI_272
- Architecture: ARCH_UI_015
- Depends on: none
- Files: crates/ticad-project/src/update_feed.rs (new); crates/ticad-project/tests/update_feed.rs
  (new); docs/user/reference/schemas/release-list.md (new)
- Do: Read the release list of the ticad GitHub repository as its releases interface returns it (a
  JSON array with tag name, draft and pre-release flags, publication date and page address per
  release): `ReleaseList::parse` and `newer_than(current)` with semantic-version ordering of the
  tags, drafts ignored and pre-releases ignored unless the user asks for them. Document the fields
  ticad reads. Pure parsing and comparison here; fetching and the notification come in wave 2.
- Tests: req_ui_272_release_list_reports_newer_release (a recorded reply as fixture);
  release_list_ignores_drafts_and_prereleases_by_default;
  release_list_rejects_malformed_document_without_panic;
  tag_with_and_without_v_prefix_compare_equal.
- Review focus: only documented fields are read, unknown ones ignored; malformed or hostile input
  cannot crash or hang the parser; the fixture is a recorded reply, the test contacts nothing.

#### T5.013 Package format and repository index [S]
- Requirements: REQ_UI_233
- Architecture: ARCH_API_005
- Depends on: none
- Files: crates/ticad-script/src/pkg/manifest.rs (new); crates/ticad-script/src/pkg/index.rs (new);
  crates/ticad-script/tests/pkg_format.rs (new); docs/user/reference/schemas/package.md (new)
- Do: Define and document the package: an archive with `package.toml` (identifier, name, version,
  kind: plugin, library, template, colour theme or shortcut preset; ticad version range; licence;
  files) and its content; and the repository index: a JSON list of packages with versions, archive
  addresses and SHA-256 digests. Parsers, validation and version-range matching. A repository is any
  address serving that index, including a local directory.
- Tests: req_ui_233_manifest_and_index_parse_and_validate; pkg_rejects_path_traversal_in_file_list;
  pkg_version_range_matching.
- Review focus: an archive cannot write outside its install directory; identifiers are stable and
  case-insensitive-unique; nothing in the format names a hosting service.

#### T5.014 Part record and provider interface [S]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006
- Depends on: none
- Files: crates/ticad-lib/src/provider/mod.rs (new); crates/ticad-lib/src/provider/record.rs (new);
  crates/ticad-lib/tests/provider_record.rs (new); docs/user/reference/schemas/part-provider.md
  (new)
- Do: Define `PartRecord` (manufacturer, part number, description, parametric values with units,
  lifecycle state, offers with distributor name, stock, price breaks and currency, lead time,
  data-sheet address, footprint and 3D model downloads with digest) and `trait PartProvider {
  search(query) -> Vec<PartRecord>; get(id); capabilities() }`. Document the REST schema a provider
  endpoint speaks (search, part detail, file download). Every field beyond manufacturer and part
  number is optional, so a small in-house service qualifies.
- Tests: req_lib_104_part_record_round_trips_documented_schema;
  part_record_tolerates_missing_optional_fields; provider_trait_object_is_send (usable from jobs).
- Review focus: the schema names no supplier and assumes no particular catalogue; money is a decimal
  with a currency, not a float; the record carries its provider name and fetch time.

#### T5.015 Component record connector and SQL connector [M]
- Requirements: REQ_LIB_092
- Architecture: ARCH_LIB_006
- Depends on: none
- Files: crates/ticad-lib/src/database/mod.rs (new); crates/ticad-lib/src/database/sql.rs (new);
  crates/ticad-lib/tests/database_sql.rs (new); docs/user/reference/schemas/database-library.md
  (new)
- Do: Define `trait ComponentSource { tables(); records(table, filter); record(key) }` giving
  `ComponentRecord` (part number, parameters, footprint link as library and item name, 3D model
  link), and a library configuration file that maps the source's columns to those fields. The first
  connector reads an SQLite database file with read-only access. Document the configuration file and
  the mapping. Queries run as jobs; results are cached per session and refreshed on request.
- Tests: req_lib_092_sql_connector_reads_part_number_parameters_footprint_and_model_links (a fixture
  database); database_library_config_maps_columns; database_bad_mapping_reports_column_by_name;
  database_opened_read_only.
- Review focus: parameterised queries only; the database is never written; a missing footprint link
  is reported per record, not as a failed library.

#### T5.016 Accessibility tree audit tool [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: none
- Files: crates/ticad-ui/src/testkit/a11y.rs (new); crates/ticad-ui/tests/a11y_audit.rs (new)
- Do: A test helper that takes the AccessKit tree of a headless screen and reports every interactive
  node without a role, without a name, with a name that is not unique in its window, or without its
  state (checked, expanded, disabled, value) (UIG-131). Run it on the main window in its default
  layout as the first acceptance test; later tasks run it on every screen. It extends the stage 2 UI
  test kit (`ticad-ui/src/testkit.rs`) and the accessibility helpers of stage 2, and adds no second
  way of starting the app headless.
- Tests: req_ui_264_default_window_controls_have_role_name_and_state;
  a11y_audit_reports_unlabelled_fixture_widget.
- Review focus: the helper reads the published tree, not egui internals, so it sees what a screen
  reader sees; icon-only buttons are named by their command label, not their icon name.

#### T5.017 UIG conformance matrix tooling [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: none
- Files: scripts/uig_matrix.py (new); docs/release/uig/README.md (new); docs/release/findings.csv
  (new)
- Do: A script that reads the 140 rules and their check kind (review, test, lint, measure) from
  `ui_design_guide.rst` and the screen list from the catalogue, and keeps
  `docs/release/uig/matrix.csv`: one row per rule and applicable screen with status (pass, fail, not
  applicable with a reason), the evidence (test name, lint, measurement file or screenshot) and the
  reviewing task. `--check` fails on any empty or failing cell. Also create the findings file with
  its columns (ID, rule or area, screen, finding, proposed fix, status).
- Tests: uig_matrix_lists_all_140_rules; uig_matrix_check_fails_on_empty_cell;
  uig_matrix_rejects_not_applicable_without_reason.
- Review focus: every rule in the guide appears, including UIG-135 to UIG-140; a rule cannot be
  marked pass without evidence.

#### T5.018 Screen catalogue and screenshot harness [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011, ARCH_UI_002
- Depends on: none
- Files: crates/ticad-ui/src/testkit/catalogue.rs (new); crates/ticad-ui/tests/screens.rs (new);
  scripts/uishots.sh (new); docs/release/uig/screens.csv (new)
- Do: Enumerate every screen from the running application, not by hand: every panel ID, every dialog
  and each of its pages, every canvas tool with its states (idle, in progress, rejected), context
  menus, the palette, the message bar kinds and the empty-window placeholder. For each, a headless
  routine brings it up on a sample board and writes screenshots in the light and dark themes at 100,
  150 and 200 % scale. `screens.csv` records screen ID, kind, source module and owning review task.
  A test fails if a registered panel, dialog or tool has no catalogue entry. The catalogue is built
  on the screen registration of the stage 2 conformance harness (which stages 3 and 4 kept filled)
  and on the stage 2 UI test kit; this task adds the states, scales and the CSV, not a second
  harness.
- Tests: catalogue_covers_every_registered_panel_dialog_and_tool;
  screenshots_are_deterministic_on_lavapipe; catalogue_screens_csv_is_current.
- Review focus: nothing is listed by hand that could be read from the registry; screenshots are
  stable enough to diff; plugin-contributed screens are excluded by a rule, not by omission.

#### T5.019 Release performance harness [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: none
- Files: scripts/perf_release.sh (new); scripts/perf_report.py (new); bench/release/README.md (new)
- Do: One script that runs the existing measurements in their release form on the largest reference
  boards: the latency probe with the worker pool saturated (maximum per event class), the frame-rate
  bench, `ticad bench scale` at 1, 2, 4 and 8 threads, and each GPU compute stage on and off with a
  result comparison. Every measurement starts with the quiet-machine wait of stage 1 (`ticad bench
  wait-quiet`) and runs under its guard, so the script may wait for hours for the machine to become
  quiet. It records the machine (CPU, both GPUs, driver, kernel) and the load samples before, during
  and after, and writes one dated directory under `bench/release/`. `perf_report.py` turns a run
  into a pass or fail table against the limits (5 ms maximum, 30 frames per second, 5 times at 8
  cores, identical results GPU on and off) and marks a run *void* when the guard saw foreign load
  above the thresholds, and *not measured* when the wait timed out.
- Tests: perf_report_flags_single_event_over_5ms; perf_report_voids_run_under_foreign_load;
  perf_release_dry_run_on_lavapipe (the script completes on a small board in CI).
- Review focus: the script never stops, signals or re-prioritises any process it did not start; the
  maximum is reported, never a percentile; thresholds come from the requirements, not from the
  script.

#### T5.020 User documentation skeleton and build [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: none
- Files: docs/user/conf.py (new); docs/user/index.rst (new); docs/user/build.sh (new);
  docs/user/style.rst (new)
- Do: A Sphinx project for the user documentation, built like the requirements and architecture
  documents: user guide, reference (commands, tl, MCP, schemas), scripting guide. The HTML build is
  self-contained (no remote fonts, scripts or images) because it is installed and opened offline by
  `help.open`. `style.rst` fixes the writing rules: British spelling, the glossary terms, UIG-118 to
  UIG-127 for any quoted label, one task per page.
- Tests: docs_user_build_has_no_warnings; docs_user_html_has_no_remote_references (a scan of the
  built HTML).
- Review focus: the build runs offline; the table of contents matches the tasks of waves 4 and 5.

#### T5.021 String and message inventory [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: none
- Files: scripts/text_inventory.py (new); docs/release/text/README.md (new)
- Do: A script that lists every user-visible string with its source location and kind: `tr!`
  strings, command labels and descriptions, error and warning messages of every crate, tl and
  MCP replies, CLI help text. Output is one CSV per area under `docs/release/text/` with a
  review column. It also reports user-visible strings that bypass `tr!`.
- Tests: text_inventory_finds_fixture_strings; text_inventory_reports_untranslated_literal.
- Review focus: engine error enums and their display text are included, not only UI labels; the
  split into areas matches the text review tasks of wave 4.

#### T5.022 Install tree and distribution script [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001, ARCH_API_007
- Depends on: none
- Files: scripts/dist.sh (new); packaging/README.md (new); packaging/layout.toml (new)
- Do: Define the install tree (`bin/ticad`, `share/ticad/{templates,samples,presets}`,
  `share/doc/ticad/html`, `share/applications`, `share/icons`, `share/metainfo`, `share/mime`,
  `share/licenses/ticad`) and a script that stages it from a release build into a directory.
  ticad finds its data relative to the binary, with an override, so the tree works under `/usr`,
  `/opt` and an unpacked tarball. This replaces the ad hoc packaging step in CI.
- Tests: dist_tree_matches_layout; ticad_finds_data_relative_to_binary (run from a staged tree in
  a temporary directory).
- Review focus: no absolute path baked into the binary; nothing OS-specific outside the platform
  module, so Windows and macOS stay possible.

### Wave 2

The visible half of each feature, the remaining connectors, and screen-reader labels screen by
screen.

#### T5.023 Project panel [S]
- Requirements: REQ_UI_238, REQ_UI_241
- Architecture: ARCH_UI_015, ARCH_UI_010
- Depends on: T5.003
- Files: crates/ticad-ui/src/panels/project.rs (new); crates/ticad-ui/tests/project_panel.rs (new)
- Do: The Project panel (hidden by default, panel ID `project`): a tree of the inventory groups
  Boards, Rules, Libraries, Outputs and Other. Activating a board opens it as a tab; rules open the
  Rules panel; a library opens the library browser at that library; an output opens with the
  desktop's default application. Modified and missing files are marked by icon and text. Opening a
  board file sets the project context from its folder. The tree hosts the stage 4 version-control
  status widget, so each file row carries its status badge and text.
- Tests: req_ui_238_project_panel_shows_board_rules_libraries_outputs (UI test with screenshot);
  req_ui_238_opening_board_sets_project_context; project_panel_activates_each_kind;
  req_ui_241_version_control_status_of_each_file_shown_in_project_tree (UI test in a Git working
  copy: modify, stage, add and ignore files; each row of the Project panel shows its state as icon
  and text and follows a commit).
- Review focus: UIG-019, UIG-021 (panel rules), UIG-100 to UIG-103 (tree), UIG-133 (state not by
  colour alone); the tree is filled off the UI thread.

#### T5.024 Recent projects in the placeholder and File menu [S]
- Requirements: REQ_UI_239
- Architecture: ARCH_UI_015, ARCH_UI_001
- Depends on: T5.004
- Files: crates/ticad-ui/src/recent_menu.rs (new); crates/ticad-ui/tests/recent_menu.rs (new)
- Do: Show the recent list in File ▸ Open Recent (with Clear List) and in the empty-window
  placeholder (UIG-017), each entry with project name and shortened folder, missing ones
  disabled with the reason in the tooltip. The palette lists recent projects under "Open
  Recent". The placeholder itself exists from stage 2; this task feeds it.
- Tests: req_ui_239_open_recent_menu_lists_projects; req_ui_239_placeholder_lists_recent_projects
  (screenshot); recent_entry_opens_project_from_keyboard.
- Review focus: UIG-017, UIG-018 (same-name projects told apart by folder), UIG-008 (disabled,
  not hidden).

#### T5.025 New Project page with template choice [S]
- Requirements: REQ_UI_269
- Architecture: ARCH_UI_015
- Depends on: T5.006
- Files: crates/ticad-ui/src/dialogs/new_project.rs (new); crates/ticad-ui/tests/new_project.rs
  (new)
- Do: The Create Project dialog: a template list with preview and description (bundled and user
  templates), project name and folder, and a Create Project button. An empty project is the first
  entry. Save Project as Template… adds to the user templates through the existing archive
  interface.
- Tests: req_ui_269_create_project_offers_templates (screenshot shows the three bundled templates
  and Empty); req_ui_269_created_project_matches_template;
  new_project_refuses_non_empty_folder_with_message.
- Review focus: UIG-090 to UIG-092 (a decision dialog, verb title, action-named button); UIG-113 to
  UIG-117 for the error message; the folder chooser is the desktop's.

#### T5.026 Sample designs in the Help menu and placeholder [S]
- Requirements: REQ_UI_270
- Architecture: ARCH_UI_015
- Depends on: T5.007
- Files: crates/ticad-ui/src/samples_menu.rs (new); crates/ticad-ui/tests/samples_menu.rs (new)
- Do: Help ▸ Sample Designs lists the shipped samples with a one-line description each; choosing one
  asks where to put the copy (default: the user's documents folder under `ticad/samples`) and opens
  it. The placeholder offers "Open a Sample Design" when the recent list is empty.
- Tests: req_ui_270_sample_opens_from_help_menu;
  req_ui_270_placeholder_offers_samples_when_no_recent_projects.
- Review focus: UIG-009 (Help menu contents), UIG-017; an existing copy is reopened, not silently
  overwritten.

#### T5.027 First-run tour overlay [S]
- Requirements: REQ_UI_271
- Architecture: ARCH_UI_015, ARCH_REND_004
- Depends on: T5.008
- Files: crates/ticad-ui/src/tour_overlay.rs (new); crates/ticad-ui/tests/tour_overlay.rs (new)
- Do: Draw the tour: on first launch an inline message offers "Take the Tour" and "Not Now"; a
  running tour outlines the step's region and shows a small callout with title, text, Back, Next and
  End Tour, opening a sample board for the navigation steps. The tour never blocks input to the rest
  of the window and ends cleanly if the user starts working.
- Tests: req_ui_271_first_launch_offers_tour (screenshot);
  req_ui_271_tour_walks_panels_and_navigation (every step highlights an on-screen region);
  tour_is_keyboard_operable; tour_not_offered_on_second_launch.
- Review focus: UIG-113 to UIG-117 (offer as an inline message, not a modal dialog), UIG-130
  (keyboard), UIG-132 (callout at 200 %), the 5 ms rule while the overlay is up.

#### T5.028 Context help in panels, dialogs and the palette [S]
- Requirements: REQ_UI_267
- Architecture: ARCH_UI_015, ARCH_UI_003
- Depends on: T5.005
- Files: crates/ticad-ui/src/context_help.rs (new); crates/ticad-ui/tests/context_help.rs (new)
- Do: F1 opens the page of whatever has focus: the active tool on the canvas, the focused panel,
  the open dialog or page, the highlighted palette entry or the hovered menu item. Every dialog
  has a Help button; Help ▸ ticad Handbook opens the contents; What's This follows the standard
  shortcut. All go through `help.open`.
- Tests: req_ui_267_f1_in_dialog_opens_its_page; req_ui_267_f1_on_palette_entry_opens_command_page;
  req_ui_267_f1_with_tool_active_opens_tool_page; every_dialog_has_help_button.
- Review focus: UIG-009, UIG-068 to UIG-072 (F1 not rebound by a preset), no dialog opened from a
  dialog (UIG-091).

#### T5.029 Crash report: review, consent and pre-filled GitHub issue [S]
- Requirements: REQ_UI_274
- Architecture: ARCH_UI_015
- Depends on: T5.010, T5.002, T5.009
- Files: crates/ticad-ui/src/crash_notice.rs (new); crates/ticad-project/src/crash_issue.rs (new);
  crates/ticad-ui/tests/crash_notice.rs (new)
- Do: On the start after a crash, an inline message says that ticad closed unexpectedly, that the
  board was restored from the recovery journal, and offers Review Crash Report… and Dismiss. Review
  opens a dialog showing the whole report exactly as it would be submitted (version, platform,
  backtrace, recent command IDs), a field for what the user was doing, and the buttons Open Issue on
  GitHub and Cancel. Only Open Issue does anything outside the machine: it opens the new-issue page
  of the ticad GitHub repository in the user's browser, pre-filled with a title and the report as
  the body, for the user to read again and submit there. ticad itself makes no request and attaches
  no board content; a report too long for an address is shortened in the body and the full text is
  copied to the clipboard and saved to a file the dialog names, for the user to attach. With Dismiss
  or Cancel nothing leaves the machine and the record stays in the state directory. There is no
  setting that reports automatically.
- Tests: req_ui_274_after_crash_nothing_opened_or_sent_without_consent (a child process crashes and
  restarts: the recorded opener and the recording proxy saw nothing until Open Issue is pressed);
  req_ui_274_report_shown_in_full_before_issue_is_opened (the dialog text equals the record's text
  form); req_ui_274_consent_opens_prefilled_issue_on_ticad_repository (the opened address is the
  repository's new-issue page and its decoded body is the text shown);
  crash_issue_body_within_address_limit_and_full_text_offered;
  crash_report_contains_no_board_content_paths_or_names.
- Review focus: consent is per crash and after the full text; the text shown is byte for byte what
  the issue is pre-filled with; UIG-090 to UIG-092 and UIG-113 to UIG-117; the browser is opened
  through the platform layer and recorded in the request log; the issue address is the build
  constant the bug report command uses.

#### T5.030 Usage data sending [S]
- Requirements: REQ_UI_275
- Architecture: ARCH_UI_015
- Depends on: T5.011, T5.001, T5.002
- Files: crates/ticad-project/src/usage_send.rs (new); crates/ticad-project/tests/usage_send.rs
  (new)
- Do: When `usage.send` is on and an endpoint is configured, send the day's record at most once a
  day as a background job through the gate; otherwise never. Turning the preference off deletes the
  unsent records and stops recording at once.
- Tests: req_ui_275_nothing_sent_without_opt_in (a scripted session with the default preferences;
  the loopback server sees no request); req_ui_275_sent_record_is_anonymous_and_matches_schema;
  usage_opt_out_deletes_pending_records.
- Review focus: no identifier beyond the resettable installation ID; no IP-derived or timing data
  added by ticad; the job has the lowest priority.

#### T5.031 Updates and data collection preference pages [S]
- Requirements: REQ_UI_273, REQ_UI_274, REQ_UI_275
- Architecture: ARCH_UI_015, ARCH_UI_012
- Depends on: T5.002, T5.001
- Files: crates/ticad-ui/src/dialogs/prefs_network.rs (new); crates/ticad-ui/tests/prefs_network.rs
  (new)
- Do: Two pages in Configure ticad…: *Updates* (notify about new ticad releases, on by default, with
  a line saying that it reads the ticad GitHub releases once a day; notify about plugin updates;
  include pre-releases; Check Now) and *Data Collection* (send anonymous usage data, off by default,
  with its endpoint, a plain description of what is sent and Show What Would Be Sent; a paragraph
  saying that crash reports are never sent automatically and how the review and GitHub issue work,
  with Show Last Crash Report; and View Request Log). Switches apply at once and both pages have
  Reset to Defaults.
- Tests: req_ui_273_updates_page_switch_turns_notification_off;
  req_ui_274_no_automatic_crash_reporting_setting_exists (screenshot of the page in a fresh
  profile); req_ui_275_usage_data_is_off_by_default; prefs_network_reset_restores_defaults (updates
  on, usage off).
- Review focus: UIG-093, UIG-094; the descriptions say exactly what is sent in plain words (UIG-118
  to UIG-127); no pre-ticked consent; the request log is readable from here.

#### T5.032 Update check and notification [S]
- Requirements: REQ_UI_272, REQ_UI_273
- Architecture: ARCH_UI_015, ARCH_UI_013
- Depends on: T5.012, T5.001, T5.002
- Files: crates/ticad-ui/src/update_notice.rs (new); crates/ticad-project/src/update_check.rs (new);
  crates/ticad-ui/tests/update_notice.rs (new)
- Do: When `updates.notify` is on (the default), read the release list of the ticad GitHub
  repository at most once a day as a background job through the gate and, when a newer release
  exists, show one inline message with the version, Release Notes (opens the release page) and Don't
  Show Again for This Version. ticad does not download or install anything. With `updates.notify`
  off there is no request and no message (REQ_UI_273). The repository is private at present and may
  be unreachable for other reasons: an `Unreachable` result (not found, forbidden, rate limited, no
  network, timeout) gives no message and no status-bar note, is written once to the request log, and
  is not retried before the next day.
- Tests: req_ui_272_newer_release_on_github_shows_notification (loopback server standing in for the
  releases address; screenshot); req_ui_272_check_is_on_by_default_and_at_most_daily;
  req_ui_273_disabled_notifications_make_no_request_and_show_nothing;
  update_check_unreachable_repository_is_quiet (404, 403, 429, refused connection and timeout: no
  message, one log line, next attempt a day later); update_check_never_delays_start_up.
- Review focus: the message is not modal and not repeated (UIG-113 to UIG-117); the request carries
  nothing but the ticad version in its client name (no installation ID); the first-run tour says
  that the check exists and where to turn it off; network failure never delays start-up.

#### T5.033 Package manager core [M]
- Requirements: REQ_UI_233
- Architecture: ARCH_API_005
- Depends on: T5.013, T5.001, T5.002
- Files: crates/ticad-script/src/pkg/manager.rs (new); crates/ticad-script/src/pkg/repo.rs (new);
  crates/ticad-script/src/pkg/install.rs (new); crates/ticad-script/tests/pkg_manager.rs (new)
- Do: The package manager behind registry commands: `pkg.repo_add`, `pkg.repo_remove`, `pkg.refresh`
  (fetch the index of each configured repository), `pkg.search`, `pkg.install`, `pkg.update`,
  `pkg.remove`, `pkg.list`, and `pkg.install_file` for an archive on disk. Installation verifies the
  digest, unpacks into the user data directory, and registers the content with the existing loaders:
  plugins with the plugin loader (commands appear without a restart), libraries with the library
  table, templates, themes and shortcut presets with their catalogues. Removal undoes exactly that.
  The repository list is empty by default.
- Tests: req_ui_233_discover_install_update_remove_from_repository (a loopback repository with two
  versions of a plugin; the plugin's command appears, changes on update and disappears on removal);
  req_ui_233_install_content_package_adds_library; pkg_rejects_digest_mismatch;
  pkg_failed_install_leaves_no_partial_files; pkg_commands_same_through_tl_and_mcp.
- Review focus: installs are atomic and confined to the package directory; the ticad version range
  is enforced; a plugin runs with the user's rights, so the install command states that and names
  the repository; no default repository.

#### T5.034 HTTP component record connector [S]
- Requirements: REQ_LIB_092
- Architecture: ARCH_LIB_006
- Depends on: T5.015, T5.001
- Files: crates/ticad-lib/src/database/http.rs (new); crates/ticad-lib/tests/database_http.rs (new);
  docs/user/reference/schemas/component-service.md (new)
- Do: A `ComponentSource` that reads records from an HTTP service: categories, the parts of a
  category, and one part by key, in a documented JSON schema, with a token taken from the secret
  store. Responses are cached with the service's cache headers and usable offline from the last good
  copy, marked stale.
- Tests: req_lib_092_http_connector_reads_records_from_documented_schema (loopback service);
  database_http_offline_uses_stale_cache_and_says_so; database_http_requires_feature_enabled.
- Review focus: the schema is ticad's own documented one, not a named product's; the token never
  appears in logs or project files; all requests pass the gate.

#### T5.035 ODBC component record connector [S]
- Requirements: REQ_LIB_092
- Architecture: ARCH_LIB_006
- Depends on: T5.015
- Files: crates/ticad-lib/src/database/odbc.rs (new); crates/ticad-lib/tests/database_odbc.rs (new)
- Do: A `ComponentSource` over ODBC behind the cargo feature `odbc`, so any database with a driver
  can serve component records through the same column mapping. The connection string comes from the
  library configuration with the password from the secret store. The feature is on in release builds
  and loads the driver manager at run time, so ticad starts without it.
- Tests: req_lib_092_odbc_connector_reads_records (against the SQLite ODBC driver in CI; skipped
  with a clear message when no driver manager is installed);
  database_odbc_missing_driver_reports_cleanly.
- Review focus: read-only use; parameterised queries; no hard link-time dependency on a driver
  manager; errors name the data source and the column.

#### T5.036 Database library as a library kind [S]
- Requirements: REQ_LIB_092
- Architecture: ARCH_LIB_006, ARCH_LIB_001
- Depends on: T5.015
- Files: crates/ticad-lib/src/database/library.rs (new); crates/ticad-lib/tests/database_library.rs
  (new)
- Do: Register "database" as a library kind in the library table: its items are component records,
  each resolved through its footprint link to a footprint in another library and through its model
  link to a 3D model. Placing or updating a component from a record copies the part number and
  parameters into the component's fields, so they reach the BOM through the existing component
  parameter export. The library browser lists the records with their parameters as columns without
  new UI code.
- Tests: req_lib_092_database_record_resolves_footprint_and_3d_model;
  req_lib_092_placed_component_carries_record_parameters;
  database_library_unresolved_link_is_a_library_check_finding.
- Review focus: the record is the source of fields, the footprint library stays the source of
  geometry; record lookups never run on the UI thread; works with any `ComponentSource`.

#### T5.037 HTTP part provider connector [S]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006
- Depends on: T5.014, T5.001
- Files: crates/ticad-lib/src/provider/http.rs (new); crates/ticad-lib/tests/provider_http.rs (new)
- Do: The reference `PartProvider` for an endpoint that speaks the documented REST schema:
  search with paging, part detail, and file download with digest check. Rate limiting and
  retry-after are honoured; results carry the provider's name and the fetch time.
- Tests: req_lib_104_http_provider_returns_parametrics_lifecycle_and_availability (loopback
  endpoint); provider_http_download_verifies_digest; provider_http_honours_rate_limit.
- Review focus: only the documented schema is spoken; no HTML is parsed anywhere; the endpoint
  address is entirely the user's.

#### T5.038 Local catalogue part provider [S]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006
- Depends on: T5.014
- Files: crates/ticad-lib/src/provider/file.rs (new); crates/ticad-lib/tests/provider_file.rs (new)
- Do: A `PartProvider` over a local folder of catalogue files (JSON in the documented record
  schema, or CSV with a column mapping) with footprints and models beside them. It needs no
  network, serves as the second provider that proves independence from any single source, and
  is the fixture for UI tests.
- Tests: req_lib_104_file_provider_searches_local_catalogue; provider_file_csv_mapping;
  provider_file_search_is_deterministic.
- Review focus: parametric search treats units properly (10k equals 10 kΩ) using the existing
  units module; large catalogues are indexed off the UI thread.

#### T5.039 Provider configuration and registry [S]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006, ARCH_UI_012
- Depends on: T5.014, T5.002
- Files: crates/ticad-lib/src/provider/registry.rs (new);
  crates/ticad-ui/src/dialogs/prefs_providers.rs (new); crates/ticad-lib/tests/provider_registry.rs
  (new)
- Do: The list of configured providers (name, kind, address or folder, token reference, enabled,
  order) with commands `parts.provider_add`, `parts.provider_remove`, `parts.provider_test` and a
  *Part Providers* preferences page. `parts.search QUERY` fans out to the enabled providers in
  parallel as one cancellable job and merges results, grouped by manufacturer part number with the
  offers of each provider kept apart. No provider is configured by default.
- Tests: req_lib_104_search_merges_two_configured_providers;
  req_lib_104_no_provider_configured_by_default; provider_failure_does_not_hide_other_results.
- Review focus: no supplier name in defaults, examples or tests; one slow provider does not delay
  the others; UIG-093, UIG-094 for the page.

#### T5.040 Supplier data columns in the BOM [S]
- Requirements: REQ_OUT_076
- Architecture: ARCH_OUT_006, ARCH_LIB_006
- Depends on: T5.014
- Files: crates/ticad-fab/src/bom_supplier.rs (new); crates/ticad-fab/tests/bom_supplier.rs (new)
- Do: Add BOM columns fed by a list of `PartProvider` objects (the configured providers at run time,
  a fixture provider in the tests), looked up by each group's manufacturer part number (and its
  alternates): unit price at the build quantity, extended price, currency, stock, lead time,
  lifecycle state, provider name and data date; template placeholders `{supplier:price}`,
  `{supplier:stock}`, `{supplier:lifecycle}` and so on, and a board total.
  `bom.refresh_supplier_data` fetches as a job and stores a snapshot beside the project; BOM
  generation reads only the snapshot, so output is deterministic and works offline, and every row
  states the snapshot date.
- Tests: req_out_076_bom_has_price_availability_and_lifecycle_from_configured_source (a fixture
  provider; CSV compared with a golden file);
  req_out_076_bom_without_snapshot_leaves_columns_empty_and_says_so;
  bom_supplier_output_is_deterministic; bom_price_break_selected_by_build_quantity.
- Review focus: generation itself makes no network request; prices are decimals with a currency and
  are never summed across currencies; a part with no match is reported, not dropped.

#### T5.041 Screen-reader labels: window frame, menus, toolbars, status bar [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: T5.016
- Files: the modules of the menubar, main toolbar, toolbox, tool options bar, status bar, message
  bar and board tabs in crates/ticad-ui; crates/ticad-ui/tests/a11y_shell.rs (new)
- Do: Run the audit on the window frame and fix every finding: icon-only buttons take their
  command's label, status fields are named ("Cursor position", "Active layer"), toolbox buttons
  expose checked state, message bars are announced as alerts with their actions.
- Tests: req_ui_264_shell_controls_labelled (audit reports nothing for the frame regions);
  status_fields_have_names_and_values; message_bar_is_announced.
- Review focus: UIG-131; names are the visible labels where there are any; live regions do not
  announce every cursor move.

#### T5.042 Screen-reader labels: default panels [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: T5.016
- Files: the modules of the Properties, Layers, Objects, Nets, Selection filter, Console,
  Violations, Agent and History panels in crates/ticad-ui;
  crates/ticad-ui/tests/a11y_panels_default.rs (new)
- Do: Run the audit on the nine default panels and fix every finding. Property rows pair label and
  value; the layer list exposes each row's visibility, colour name and active state; tables expose
  rows, columns, sort state and selection; the transcript is a readable log.
- Tests: req_ui_264_default_panels_labelled; layer_row_exposes_visibility_and_active_state;
  table_exposes_sort_and_selection.
- Review focus: UIG-131, UIG-133 (a layer's colour is also named in text); large tables expose the
  visible rows and the total, not thousands of nodes.

#### T5.043 Screen-reader labels: remaining panels and editors [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: T5.016
- Files: the modules of the Search, Overview, Comments, Rules, library browser, footprint and
  padstack editor, Git, co-editing, 3D viewer and fabrication viewer panels in crates/ticad-ui;
  crates/ticad-ui/tests/a11y_panels_other.rs (new)
- Do: Run the audit on every panel outside the default layout and fix every finding, including the
  side panels of the footprint editor, the 3D viewer and the fabrication data viewer.
- Tests: req_ui_264_remaining_panels_labelled; rules_table_cells_have_names.
- Review focus: UIG-131; panels added in stages 3 and 4 follow the same naming as the default ones;
  no label is a raw identifier.

#### T5.044 Screen-reader labels: dialogs and preference pages [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: T5.016
- Files: the modules of Configure ticad…, Board Setup, shortcut and toolbar configuration, output,
  import and export dialogs in crates/ticad-ui; crates/ticad-ui/tests/a11y_dialogs.rs (new)
- Do: Run the audit on every dialog and every page of the two settings collections and fix every
  finding: each field has a label tied to it, groups have names, the sidebar exposes the current
  page, validation errors are tied to their field.
- Tests: req_ui_264_dialogs_and_pages_labelled; validation_error_is_associated_with_field.
- Review focus: UIG-131, UIG-092 (the dialog's accessible name is its title); units are part of the
  value, not of the name.

#### T5.045 Screen-reader text for the canvas and custom widgets [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011, ARCH_UI_009
- Depends on: T5.016
- Files: the canvas widget, command palette, command line and colour picker modules in
  crates/ticad-ui; crates/ticad-ui/tests/a11y_canvas.rs (new)
- Do: Give the custom widgets roles and names through `WidgetInfo`. The canvas exposes, as text, the
  active tool and its state, the selection ("3 tracks on F.Cu, net GND") and the object under the
  cursor, updated when they change and not on every pointer move; a route rejection is announced
  with its reason. The palette exposes its list, the highlighted entry and its shortcut; the command
  line is a labelled text field with its output readable.
- Tests: req_ui_264_canvas_exposes_selection_and_hover_as_text; req_ui_264_palette_entries_labelled;
  canvas_announcement_rate_is_bounded.
- Review focus: the text comes from the same description the status bar and hover inspection use;
  building it never runs an engine query on the UI thread (UIG-107).

### Wave 3

The features that sit on wave 2, and the checks that close the stage's own requirements.

#### T5.046 Package manager panel [S]
- Requirements: REQ_UI_233
- Architecture: ARCH_API_005, ARCH_UI_010
- Depends on: T5.033
- Files: crates/ticad-ui/src/panels/packages.rs (new); crates/ticad-ui/tests/packages_panel.rs (new)
- Do: The Packages panel (hidden by default): a kind filter (not tabs); a searchable table of
  available and installed packages with version, repository and state; a detail area with
  description, licence and files; Install, Update, Update All and Remove; a Repositories section to
  add and remove addresses. All actions are the `pkg.*` commands and run as jobs with progress in
  the status bar.
- Tests: req_ui_233_packages_panel_installs_updates_and_removes (loopback repository; screenshots of
  each state); packages_panel_empty_state_explains_repositories; packages_panel_keyboard_operable.
- Review focus: UIG-089 (a panel, not a dialog), UIG-100 to UIG-103, UIG-110 to UIG-112, the empty
  state explains that no repository is configured and how to add one, without naming one.

#### T5.047 Plugin update notification [S]
- Requirements: REQ_UI_272
- Architecture: ARCH_UI_015, ARCH_API_005
- Depends on: T5.033, T5.032
- Files: crates/ticad-script/src/pkg/update_check.rs (new);
  crates/ticad-ui/tests/plugin_update_notice.rs (new)
- Do: With plugin-update notification on and at least one repository configured, refresh the indexes
  at most once a day and show one inline message naming the number of packages with updates and
  offering Show Packages. It shares the message and the preference page of the version notification
  and makes no request when the switch is off.
- Tests: req_ui_272_plugin_update_shows_notification (loopback repository gains a newer version);
  plugin_update_check_silent_when_disabled; plugin_update_notice_opens_packages_panel.
- Review focus: one combined message when both a new version and plugin updates exist; nothing is
  installed without the user's action.

#### T5.048 Part search panel [M]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006, ARCH_UI_010
- Depends on: T5.039, T5.037, T5.038
- Files: crates/ticad-ui/src/panels/part_search.rs (new); crates/ticad-ui/tests/part_search_panel.rs
  (new)
- Do: The Part Search panel (hidden by default): a query field with parametric filters, a results
  table (manufacturer, part number, description, lifecycle, total stock, best price at a chosen
  quantity, providers), and a detail area with all parametrics, each provider's offers, the
  data-sheet link and the available footprint and 3D model with a preview. Results stream in per
  provider; each row says which providers answered and when. The search is one cancellable job.
- Tests: req_lib_104_part_search_panel_shows_parametrics_lifecycle_availability (two fixture
  providers; screenshot); req_lib_104_panel_works_with_either_provider_alone;
  part_search_empty_state_without_providers; part_search_cancel_stops_requests.
- Review focus: UIG-095 to UIG-103 for the detail and table, UIG-110 to UIG-112 for progress,
  UIG-133 (lifecycle state by text and icon, not colour alone); typing never waits on a provider
  (UIG-106); no supplier name in any label.

#### T5.049 Save a found part to a library [S]
- Requirements: REQ_LIB_104
- Architecture: ARCH_LIB_006, ARCH_LIB_001
- Depends on: T5.039, T5.037, T5.038
- Files: crates/ticad-lib/src/provider/acquire.rs (new); crates/ticad-lib/tests/provider_acquire.rs
  (new)
- Do: `parts.acquire PART library=NAME`: download the part's footprint and 3D model from the
  provider, verify digests, run the existing footprint checks, and save them into a writable library
  with the part number, manufacturer and parameters as fields and the provider and date as
  provenance. Formats are those the existing library importers read. `parts.place PART` does the
  same and starts the place tool.
- Tests: req_lib_104_acquire_saves_footprint_and_model_to_library;
  req_lib_104_acquired_part_places_with_parameters; acquire_reports_footprint_check_findings;
  acquire_refuses_read_only_library_with_message.
- Review focus: a downloaded footprint is data, never executed; the 3D model is checked for size and
  format before it is stored; existing library items are not overwritten without a confirmation.

#### T5.050 Supplier data in the BOM dialog [S]
- Requirements: REQ_OUT_076
- Architecture: ARCH_OUT_006
- Depends on: T5.040, T5.039, T5.038
- Files: the BOM output page module in crates/ticad-ui (supplier section only);
  crates/ticad-ui/tests/bom_supplier_ui.rs (new)
- Do: In the BOM output page add the supplier columns to the column chooser, a build quantity field,
  the snapshot date with Refresh Supplier Data, and a preferred-provider order. With no provider
  configured the section explains how to add one and the columns are unavailable, not hidden.
  Refresh uses the configured providers; this task adds only UI over the existing commands.
- Tests: req_out_076_bom_page_offers_supplier_columns_and_refresh (screenshot);
  bom_page_shows_snapshot_age; bom_page_explains_missing_providers.
- Review focus: UIG-093 (applies at once; refresh is the explicit expensive action), UIG-110 to
  UIG-112 for the refresh job, UIG-008 style (disabled, not hidden).

#### T5.051 Database library in the browser and place flow [S]
- Requirements: REQ_LIB_092
- Architecture: ARCH_LIB_006, ARCH_LIB_001
- Depends on: T5.036, T5.034, T5.035
- Files: crates/ticad-ui/src/dialogs/prefs_database_library.rs (new);
  crates/ticad-ui/tests/database_library_ui.rs (new)
- Do: An Add Database Library page in the library table settings (connector kind, connection, column
  mapping with a live preview of the first rows, Test Connection), and an end-to-end check that
  records of all three connectors browse, filter by parameter and place from the library browser.
  Fix what the generic browser lacks for records (parameter columns, stale marker).
- Tests: req_lib_092_database_library_browses_and_places_from_each_connector (SQL, HTTP and ODBC
  fixtures); database_library_settings_preview_shows_mapped_columns;
  database_library_test_connection_reports_errors.
- Review focus: UIG-093, UIG-094, UIG-113 to UIG-117 for connection errors; the preview query runs
  as a job; passwords are entered once and stored in the secret store.

#### T5.052 Screen-reader audit of every screen [S]
- Requirements: REQ_UI_264
- Architecture: ARCH_UI_011
- Depends on: T5.018, T5.041, T5.042, T5.043, T5.044, T5.045
- Files: crates/ticad-ui/tests/a11y_all_screens.rs (new)
- Do: Run the accessibility audit over every entry of the screen catalogue, including the
  screens added in waves 2 and 3 of this stage, in a generated test, and fix what is left. A new
  screen without labels then fails CI.
- Tests: req_ui_264_every_control_on_every_screen_has_a_readable_label (generated from the
  catalogue); req_ui_264_at_spi_tree_is_published (the headless app answers on the AT-SPI bus).
- Review focus: the test fails on a new unlabelled control; no exclusion list beyond
  plugin-contributed screens.

#### T5.053 Default network behaviour test [S]
- Requirements: REQ_UI_274, REQ_UI_275, REQ_UI_273
- Architecture: ARCH_UI_015
- Depends on: T5.029, T5.030, T5.032, T5.033, T5.039, T5.034
- Files: crates/ticad-ui/tests/zero_network.rs (new); scripts/zero_network.sh (new)
- Do: An end-to-end test that runs a long scripted session (open, edit, DRC, outputs, a forced crash
  and restart, the tour, the part search and packages panels) in a fresh profile inside a network
  namespace whose only route is a recording proxy. With the defaults it expects exactly the release
  check to the ticad GitHub repository's address (answered by the proxy as not found, as the private
  repository does) at most once, no message about it, and no other connection attempt; after the
  crash nothing is sent and the browser opener is not called. A second run with update notification
  off expects no connection attempt at all. A third enables each other feature in turn against
  loopback endpoints and expects requests only from the feature just enabled.
- Tests: req_ui_274_req_ui_275_default_profile_sends_no_crash_or_usage_data;
  default_profile_requests_only_the_release_check;
  req_ui_273_updates_disabled_makes_no_request_at_all; each_feature_requests_only_when_enabled.
- Review focus: the test observes sockets, not ticad's own log; DNS lookups count as requests;
  co-editing and the agent's model connection are off in the scripted session and are checked to be
  off by default.

#### T5.054 Schema reference and examples check [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_006, ARCH_UI_015
- Depends on: T5.010, T5.011, T5.012, T5.013, T5.014, T5.015, T5.034
- Files: docs/user/reference/schemas/index.rst (new); docs/user/reference/schemas/examples/ (new);
  crates/ticad-lib/tests/schema_examples.rs (new)
- Do: Gather the seven schema pages (release list as read from GitHub, package and repository index, crash report, usage
  data, database library configuration, component service, part provider) under one index with a
  JSON Schema file and a worked example each, and a small example server script per HTTP schema so a
  user can stand one up. A test parses every example with the real parsers.
- Tests: schema_examples_parse_with_real_parsers; schema_docs_name_no_vendor (a word-list scan);
  example_servers_answer_reference_clients.
- Review focus: a reader can implement an endpoint from the page alone; versioning of each schema is
  stated; no named supplier, service or product appears.

#### T5.055 Command parity for the stage's commands [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_003, ARCH_API_002, ARCH_API_003
- Depends on: T5.033, T5.039, T5.003, T5.004, T5.006, T5.007, T5.005, T5.009, T5.008
- Files: crates/ticad-edit/tests/stage5_command_parity.rs (new)
- Do: Check that every command added in this stage (`project.*`, `samples.*`, `help.*`, `pkg.*`,
  `parts.*`, `bom.refresh_supplier_data`, `usage.show`) has a label, description, menu place, help
  page, tl long name and MCP tool, and gives the same result through the registry, tl and MCP. Add
  what is missing.
- Tests: stage5_commands_have_complete_registry_entries;
  stage5_commands_agree_through_registry_tl_and_mcp.
- Review focus: UIG-063 to UIG-067 and UIG-139; each command sits in exactly one menu (UIG-008);
  commands that open a browser or file are testable through the recorded opener.

### Wave 4

Feature freeze. From here on no new capability is added. This wave reviews every screen against
the guide and fixes it, measures performance, reviews text, writes the user guide and builds the
packages. Each screen review task follows one procedure: take the catalogue screenshots of its
screens (both themes; 100, 150 and 200 %), check every UIG rule applicable to those screens with
the *review* check kind and confirm the *test*, *lint* and *measure* rules have evidence for
them, fix what fits, file the rest in `docs/release/findings.csv`, fill the matrix rows, and
store before and after screenshots under `docs/release/uig/shots/<screen>/`.

#### T5.056 UIG review: window frame, menus and main toolbar [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_001, ARCH_UI_011
- Depends on: T5.017, T5.018
- Files: docs/release/uig/frame.md (new); the menubar, main toolbar, board tab and placeholder
  modules in crates/ticad-ui
- Do: Review and fix the window frame: region order, the nine menus and their contents, the Settings
  and Help menus, the hidden-menubar button, board tabs, the empty-window placeholder and the window
  title.
- Tests: uig_frame_matrix_rows_filled; frame_screenshots_before_after_stored;
  every_command_in_exactly_one_menu (existing lint re-run over the final command set).
- Review focus: UIG-007 to UIG-010, UIG-013, UIG-016 to UIG-018; commands added in stages 3 to 5
  landed in the right menu; disabled, not hidden.

#### T5.057 UIG review: toolbox and tool options bar [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_006, ARCH_UI_011
- Depends on: T5.017, T5.018
- Files: docs/release/uig/toolbox.md (new); the toolbox and tool options bar modules in
  crates/ticad-ui
- Do: Review and fix the toolbox grouping and the options bar of every tool, one screenshot per
  tool: only the active tool's parameters, present but empty when there are none.
- Tests: uig_toolbox_matrix_rows_filled; options_bar_screenshot_per_tool_stored;
  canvas_does_not_jump_when_tool_changes.
- Review focus: UIG-011, UIG-012, UIG-055 to UIG-058; tools added in stage 3 (differential pair,
  tuning, fanout) follow the same pattern.

#### T5.058 UIG review: status bar, message bars and progress [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_013
- Depends on: T5.017, T5.018
- Files: docs/release/uig/status.md (new); the status bar, message bar and progress modules in
  crates/ticad-ui
- Do: Review and fix the status bar fields and widths, every kind of inline message in use across
  the application (collected by searching for the message API), and the progress and cancel display
  of every long operation.
- Tests: uig_status_matrix_rows_filled; status_fields_do_not_shift (screenshot diff while values
  change); every_job_kind_shows_progress_and_cancel.
- Review focus: UIG-015, UIG-024, UIG-110 to UIG-117; no modal dialog used where a message bar is
  required; each message says what happened and what to do.

#### T5.059 UIG review: command line, Console and command palette [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_014, ARCH_UI_003
- Depends on: T5.017, T5.018
- Files: docs/release/uig/console_palette.md (new); the command line, Console panel and palette
  modules in crates/ticad-ui
- Do: Review and fix the command line, the Console's echo of every GUI action as tl, and the
  palette's search, ranking, shortcut display and recent entries.
- Tests: uig_console_palette_matrix_rows_filled; every_gui_action_echoes_tl (existing test re-run
  over the final command set); palette_finds_every_command_by_label_and_id.
- Review focus: UIG-014, UIG-076 to UIG-083.

#### T5.060 UIG review: Properties panel [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_010
- Depends on: T5.017, T5.018
- Files: docs/release/uig/properties.md (new); the Properties panel module in crates/ticad-ui
- Do: Review and fix the Properties panel for every object kind and for mixed selections and
  the empty selection, one screenshot per kind: grouping, units, mixed values, validation,
  immediate apply.
- Tests: uig_properties_matrix_rows_filled; properties_screenshot_per_object_kind_stored;
  properties_mixed_selection_shows_mixed_marker.
- Review focus: UIG-095 to UIG-099, UIG-093, UIG-104, UIG-105.

#### T5.061 UIG review: Layers panel, appearance and presets [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_003, ARCH_UI_010
- Depends on: T5.017, T5.018
- Files: docs/release/uig/layers.md (new); the Layers panel and colour preset modules in
  crates/ticad-ui
- Do: Review and fix the layer list, object classes, layer presets and the colour presets, including
  boards with 2, 6 and 50 layers.
- Tests: uig_layers_matrix_rows_filled; layers_panel_screenshots_2_6_50_layers_stored;
  colour_blind_presets_meet_measure (existing measurement re-run).
- Review focus: UIG-042 to UIG-044, UIG-135, UIG-133, UIG-100 to UIG-103.

#### T5.062 UIG review: Objects, Nets, Selection filter, Search and History panels [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_010, ARCH_UI_008
- Depends on: T5.017, T5.018
- Files: docs/release/uig/lists.md (new); the Objects, Nets, Selection filter, Search, Overview and
  History panel modules in crates/ticad-ui
- Do: Review and fix the list and tree panels: column headers, sorting, filtering, selection linked
  with the canvas, behaviour on the largest reference board.
- Tests: uig_lists_matrix_rows_filled; list_panels_screenshots_stored;
  list_panels_stay_within_latency_on_largest_board.
- Review focus: UIG-100 to UIG-103, UIG-019 to UIG-021, UIG-107.

#### T5.063 UIG review: Violations panel, design status and Rules panel [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_017, ARCH_UI_016
- Depends on: T5.017, T5.018
- Files: docs/release/uig/violations_rules.md (new); the Violations, design status and Rules panel
  modules in crates/ticad-ui
- Do: Review and fix the violation browser (grouping, severity, waivers, markers on the canvas), the
  design status display and the rule and constraint editors.
- Tests: uig_violations_rules_matrix_rows_filled; violations_rules_screenshots_stored;
  severity_shown_by_icon_and_text.
- Review focus: UIG-089, UIG-100 to UIG-105, UIG-133, UIG-113 to UIG-117 for rule validation
  messages.

#### T5.064 UIG review: Agent panel and branch preview [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_006, ARCH_UI_013
- Depends on: T5.017, T5.018
- Files: docs/release/uig/agent.md (new); the Agent panel module in crates/ticad-ui
- Do: Review and fix the Agent panel, the `agent>` echo in the Console, the branch message bar with
  Accept Branch and Discard Branch, and the serve, follow and watch indicators.
- Tests: uig_agent_matrix_rows_filled; agent_screenshots_stored;
  branch_preview_does_not_change_board_until_accept.
- Review focus: UIG-022 to UIG-024, UIG-110 to UIG-112.

#### T5.065 UIG review: comments, viewer mode, Git and co-editing screens [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_018, ARCH_IO_007, ARCH_NET_004
- Depends on: T5.017, T5.018
- Files: docs/release/uig/collaboration.md (new); the Comments, viewer mode, Git, compare, merge and
  co-editing session modules in crates/ticad-ui
- Do: Review and fix the Comments panel and markup, viewer mode, the Git panels, the board
  comparison and merge views, and the co-editing session and presence displays.
- Tests: uig_collaboration_matrix_rows_filled; collaboration_screenshots_stored;
  presence_colours_have_text_labels.
- Review focus: UIG-089 to UIG-092, UIG-133 (peers told apart by name, not colour alone), UIG-113 to
  UIG-117 for conflicts and disconnection.

#### T5.066 UIG review: library browser, footprint and padstack editors [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_LIB_001, ARCH_LIB_002, ARCH_LIB_003
- Depends on: T5.017, T5.018
- Files: docs/release/uig/library.md (new); the library browser, footprint editor and padstack
  editor modules in crates/ticad-ui
- Do: Review and fix the library browser, the footprint editor (as a document with its own tools)
  and the padstack editor.
- Tests: uig_library_matrix_rows_filled; library_screenshots_stored;
  footprint_editor_uses_same_tool_model_as_board.
- Review focus: UIG-055 to UIG-062, UIG-095 to UIG-103, UIG-016.

#### T5.067 UIG review: project, onboarding, packages and part search screens [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015, ARCH_LIB_006
- Depends on: T5.017, T5.018, T5.023, T5.027, T5.046, T5.048, T5.025
- Files: docs/release/uig/stage5_screens.md (new); crates/ticad-ui/src/panels/project.rs;
  crates/ticad-ui/src/panels/packages.rs; crates/ticad-ui/src/panels/part_search.rs;
  crates/ticad-ui/src/tour_overlay.rs; crates/ticad-ui/src/dialogs/new_project.rs
- Do: Review and fix the screens this stage added: Project, Packages and Part Search panels, Create
  Project, the tour, the update, crash and plugin messages, and the sample entries.
- Tests: uig_stage5_screens_matrix_rows_filled; stage5_screens_screenshots_stored.
- Review focus: every applicable rule, with weight on UIG-017, UIG-019 to UIG-021, UIG-089 to
  UIG-092, UIG-113 to UIG-117 and UIG-118 to UIG-127.

#### T5.068 UIG review: Configure ticad, shortcuts and toolbars [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_012, ARCH_UI_004
- Depends on: T5.017, T5.018, T5.031, T5.039
- Files: docs/release/uig/preferences.md (new); the preference page modules in crates/ticad-ui,
  including crates/ticad-ui/src/dialogs/prefs_*.rs
- Do: Review and fix every page of Configure ticad…, Configure Keyboard Shortcuts… (including the
  shortcut presets) and Configure Toolbars…, one screenshot per page.
- Tests: uig_preferences_matrix_rows_filled; preferences_screenshot_per_page_stored;
  every_settings_page_has_reset_to_defaults; settings_sidebar_search_finds_every_setting.
- Review focus: UIG-090 to UIG-094, UIG-068 to UIG-075, UIG-136 to UIG-138, UIG-104, UIG-105.

#### T5.069 UIG review: Board Setup [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_019
- Depends on: T5.017, T5.018
- Files: docs/release/uig/board_setup.md (new); the Board Setup page modules in crates/ticad-ui
- Do: Review and fix every page of Board Setup (layer stack, physical stack-up, net classes,
  rules, text and graphics defaults, variants), one screenshot per page.
- Tests: uig_board_setup_matrix_rows_filled; board_setup_screenshot_per_page_stored;
  board_setup_applies_immediately_except_expensive_pages.
- Review focus: UIG-090 to UIG-094, UIG-095 to UIG-099; Apply only where a change is expensive.

#### T5.070 UIG review: output, plot and import dialogs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_OUT_009, ARCH_IO_003
- Depends on: T5.017, T5.018
- Files: docs/release/uig/outputs_imports.md (new); the output job, plot, fabrication export, BOM,
  import mapping and netlist change modules in crates/ticad-ui
- Do: Review and fix the output job editor, each output's settings page, print and plot, the import
  mapping dialogs and the netlist change list.
- Tests: uig_outputs_imports_matrix_rows_filled; outputs_imports_screenshots_stored;
  no_dialog_opens_a_dialog (existing test re-run over the final dialog set).
- Review focus: UIG-090 to UIG-093, UIG-110 to UIG-117; file choosers are the desktop's.

#### T5.071 UIG review: 3D viewer, fabrication viewer and document editors [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_3D_001, ARCH_OUT_010, ARCH_OUT_007
- Depends on: T5.017, T5.018
- Files: docs/release/uig/viewers.md (new); the 3D viewer, fabrication data viewer, drawing document
  and panel document modules in crates/ticad-ui
- Do: Review and fix the 3D viewer, the fabrication data viewer and comparison, and the drawing and
  panel document editors: navigation consistent with the board canvas, their panels, their tools.
- Tests: uig_viewers_matrix_rows_filled; viewers_screenshots_stored;
  viewer_navigation_matches_canvas_bindings.
- Review focus: UIG-084 to UIG-088, UIG-055 to UIG-058, UIG-106 while orbiting.

#### T5.072 UIG review: tuning, analysis and calculator screens [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_SIG_004, ARCH_ROUTE_005
- Depends on: T5.017, T5.018
- Files: docs/release/uig/signal.md (new); the length tuning, analysis result and calculator modules
  in crates/ticad-ui
- Do: Review and fix the length and delay displays, the analysis result panels and the calculators.
- Tests: uig_signal_matrix_rows_filled; signal_screenshots_stored; calculators_use_expression_input.
- Review focus: UIG-089, UIG-095 to UIG-103, UIG-059 to UIG-062 for the tuning meter.

#### T5.073 UIG review: selection, hover, highlight and context menus on the canvas [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_008, ARCH_UI_009
- Depends on: T5.017, T5.018
- Files: docs/release/uig/canvas_select.md (new); the selection, highlight, hover inspection and
  context menu modules in crates/ticad-edit and crates/ticad-ui
- Do: Review and fix selection and pre-highlight, dimming, net highlight, hover inspection, cursor,
  crosshair and grid, and the context menu for every object kind.
- Tests: uig_canvas_select_matrix_rows_filled; canvas_select_screenshots_stored;
  context_menu_entries_are_registry_commands.
- Review focus: UIG-047 to UIG-054, UIG-039 to UIG-041, UIG-084 to UIG-088.

#### T5.074 UIG review: routing modes on the canvas [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_ROUTE_001, ARCH_UI_006
- Depends on: T5.017, T5.018
- Files: docs/release/uig/canvas_route.md (new); the route, differential pair, tuning, fanout and
  via tool modules in crates/ticad-edit
- Do: Review and fix every routing tool in its idle, in-progress, shove and rejected states:
  previews, clearance display, rejection feedback with the reason at the cursor, Escape and finish
  behaviour.
- Tests: uig_canvas_route_matrix_rows_filled; canvas_route_screenshots_per_state_stored;
  route_rejection_shows_reason_on_canvas.
- Review focus: UIG-055 to UIG-062, UIG-045, UIG-046, UIG-106 during a shove.

#### T5.075 UIG review: place, move, draw, zone and measure modes on the canvas [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLACE_001, ARCH_EDIT_002, ARCH_ZONE_002
- Depends on: T5.017, T5.018
- Files: docs/release/uig/canvas_edit.md (new); the place, move, align, draw, outline, zone,
  dimension and measure tool modules in crates/ticad-edit
- Do: Review and fix the placement, drawing, zone and measurement tools in each state: previews,
  snapping marks, numeric entry, on-canvas read-outs.
- Tests: uig_canvas_edit_matrix_rows_filled; canvas_edit_screenshots_per_state_stored;
  every_tool_cancels_with_escape_and_shows_state.
- Review focus: UIG-055 to UIG-062, UIG-051, UIG-052.

#### T5.076 Measure: input latency on the largest reference boards [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010, ARCH_CORE_005
- Depends on: T5.019
- Files: bench/release/latency/ (new: run output and report)
- Do: On the RTX 4070 Ti/4070 machine and on lavapipe, replay the scripted input sessions (pointer
  moves, clicks, keys, wheel, typing in panels, each while DRC, zone fill, autorouting and an output
  job run with the pool saturated) on the largest reference boards. Report the maximum per event
  class and per screen, and every event over 5 ms with its stack and what the UI thread was doing.
  No fixes in this task.
- Tests: latency_run_recorded_on_hardware_gpu_and_lavapipe;
  latency_report_lists_every_event_over_5ms.
- Review focus: the run waited for a quiet machine and was not void (load samples recorded); every
  screen of the catalogue was exercised, not only the canvas; the maximum is reported.

#### T5.077 Measure: frame rate and UI-thread time [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_002, ARCH_CORE_010
- Depends on: T5.019
- Files: bench/release/framerate/ (new: run output and report)
- Do: Measure pan and zoom frame rate on the board of 20,000 components, 200,000 track segments and
  50 layers, at 1080p and 4K, in both themes and with all layers visible; and record every UI-thread
  section over 1 ms on the largest reference board (UIG-107). Report the minimum frame rate, the
  slowest frames and their cause.
- Tests: framerate_run_recorded_at_1080p_and_4k; ui_thread_sections_over_1ms_listed.
- Review focus: the minimum, not the average, is compared with 30; the previous-image path (UIG-108)
  is exercised. The hardware run waited for a quiet machine and was not void.

#### T5.078 Measure: multi-core scaling and determinism [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010, ARCH_CORE_009
- Depends on: T5.019
- Files: bench/release/scaling/ (new: run output and report)
- Do: Run full DRC, full zone fill, the connectivity rebuild and fabrication output on the largest
  reference board at 1, 2, 4 and 8 threads, five repetitions each; report the factor at 8 threads
  per operation, the serial fraction, and whether results are identical at every thread count.
- Tests: scaling_run_recorded_for_four_operations; scaling_results_identical_across_thread_counts.
- Review focus: the run waited for a quiet machine and was not void; the comparison is of results,
  not of timings only.

#### T5.079 Measure: GPU compute on and off, one and two GPUs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_006
- Depends on: T5.019
- Files: bench/release/gpu/ (new: run output and report)
- Do: For each data-parallel stage (DRC broad phase, zone rasterisation, connectivity, routing cost
  grids, placement scoring, output rasterisation) run with GPU compute off, on with the 4070 Ti, on
  with the 4070, and on with both. Report time per stage and configuration, whether the automatic
  choice picked the faster path, and whether every result is identical to the CPU result.
- Tests: gpu_on_off_results_identical_per_stage; gpu_run_recorded_for_one_and_two_devices.
- Review focus: identity is exact (the same board, the same violations in the same order), not
  approximate; a GPU busy with another user's job means waiting (the quiet-machine wait covers each
  GPU's utilisation), never a failure and never touching that job.

#### T5.080 Measure: long-session stability and memory [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_CORE_001
- Depends on: T5.019
- Files: scripts/soak.sh (new); bench/release/soak/ (new: run output and report)
- Do: A two-hour scripted session on a large board (routing, undo and redo, zone refills, DRC,
  checkpoints, panel changes, theme and scale changes, open and close of boards) recording resident
  memory, GPU memory, snapshot count, handle count and latency over time. Report any growth without
  bound, any crash and any latency drift.
- Tests: soak_run_completes_without_crash; soak_memory_returns_to_baseline_after_close.
- Review focus: old snapshots are released; GPU buffers of closed boards are freed; the soak starts
  after the quiet-machine wait and records foreign load throughout; growth figures from a period
  with foreign load are marked, not used; no other process is touched.

#### T5.081 Text review: engine, DRC and routing messages [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_DRC_008, ARCH_API_001
- Depends on: T5.021
- Files: docs/release/text/engine.csv (new); the error and message definitions of ticad-core,
  ticad-drc, ticad-rules, ticad-route, ticad-zone and ticad-conn
- Do: Review every error, warning and violation text of the engine crates: it says what is wrong,
  where (object, layer, position in the user's units), the required and actual values, and what to
  do. Fix wording, units and missing context; keep message identifiers and the machine-readable
  fields unchanged.
- Tests: engine_messages_reviewed_column_complete; violation_texts_include_required_and_actual;
  message_ids_unchanged (comparison with the pre-review list).
- Review focus: UIG-113 to UIG-127; British spelling; no internal type names or debug output in user
  text; agents' parsing of REJECT replies still works.

#### T5.082 Text review: file, import, export and output messages [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_IO_001, ARCH_OUT_001
- Depends on: T5.021
- Files: docs/release/text/files.csv (new); the error and message definitions of ticad-project,
  ticad-interop, ticad-fab, ticad-plot, ticad-doc, ticad-lib and ticad-3d
- Do: Review every message about files: read and parse errors name the file, line and construct;
  import reports list what was approximated or dropped; output errors name the output and the
  setting to change. Fix wording and missing context.
- Tests: file_messages_reviewed_column_complete; parse_errors_name_file_and_line;
  import_report_lists_unsupported_items.
- Review focus: UIG-113 to UIG-127; no path of the build machine; a failed save never loses the
  message that says the board was not saved.

#### T5.083 Text review: tl, MCP, CLI and scripting messages [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_002, ARCH_API_003, ARCH_API_007
- Depends on: T5.021
- Files: docs/release/text/api.csv (new); the reply and help text of ticad-dsl, ticad-mcp,
  ticad-api, ticad-script and apps/ticad
- Do: Review tl and MCP replies, CLI help and usage errors, and Python exceptions: consistent form,
  the failing argument named, a suggestion for a mistyped command, exit statuses documented. Keep
  replies terse where agents pay per token and keep their format stable.
- Tests: api_messages_reviewed_column_complete; unknown_command_suggests_nearest;
  cli_help_covers_every_subcommand; reply_formats_unchanged (golden transcripts still match apart
  from reviewed wording).
- Review focus: no reply format change that breaks a stage 1 to 4 test; token cost of common replies
  does not rise.

#### T5.084 Text review: labels, tooltips and descriptions [S]
- Requirements: REQ_UI_260
- Architecture: ARCH_UI_011, ARCH_UI_003
- Depends on: T5.021
- Files: docs/release/text/ui.csv (new); string definitions in crates/ticad-ui and command labels
  and descriptions in crates/ticad-edit
- Do: Review every label, tooltip, command description, placeholder and panel title against the text
  rules: title case for titles and buttons, sentence case elsewhere, the ellipsis rule, glossary
  terms, no jargon, no abbreviations without need. Remove strings that bypass `tr!` and regenerate
  the translation template.
- Tests: ui_strings_reviewed_column_complete; no_user_visible_string_bypasses_tr; string_lints_pass
  (existing lints re-run); translation_template_is_current;
  req_ui_260_user_switches_language_and_every_ui_string_is_translatable (switch to the pseudo-locale
  at run time: on every screen of the catalogue no string stays in the source language; switch back
  without restart).
- Review focus: UIG-118 to UIG-127, UIG-064 (labels), UIG-021 (panel titles); British spelling.

#### T5.085 User guide: installing, first project and the window [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: T5.020
- Files: docs/user/guide/install.rst (new); docs/user/guide/first_board.rst (new);
  docs/user/guide/window.rst (new)
- Do: Write the first three chapters: installing on Linux and what the GPU needs; a first board from
  a netlist to fabrication files using a shipped sample; the window, panels, palette, command line,
  shortcuts and workspace presets.
- Tests: docs_user_build_has_no_warnings; first_board_chapter_commands_run (the chapter's tl blocks
  execute on the sample and give 0 DRC errors).
- Review focus: a newcomer can follow it without other help; every named command and label exists as
  written; style rules of the documentation.

#### T5.086 User guide: placement, routing, zones and rules [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: T5.020
- Files: docs/user/guide/placement.rst (new); docs/user/guide/routing.rst (new);
  docs/user/guide/zones.rst (new); docs/user/guide/rules_drc.rst (new)
- Do: Write the layout chapters: board setup and outline, placement and its automation, interactive
  routing with shove, differential pairs and tuning, zones and planes, writing rules and running
  DRC, waivers.
- Tests: docs_user_build_has_no_warnings; layout_chapter_commands_run.
- Review focus: tasks, not feature lists; terms match the glossary and the UI.

#### T5.087 User guide: libraries, outputs, exchange and collaboration [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: T5.020
- Files: docs/user/guide/libraries.rst (new); docs/user/guide/outputs.rst (new);
  docs/user/guide/exchange.rst (new); docs/user/guide/git_coediting.rst (new)
- Do: Write the chapters on libraries (including database libraries and part providers, with the
  example servers), output jobs and each output kind, import and export with other tools and
  mechanical CAD, Git and co-editing.
- Tests: docs_user_build_has_no_warnings; outputs_chapter_commands_run;
  guide_names_no_vendor_as_default.
- Review focus: the provider and database sections describe schemas and configuration only; no
  supplier is recommended.

#### T5.088 User guide: agents, MCP, privacy and troubleshooting [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015, ARCH_API_006
- Depends on: T5.020
- Files: docs/user/guide/agents.rst (new); docs/user/guide/privacy.rst (new);
  docs/user/guide/troubleshooting.rst (new)
- Do: Write the chapters on working with an agent (the Agent panel, branches, connecting an MCP
  client), on what ticad sends over the network and when (nothing by default; each switch, each
  schema, the request log), and on troubleshooting (GPU and driver problems, software rendering,
  recovery after a crash, reporting a bug).
- Tests: docs_user_build_has_no_warnings; privacy_chapter_lists_every_gate_feature (compared with
  the `Feature` list of the request gate).
- Review focus: the privacy chapter is exact and complete; troubleshooting steps were tried.

#### T5.089 Release tarball [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.022, T5.007, T5.006
- Files: packaging/tarball/build.sh (new); packaging/tarball/install.sh (new);
  packaging/tarball/README (new)
- Do: Build `ticad-<version>-linux-x86_64.tar.gz` from the install tree: the binary built on the
  oldest supported glibc, data, documentation, licences, an `install.sh` that copies to a prefix and
  registers the desktop files, and a checksum file. The binary is stripped with separate debug
  symbols kept as a release artefact for crash records.
- Tests: tarball_contains_layout; tarball_runs_from_unpacked_directory;
  tarball_install_and_uninstall_leave_no_strays.
- Review focus: the dynamic dependencies are only what a desktop Linux has (Vulkan loader, Wayland
  or X11 libraries); no file from the build machine's home directory.

#### T5.090 Debian package [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.022, T5.007, T5.006
- Files: packaging/deb/ (new: control, rules, copyright, changelog, build.sh)
- Do: Build a `.deb` for current Debian and Ubuntu from the install tree with correct dependencies,
  the documentation in a separate `ticad-doc` package, and a packager's switch that builds with update notification off by default, so that the
  distribution's package manager stays in charge of updates.
- Tests: deb_passes_lintian; deb_installs_and_removes_cleanly_in_container;
  deb_declares_runtime_dependencies.
- Review focus: lintian clean without overrides that hide real problems; files land in standard
  places; removal leaves the user's configuration alone.

#### T5.091 Desktop integration files [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.022
- Files: packaging/desktop/ticad.desktop (new); packaging/desktop/ticad.metainfo.xml (new);
  packaging/desktop/ticad-mime.xml (new); packaging/desktop/icons/ (new)
- Do: The desktop entry, AppStream metadata, MIME types for the files ticad opens, and the
  application icon in scalable form and the standard sizes, following the icon rules of the guide.
  Opening a board file from the file manager starts ticad on it.
- Tests: desktop_file_validates; metainfo_validates; mime_type_opens_board_in_ticad.
- Review focus: UIG-035 to UIG-038 for the icon; the metadata's description and screenshots are
  current.

#### T5.092 Licences, third-party notices and dependency audit [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.022
- Files: deny.toml (new); packaging/licences/build.sh (new); packaging/licences/template.hbs (new)
- Do: Generate the third-party notices for every crate and bundled asset (fonts, icons, samples,
  templates) into `share/licenses/ticad`, and add a CI check of dependency licences, known
  advisories and duplicate versions. Help ▸ About ticad lists the notices.
- Tests: third_party_notices_cover_every_dependency; dependency_audit_passes;
  about_lists_licences.
- Review focus: every bundled file has a known licence compatible with distribution; no
  dependency with an unresolved advisory in the release.

#### T5.093 Version stamping and reproducible build [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_007
- Depends on: T5.022
- Files: apps/ticad/build.rs; scripts/version.sh (new); scripts/repro_check.sh (new)
- Do: One source of the version (the workspace version and the Git tag must agree), stamped
  with commit and date into `ticad --version`, the About page, the bug report block and the file
  header written to saved boards where that is already done. Building the same commit twice in
  the release container gives identical binaries.
- Tests: version_matches_tag; version_block_same_everywhere; release_build_is_reproducible.
- Review focus: no build-time path or host name in the binary; the build date comes from the
  commit, not the clock.

#### T5.094 Portability check for Windows and macOS [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: none
- Files: scripts/platform_lint.py (new); .github/workflows/ci.yml (one added job)
- Do: Keep the other platforms possible without building them: a lint that finds OS-specific code
  (`cfg(target_os)`, Unix-only APIs, hard-coded path separators and directories) outside the
  platform module, and a `cargo check` of the headless crates for the Windows and macOS targets. No
  package, no test run, no support claim.
- Tests: platform_lint_passes; platform_lint_finds_fixture_violation;
  headless_crates_check_for_other_targets.
- Review focus: findings are fixed by moving code into the platform module, not by adding
  exceptions; the README states that only Linux is built and tested.

### Wave 5

Whole-application reviews by rule group, the fixes for what wave 4 measured, keyboard-only
walkthroughs, the generated references and the clean-machine test. A rule-group task re-runs
that group's lints, tests and measurements over the final application, reviews the group's
*review* rules across all screens using the screenshots of wave 4, fixes what fits and files
the rest.

#### T5.095 UIG rule group: principles and progressive disclosure [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T5.056, T5.060, T5.068, T5.067
- Files: docs/release/uig/group_principles.md (new)
- Do: Walk through the three sample designs as a new user and as an expert and judge the whole
  application against the principles and the disclosure rules: what is shown by default, what is
  one step away, whether anything common is buried or anything rare is prominent. Fix defaults
  and placement; file larger findings.
- Tests: uig_group_principles_matrix_rows_filled; walkthrough_notes_and_screenshots_stored.
- Review focus: UIG-001 to UIG-006, UIG-104, UIG-105.

#### T5.096 UIG rule group: colour tokens, spacing, typography and icons [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T5.056, T5.060, T5.062, T5.068, T5.069, T5.070, T5.067
- Files: docs/release/uig/group_visual.md (new); the theme token module and icon set in
  crates/ticad-ui
- Do: Re-run the token lint over the whole workspace (no colour, size or font literal outside the
  theme module), measure spacing and control sizes on the screenshots of every screen, and check
  every icon: one per command that needs one, monochrome action style, consistent metaphor, both
  themes.
- Tests: token_lint_passes_workspace_wide; uig_group_visual_matrix_rows_filled;
  every_toolbar_command_has_an_icon; icon_sheet_light_and_dark_stored.
- Review focus: UIG-027 to UIG-038; screens from stages 3 to 5 use the same spacing steps as the
  default panels.

#### T5.097 UIG rule group: focus and selection indication, contrast [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T5.056, T5.073, T5.060, T5.062
- Files: docs/release/uig/group_focus_contrast.md (new); the theme token module in crates/ticad-ui
- Do: Check the focus ring on every control kind and on the canvas, selection indication in
  lists and on the canvas, and re-run the contrast measurements for every token pair in both
  themes and for the layer and overlay colours.
- Tests: contrast_measure_passes_both_themes; focus_ring_visible_on_every_control_kind (screenshot
  per kind); uig_group_focus_contrast_matrix_rows_filled.
- Review focus: UIG-039 to UIG-041, UIG-128, UIG-129, UIG-133, UIG-134.

#### T5.098 UIG rule group: layer colours and overlay tokens [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_003, ARCH_REND_004
- Depends on: T5.061, T5.073, T5.074, T5.075
- Files: docs/release/uig/group_canvas_colours.md (new); the layer colour presets and overlay token
  definitions
- Do: Re-run the layer colour measurements (the Standard preset against the convention, the
  colour-blind presets under the three simulations) and review every overlay kind on dark and light
  canvas backgrounds over dense copper for legibility.
- Tests: layer_colour_measures_pass; overlay_sheet_over_dense_copper_stored;
  uig_group_canvas_colours_matrix_rows_filled.
- Review focus: UIG-042 to UIG-046, UIG-135; overlays added in stages 3 and 4 use tokens.

#### T5.099 Command identity, menus and final MCP and tl parity [S]
- Requirements: REQ_UI_277, REQ_UI_278
- Architecture: ARCH_UI_003
- Depends on: T5.056, T5.059, T5.055
- Files: docs/release/uig/group_commands.md (new); command definitions in crates/ticad-edit;
  crates/ticad-edit/tests/final_command_parity.rs (new)
- Do: Re-run the registry lints over the final command set: every command has an ID that is its tl
  long name, a label, a description, a menu place, a help page, and is reachable from the GUI, tl
  and MCP with identical results. Review labels and menu grouping across all nine menus as a whole.
- Tests: registry_completeness_lint_passes; command_parity_test_passes_for_every_command;
  uig_group_commands_matrix_rows_filled; menu_tree_dump_stored;
  req_ui_277_every_user_command_is_an_mcp_tool_with_the_same_parameters_options_and_effect;
  req_ui_278_every_user_command_has_a_tl_form_with_the_same_parameters_options_and_effect (both: the
  parity sweep over the final registry; the number of IDs swept equals the registry's; a source lint
  finds no user action in the GUI that is not a registry command).
- Review focus: UIG-063 to UIG-067, UIG-139, UIG-008; nothing reachable only by mouse or only by
  script.

#### T5.100 UIG rule group: shortcuts and presets [S]
- Requirements: REQ_UI_284
- Architecture: ARCH_UI_004
- Depends on: T5.068, T5.056
- Files: docs/release/uig/group_shortcuts.md (new); the default keymap and shortcut preset files
- Do: Check the default scheme against the guide's table, every preset for conflicts and for
  bindings to commands that no longer exist, and that the standard desktop shortcuts are intact in
  every preset. Generate the printable shortcut sheet for the documentation.
- Tests: default_keymap_matches_guide_table; no_preset_has_conflicts_or_dangling_commands;
  uig_group_shortcuts_matrix_rows_filled;
  req_ui_284_presets_reproduce_kicad_altium_orcad_and_allegro_default_shortcuts (for each of the
  four presets over the final command set: every row of the tool's tabulated defaults resolves to
  its mapped command with the tabulated key or carries a no-equivalent reason; no pending command ID
  is left).
- Review focus: UIG-068 to UIG-075, UIG-136 to UIG-138.

#### T5.101 UIG rule group: panels, docking, workspaces and dialogs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_002
- Depends on: T5.062, T5.068, T5.069, T5.070, T5.067, T5.065
- Files: docs/release/uig/group_panels_dialogs.md (new); the workspace preset files
- Do: For every panel: dock on each edge, tab, float on a second monitor, close, restore with
  the workspace. For every dialog: justified as a dialog, verb title, action-named buttons,
  never opening another. Check each workspace preset and its tab group sizes.
- Tests: every_panel_docks_tabs_floats_and_restores (generated from the catalogue);
  no_dialog_opens_a_dialog; uig_group_panels_dialogs_matrix_rows_filled.
- Review focus: UIG-019 to UIG-021, UIG-025, UIG-026, UIG-089 to UIG-094.

#### T5.102 UIG rule group: mouse, touchpad and the tool model [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_005, ARCH_UI_006
- Depends on: T5.073, T5.074, T5.075, T5.071
- Files: docs/release/uig/group_mouse_tools.md (new)
- Do: Check mouse and touchpad behaviour (buttons, drag, wheel, pinch, scroll against zoom) in
  every canvas-like view on a real mouse and a real touchpad, and that every tool follows the
  tool model: one active tool, the same start, cancel and finish keys, feedback at the cursor.
- Tests: tool_model_conformance_test_passes_for_every_tool (generated from the registry);
  touchpad_scroll_and_pinch_distinguished; uig_group_mouse_tools_matrix_rows_filled.
- Review focus: UIG-055 to UIG-062, UIG-084 to UIG-088; hands-on notes with the hardware used.

#### T5.103 UIG rule group: text, messages and long operations [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011, ARCH_UI_013
- Depends on: T5.081, T5.082, T5.083, T5.084, T5.058
- Files: docs/release/uig/group_text_messages.md (new)
- Do: With the four text reviews merged, read the whole string inventory once more as one text
  for consistency of terms and tone, check the pseudo-localised build (long strings, right
  alignment of numbers) on every screen, and confirm every operation over the long-operation
  threshold shows progress and can be cancelled.
- Tests: string_lints_pass; pseudo_locale_screenshots_show_no_clipping;
  every_long_operation_is_cancellable; uig_group_text_messages_matrix_rows_filled.
- Review focus: UIG-110 to UIG-127; one term for one thing across engine, UI and documentation.

#### T5.104 UIG rule group: scaling from 100 to 200 % and large fonts [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T5.056, T5.060, T5.062, T5.068, T5.069, T5.070, T5.067, T5.066, T5.063
- Files: docs/release/uig/group_scaling.md (new)
- Do: Go through the 150 and 200 % screenshots and a 14 pt desktop font run of every screen for
  clipped, overlapping or truncated text and controls that leave the window at the minimum
  supported window size; fix layouts.
- Tests: no_clipped_text_at_100_150_200 (automated overlap and clip detection on the catalogue);
  uig_group_scaling_matrix_rows_filled.
- Review focus: UIG-132, UIG-030 to UIG-034, UIG-013 at each scale.

#### T5.105 Keyboard-only walkthrough: layout workflow [S]
- Requirements: REQ_UI_263
- Architecture: ARCH_UI_004, ARCH_UI_011
- Depends on: T5.052, T5.056, T5.073, T5.074, T5.075
- Files: crates/ticad-ui/tests/keyboard_walk_layout.rs (new); docs/release/a11y/keyboard_layout.md
  (new)
- Do: Script and perform, with no pointer events at all, a whole small layout: open a sample, place
  and move parts, route with layer changes, add a zone, run DRC and step through violations, save.
  Record every point where the keyboard path is missing, awkward or loses focus, and fix them.
- Tests: keyboard_only_layout_reaches_zero_drc_errors (the scripted run); focus_never_hidden_or_lost
  (focus is on a visible control after every step); f6_cycles_all_regions;
  req_ui_263_every_command_and_all_its_parameters_by_keyboard_alone (the stage 2 keyboard sweep over
  the final registry, the commands of every stage and of a test plugin: each is reached and every
  parameter kind supplied with key events only).
- Review focus: UIG-130, UIG-039 to UIG-041; the script uses the default shortcuts and Tab order
  only, no test back doors.

#### T5.106 Keyboard-only walkthrough: settings, libraries and outputs [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_004, ARCH_UI_011
- Depends on: T5.052, T5.068, T5.069, T5.070, T5.066, T5.067
- Files: crates/ticad-ui/tests/keyboard_walk_settings.rs (new);
  docs/release/a11y/keyboard_settings.md (new)
- Do: With no pointer events: create a project from a template, change board setup and preferences,
  rebind a shortcut, browse a library and edit a footprint, search for a part, install a package,
  run an output job. Record and fix gaps as in the layout walkthrough.
- Tests: keyboard_only_settings_and_outputs_complete; tab_order_is_reading_order_on_every_dialog
  (generated from the catalogue).
- Review focus: UIG-130, UIG-091 to UIG-094; no keyboard trap in any table or text field.

#### T5.107 Screen-reader walkthrough with Orca [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_011
- Depends on: T5.052
- Files: docs/release/a11y/screen_reader.md (new); scripts/atspi_dump.py (new)
- Do: Run ticad under a real AT-SPI client: dump the tree with a script for every catalogue
  screen and, as a review check, listen to a short session with the Orca screen reader (open,
  select, read properties, run DRC, read a violation, change a preference). Fix what is exposed
  but unintelligible when spoken: order, verbosity, missing context.
- Tests: atspi_dump_matches_accesskit_tree; screen_reader_session_notes_stored.
- Review focus: UIG-131, UIG-134; names read naturally; the canvas description is useful, not
  noise.

#### T5.108 Performance fix: input latency findings [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_005, ARCH_UI_001
- Depends on: T5.076, T5.077
- Files: the modules named in bench/release/latency and the UI-thread section report;
  bench/release/latency/fixes.md (new)
- Do: Remove every event over 5 ms and every UI-thread section over 1 ms found by the measurements:
  move work to jobs, show progress first, cache, or split. Add a regression test per fixed cause.
  One task per cause when a fix exceeds this task's size: the orchestrator splits by the report's
  cause list.
- Tests: latency_max_within_5ms_on_lavapipe_reference_run; one named regression test per fixed
  cause; ui_thread_no_section_over_1ms.
- Review focus: UIG-106 to UIG-109, UIG-140; fixes do not queue inputs and apply them late; no
  result or ordering change (determinism tests still pass).

#### T5.109 Performance fix: frame rate findings [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_002, ARCH_REND_004
- Depends on: T5.077
- Files: the modules of crates/ticad-render named in bench/release/framerate;
  bench/release/framerate/fixes.md (new)
- Do: Bring the minimum pan and zoom frame rate on the 20,000-component board to 30 or more at both
  resolutions: culling, level of detail, buffer updates, the layer image cache and the
  previous-image path. Add a regression bench per fix.
- Tests: framerate_min_30_on_reference_board (hardware run); render_output_unchanged (image
  comparison at full detail); layer_cache_invalidation_still_correct.
- Review focus: UIG-108, UIG-109; no visual change at rest; GPU memory stays bounded.

#### T5.110 Performance fix: scaling findings [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_009, ARCH_CORE_004
- Depends on: T5.078
- Files: the kernels named in bench/release/scaling; bench/release/scaling/fixes.md (new)
- Do: Bring each of the four operations to at least 5 times at 8 cores where the measurement
  fell short: remove serial sections and contention named in the report, tune task sizes. Results
  must stay identical at every thread count.
- Tests: scaling_factor_at_least_5_for_each_operation (hardware run);
  results_identical_at_1_2_4_8_threads; thread_limit_still_honoured.
- Review focus: ARCH_CORE_009 determinism rules; no speed-up bought by lowering the single-thread
  baseline.

#### T5.111 Performance fix: GPU compute findings [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_REND_006
- Depends on: T5.079
- Files: the modules of crates/ticad-gpu named in bench/release/gpu; bench/release/gpu/fixes.md
  (new)
- Do: Fix any stage whose GPU result differed from the CPU result, any stage where the automatic
  choice picked the slower path, and any failure with one device busy or absent. Results with GPU
  compute on, off, on either device and on both must be identical.
- Tests: gpu_on_off_identity_for_every_stage (CI on lavapipe and hardware run);
  gpu_auto_choice_picks_faster_path; gpu_device_loss_falls_back_without_error.
- Review focus: identity is exact; falling back is silent to the result and visible in the log;
  compute never delays a frame (it runs off the render queue).

#### T5.112 Performance fix: long-session findings [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_008, ARCH_CORE_001
- Depends on: T5.080
- Files: the modules named in bench/release/soak; bench/release/soak/fixes.md (new)
- Do: Fix every leak, unbounded growth, crash and latency drift found by the soak run, each with
  a short regression test that repeats the leaking action and checks the count returns.
- Tests: one named regression test per fixed cause; soak_short_run_in_ci_is_flat (a ten-minute
  version).
- Review focus: snapshots, undo history limits and GPU buffers; fixes do not shorten undo history
  below its documented limit.

#### T5.113 Reference: tl language, generated from the registry [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_002, ARCH_UI_003
- Depends on: T5.020, T5.055
- Files: scripts/gen_tl_reference.py (new); docs/user/reference/tl/ (new: syntax.rst written,
  commands generated)
- Do: Write the tl syntax chapter by hand (grammar, coordinates, units, pad references, queries,
  scripts and streaming) and generate the command list from the registry: long name, short form,
  parameters with types and defaults, an example, the reply. The generator runs in the documentation
  build and every example is executed in a test.
- Tests: tl_reference_covers_every_registry_command; tl_reference_examples_execute;
  tl_reference_is_current (the build fails if the registry changed and the pages did not).
- Review focus: nothing documented by hand that could drift; short forms kept from today's tl are
  listed.

#### T5.114 Reference: MCP tools, generated from the registry [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_003
- Depends on: T5.020, T5.055
- Files: scripts/gen_mcp_reference.py (new); docs/user/reference/mcp/ (new: connecting.rst written,
  tools generated)
- Do: Write the connection chapter (stdio and HTTP, configuring a client, images and token budgets,
  the workflow) and generate the tool list from the registry and the server's own tool descriptions:
  name, description, input schema, reply form. The server instructions and the reference are
  generated from the same source.
- Tests: mcp_reference_covers_every_tool; mcp_reference_schemas_match_server (compared with a live
  `tools/list`); mcp_reference_is_current.
- Review focus: the existing tool names are kept and documented; no client product is required or
  assumed.

#### T5.115 Reference: command pages and the help link check [S]
- Requirements: REQ_UI_267
- Architecture: ARCH_UI_015, ARCH_UI_003
- Depends on: T5.020, T5.005, T5.028, T5.055
- Files: scripts/gen_command_reference.py (new); docs/user/reference/commands/ (generated);
  docs/user/reference/dialogs/ (new: one page per dialog and settings page);
  crates/ticad-edit/tests/help_links.rs (new)
- Do: Generate one page per registry command (label, description, menu place, default shortcut,
  parameters, tl and MCP forms, a link to the guide chapter that uses it) and write one short page
  per dialog and settings page. A test resolves the help page of every command, panel, dialog and
  page against the built documentation.
- Tests: req_ui_267_every_command_and_dialog_has_an_existing_help_page;
  command_reference_is_current; help_pages_link_to_guide_chapters.
- Review focus: no dead help link anywhere; dialog pages explain decisions, not repeat labels; the
  check runs on the installed tree as well as the build tree.

#### T5.116 Scripting guide [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_005
- Depends on: T5.020, T5.033
- Files: docs/user/scripting/ (new: python.rst, plugins.rst, packages.rst, examples/)
- Do: Write the scripting guide: the `ticad` Python module inside and outside ticad,
  transactions and undo, registering commands, writing a plugin and a custom exporter, packaging
  it and serving a repository from a folder. Every example is a file under `examples/` that a
  test runs.
- Tests: scripting_examples_run_inside_and_outside_ticad; example_plugin_packages_and_installs;
  docs_user_build_has_no_warnings.
- Review focus: examples are short and complete; the threading rules for scripts are stated;
  the repository example is a plain folder or static file server.

#### T5.117 Man page, shell completions and README [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_007
- Depends on: T5.083, T5.022
- Files: packaging/man/gen.sh (new); packaging/completions/gen.sh (new); README.md
- Do: Generate `ticad(1)` and bash, zsh and fish completions from the CLI definition and add
  them to the install tree; bring the README up to date for the release (what ticad is,
  installing, the first five minutes, where the documentation is, building from source).
- Tests: man_page_covers_every_subcommand; completions_generated_for_three_shells;
  readme_commands_run.
- Review focus: the README claims only what the gate proves; Linux is stated as the only built
  and tested platform.

#### T5.118 Clean-machine install-and-run test [M]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.089, T5.090, T5.091, T5.092, T5.093
- Files: scripts/clean_machine_test.sh (new); packaging/test/smoke.tl (new);
  packaging/test/README.md (new); .github/workflows/ci.yml (one added job)
- Do: In freshly created minimal containers of the supported distributions (current Debian stable,
  Ubuntu LTS and one RPM-based distribution for the tarball), with no Rust, no KiCad and no
  development packages: install the `.deb` or unpack the tarball, then run the smoke scenario
  headless on lavapipe: `ticad --version`, open each sample, the GUI start with a screenshot, a tl
  script that routes and runs DRC, a fabrication export, `help.open` resolving an installed page,
  and an MCP `tools/list`. Then the same by hand on a clean machine with a hardware GPU, following a
  written checklist.
- Tests: clean_container_install_and_smoke_passes_for_each_distribution;
  installed_tree_has_docs_samples_templates; hardware_clean_machine_checklist_signed_off.
- Review focus: the containers really are minimal (the dependency list is what the package
  declares); the first start in a fresh profile makes no request other than the release check; uninstalling leaves
  nothing but user files.

### Wave 6

Closing. No behaviour changes here: confirmation runs, the last documents, the release
candidate and the gate.

#### T5.119 UIG conformance matrix complete [S]
- Requirements: REQ_UI_280
- Architecture: ARCH_UI_011
- Depends on: T5.095, T5.096, T5.097, T5.098, T5.099, T5.100, T5.101, T5.102, T5.103, T5.104,
  T5.105, T5.106, T5.107
- Files: docs/release/uig/matrix.csv; docs/release/uig/summary.md (new); docs/release/findings.csv
- Do: Close the matrix: every one of the 140 rules has, for every applicable screen, a pass with
  evidence or a reasoned not-applicable; every row of the findings file is fixed and re-checked.
  Regenerate all catalogue screenshots from the final build and compare them with the reviewed ones,
  so a late change that undid a fix is seen. Write the one-page summary.
- Tests: uig_matrix_check_passes (`scripts/uig_matrix.py --check`); findings_file_has_no_open_row;
  final_screenshots_match_reviewed_ones;
  req_ui_280_every_window_panel_dialog_and_toolbar_follows_the_design_guide (the automated layout
  checks of the stage 2 conformance harness run over every screen of the final catalogue and pass,
  and the matrix check passes).
- Review focus: an independent reviewer samples twenty cells at random and re-checks them against
  the final build; not-applicable reasons are real.

#### T5.120 Performance confirmation on the reference machine [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: T5.108, T5.109, T5.110, T5.111, T5.112
- Files: bench/release/final/ (new: run output and signed report)
- Do: With all fixes merged, run the whole release performance harness three times on the RTX 4070
  Ti/4070 machine, each run after the quiet-machine wait and under its guard, and once on lavapipe
  in CI. All three hardware runs must pass every limit: 5 ms maximum for every input event, 30
  frames per second minimum, 5 times at 8 cores for the four operations, identical results with GPU
  compute on and off and at every thread count. A void run is repeated, not counted.
- Tests: final_perf_three_hardware_runs_pass_every_limit; final_perf_lavapipe_identity_passes;
  final_perf_report_stored.
- Review focus: no run was dropped for any reason other than being void or not measured by the
  quiet-machine rules; the build measured is the release candidate's commit.

#### T5.121 Documentation screenshots and final read-through [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: T5.085, T5.086, T5.087, T5.088, T5.113, T5.114, T5.115, T5.116, T5.103, T5.096
- Files: scripts/doc_screenshots.sh (new); docs/user/_static/shots/ (generated); docs/user/index.rst
- Do: Generate every screenshot in the user documentation from the final build with the
  screenshot harness, so none is taken by hand or out of date; read the whole documentation once
  for consistency with the final labels and commands; run the link check.
- Tests: doc_screenshots_generated_from_final_build; docs_user_build_has_no_warnings;
  docs_internal_links_resolve; docs_quoted_labels_exist_in_string_inventory.
- Review focus: every label quoted in the documentation matches the UI exactly; the guide can be
  followed start to end on the release candidate.

#### T5.122 Release process and automation [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_API_007
- Depends on: T5.118, T5.093
- Files: docs/release/process.md (new); scripts/release.sh (new); .github/workflows/release.yml
  (new); CHANGELOG.md (new)
- Do: Write the release process and automate it: version bump and tag, the release workflow that
  builds in the release container, runs the full suite and the clean-machine test, builds the
  tarball, the `.deb`, the documentation and the debug symbols, writes checksums and signatures, and
  publishes the artefacts as a GitHub release of the ticad repository, which is what the release
  check of installed copies reads. Include the change log format, the
  release-candidate period, how a failed release is withdrawn, and how patch releases branch.
- Tests: release_script_dry_run_produces_all_artefacts;
  release_workflow_refuses_untagged_or_dirty_tree; checksums_and_signatures_verify.
- Review focus: nothing is published before the gate passes; signing keys are never in the
  repository or the logs; the process can be run by someone who did not write it.

#### T5.123 Change log and release notes [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_UI_015
- Depends on: T5.103, T5.115
- Files: CHANGELOG.md (release section only); docs/user/release_notes.rst (new);
  packaging/desktop/ticad.metainfo.xml (release entry only)
- Do: Write the release notes for users: what ticad does, what is new since the last release, known
  limitations (Linux only; what needs a hardware GPU), how to report problems, and the privacy
  statement in three sentences. Add the release entry to the AppStream metadata.
- Tests: release_notes_build_into_docs; metainfo_validates_with_release_entry;
  known_limitations_match_gate_results.
- Review focus: every claim is backed by a passing requirement; limitations are stated plainly.

#### T5.124 Release candidate dry run [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_PLAT_001
- Depends on: T5.118, T5.108, T5.109, T5.110, T5.111, T5.112, T5.095, T5.096, T5.097, T5.098,
  T5.099, T5.100, T5.101, T5.102, T5.103, T5.104, T5.105, T5.106, T5.107, T5.117, T5.116
- Files: docs/release/rc1.md (new)
- Do: Cut a release candidate from `main` with the release script in dry-run mode (nothing
  published), install it on the clean machine and perform the end-to-end scenario of the gate by
  hand and by script. Record every problem; each becomes a fix task before the gate. No code changes
  in this task.
- Tests: rc_artefacts_built_by_release_script; rc_end_to_end_scenario_passes;
  rc_problem_list_stored.
- Review focus: the candidate is built by the automation, not by hand; the scenario is run by
  someone following only the user documentation.

#### T5.125 Full-suite requirement gate [S]
- Requirements: none (infrastructure)
- Architecture: ARCH_CORE_010
- Depends on: T5.052, T5.053, T5.115, T5.040, T5.050, T5.051, T5.048, T5.049, T5.046, T5.047,
  T5.023, T5.024, T5.025, T5.026, T5.027, T5.031, T5.009, T5.084, T5.099, T5.100, T5.105
- Files: docs/release/gate5.md (new); scripts/stage_gate.py (report output only, if needed)
- Do: Run `python3 scripts/stage_gate.py 5` on the release candidate commit: all 1,221 requirements
  must report pass, none missing, none failing; with the tests of stages 1 to 4 unchanged in number
  or weakened. Run the suite on lavapipe in CI and the hardware-only tests on the reference machine,
  and store the per-requirement table. Compare the test list with the list at the end of stage 4 and
  explain every removed or changed acceptance test.
- Tests: stage_gate_5_reports_1221_pass; no_acceptance_test_removed_or_weakened_since_stage_4;
  gate_report_stored_with_commit_and_machine.
- Review focus: a requirement passes by a test that tests the requirement; no test is skipped or
  ignored on the gate run; the 23 requirements of this stage each have a test tagged with their ID.

### Gate

Stage 5, and with it the plan, ends when all of the following hold on one commit of `main`, the
release candidate:

- [ ] **Requirements.** `python3 scripts/stage_gate.py 5` reports all 1,221 requirements as
  pass: none missing, none failing, no test skipped (T5.125).
- [ ] **This stage's 23.** REQ_UI_233, 238, 239, 241, 264, 267, 269 to 276, REQ_LIB_092,
  REQ_LIB_104 and REQ_OUT_076, and the six whole-application requirements REQ_UI_260, 263, 277,
  278, 280 and 284 (closed over the final command set and screen catalogue by T5.084, T5.105,
  T5.099, T5.119 and T5.100), each have at least one passing acceptance test tagged with their ID.
- [ ] **Plan check.** `python3 scripts/plan_check.py` reports 0 problems.
- [ ] **UI guide.** `python3 scripts/uig_matrix.py --check` passes: each of the 140 rules has a
  pass with evidence or a reasoned not-applicable for every screen of the catalogue, and
  `docs/release/findings.csv` has no open row.
- [ ] **Accessibility.** The audit of every screen passes; both keyboard-only walkthroughs
  complete with no pointer event; the screen-reader session notes are stored; no clipping at
  100, 150 and 200 %.
- [ ] **Performance on the RTX 4070 Ti/4070 machine,** three accepted runs on the largest
  reference boards, each after the quiet-machine wait and not void: maximum input latency 5 ms for every event with the worker pool saturated;
  pan and zoom at 30 frames per second or more; full DRC, zone fill, connectivity rebuild and
  fabrication output at least 5 times faster on 8 cores than on 1; results identical with GPU
  compute on and off, on either GPU and both, and at every thread count. The two-hour soak run
  shows no growth, crash or drift. No run touched another user's jobs.
- [ ] **Network.** In the default-network test a fresh profile makes only the daily release check
  to the ticad GitHub repository, and no request at all with update notification off; an
  unreachable repository gives no message; a crash sends nothing and opens the issue page only
  after the user has read the report and agreed; usage data is off; each other feature requests
  only when enabled; `scripts/net_lint.py` passes; apart from the ticad repository address no
  schema page, default, example or test names a supplier or service; nothing parses web pages.
- [ ] **Text.** All four text review tables are complete; the string lints pass; the translation
  template is current.
- [ ] **Documentation.** The user guide, the tl reference, the MCP reference, the command and
  dialog pages, the schema reference and the scripting guide build without warnings and without
  remote references; generated references are current; every help link resolves; every example
  runs.
- [ ] **Packaging.** The tarball and the `.deb` build reproducibly from the tag; lintian, the
  desktop file and the AppStream metadata validate; the licence audit passes; the portability
  lint passes (Windows and macOS possible, not built).
- [ ] **Clean machine.** The clean-container test passes for each supported distribution and
  the hardware clean-machine checklist is signed off.
- [ ] **End-to-end scenario,** on the clean machine from the installed package, following only
  the user documentation: start ticad for the first time and take the tour; create a project
  from the four-layer template; add a database library and a local part provider; find a part,
  save it to a library and place it; import a netlist; place and route the board (part by hand,
  part by an agent on a branch, accepted), with a second ticad co-editing on loopback; fill
  zones; reach 0 DRC errors; generate the output job including a BOM with supplier columns from
  the stored snapshot; commit to Git; press F1 in a dialog and get its page; run the same layout
  from the saved tl script and through MCP and get an identical board. Throughout, the latency
  probe reports no event over 5 ms and the request log shows only the requests of the features
  that were switched on.
- [ ] **Release.** The release script's dry run produces every artefact with valid checksums and
  signatures; the change log and release notes are written; the process document has been
  followed by someone other than its author.
