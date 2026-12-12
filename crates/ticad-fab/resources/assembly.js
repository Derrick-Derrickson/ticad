(function () {
  "use strict";

  var rows = Array.prototype.slice.call(
    document.querySelectorAll("tr.bom-row[data-targets]")
  );
  var comps = Array.prototype.slice.call(
    document.querySelectorAll("g.comp[data-bom-row]")
  );
  var statusEl = document.getElementById("selection-status");

  function clearSelection() {
    rows.forEach(function (row) {
      row.classList.remove("is-highlighted");
      row.setAttribute("aria-pressed", "false");
      row.removeAttribute("data-selected");
    });
    comps.forEach(function (comp) {
      comp.classList.remove("is-highlighted");
      comp.setAttribute("aria-pressed", "false");
    });
    if (statusEl) {
      statusEl.textContent = statusEl.getAttribute("data-empty-text") || "";
    }
  }

  function selectBomRow(row) {
    if (!row) {
      return;
    }
    clearSelection();
    row.classList.add("is-highlighted");
    row.setAttribute("aria-pressed", "true");
    row.setAttribute("data-selected", "true");

    var targets = (row.getAttribute("data-targets") || "")
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    targets.forEach(function (id) {
      var el = document.getElementById(id);
      if (el) {
        el.classList.add("is-highlighted");
        el.setAttribute("aria-pressed", "true");
      }
    });

    if (statusEl) {
      var refs = row.getAttribute("data-refs") || "";
      statusEl.textContent = refs
        ? "Selected BOM line: " + refs
        : "Selected BOM line";
    }
  }

  function selectComponent(comp) {
    if (!comp) {
      return;
    }
    clearSelection();
    comp.classList.add("is-highlighted");
    comp.setAttribute("aria-pressed", "true");

    var rowId = comp.getAttribute("data-bom-row");
    var row = rowId ? document.getElementById(rowId) : null;
    if (row) {
      row.classList.add("is-highlighted");
      row.setAttribute("aria-pressed", "true");
      row.setAttribute("data-selected", "true");
      if (typeof row.scrollIntoView === "function") {
        row.scrollIntoView({ block: "nearest", behavior: "auto" });
      }
    }

    if (statusEl) {
      var refName = comp.getAttribute("data-ref") || comp.id;
      statusEl.textContent = "Selected component: " + refName;
    }
  }

  rows.forEach(function (row, index) {
    row.addEventListener("click", function () {
      selectBomRow(row);
    });
    row.addEventListener("keydown", function (ev) {
      if (ev.key === "Enter" || ev.key === " ") {
        ev.preventDefault();
        selectBomRow(row);
      } else if (ev.key === "ArrowDown" && index + 1 < rows.length) {
        ev.preventDefault();
        rows[index + 1].focus();
      } else if (ev.key === "ArrowUp" && index > 0) {
        ev.preventDefault();
        rows[index - 1].focus();
      }
    });
  });

  comps.forEach(function (comp) {
    comp.addEventListener("click", function (ev) {
      ev.stopPropagation();
      selectComponent(comp);
    });
    comp.addEventListener("keydown", function (ev) {
      if (ev.key === "Enter" || ev.key === " ") {
        ev.preventDefault();
        ev.stopPropagation();
        selectComponent(comp);
      }
    });
  });

  document.addEventListener("keydown", function (ev) {
    if (ev.key === "Escape") {
      clearSelection();
    }
  });
})();
