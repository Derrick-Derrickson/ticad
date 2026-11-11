Real-time co-editing
====================

Several users, people or agents, lay out one board together. One peer hosts and is
authoritative; the others connect to it directly. There is no central server. The design
borrows from multiplayer games: the local user never waits for the network, the host has the
last word, and what is cheap to lose is sent on a channel that may lose it.

.. arch:: Co-editing session and commit replication
   :id: ARCH_NET_001
   :status: new
   :crates: ticad-collab, ticad-core
   :satisfies: REQ_UI_244, REQ_UI_245, REQ_UI_288

   **Responsibility.** Keep every peer's board the same by replicating commits in one order
   that the host decides; detect conflicts between simultaneous edits; and let a user claim a
   region or objects so that others cannot edit them meanwhile.

   **Interfaces.** ``Session::host(options) -> Invitation`` and ``Session::join(invitation)``;
   the wire message ``Commit { author, client_seq, base_seq, ops }`` and the host's
   ``Accepted { seq, author, client_seq, ops }`` or ``Rejected { client_seq, reason,
   objects }``; ``Claim { region or object set }``.

   **Design.** The replication unit is the commit that already exists: a short list of
   invertible operations naming objects by UUID (:need:`ARCH_CORE_001`). Board state is
   never diffed or sent after joining.

   *Host sequencing.* The host's commit thread is the sequencer. It takes commits from its
   own user and from peers in arrival order, validates each against the current board, gives
   it the next sequence number, applies it and sends ``Accepted`` to every peer, including
   the author. All peers apply accepted commits in sequence order, so all hold the same
   board at the same sequence number.

   *Conflicts.* A commit carries the sequence number it was made against. The host accepts
   it if none of the objects it modifies or deletes was modified or deleted by another
   author after that number, and if the objects it refers to still exist; commits touching
   different objects commute and are accepted as they come. Otherwise it is rejected with
   the objects named, and the author's ticad shows what happened (:need:`ARCH_NET_002`).
   Two edits that are each valid but together break a rule (two tracks routed through the
   same gap) are both accepted: that is a design-rule violation, found by each peer's
   online DRC within the usual time, not a replication conflict.

   *Claims.* A claim is itself a commit, so it is ordered like any other. The host
   rejects edits by others inside a claimed region or to claimed objects; a claim is shown
   to everyone and released by its owner or by the host.

   *Derived data stays local.* Connectivity, DRC markers, render buffers and zone fills are
   recomputed by each peer on its own cores from the same commits. Because results are
   deterministic (:need:`ARCH_CORE_009`), peers agree without exchanging them. A zone refill
   is replicated as "refill these zones at sequence *n*", not as polygons. Peers must run
   the same ticad version; the handshake checks it.

   *Agents.* An agent joins as a peer like anyone else, from the same process as its user or
   from another machine, with its own name, pointer, undo stack and claims. Eight users at
   an interactive rate is a few commits per second in total, each a few hundred bytes; the
   limit is set by presence traffic and by each peer's pipeline, not by commit volume.

