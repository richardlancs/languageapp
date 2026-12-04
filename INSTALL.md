# Install ClearSpeak on your computer

ClearSpeak runs entirely on your own computer inside Docker. Your recordings never leave it.
It works on Mac (Intel or Apple chip), Windows 10/11 and Linux.

## What you need

- **Docker Desktop** (free for personal use): <https://www.docker.com/products/docker-desktop/>.
  On Linux, Docker Engine with the Compose plugin works too.
- About **6 GB of free disk space** (app about 2 GB, speech models about 1.3 GB, room for your data).
- **8 GB of memory** or more. In Docker Desktop, give Docker at least 6 GB
  (Settings → Resources → Memory).
- An internet connection for the first start only.

## Install

1. Install Docker Desktop and start it. Wait until it says Docker is running.
2. Make a folder for ClearSpeak, for example `ClearSpeak` in your home folder.
3. Download [`docker-compose.yml`](https://github.com/richardlancs/languageapp/releases/latest/download/docker-compose.yml)
   into that folder.
4. Open a terminal in that folder (Mac: Terminal; Windows: PowerShell) and run:

   ```
   docker compose up -d
   ```

   The first start downloads the app (about 2 GB) and the speech models (about 1.3 GB). This can
   take 5 to 20 minutes depending on your connection. To watch the model download:

   ```
   docker compose logs -f models
   ```

   It prints `all models ready` when done. Press Ctrl+C to stop watching (the app keeps running).
5. Open **<http://localhost:8080>** in Chrome, Edge, Firefox or Safari and create an account.
   Allow the microphone when your browser asks.

Use `localhost`, not your computer's network address. Browsers only allow the microphone on
`localhost` or on HTTPS sites.

## Everyday use

Run these in the ClearSpeak folder:

| To | Run |
|---|---|
| Stop ClearSpeak | `docker compose down` |
| Start it again | `docker compose up -d` |
| Update to the newest version | `docker compose pull` then `docker compose up -d` |
| See what is running | `docker compose ps` |
| See the logs | `docker compose logs -f` |

ClearSpeak starts again by itself when Docker Desktop starts, unless you stopped it with
`docker compose down`.

Your account, progress and recordings are kept in Docker volumes and survive stops and updates.

## Optional: AI coach and conversation partner

Without the coach, feedback uses written tips and the conversation partner follows a script.
To turn on the local AI coach (a further 2 GB download; slow on computers without a strong
processor, because Docker cannot use your graphics card):

```
COACH=ollama docker compose --profile coach up -d
```

On Windows PowerShell:

```
$env:COACH="ollama"; docker compose --profile coach up -d
```

## Use a different port

If something else already uses port 8080, pick another, for example 8090:

```
CLEARSPEAK_PORT=8090 docker compose up -d
```

(PowerShell: `$env:CLEARSPEAK_PORT="8090"; docker compose up -d`). Then open <http://localhost:8090>.

## Uninstall

```
docker compose down -v
```

This deletes ClearSpeak and **all of its data**, including your account and recordings, and the
downloaded models. Then delete the folder and, if you like, Docker Desktop.

## Troubleshooting

- **"Cannot connect to the Docker daemon"**: start Docker Desktop and wait until it is running.
- **"port is already allocated"**: use a different port (see above).
- **The page does not load right after starting**: the first start waits for the model
  download. Check `docker compose logs -f models`.
- **"checksum mismatch"** during the model download: the download was damaged. Run
  `docker compose up -d` again; it starts that file over.
- **The microphone does not work**: open the app at `http://localhost:8080` (not `127.0.0.1` on
  some browsers, and not a network address), and allow the microphone in the browser's site
  settings.
- **Free speech is slow**: speech recognition runs on the processor inside Docker. Long answers can
  take several seconds to score.
- **Something else**: `docker compose logs api-gateway scoring` shows what went wrong.

## What gets downloaded

| What | From | Licence |
|---|---|---|
| ClearSpeak images | `ghcr.io/richardlancs/clearspeak-*` | see this repository |
| Pronunciation model (wav2vec2, INT8) and CMU dictionary | this repository's [`models-v1` release](https://github.com/richardlancs/languageapp/releases/tag/models-v1) | Apache-2.0, BSD-2-Clause |
| Kokoro voice (conversation partner) | [kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx/releases/tag/model-files-v1.0) | Apache-2.0 |
| Whisper large-v3-turbo (q5_0) speech recognition | [whisper.cpp on Hugging Face](https://huggingface.co/ggerganov/whisper.cpp) | MIT |
| Qwen2.5 3B (only with the coach) | Ollama library | Qwen Research Licence (non-commercial) |

Every model file is checked against a fixed SHA-256 checksum before use.

For developers: building from source and the dev setup are in
[`docs/runbook-local.md`](docs/runbook-local.md).
