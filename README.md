# Rashad Voice 🎙

A personal, fully offline Windows app built on
[NeuTTS Mini 1](https://huggingface.co/neuphonic/neutts-mini-1):
clone my own voice once, then type English and hear it spoken in my voice.

- **Rust** UI (egui) — dark navy, red buttons
- Official NeuTTS C++ runtime through its C API (`neutts.h`), linked as `neutts.dll`
- Voice cloning in the app (5–8 second English WAV + exact transcript)
- Speed control 0.5×–2×, pitch preserved (WSOLA)
- Download the result as a 24 kHz WAV
- One `RashadVoice-Setup.exe` with the model embedded; no internet needed after install
- No telemetry: the runtime is built with `NEUTTS_TELEMETRY_DEFAULT=0`
  and the app also sets `telemetry = 0` when opening the model

## Build the installer (GitHub Actions)

1. Accept the model terms at <https://huggingface.co/neuphonic/neutts-mini-1>
   with your Hugging Face account.
2. In this repo: **Settings → Secrets and variables → Actions → New repository secret**
   - Name: `HF_TOKEN`
   - Value: a Hugging Face token with read access
3. **Actions → Build Windows installer → Run workflow**
4. Download the `RashadVoice-Setup` artifact, run it, done.

Tagging `v0.1.0` also publishes the installer as a GitHub Release.

The token is only used inside the workflow to download the gated model files.
It is never committed and never ships inside the app or the installer.

## Clone your voice

Record yourself reading this in English — 5 to 8 seconds, quiet room,
natural voice — and save it as WAV:

> Hello, my name is Rashad. I enjoy learning new things, speaking clearly,
> and sharing my ideas with people around the world.

Then open the **Clone my voice** tab, choose the recording, keep the
transcript exactly as read, and press **Clone my voice**.
Your cloned voice is stored under `%APPDATA%\RashadVoice\voices` and
never leaves your computer.

## Layout after install

```
RashadVoice/
  RashadVoice.exe
  neutts.dll
  models/    backbone + decoder + voice encoder (.gguf), neutts-data/
  voices/    built-in English voices (Amelia, Oscar)
  licenses/  NeuTTS Open License 1.1 + third-party notices
```

## Licence

The NeuTTS Mini 1 model and runtime are under the NeuTTS Open License 1.1
(free for personal use and for commercial use below US$1M annual revenue);
the voice encoder is Apache 2.0. Licence texts ship inside the installer.
Only clone a voice with the speaker's permission.
