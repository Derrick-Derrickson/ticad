# Usage data record

ticad can count which commands are used, to help decide what to work on. This is off until you turn on the preference `usage.send`. While it is off nothing is recorded and no installation ID is made.

`usage.show` prints exactly what would be sent: a JSON array of records, oldest first, or `[]` when there is nothing or the preference is off. This version of ticad only records; it sends nothing.

## Record

One record holds the counts of one day for one ticad version. Schema version: 1. A change to the fields or their meaning raises `schema_version`.

| Field | Type | Meaning |
| --- | --- | --- |
| `schema_version` | integer | Version of this layout, `1`. |
| `installation_id` | string | A random UUID (version 4). It is not derived from the machine, the user or a design. |
| `ticad_version` | string | The ticad version that counted. |
| `day` | string | The day in UTC, `YYYY-MM-DD`. |
| `counts` | array | One entry per command and origin, ordered by both. |
| `counts[].command` | string | The ID of a command that ships with ticad, such as `board.save`. |
| `counts[].origin` | string | `gui`, `tl`, `mcp` or `agent`. |
| `counts[].count` | integer | How often it ran that day, successful or not. |

A record holds nothing else: no parameters, file names, net names, board sizes, times of day or durations.

## What is counted

- Each command that runs, including the commands that a macro or a repeat runs. A call refused for a bad parameter or an unavailable command is not counted.
- Only commands that ship with ticad. Plugin commands are left out, because their IDs are chosen by their authors.
- Not the `usage.` commands, and not the command that turns the preference on or off.

The origin is `tl` for tl lines (scripts, the command line, the live socket), `mcp` for MCP tool calls and tl sent through MCP, and `agent` for everything the built-in agent runs. It is `gui` for menus, shortcuts, tools, panels and any other caller.

## Keeping and deleting

Unsent records are kept in `usage.json` in the `ticad` folder of your data directory, for at most the last 30 days that have counts. `usage.reset_id` deletes the records and the installation ID; the next count makes a new ID. Turning `usage.send` off with a command deletes the unsent records.

## JSON Schema

This describes one record.

```json
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "type": "object",
  "additionalProperties": false,
  "required": ["schema_version", "installation_id", "ticad_version", "day", "counts"],
  "properties": {
    "schema_version": { "type": "integer", "const": 1 },
    "installation_id": { "type": "string", "format": "uuid" },
    "ticad_version": { "type": "string" },
    "day": { "type": "string", "format": "date" },
    "counts": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["command", "origin", "count"],
        "properties": {
          "command": { "type": "string" },
          "origin": { "type": "string", "enum": ["gui", "tl", "mcp", "agent"] },
          "count": { "type": "integer", "minimum": 1 }
        }
      }
    }
  }
}
```

## Example

```json
[
  {
    "schema_version": 1,
    "installation_id": "3f2b8c1e-9a4d-4c7b-8f10-2d6e5a1b9c33",
    "ticad_version": "0.3.0",
    "day": "2026-01-31",
    "counts": [
      { "command": "board.save", "origin": "gui", "count": 4 },
      { "command": "route.begin", "origin": "tl", "count": 12 }
    ]
  }
]
```
