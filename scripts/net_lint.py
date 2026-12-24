#!/usr/bin/env python3
"""Fail if a crate other than ticad-fetch opens an HTTP client (ARCH_UI_015).

Usage: net_lint.py [ROOT ...]   (default: the workspace root of this script)

Outbound requests ticad makes on its own behalf go through the gate in <root>/crates/ticad-fetch,
which checks the user's preference and logs the request. Checked: HTTP, WebSocket and QUIC client
dependencies in every Cargo.toml; in Rust source, use of those crates, raw TCP connections and UDP
sockets, and running curl or wget. A connection to 127.0.0.1 is not outbound and is allowed.

This catches the ordinary ways in, not a determined one; review covers the rest.
"""
import re
import sys
import tomllib
from pathlib import Path

GATE = "crates/ticad-fetch/"

# The listed exceptions: path prefix -> the only things it may use. The MCP server and the API
# server need no entry: they listen, and the API's own client connects to loopback.
EXCEPTIONS = {
    # The agent's model connection (the user's own model account and endpoint).
    "crates/ticad-agent/Cargo.toml": {"ureq"},
    "crates/ticad-agent/src/model.rs": {"ureq"},
    # The co-editing transport: QUIC to the peers the user invites.
    "crates/ticad-collab/": {"quinn", "udp"},
}

CLIENTS = ("ureq", "reqwest", "hyper", "hyper-util", "isahc", "curl", "surf", "attohttpc", "minreq",
           "awc", "tungstenite", "tokio-tungstenite", "quinn")

# what is used -> pattern
PATTERNS = {c: re.compile(rf"(\b{c.replace('-', '_')}::|\b(use|extern crate)\s+{c.replace('-', '_')}\b)")
            for c in CLIENTS}
PATTERNS["socket"] = re.compile(r"\bTcpStream::connect(_timeout)?\b")
PATTERNS["udp"] = re.compile(r"\bUdpSocket::bind\b")
PATTERNS["command"] = re.compile(r"Command::new\(\s*\"(curl|wget)\"")

SKIP_TOP = {"target", ".git", "third_party", "corpus", "node_modules", ".claude"}


def dependencies(table):
    """(name of the package, name in the manifest) for every dependency table, at any depth."""
    for key, value in table.items():
        if not isinstance(value, dict):
            continue
        if key in ("dependencies", "dev-dependencies", "build-dependencies"):
            for name, spec in value.items():
                yield (spec.get("package", name) if isinstance(spec, dict) else name), name
        else:
            yield from dependencies(value)


def allowed(path: str, what: str) -> bool:
    if path.startswith(GATE):
        return True
    return any(what in uses and (path == p or p.endswith("/") and path.startswith(p))
               for p, uses in EXCEPTIONS.items())


def scan(root: Path):
    bad = []
    for f in sorted(list(root.rglob("*.rs")) + list(root.rglob("Cargo.toml"))):
        rel = f.relative_to(root)
        if rel.parts[0] in SKIP_TOP:
            continue
        path = rel.as_posix()
        text = f.read_text(errors="replace")
        if f.name == "Cargo.toml":
            for package, name in dependencies(tomllib.loads(text)):
                if package in CLIENTS and not allowed(path, package):
                    bad.append(f"{path}: dependency {name} ({package})")
            continue
        for n, line in enumerate(text.splitlines(), 1):
            if line.lstrip().startswith("//"):
                continue
            for what, pattern in PATTERNS.items():
                if what == "socket" and "127.0.0.1" in line:
                    continue
                if pattern.search(line) and not allowed(path, what):
                    bad.append(f"{path}:{n}: {line.strip()}")
                    break
    return bad


def main(argv):
    roots = [Path(a) for a in argv] or [Path(__file__).resolve().parent.parent]
    bad = [b for r in roots for b in scan(r)]
    for b in bad:
        print(b)
    if bad:
        print(f"net_lint: {len(bad)} network use(s) outside ticad-fetch", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
