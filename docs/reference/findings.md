# External DFM Findings Format (JSON)

`ticad` imports and exports manufacturability findings in a vendor-neutral JSON format (`check.import_findings FILE`, `check.export_findings FILE`). Imported findings appear as markers of type `external`, persist across DRC runs until cleared (`check.clear_markers`), and are never mixed into `ticad`'s own DRC results.

## Top-level structure

```json
{
  "version": 1,
  "findings": [
    {
      "id": "EXT-001",
      "severity": "error",
      "title": "Acid trap",
      "description": "Acute angle between traces may trap etchant",
      "layer": "F.Cu",
      "position": { "x_mm": 12.5, "y_mm": 18.25 },
      "outline": [
        { "x_mm": 12.0, "y_mm": 18.0 },
        { "x_mm": 13.0, "y_mm": 18.0 },
        { "x_mm": 13.0, "y_mm": 18.5 },
        { "x_mm": 12.0, "y_mm": 18.5 }
      ],
      "source": "external-dfm"
    }
  ]
}
```

- `version` (integer, required): schema version; must be `1`.
- `findings` (array, required): list of finding objects.

## Finding fields

- `id` (string, required): non-empty, unique identifier for the finding within the file.
- `severity` (string, required): `"error"`, `"warning"`, or `"info"` (`"ignore"` is also accepted on import). Note: `"info"` currently maps to `ticad`'s internal `Ignore` severity, so imported `"info"` findings may be styled or filtered as ignored markers.
- `title` (string, required): short non-empty summary shown as the marker title.
- `description` (string, optional): detailed explanation of the finding.
- `layer` (string, optional): board layer name (for example `"F.Cu"`, `"B.Cu"`, `"Edge.Cuts"`).
- `position` (object, optional): representative board coordinate `{ "x_mm": <number>, "y_mm": <number> }` in millimetres (top-view coordinates).
- `outline` (array of points, optional): non-empty list of `{ "x_mm": <number>, "y_mm": <number> }` vertices in millimetres. At least one of `position` or `outline` must be provided; when `position` is omitted, the marker position is the center of `outline`'s bounding box.
- `source` (string, optional): non-empty identifier of the tool or check that produced the finding (defaults to `"external"` on import; `"ticad"` on export).

## Validation

- Hostile or malformed inputs (invalid JSON, unsupported `version`, empty or duplicate `id`, empty `title`/`source`, unknown `severity` or `layer`, missing both `position` and `outline`, empty `outline`, non-finite or out-of-range coordinates beyond ±1,000,000 mm) are rejected with a descriptive error and leave existing markers unchanged.
