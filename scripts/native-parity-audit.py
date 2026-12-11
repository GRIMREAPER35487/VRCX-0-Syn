"""Native parity audit: what of the VRCX-0 web UI has no trace in the native
(GPUI) app yet.

Run from the repo root:  python scripts/native-parity-audit.py
Writes docs/native-parity-report.md and prints a summary.

Four checks, each a list of candidate gaps (verify before porting; some are
deliberate skips, put those in scripts/native-parity-allow.txt):

1. Source files: every non-test .ts/.tsx under src/ whose file stem and
   exported names never appear in the native crates (ports cite the TS names
   they came from in doc comments).
2. i18n keys: every en.json key the TS uses as a literal that no native code
   uses (literal, or a `prefix.{...}` / `prefix.` built key).
3. Backend commands: every `commands.appX` the TS calls whose Tauri command
   body's host methods are never called natively.
4. Runtime events: every event name the TS event bridge handles that the
   native app never names.
"""

from __future__ import annotations

import json
import re
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SRC = ROOT / "src"
NATIVE = [ROOT / "crates" / "native-app" / "src", ROOT / "crates" / "native-kit" / "src"]
OTHER_RUST = ROOT / "crates"
TAURI_COMMANDS = ROOT / "src-tauri" / "src" / "commands"
EN_JSON = SRC / "localization" / "en.json"
EVENT_BRIDGE = SRC / "services" / "runtimeEventBridgeService.ts"
ALLOW = ROOT / "scripts" / "native-parity-allow.txt"
REPORT = ROOT / "docs" / "native-parity-report.md"

# Web-only plumbing with no native counterpart by design.
SKIP_DIRS = ("src/ui/shadcn/", "src/devkit/", "src/features/devkit/", "src/test/", "src/types/")
GENERIC_EXPORTS = {
    "default", "Props", "props", "State", "state", "Options", "options", "Config", "config",
    "Item", "Row", "Value", "Key", "Kind", "Mode", "Status", "Result", "Entry", "Data",
}
GENERIC_METHODS = {
    "runtime_host", "map_err", "local_data", "clone", "into", "to_string", "as_ref", "await",
    "unwrap_or_default", "unwrap_or", "ok", "map", "and_then", "vrchat_remote", "lock", "read",
    "write", "get", "iter", "collect", "from", "new", "inner", "state", "as_str", "len",
}


def read(path: Path) -> str:
    try:
        return path.read_text(encoding="utf-8-sig")
    except (UnicodeDecodeError, OSError):
        return ""


def rust_files(roots):
    for root in roots:
        for p in root.rglob("*.rs"):
            if "target" not in p.parts:
                yield p


def load_allow() -> set[str]:
    if not ALLOW.exists():
        return set()
    return {
        line.split("#", 1)[0].strip()
        for line in read(ALLOW).splitlines()
        if line.split("#", 1)[0].strip()
    }


def ts_sources():
    for p in sorted(SRC.rglob("*")):
        if p.suffix not in (".ts", ".tsx") or p.name.endswith(".d.ts"):
            continue
        rel = p.relative_to(ROOT).as_posix()
        if ".test." in p.name or "/__tests__/" in rel or rel.startswith(SKIP_DIRS):
            continue
        yield p, rel


EXPORT_RE = re.compile(
    r"export\s+(?:default\s+)?(?:async\s+)?(?:function\*?|const|let|class|enum|interface|type)\s+([A-Za-z_]\w*)"
)
WORD_RE = re.compile(r"[A-Za-z_]\w*")


# ---------------------------------------------------------------- 1. files
def audit_files(native_words: set[str], other_words: set[str], allow: set[str]):
    gaps = []
    for path, rel in ts_sources():
        if rel in allow:
            continue
        text = read(path)
        stem = path.name.split(".")[0]
        names = {n for n in EXPORT_RE.findall(text) if n not in GENERIC_EXPORTS and len(n) > 3}
        candidates = {stem} | names
        if candidates & native_words:
            continue
        lines = text.count("\n") + 1
        elsewhere = bool(candidates & other_words)
        gaps.append((rel, lines, elsewhere))
    return gaps


# ---------------------------------------------------------------- 2. i18n
def flatten(obj, prefix=""):
    if isinstance(obj, dict):
        for k, v in obj.items():
            yield from flatten(v, f"{prefix}{k}.")
    else:
        yield prefix[:-1]


STRING_RE = re.compile(r"""(['"`])((?:[a-z0-9_]+)(?:\.[a-zA-Z0-9_]+)+)\1""")
RUST_STR_RE = re.compile(r'"((?:[a-z0-9_]+)(?:\.[a-zA-Z0-9_{}]+)*\.?)"')


def audit_i18n(native_texts: list[str], allow: set[str]):
    keys = set(flatten(json.loads(read(EN_JSON)))) if EN_JSON.exists() else set()
    ts_used = set()
    for path, _ in ts_sources():
        for _, s in STRING_RE.findall(read(path)):
            if s in keys:
                ts_used.add(s)
    native_used, prefixes = set(), set()
    for text in native_texts:
        for s in RUST_STR_RE.findall(text):
            if s in keys:
                native_used.add(s)
            elif "{" in s:
                prefixes.add(s.split("{", 1)[0])
            elif s.endswith("."):
                prefixes.add(s)
    prefixes = {p for p in prefixes if p.count(".") >= 1 and len(p) > 4}

    def covered(k):
        return k in native_used or any(k.startswith(p) for p in prefixes)

    missing = sorted(k for k in ts_used if not covered(k) and k not in allow
                     and not any(k.startswith(a) for a in allow if a.endswith(".")))
    return missing, len(ts_used)


