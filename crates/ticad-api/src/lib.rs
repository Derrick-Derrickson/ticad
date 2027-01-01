//! The inter-process API: another process queries and modifies the board of a running ticad over
//! a socket on the loopback interface, in plain JSON, from any language.
//!
//! `ticad serve PORT BOARD` listens on `127.0.0.1:PORT`. The one listener carries two encodings
//! of the same registry commands, told apart by the first byte that is not white space:
//!
//! - `{`: the JSON encoding described here;
//! - anything else: tl, one request per connection, as described in `ticad_dsl::serve`. It needs
//!   no token.
//!
//! # JSON encoding
//!
//! UTF-8, one JSON object per line (`\n`), one reply line per request line, in request order. A
//! connection stays open for any number of requests. Blank lines are ignored.
//!
//! ## Token and greeting
//!
//! The client speaks first, with the token of this session: the value of the environment variable
//! `TICAD_API_TOKEN` if the server was started with one, otherwise the random token that
//! `ticad serve` prints on standard error. (The server cannot greet first: a tl client on the same
//! port would receive the greeting as part of its reply.)
//!
//! ```text
//! -> {"token":"3f9c..."}
//! <- {"id":null,"ok":true,"greeting":"ticad","api_version":"1.0.0","ticad_version":"0.3.0"}
//! ```
//!
//! A first request without the token, or with a wrong one, gets an error reply and the connection
//! is closed.
//!
//! ## Requests and replies
//!
//! ```text
//! -> {"id":1,"command":"board.info"}
//! <- {"id":1,"ok":true,"text":"board: ...\noutline: ..."}
//! -> {"id":2,"command":"place.move","params":{"reference":"R1","x":12.5,"y":14}}
//! <- {"id":2,"ok":true,"text":"..."}
//! -> {"id":3,"command":"api.version"}
//! <- {"id":3,"ok":true,"api_version":"1.0.0","ticad_version":"0.3.0"}
//! -> {"id":4,"command":"no.such"}
//! <- {"id":4,"ok":false,"error":"unknown command 'no.such'"}
//! ```
//!
//! - `id`: any JSON value, repeated in the reply; `null` when absent or unreadable.
//! - `command`: the ID or alias of a registry command (`docs/commands/released_ids.txt`),
//!   `api.version`, `commands.list`, or one of the selection, view state and commit group requests
//!   below. The commands are the board's queries and modifications; there is no other way in.
//! - `params`: an object of the command's parameters by name, optional. A number for a length is
//!   millimetres, whatever the display unit; a string is parsed as in tl and may name a unit
//!   (`"50mil"`). Numbers, booleans and strings are otherwise themselves; a list is an array
//!   (points as `[[x,y],...]`); `null` leaves the parameter out.
//! - A reply has `text` (the command's reply text) when `ok`, and `error` when not. It may have
//!   `warning`, and `png` (a base64 image, from commands that render).
//!
//! A request that cannot be read (not UTF-8, not a JSON object, longer than
//! [`MAX_REQUEST_BYTES`]) gets an error reply and the connection stays open.
//!
//! # Commands
//!
//! Every command of the registry runs by its ID, including the interactive ones: the points and
//! choices a user would pick on the canvas are parameters (`route.begin`, then `route.to` with
//! `x` and `y` or a `pad`, then `route.commit`). A command that cannot run now is refused with the
//! reason the palette shows: `<id>: not available: <why>`. Each command that runs is echoed to the
//! console as its tl line.
//!
//! `commands.list` gives what there is to run, sorted by ID. Each entry has `id`, `title`,
//! `description`, `aliases`, `read_only` and `params_schema`, the JSON Schema of its `params`.
//! A property also has `x-type`, the registry's name of the type, and `x-choices` where the
//! command names its values. A list given as a string is written as in tl.
//!
//! ```text
//! -> {"id":5,"command":"commands.list"}
//! <- {"id":5,"ok":true,"commands":[{"id":"align.bottom","title":"...","params_schema":{...}},...]}
//! ```
//!
//! # Selection
//!
//! `selection.get`, `selection.set`, `selection.add`, `selection.remove` and `selection.clear`
//! read and change the selection of the served board, the one an editor of this session shows.
//! `set`, `add` and `remove` take `items`: a list of UUIDs or footprint references. Every reply
//! carries the resulting selection, in selection order, as `selection`:
//!
//! ```text
//! -> {"id":6,"command":"selection.set","params":{"items":["R1"]}}
//! <- {"id":6,"ok":true,"selection":[{"uuid":"...","kind":"footprint","reference":"R1"}]}
//! ```
//!
//! An object has its `uuid` and `kind`, a `reference` if it is a footprint or part of one (`R1.2`
//! for a pad), and a `net` if it is on one. An item that is not on the board is an error naming
//! it, and the selection is left as it was. A change is made by the command `select.set`, so the
//! user's selection filter applies to it, and it deselects DRC markers (`kind` `marker`).
//!
//! # View state
//!
//! What an editor of this session shows of the served board: `layers`, `appearance`, `extents` and
//! `highlight`, each with a `.get` and a `.set` request. Every reply carries the resulting state
//! under that name. A `set` changes only what its `params` name, and one that is refused changes
//! nothing. None of it is part of the board: there is no undo step, and inside a commit group a
//! request acts at once, on the served board, and stays after `commit.abort`.
//!
//! ```text
//! -> {"id":10,"command":"layers.set","params":{"visible":["F.Cu","Edge.Cuts"],"active":"F.Cu"}}
//! <- {"id":10,"ok":true,"layers":{"active":"F.Cu","visible":["F.Cu","Edge.Cuts"],"all":["F.Cu","B.Cu","Edge.Cuts"]}}
//! ```
//!
//! - `layers`: `active`, one layer name; `visible`, the whole list of visible layers. `all`, the
//!   board's layers, is read only.
//! - `appearance`:
//!   - `preset`: a visibility preset, built in or the user's; read back as the one last applied,
//!     or `null`.
//!   - `theme`: the canvas colour theme.
//!   - `layers`: by layer name, `colour` (`"#RRGGBB"`, or `null` for the theme's) and `opacity`
//!     (0 to 1); `colour_overridden` is read only.
//!   - `classes`: by object class (`track`, `via`, `pad_front`, ...), `visible`, `opacity` and
//!     `fill` (`filled`, `outline`).
//!   - `zones`: `mode` (`filled`, `outline`, `hidden`) and `hatch` (`none`, `edge`, `full`).
//!   - `emphasis`: `mode` (`normal`, `dim`, `hide`) of the inactive layers, and `dim`, 0 to 1.
//!   - `filter`: `mode` (`mask`, `dim`, `highlight`) and `intensity` of a query filter's display.
//!   - `flipped`: the board seen from the bottom.
//! - `extents`, in millimetres: set either `rect` (`[x0,y0,x1,y1]`, which is fitted into the
//!   viewport), or `center` (`[x,y]`) and `mm_per_px` (board millimetres per screen point), either
//!   of the two alone. A read gives all three, `viewport` (its size in screen points) and
//!   `rotation`.
//! - `highlight`: `nets`, a list of net names, and `objects`, a list of UUIDs or footprint
//!   references (read back as `selection` describes objects). A `set` replaces the highlight with
//!   exactly what it names; empty lists clear it.
//!
//! # Commit groups
//!
//! `commit.begin` (with `name`) and `commit.end` make the changes a connection asks for between
//! them one undo step titled `name`; `commit.abort` drops them.
//!
//! ```text
//! -> {"id":7,"command":"commit.begin","params":{"name":"Align connectors"}}
//! <- {"id":7,"ok":true}
//! -> {"id":8,"command":"place.move","params":{"reference":"J1","x":5,"y":10}}
//! <- {"id":8,"ok":true,"text":"..."}
//! -> {"id":9,"command":"commit.end"}
//! <- {"id":9,"ok":true}
//! ```
//!
//! - A group belongs to its connection; a connection that closes with a group open aborts it.
//!   Groups do not nest.
//! - `commit.begin` holds up the user and other clients no longer than a commit does: the copy is
//!   made on the connection's own thread.
//! - The group works on a copy of the board made at `commit.begin`. Its own requests see its
//!   changes; the user and other clients see them at `commit.end`, and can go on editing and
//!   undoing meanwhile. Within the group, `edit.undo` reaches the group's changes only. An aborted
//!   group leaves no trace in the board or its undo history.
//! - `commit.end` is refused, and the group discarded, if an object the group changed has been
//!   changed by someone else since `commit.begin`; so is a group that changed board settings or
//!   net classes if the board has changed at all. It is refused, with the group kept open, while a
//!   route is in progress in the group.
//! - The group's changes land under the guards of an ordinary edit, those of object locks and of
//!   mechanical ownership. A command that is allowed past one of them (a system command that
//!   changes a locked object, an exchange with mechanical CAD that moves an owned one) succeeds
//!   inside the group, but `commit.end` is then refused and the group discarded. Run such a
//!   command outside a group.
//! - A command that saves the board, opens or replaces a board, imports or applies a netlist, or
//!   saves or restores a checkpoint is not available inside a group. A macro or script that
//!   replaces the group's board all the same (`file.revert`, `file.history_restore`) makes
//!   `commit.end` refuse and discard the group.
//! - Settings of the running editor that are not part of the board, such as the route width, start
//!   as they are at `commit.begin`, and what the group sets ends with it.
//!
//! # Version
//!
//! [`API_VERSION`] is the semantic version of this encoding: the major number changes when a
//! client could break, the minor number when something is added.
//!
//! # Threads
//!
//! Each connection has a service thread, which does all of its socket reads and writes. Every
//! command, query or modification, is queued to the board's commit thread as from tl, and the
//! service thread waits for the reply; the commit thread never waits for a socket.

mod commit;
mod invoke;
mod json;
mod selection;
mod server;
mod view;

pub use server::{serve, session_token, MAX_REQUEST_BYTES};

/// The semantic version of the API.
pub const API_VERSION: &str = "1.0.0";

/// The version of ticad that serves the API.
pub const TICAD_VERSION: &str = env!("CARGO_PKG_VERSION");
