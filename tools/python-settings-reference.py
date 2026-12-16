"""Save the Python settings window on copies of the config, so Rust's save can be compared byte for byte.

Works on copies in <out-dir> only: config.toml, profile.md and vocabulary.txt are copied there and the
window's ROOT is pointed at that folder, so the real files are never written.
Writes <out-dir>/unchanged/ (Save with nothing edited) and <out-dir>/edited/ (a fixed set of edits).
Usage: <python-venv>\\python.exe tools\\python-settings-reference.py <wisperclone-dir> <out-dir>
"""

import shutil
import sys
import tkinter as tk
from pathlib import Path

src, out = Path(sys.argv[1]), Path(sys.argv[2])
sys.path.insert(0, str(src))
from wisperclone import settings_ui  # noqa: E402


def fresh(name: str) -> Path:
    d = out / name
    if d.exists():
        shutil.rmtree(d)
    d.mkdir(parents=True)
    for f in ("config.toml", "profile.md", "vocabulary.txt"):
        shutil.copyfile(src / f, d / f)
    settings_ui.ROOT = d
    return d


root = tk.Tk()
root.withdraw()

d = fresh("unchanged")
w = settings_ui.SettingsWindow(root, config_path=d / "config.toml")
assert w._save()
w.win.destroy()

d = fresh("edited")
w = settings_ui.SettingsWindow(root, config_path=d / "config.toml")
v = w.v
v["hotkey.combo"].set("Ctrl+Alt")
v["hotkey.toggle"].set("f9")
v["hotkey.tap_seconds"].set("0.35")
v["feedback.pill_opacity_pct"].set("70")
v["feedback.sounds"].set(False)
v["cleanup.timeout_seconds"].set("5.25")
v["cleanup.polish"].set("light")
v["output.keep_history"].set(False)
w.rich_vars["chat"].set(False)
w.rule_match.set("Notepad.exe"); w.rule_kind.set("process"); w.rule_tone.set("document"); w._rule_save()
for item in w.rules.get_children():
    if w.rules.item(item, "values")[0] == "Gmail":
        w.rules.delete(item)
w.tones["formal"] = "Formal and precise."
w._refresh_tones("formal")
v["personal.glossaries"].set("~/.claude/glossary.md; extra.md")
w.profile_text.insert("end", "\nAdded line.")
assert w._save()
w.win.destroy()
print("ok")
