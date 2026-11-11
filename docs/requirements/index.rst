ticad feature requirements
==========================

What a polished, full-featured PCB design environment needs, collected by surveying what the
leading tools do: **KiCad 10**, **Altium Designer**, **Cadence OrCAD X** and **Cadence Allegro
X**. This is the starting point for ticad's user interface and feature work.

.. include:: areas/summary.rst

Scope
-----

PCB design only: the board editor, footprints and libraries, 3D and mechanical data, rules and
verification, and manufacturing outputs. Schematic capture is out of scope; designs arrive as
netlists in standard formats. No requirement depends on a particular vendor, fabricator or web
service: where a tool offers a vendor-specific feature, the requirement describes the general,
configurable capability.

How it was collected
--------------------

Each area was surveyed against all four tools. KiCad entries are checked against its source
code (``third_party/kicad``); Altium entries against its public documentation; OrCAD X and
Allegro X against Cadence's public material. The raw survey notes, with every source, are kept
in ``survey/`` and the pages here are generated from them (``build.sh``), so the IDs are stable.
Duplicates found in more than one area were merged (``merges.py``); merged IDs are not reused.

.. warning::

   Cadence's user guides need a login and its community site refused automated fetches, so
   many OrCAD X and Allegro X entries rest on datasheets, blogs, reseller how-tos and forum
   posts, and some on long-standing Allegro behaviour. Treat those columns as indicative and
   spot-check them before relying on them; unverified support is marked ``unknown``.

Reading a requirement
---------------------

Each requirement has an ID (``REQ_<AREA>_<NNN>``), a one-sentence *shall* statement, what the
surveyed tools do, and its sources. Fields:

``priority``
   **must**: expected of any professional PCB editor. **should**: expected of a full-featured
   one. **could**: niche, high-end or unique to one tool.

``kicad`` / ``altium`` / ``orcad`` / ``allegro``
   Whether that tool has it: ``yes``, ``partial``, ``no`` or ``unknown``.

``ticad``
   ticad's own status (``unassessed`` until reviewed).

``status``
   ``proposed`` (from the survey), ``accepted`` or ``rejected`` after review.

.. toctree::
   :maxdepth: 2
   :caption: Areas

   areas/ui
   areas/brd
   areas/rte
   areas/rul
   areas/lib
   areas/out

.. toctree::
   :maxdepth: 1
   :caption: Views

   views/must
   views/gaps
   views/unique