.. arch:: Client-side prediction and reconciliation
   :id: ARCH_NET_002
   :status: new
   :crates: ticad-collab, ticad-core
   :satisfies: REQ_UI_286, REQ_UI_245, REQ_UI_287

   **Responsibility.** Make a peer's own edits appear at once, and make them right when the
   host disagrees or other users' edits arrive in between.

   **Interfaces.** On each peer the session keeps ``confirmed`` (the board at the last
   accepted sequence number) and ``pending`` (this peer's commits not yet acknowledged);
   the board the user sees is ``predicted = confirmed + pending``.

   **Design.** A local command is applied to ``predicted`` immediately, through the normal
   commit path, so the response time is the same as when working alone; the commit is also
   sent to the host. Then:

   * ``Accepted`` for the oldest pending commit: it moves from ``pending`` into
     ``confirmed``. ``predicted`` does not change, so nothing flickers.
   * ``Accepted`` for another author's commit: it is applied to ``confirmed``, and
     ``predicted`` is rebuilt by re-applying ``pending`` on top (a rollback and replay, as a
     game client does with inputs). With persistent snapshots (:need:`ARCH_CORE_008`) this
     is a handful of chunk copies. Since pending commits rarely touch the objects the other
     author changed, the replay normally yields the same items and the only visible change
     is the other user's edit.
   * ``Rejected``, or a pending commit that no longer applies after a replay: it is dropped
     from ``pending`` with every later pending commit that depends on its objects,
     ``predicted`` is rebuilt, and a message bar says which edit was undone and why, with
     the objects highlighted. An interactive tool in progress on a vanished object is
     cancelled.

   A remote commit is drawn in the first frame after it arrives: it is applied on the commit
   thread, the render buffers are patched from its ``ChangeSet``, and the derived-data
   pipeline follows behind. The budget of 50 ms over the network latency is spent as: host
   validation and forwarding (the host forwards before running its own pipeline), one
   apply, one frame.

.. arch:: Transport, admission and encryption
   :id: ARCH_NET_003
   :status: new
   :crates: ticad-collab
   :satisfies: REQ_UI_244, REQ_UI_289, REQ_UI_287, REQ_UI_288

   **Responsibility.** Carry session traffic directly between host and peers, encrypted,
   admitting only peers the host has accepted.

   **Interfaces.** QUIC (the ``quinn`` crate) over UDP. Per connection: one ordered reliable
   stream for commits and control; a second reliable stream for bulk transfer (the joining
   snapshot); unreliable datagrams for presence. ``Invitation`` (host address and port, host
   key fingerprint, a one-time token) as a short string or file.

   **Design.** *Topology.* A star: every peer holds one connection, to the host, and the
   host relays. The host must order commits anyway, so a mesh would save nothing for
   commits; presence is relayed too, which costs one extra hop and keeps the number of
   connections and the admission logic small.

   *Why QUIC.* Streams do not block each other, so a lost packet in the snapshot transfer
   does not delay commits, and datagrams give the unreliable channel on the same encrypted
   connection. TLS 1.3 is part of the protocol; there is no unencrypted mode.

   *Admission.* Every ticad installation has a long-lived key pair. The host's invitation
   pins the host's key, so a peer knows it has reached the right host; the peer presents
   its own key and the token, and the host's user accepts the peer once (by token) or
   permanently (by key). The host can remove a peer at any time.

   *Reaching the host.* The peer dials the address in the invitation: a LAN address, an
   IPv6 address, a VPN address, or a public address with a forwarded UDP port. The host asks
   its router for a port mapping (PCP, NAT-PMP or UPnP) where the router offers it.
   Hole punching between two peers that are both behind address translation needs a third
   machine both can reach; ticad does not provide or assume one, and the owner has ruled this out
   of scope.

   *I/O.* Network I/O runs on service threads; messages cross to the commit thread and the
   UI thread on channels. Neither ever waits on a socket.

.. arch:: Presence and in-progress state
   :id: ARCH_NET_004
   :status: new
   :crates: ticad-collab, ticad-edit, ticad-render
   :satisfies: REQ_UI_247, REQ_UI_287

   **Responsibility.** Show each collaborator's name, pointer, selection, active tool and
   route in progress on the canvas, live.

   **Interfaces.** ``Presence { peer, pointer, view rectangle, selection (item UUIDs), tool,
   preview (the tool's overlay geometry: route head and pending segments, a dragged
   outline) }`` sent as datagrams; drawn by the overlay renderer (:need:`ARCH_REND_004`) in
   the peer's colour.

   **Design.** Presence is *ephemeral*: it is never part of the board, never in a commit,
   never undone and never saved. It is sent at up to 30 times a second while it changes and
   once a second otherwise, each datagram complete in itself and numbered, so a lost or late
   one is simply replaced by the next. Receivers interpolate pointer positions between
   updates. A route in progress is presence until its user commits it, at which point it
   arrives as an ordinary commit and the preview is dropped; nobody else's board or DRC ever
   contains a half-drawn route. The host relays each peer's presence only to peers whose
   view rectangle overlaps it or who are following that peer (interest management), which
   keeps traffic bounded as sessions grow. Selections are sent only when they change, on the
   reliable stream when large.

.. arch:: Joining, rejoining and host hand-over
   :id: ARCH_NET_005
   :status: new
   :crates: ticad-collab, ticad-project
   :satisfies: REQ_UI_290, REQ_UI_244

   **Responsibility.** Bring a peer into a running session, bring one back after a lost
   connection with the edits it made meanwhile, and keep the session alive when the host
   leaves.

   **Interfaces.** ``Join { last_seq? }`` answered by ``Snapshot { seq, board text }`` or
   ``Deltas { commits after last_seq }``; ``Handover { new_host, seq }``.

   **Design.** *Join.* The host sends the board at some sequence number as compressed board
   text on the bulk stream (written from a snapshot by a worker, so the session does not
   pause), then the commits accepted since. The joiner loads it, applies them, and is live.
   Project files the board needs (rules, settings) travel the same way.

   *Rejoin.* A disconnected peer keeps working: its commits accumulate in ``pending``.
   On reconnecting it states the last sequence number it confirmed. If the host still has
   the log from there (it keeps a bounded log), the peer receives the missing commits and
   its pending commits go through the ordinary prediction path, each accepted or rejected.
   If the gap is too long for the log, or too many pending commits are rejected to be useful
   one by one, ticad falls back to the three-way board merge (:need:`ARCH_IO_010`) with the
   last confirmed board as the ancestor, the host's board as one side and the peer's as the
   other; conflicts are shown on the canvas and the resolved result is submitted as one
   commit. Nothing the user did while disconnected is discarded without being shown.

   *Host hand-over.* A host that leaves on purpose names a successor at a sequence boundary;
   peers reconnect to it and continue, the successor's confirmed board being by definition
   the session's. If the host vanishes, the session stops accepting commits but nobody loses
   work: every peer holds the confirmed board and its own pending edits, any peer can host
   again from its confirmed state, and the others rejoin through the path above. Automatic
   election of a new host is not attempted, because peers behind address translation cannot
   be assumed to reach one another.
