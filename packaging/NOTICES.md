# Third-party components

Budgie itself is MIT-licensed (`LICENSE.txt`). It uses the components below, each under its own licence. None of them is inside the installer: `setup-budgie.ps1` downloads each one from its own source at install time, pinned to an exact version and checked by SHA-256 (see `components.json`). Licence texts are copied into `licenses\` as they are installed, and Ollama's are in `ollama\`.

| Component | Where it goes | Source | Licence |
|---|---|---|---|
| Parakeet TDT 0.6B v2 speech model, ONNX export of NVIDIA's model | `runtime\models\` | Hugging Face `istupakov/parakeet-tdt-0.6b-v2-onnx` | CC-BY-4.0 (NVIDIA). Attribution: NVIDIA, Parakeet TDT 0.6B v2 |
| Qwen3 8B cleanup model (`qwen3:8b`, Q4_K_M) | `ollama-models\` | Ollama library | Apache 2.0 (Alibaba Qwen team) |
| Ollama | `ollama\` | github.com/ollama/ollama releases | MIT |
| ONNX Runtime GPU 1.32 | `runtime\.venv\...\onnxruntime\capi\` | PyPI `onnxruntime-gpu` | MIT (Microsoft) |
| NVIDIA CUDA 13 runtime libraries (cuBLAS, cuFFT, cuRAND, NVRTC, nvJitLink, CUDA runtime) and cuDNN 9 | `runtime\.venv\...\nvidia\` | NVIDIA's own PyPI packages | NVIDIA licence terms (`licenses\nvidia-*`) |

The `runtime\.venv` folder name is only the layout Budgie expects for these libraries; there is no Python involved.
