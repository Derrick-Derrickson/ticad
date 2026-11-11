Requirements writing guide
==========================

Every requirement in this document follows these rules. ``scripts/reqs_lint.py`` checks the
mechanical ones and the build fails on a violation; the rest are for reviewers.

Structure
---------

A requirement is a level-3 markdown heading (its title) followed by these fields, in this
order, each on one line starting with ``- Field:``::

   ### Title
   - ID: REQ_RTE_014
   - Statement: ticad shall ...
   - Detail: ...
   - Found in: KiCad yes; Altium partial; OrCAD X no; Allegro X unknown
   - Sources: kicad:pcbnew/router/pns_router.cpp; https://...
   - Was: SRV_RTE_014, SRV_RTE_031

Requirements sit under level-2 headings (sub-areas). Fields:

ID
   ``REQ_<AREA>_<NNN>``: the area code (UI, BRD, RTE, RUL, LIB, OUT) and a three-digit number.
   An ID is never reused or renumbered once assigned; a removed requirement leaves a gap.

Title
   A noun phrase naming the capability, sentence case, at most 8 words, no full stop, no vendor
   or product names (except a file format, see below), unique across the document.
   *Good:* "Differential pair routing". *Bad:* "Altium-style diff pair router."

Statement
   See *The statement* below.

Detail
   Context for a reader: what the surveyed tools do, notable variations, limits. At most three
   sentences. This is the only field (with *Found in* and *Sources*) where vendor and product
   names may appear.

Found in
   Exactly ``KiCad <r>; Altium <r>; OrCAD X <r>; Allegro X <r>`` where ``<r>`` is ``yes``,
   ``partial``, ``no`` or ``unknown``. ``unknown`` means the survey could not confirm it; never
   guess.

Sources
   Semicolon-separated. KiCad source paths are prefixed ``kicad:`` and relative to the KiCad
   source root; documentation is a full URL; a project request is ``request:USR_<NNN>`` (see
   :doc:`requests`). At least one source, or exactly ``unverified``
   when the survey found none. Never cite a page that does not support the requirement.

Was
   Where this requirement came from, comma-separated: ``SRV_<AREA>_<NNN>`` is the NNN-th entry
   of that area's survey notes in ``survey/``; ``USR_<NNN>`` is a project request (:doc:`requests`). A merged requirement lists all of them; a
   split one lists the same origin in each part.

The statement
-------------

* **One sentence, one requirement, one** ``shall``. It starts ``ticad shall`` and ends with a
  full stop. ticad is the subject of every requirement, whether the feature lives in the
  board editor, the footprint editor, the command line or a file format.
* **Active voice, present tense, positive.** "ticad shall refill a zone when ..." not "Zones
  should be refilled". Prohibitions are written ``ticad shall not``.
* **Atomic.** One capability per requirement. Two capabilities joined by *and*/*or* are two
  requirements. A list of objects of the *same* capability that would be verified together is
  fine ("ticad shall export drill files in Excellon, Gerber X2 and PDF formats.").
* **Verifiable.** A tester must be able to say pass or fail. State conditions ("when the
  user ..."), quantities with units, and limits. Performance is a number: "at 60 frames per
  second or more on a board of 50,000 tracks", not "fast".
* **What, not how.** Name the capability and its observable result, not the algorithm, data
  structure or widget, unless the widget *is* the requirement (a panel, a dialog, a shortcut).
* **Vendor-neutral.** No product, vendor or proprietary feature names ("Draftsman",
  "OutJob", "Constraint Manager", "Symphony"): use the generic term ("drawing editor",
  "output job", "constraint editor", "concurrent multi-user editing"). The one exception is
  interoperability: a requirement to read or write another tool's file format, or to reproduce
  its shortcut scheme or colour theme, names it ("ticad shall import Altium Designer PCB
  documents.").
* **No vague words.** Not allowed in a statement: *easy, easily, user-friendly, intuitive,
  simple, fast, quick(ly), efficient(ly), flexible, robust, seamless(ly), appropriate,
  adequate, sufficient, etc., e.g., i.e., and/or, as needed, if possible, where possible,
  approximately, various, some, several, many, user-definable* (say "user-defined"), *support*
  as the main verb (say what ticad does).
* **Terms from the glossary**, spelt as there.

Every requirement is mandatory
------------------------------

There are no priorities: every requirement is a *shall* that ticad must meet. Nothing is
optional, desirable or "nice to have"; a capability that is not wanted is removed, not
downgraded. Ordering the work is planning, not part of the requirements.

Granularity and duplicates
--------------------------

* One capability is stated once, in the area where a user would look for it. A capability
  that has a tool side and a check side (a routing mode and the rule it obeys, an action and
  its report) is two requirements, one in each area; neither restates the other.
* Merge near-duplicates into the most general correct statement; union the sources; list all
  origins in *Was*.
* When two requirements state the same capability at different strengths, keep the stronger
  one: the one that demands more (more cases, tighter limits, live rather than on demand,
  associative rather than static). The weaker is removed and its origins go to the stronger.
  The stronger keeps its ID; the weaker's ID becomes a gap.
* Split a requirement whose statement needs *and* to join different capabilities.
* Do not invent requirements the survey did not find, and do not drop a surveyed capability
  except as a duplicate.

Glossary
--------

Use these terms, not their synonyms (in brackets).

board
   The printed circuit board being designed. (PCB document, design)
board outline
   The board's edge geometry. (edge cuts, board shape, profile)
footprint
   A component's land pattern and graphics as placed or stored in a library. (land pattern,
   decal, cell, package symbol)
component
   A placed part on the board, identified by its reference designator.
pad
   A copper connection point of a footprint. padstack: the per-layer definition of a pad or via.
track
   A routed copper segment or arc. (trace, wire, connection, cline)
via
   A plated hole joining layers; *blind*, *buried*, *micro* and *back-drilled* qualify it.
zone
   A copper area filled around obstacles. (pour, polygon, copper area, shape, plane) A *plane*
   is a zone covering a whole layer.
rule area
   An area that forbids or restricts objects. (keepout, keep-in, room is a rule area with rules)
net, net class
   A set of connected pins; a named group of nets sharing rules. (signal, net group)
ratsnest
   The lines showing unrouted connections. (airwires, rats)
layer stack
   The ordered copper and dielectric layers with their materials and thicknesses. (stackup)
design rule
   A constraint the design must meet; DRC checks design rules. (constraint, spacing rule)
DRC
   Design rule check, run on demand (*batch*) or while editing (*online*).
netlist
   The connectivity and component list imported from schematic capture.
output
   Any file ticad writes for manufacture or documentation; an *output job* is a saved set of
   outputs generated together.
variant
   A named assembly configuration choosing which components are fitted.
design block
   A reusable piece of board layout. (snippet, reuse block)
user
   The person or agent operating ticad.
