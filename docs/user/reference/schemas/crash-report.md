# Crash records

When ticad crashes it writes a record to a local file. Nothing is sent and nothing is opened.

## Where

`ticad/crashes` in the user state directory:

| Platform | Directory |
|---|---|
| Linux | `$XDG_STATE_HOME/ticad/crashes`, by default `~/.local/state/ticad/crashes` |
| macOS | `~/Library/Application Support/ticad/crashes` |
| Windows | `%LOCALAPPDATA%\ticad\crashes` |

Each record is two files with the same content, `crash-<time>-<process>-<n>.json` and `.txt`.
ticad does not delete them.

A record is written for a panic on any thread, including one that ticad then recovers from, and for
the fatal signals `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and `SIGABRT` (Linux and macOS). One
process writes at most 20 panic records. A crash can leave two records, for example a panic followed
by the abort it caused.

## What it does not hold

No panic message, source location, board content, file path, user, host, board or project name, or
command parameter. A command added by a plugin is recorded as `plugin.*`, because the plugin chooses
its name.

## JSON form

```json schema
{
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "title": "ticad crash record",
  "type": "object",
  "additionalProperties": false,
  "required": ["schema", "kind", "signal", "time_unix_ms", "ticad", "platform", "thread", "backtrace", "commands"],
  "properties": {
    "schema": {"const": 1},
    "kind": {"enum": ["panic", "signal"]},
    "signal": {"enum": [null, "SIGSEGV", "SIGBUS", "SIGILL", "SIGFPE", "SIGABRT"]},
    "time_unix_ms": {"type": "integer"},
    "ticad": {
      "type": "object",
      "additionalProperties": false,
      "required": ["version", "commit"],
      "properties": {"version": {"type": "string"}, "commit": {"type": "string"}}
    },
    "platform": {
      "type": "object",
      "additionalProperties": false,
      "required": ["os", "arch", "os_release", "gpu"],
      "properties": {
        "os": {"type": "string"},
        "arch": {"type": "string"},
        "os_release": {"type": "string"},
        "gpu": {"type": ["string", "null"]}
      }
    },
    "thread": {"type": "string"},
    "backtrace": {"type": "array", "maxItems": 64, "items": {"type": "string"}},
    "commands": {"type": "array", "maxItems": 50, "items": {"type": "string"}}
  }
}
```

| Field | Content |
|---|---|
| `schema` | Version of this format |
| `kind`, `signal` | What ended the work; `signal` is `null` for a panic |
| `time_unix_ms` | Time of the crash, milliseconds since 1970-01-01 UTC |
| `ticad` | Version, and the Git commit of the build (`unknown` unless `TICAD_COMMIT` was set when it was built) |
| `platform` | Operating system, processor architecture, kernel release (empty on Windows), and the graphics adapter, driver and API (`null` when no graphics device was opened) |
| `thread` | `main`, or the name ticad gave the thread. In a signal record on Linux the name is cut to 15 bytes; on other systems it is empty |
| `backtrace` | Innermost frame first. A panic gives function names. A signal, or a program without symbols, gives `ticad+0x<offset>` for a frame in the program and `?` for one outside it (Linux with glibc only; empty elsewhere). Look an offset up with `addr2line -f -C -e ticad 0x<offset>` on the same build |
| `commands` | The IDs of the last 50 commands run, oldest first |

## Text form

The `.txt` file is the form a person reads, and what a crash report shows before anything is sent.
`<...>` stands for the field of the same name; the backtrace and command lines repeat, indented by two
spaces. `signal` reads `none` for a panic and `gpu` reads `unknown` when there is none.

```text
ticad crash report
kind: <kind>
signal: <signal>
time (Unix ms): <time_unix_ms>
version: <version>
commit: <commit>
platform: <os> <arch>, release <os_release>
gpu: <gpu>
thread: <thread>

backtrace:
  <frame>

recent commands (oldest first):
  <command>
```
