"""Capture what the Python cleanup does, without calling the model, so Rust can be checked against it.

For each sample transcript and app it records the exact Ollama request (messages, schema, options,
timeout) and the final text after the deterministic passes, with the model replaced by a stand-in
that returns the transcript unchanged. It also records the deterministic passes on test strings.
Read-only use of the Python project. Also writes the prompt texts the Rust port embeds.

Usage: <python-venv>\\python.exe tools\\python-cleanup-reference.py <wisperclone-dir> <reference-dir> <prompts-dir>
"""

import json
import sys
import tomllib
from pathlib import Path

src, ref, prompts = Path(sys.argv[1]), Path(sys.argv[2]), Path(sys.argv[3])
sys.path.insert(0, str(src))
from wisperclone import cleanup  # noqa: E402
from wisperclone.context import Target  # noqa: E402
from wisperclone.personal import PersonalContext  # noqa: E402

prompts.mkdir(parents=True, exist_ok=True)
(prompts / "system.txt").write_text(cleanup.SYSTEM, encoding="utf-8", newline="")
for k, v in cleanup.POLISH.items():
    (prompts / f"polish-{k}.txt").write_text(v, encoding="utf-8", newline="")

cfg = tomllib.loads((src / "config.toml").read_text(encoding="utf-8"))


def p(x):
    q = Path(x).expanduser()
    return q if q.is_absolute() else src / q


pc = cfg["personal"]
personal = PersonalContext(str(p(pc["profile"])), str(p(pc["vocabulary"])),
                           [str(Path(g).expanduser()) for g in pc.get("glossaries", [])],
                           pc.get("max_glossary_terms", 25), term_files=[str(p(f)) for f in pc.get("term_files", [])])
c = cfg["cleanup"]
cleaner = cleanup.Cleaner(c["ollama_url"], c["model"], c["timeout_seconds"], polish=c.get("polish", "proper"))

calls = []
reply = {}


def fake_chat(messages, num_predict, timeout=None, schema=None):
    calls.append({"messages": [dict(m) for m in messages], "num_predict": num_predict,
                  "timeout": timeout or cleaner.timeout, "schema": schema})
    return json.dumps(reply["next"])


cleaner._chat = fake_chat


def clean(raw, target, force_text=False):
    """Dictation.clean from app.py, minus the GPU lock and stats."""
    text, rec = raw, {}
    if raw and len(raw.split()) >= c.get("skip_below_words", 3):
        matched = personal.matched_terms(raw)
        terms = personal.always + matched
        rec["terms_matched"] = matched
        try:
            kind, cleaned = cleaner.clean(raw, target.style, target.exe, personal.profile, terms,
                                          style_name=target.style_name, force_text=force_text)
            rec["kind"] = kind
            if cleanup.plausible(raw, cleaned, kind):
                text = cleaned
            else:
                rec["cleanup_rejected"] = cleaned
        except Exception as exc:
            rec["cleanup_error"] = str(exc)
    if c.get("polish", "proper") == "proper":
        text = cleanup.standardise_slang(text)
    text = cleanup.ensure_paragraphs(text)
    return personal.enforce_spelling(text, rec.get("terms_matched", [])), rec


samples = json.loads((ref / "python.json").read_text(encoding="utf-8"))
cases = []
for app in ("outlook.exe", "claude.exe", "ms-teams.exe", "notepad.exe"):
    style = cfg["apps"].get(app, "default")
    target = Target(app, "", style, cfg["styles"][style])
    for name, s in samples.items():
        for force_text in (False, True):
            raw = s["text"]
            calls.clear()
            reply["next"] = {"kind": "text", "text": raw}
            text, rec = clean(raw, target, force_text)
            cases.append({"sample": name, "app": app, "force_text": force_text, "raw": raw, "calls": list(calls),
                          "text": text, "rec": rec})
# The third-person correction: a prompt that says "the user" gets a second request.
target = Target("claude.exe", "", "ai-prompt", cfg["styles"]["ai-prompt"])
raw = samples["prompt"]["text"]
calls.clear()
replies = iter([{"kind": "prompt", "text": "Write a briefing for the user on Kubernetes."},
                {"kind": "prompt", "text": "Write me a briefing on Kubernetes."}])
cleaner._chat = lambda messages, num_predict, timeout=None, schema=None: (
    fake_chat(messages, num_predict, timeout, schema), json.dumps(next(replies)))[1]
text, rec = clean(raw, target)
assert len(calls) == 2 and "cleanup_error" not in rec, rec
cases.append({"sample": "prompt", "app": "claude.exe", "force_text": False, "raw": raw, "calls": list(calls),
              "text": text, "rec": rec, "third_person": True})

strings = [s["text"] for s in samples.values()] + [
    "Yeah so like, we ain't gonna make it cos the team is kinda swamped, innit.",
    "I ain't sure. They ain't ready. It ain't done. The clients gonna be well annoyed, you know.",
    "um so lemme check, dunno if we wanna go, gotta ask. gimme a sec, sorta busy, 'cause reasons.",
    "We push to git hub, then roll out. The Git Hub rollout, power shell and PowerShell.",
    "",
]
passes = [{"in": t, "slang": cleanup.standardise_slang(t), "paragraphs": cleanup.ensure_paragraphs(t),
           "matched": personal.matched_terms(t), "spelling": personal.enforce_spelling(t, personal.matched_terms(t)),
           "plausible": [cleanup.plausible(t, t[: len(t) // 3]), cleanup.plausible(t, t * 2, "prompt")]}
          for t in strings]
out = {"profile": personal.profile, "always": personal.always, "summary": personal.summary(),
       "cases": cases, "passes": passes}
(ref / "python-cleanup.json").write_text(json.dumps(out, indent=1, ensure_ascii=False), encoding="utf-8")
print(personal.summary(), f"| {len(cases)} cases, {len(passes)} pass strings")
