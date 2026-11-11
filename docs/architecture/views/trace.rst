Traceability
============

Each architecture item with the requirements it satisfies. The reverse direction (each
requirement with the items that satisfy it) and the per-area counts are in :doc:`coverage`.

Items
-----

.. needtable::
   :filter: type == 'arch'
   :columns: id, title, status, crates
   :style: table
   :sort: id

Not yet in the code
-------------------

Items that are entirely new. These are the work the requirements imply beyond what exists.

.. needtable::
   :filter: type == 'arch' and status == 'new'
   :columns: id, title, crates
   :style: table
   :sort: id

Requirements per item
---------------------

.. needtable::
   :filter: type == 'arch'
   :columns: id, title, satisfies
   :colwidths: 15, 25, 60
   :style: table
   :sort: id
