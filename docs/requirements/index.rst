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
Allegro X against Cadence's public material. The raw survey notes are kept in ``survey/``.
The requirements were then de-duplicated and rewritten to the :doc:`guide`; the result lives
in ``source/`` (one file per area), each requirement recording the survey entries it came
from (``SRV_<AREA>_<NNN>``: the NNN-th entry of that area's survey notes, which are frozen).
``build.sh`` lints the sources against the guide and generates these pages.

.. warning::

   Cadence's user guides need a login and its community site refused automated fetches, so
   many OrCAD X and Allegro X entries rest on datasheets, blogs, reseller how-tos and forum
   posts, and some on long-standing Allegro behaviour. Treat those columns as indicative and
   spot-check them before relying on them; unverified support is marked ``unknown``.

Reading a requirement
---------------------

Each requirement has an ID (``REQ_<AREA>_<NNN>``), a one-sentence *shall* statement, what the
surveyed tools do, its sources and the survey entries it came from. Fields:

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
   :maxdepth: 1
   :caption: Writing requirements

   guide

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
