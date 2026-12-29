Writing rules
=============

These rules apply to every page of the user documentation.

Language
--------

* Write British English: "colour", "centre", "initialise".
* Use short sentences in the present tense. Address the reader as "you".
* Use the terms of the :ref:`glossary <glossary>` and not their synonyms.

Pages
-----

* One task per page. The title says what the reader does, such as "Route a differential pair". A
  second task gets a second page.
* Reference pages are the exception to the task rule: one page per command, dialog or schema.
* Start with what the task achieves, then the steps in order, then what to check.
* Add each new page to the contents of its section. The build fails on a page that no contents
  list includes.
* Link to nothing that the page needs from the network. Images, fonts and scripts are files in
  this folder.

Quoted labels
-------------

A quoted label (a menu item, button, panel title or setting) is written exactly as the program
shows it, so it follows rules UIG-118 to UIG-127 of the UI design guide:

.. list-table::
   :header-rows: 1
   :widths: 15 85

   * - Rule
     - What it means for a quoted label
   * - UIG-118
     - Title case for menu items, buttons, tool names, panel and window titles, tab labels,
       column headers and section headers. Sentence case for tooltips, status messages,
       placeholders, form labels, check box and radio button labels, and full sentences.
   * - UIG-119
     - Button and menu item labels start with an imperative verb ("Run DRC"), except checkable
       items that name the thing they show.
   * - UIG-120
     - A label ends in "…" (one character) exactly when its command needs more input before it
       acts. A button that opens a menu shows a down arrow instead.
   * - UIG-121
     - An interactive label is at most four words and 30 characters in English.
   * - UIG-122
     - Labels use the glossary terms.
   * - UIG-123
     - DRC, BOM, SMD, THT, BGA, IPC, ODB++, MCP and 3D need no explanation. Spell out any other
       acronym once, with the acronym in brackets.
   * - UIG-124
     - A space comes before a unit ("0.25 mm"), except for degrees ("90°"). Dimensions use "×"
       ("50 × 30 mm").
   * - UIG-125
     - Numbers use "." as the decimal mark, no digit grouping and an ASCII minus sign.
   * - UIG-126
     - Readouts have fixed precision: mm 4 decimals, mil 2, inch 5, degrees 1. Fields show the
       shortest form that round-trips exactly.
   * - UIG-127
     - Every label is translatable. Quote the English label.

If a label in the program breaks a rule, quote it as shown and report the label as a bug.

.. _glossary:

Glossary
--------

Use these terms, not their synonyms (in brackets).

.. include:: ../requirements/guide.rst
   :start-after: Use these terms, not their synonyms (in brackets).