# ---------------------------------------------------------------- 3. commands
def camel_to_snake(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def audit_commands(native_text: str, allow: set[str]):
    ts_cmds = set()
    for path, _ in ts_sources():
        ts_cmds.update(re.findall(r"\bcommands\.(app[A-Z]\w*)", read(path)))
    bodies = {}
    for p in TAURI_COMMANDS.rglob("*.rs") if TAURI_COMMANDS.exists() else []:
        text = read(p)
        for m in re.finditer(r"pub (?:async )?fn (app__\w+)\s*\(", text):
            end = text.find("#[tauri::command", m.end())
            body = text[m.end(): end if end > 0 else len(text)]
            bodies[m.group(1)] = {
                x for x in re.findall(r"\.([a-z_][a-z0-9_]*)\s*\(", body) if x not in GENERIC_METHODS
            }
    native_methods = set(re.findall(r"\.([a-z_][a-z0-9_]*)\s*\(", native_text))
    missing = []
    for cmd in sorted(ts_cmds):
        if cmd in allow:
            continue
        snake = "app__" + camel_to_snake(cmd[3:])
        methods = bodies.get(snake)
        if methods is None:
            continue  # not a host command we can trace
        if not methods or not (methods & native_methods):
            missing.append((cmd, sorted(methods)[:4]))
    return missing, len(ts_cmds)


# ---------------------------------------------------------------- 4. events
def audit_events(native_text: str, allow: set[str]):
    text = read(EVENT_BRIDGE)
    names = set(re.findall(r"name\s*===\s*'([a-zA-Z]+)'", text))
    for block in re.findall(r"\[\s*((?:'[a-zA-Z]+',?\s*)+)\]", text):
        names.update(re.findall(r"'([a-zA-Z]+)'", block))
    missing = sorted(n for n in names if f'"{n}"' not in native_text and n not in allow)
    return missing, len(names)


# ---------------------------------------------------------------- 5. noted gaps
def noted_gaps(native_paths):
    out = []
    pat = re.compile(r"//[!/]?\s*(.*\b(?:Not ported|not ported|TODO|not yet)\b.*)")
    for p in native_paths:
        for i, line in enumerate(read(p).splitlines(), 1):
            m = pat.search(line)
            if m:
                out.append((p.relative_to(ROOT).as_posix(), i, m.group(1).strip()[:140]))
    return out


def main() -> int:
    allow = load_allow()
    native_paths = list(rust_files(NATIVE))
    native_texts = [read(p) for p in native_paths]
    native_text = "\n".join(native_texts)
    native_words = set(WORD_RE.findall(native_text))
    other_words = set()
    for p in rust_files([OTHER_RUST]):
        if not any(str(p).startswith(str(n)) for n in NATIVE):
            other_words.update(WORD_RE.findall(read(p)))

    files = audit_files(native_words, other_words, allow)
    keys, key_total = audit_i18n(native_texts, allow)
    cmds, cmd_total = audit_commands(native_text, allow)
    events, event_total = audit_events(native_text, allow)
    notes = noted_gaps(native_paths)

    by_dir = defaultdict(list)
    for rel, lines, elsewhere in files:
        parts = rel.split("/")
        by_dir["/".join(parts[:3]) if len(parts) > 3 else "/".join(parts[:2])].append((rel, lines, elsewhere))
    key_groups = defaultdict(list)
    for k in keys:
        key_groups[".".join(k.split(".")[:2])].append(k)

    out = ["# Native parity report", "",
           "Generated by `python scripts/native-parity-audit.py`. Candidates, not verdicts:",
           "check each against the TSX; add deliberate skips to `scripts/native-parity-allow.txt`.", "",
           f"- Unreferenced TS files: **{len(files)}** ({sum(l for _, l, _ in files)} lines)",
           f"- i18n keys used by TS but not native: **{len(keys)}** of {key_total}",
           f"- Backend commands with no native call: **{len(cmds)}** of {cmd_total}",
           f"- Runtime events never named natively: **{len(events)}** of {event_total}",
           f"- Noted gaps in native code comments: **{len(notes)}**", ""]
    out += ["## 1. TS files with no native reference", "",
            "Sorted by directory size. `(core)` = names found in another Rust crate (logic may exist, UI may not).", ""]
    for d, items in sorted(by_dir.items(), key=lambda kv: -sum(l for _, l, _ in kv[1])):
        out.append(f"### {d} ({sum(l for _, l, _ in items)} lines)")
        for rel, lines, elsewhere in sorted(items, key=lambda x: -x[1]):
            out.append(f"- `{rel}` {lines}{' (core)' if elsewhere else ''}")
        out.append("")
    out += ["## 2. i18n keys used by TS, unused natively", ""]
    for g, ks in sorted(key_groups.items(), key=lambda kv: -len(kv[1])):
        out.append(f"- **{g}** ({len(ks)}): " + ", ".join(f"`{k}`" for k in ks[:12]) + (" …" if len(ks) > 12 else ""))
    out += ["", "## 3. Backend commands with no native call", ""]
    out += [f"- `{c}` → host `{', '.join(m) or '?'}`" for c, m in cmds]
    out += ["", "## 4. Runtime events never named natively", ""]
    out += [f"- `{e}`" for e in events]
    out += ["", "## 5. Gaps noted in native comments", ""]
    out += [f"- `{p}:{i}` {t}" for p, i, t in notes]
    REPORT.parent.mkdir(parents=True, exist_ok=True)
    REPORT.write_text("\n".join(out) + "\n", encoding="utf-8")

    print(f"files {len(files)} | i18n keys {len(keys)}/{key_total} | commands {len(cmds)}/{cmd_total} "
          f"| events {len(events)}/{event_total} | noted gaps {len(notes)}")
    print(f"report: {REPORT.relative_to(ROOT).as_posix()}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
