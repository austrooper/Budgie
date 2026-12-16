"""Produce reference transcripts, timings and log-mel features from the Python wisperclone.

Read-only use of the Python project: imports its asr module, writes nothing there.
Usage: <python-venv>\\python.exe tools\\python-reference.py <wisperclone-dir> <out-dir>
"""

import json
import sys
import time
import wave
from pathlib import Path

import numpy as np

src, out = Path(sys.argv[1]), Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
sys.path.insert(0, str(src))
from wisperclone.asr import Parakeet  # noqa: E402

m = Parakeet(src / "models" / "parakeet-tdt-0.6b-v2")
if __import__("os").environ.get("WC_NO_SHRINK") and hasattr(m, "_run_opts"):
    import onnxruntime as ort
    m._run_opts = ort.RunOptions()  # memory arena shrinkage off, for before/after comparison
    m._shrink_opts = ort.RunOptions()
print("device:", m.device)
m.warm_up()
results = {}
for wav in sorted((src / "tests" / "samples").glob("*.wav")):
    w = wave.open(str(wav))
    assert w.getframerate() == 16000 and w.getnchannels() == 1 and w.getsampwidth() == 2, wav
    audio = np.frombuffer(w.readframes(w.getnframes()), np.int16).astype(np.float32) / 32768
    feats, n = m.front(audio)
    feats.astype("<f4").tofile(out / f"{wav.stem}.feats.f32")
    times, text = [], ""
    for _ in range(3):
        t0 = time.perf_counter()
        text = m.transcribe(audio)
        times.append(time.perf_counter() - t0)
    results[wav.stem] = {"text": text, "best_s": min(times), "frames": n, "audio_s": len(audio) / 16000}
    print(f"{wav.stem}: {min(times):.3f}s  {text[:80]}")
(out / "python.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
