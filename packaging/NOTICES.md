# Third-party components in this package

The package bundles the libraries and Ollama below, each under its own licence. The two models are not bundled: the install downloads them from their own sources (see `INSTALL-FOR-CLAUDE.md`, Step 2). Licence texts are in `licenses\` (NVIDIA, ONNX Runtime, the cleanup model) and `ollama\lib\ollama\` (Ollama's llama.cpp and Go dependencies).

| Component | Where | Licence |
|---|---|---|
| Parakeet TDT 0.6B v2 speech model, ONNX export of NVIDIA's model (Hugging Face `istupakov/parakeet-tdt-0.6b-v2-onnx`) | `runtime\models\` (downloaded at install) | CC-BY-4.0 (NVIDIA). Attribution: NVIDIA, Parakeet TDT 0.6B v2 |
| ONNX Runtime GPU 1.32 | `runtime\.venv\...\onnxruntime\capi\` | MIT (Microsoft) |
| NVIDIA CUDA 13 runtime libraries (cuBLAS, cuFFT, cuRAND, NVRTC, nvJitLink, CUDA runtime) and cuDNN 9 | `runtime\.venv\...\nvidia\` | NVIDIA licence terms, as shipped in NVIDIA's own pip packages (`licenses\nvidia_*`) |
| Ollama | `ollama\` | MIT |
| Qwen3 8B cleanup model (`qwen3:8b`, Q4_K_M) | `ollama-models\` (downloaded at install) | Apache 2.0 (Alibaba Qwen team); its licence comes with the model |

The `runtime\.venv` folder name is only the layout Budgie expects for these libraries; there is no Python in this package.
