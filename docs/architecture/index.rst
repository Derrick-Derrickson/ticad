ticad architecture
==================

The software architecture of ticad, a PCB layout program written in Rust that renders and
computes on the GPU and treats an AI agent as a user equal to a person.

The architecture is traceable to the requirements. Every architecture item (``ARCH_<COMPONENT>
_<NNN>``) lists the requirements (``REQ_<AREA>_<NNN>``) it satisfies, and every requirement is
satisfied by at least one item; ``scripts/arch_coverage.py`` checks both and fails the build and
CI on a gap. See :doc:`views/coverage` for the counts and :doc:`views/trace` for the tables.

Start with the :doc:`overview`. The items follow, grouped by layer.

Reading an item
---------------

Each item is a component, subsystem, interface or cross-cutting mechanism, written as:

*Responsibility*
   What it is for.
*Interfaces*
   How other components, and users, reach it. Rust names in ``code`` exist in the source today
   unless the text says they are to be added.
*Design*
   What exists, what changes, and the data structures and algorithms where they matter.

and carries these fields:

``status``
   ``exists`` (in the code today and doing this job), ``partial`` (some of it exists; the text
   says which part) or ``new``.
``crates``
   The crate or crates it lives in. Crates that do not exist yet are listed in the
   :doc:`overview`.
``satisfies``
   The requirements allocated to it. A requirement may be allocated to several items when
   more than one must do something for it to be met (a rule and its check, an engine and its
   panel).

Terms are those of the requirements glossary (``docs/requirements/guide.rst``): board,
footprint, track, zone, rule area, layer stack, design rule, output, user.

How this relates to the requirements project
--------------------------------------------

This is a separate Sphinx project beside ``docs/requirements``. ``build.sh`` exports the
requirements as ``needs.json`` and loads them here as sphinx-needs *external needs*, so a
requirement ID in this document is a link to that requirement's page in the requirements HTML
(build it with ``docs/requirements/build.sh`` to follow links locally). The requirement
sources are not modified.

.. toctree::
   :maxdepth: 1
   :caption: Architecture

   overview
   views/diagrams

.. toctree::
   :maxdepth: 1
   :caption: Items

   items/model
   items/core
   items/concurrency
   items/collab
   items/io
   items/rules
   items/copper
   items/edit
   items/lib
   items/render
   items/ui
   items/api
   items/out

.. toctree::
   :maxdepth: 1
   :caption: Traceability

   views/trace
   views/coverage
