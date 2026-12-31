# Murmur

Murmur is a Handy-based desktop dictation MVP with local speech recognition, bring-your-own-key endpoints and optional transcript cleanup. The intended product covers Linux, Windows, macOS, iOS and Android. The desktop app and an initial native Android voice bubble are implemented; iOS and the managed service remain future work. `Murmur` is a temporary name, with no name or trademark clearance.

Start with the [desktop setup guide](apps/desktop/README.md). The frontend and native Linux host build on the CachyOS PC. A native-Wayland AppImage passed synthetic local inference on Vulkan and CPU. A global shortcut started microphone capture and showed a layer-shell recording indicator on Hyprland. The settings window stayed at 680×570. The AppImage from the 0.1.28 bug-fix release (22 November) runs on the CachyOS laptop on native Wayland and kept every history row through its migration. Text insertion and full live dictation still need physical QA, so this is not yet a verified daily replacement for Wispr Flow.

## Desktop MVP

The application uses Tauri 2, Rust and React. Its current source includes:

- Local speech recognition with model selection, compatible existing-cache reuse and downloads on request. Local failures do not automatically switch to cloud recognition.
- An OpenAI-compatible speech endpoint with a configurable model and URL. Its optional API key is saved in the operating system credential store for that URL. A local server can work without a key.
- Optional transcript cleanup through a local Ollama server or a selected cloud provider. One dictation shortcut follows the cleanup on/off setting. Five formality levels guide tone. Longer rambles can be lightly reorganised and repeated thoughts removed without intentionally dropping substantive points. Cleanup keys use the native credential store. Failed cleanup falls back to the raw transcription.
- Global shortcuts, microphone selection, text insertion and recording indicators. Native Wayland uses an evdev shortcut listener. On Hyprland, the settings window opens as a compact floating window and the recording indicator uses GTK layer shell. If layer shell is unavailable, Murmur suppresses the overlay rather than opening a tiled normal window.
- A visible dictionary for unusual names and terms, plus local transcript/audio history, recorded WPM by week, weekly word counts and week-over-week activity. Fresh installations keep history until the user deletes it or chooses a shorter retention period. History can be exported with lossless compression. Statistics depend on retained history and available audio.

Speech recognition and cleanup are separate choices. Local recognition with cloud cleanup sends text to the cleanup provider. Endpoint recognition sends audio to the chosen endpoint. The app has no managed accounts, payment flow, provider spend cap or actual-cost dashboard. Transcript cleanup edits text. It does not perform acoustic noise suppression.

## Run the desktop

Use Node.js 24+, pnpm, stable Rust and the native prerequisites listed in the [desktop guide](apps/desktop/README.md). With those dependencies installed, run from the repository root:

```sh
git config core.hooksPath .githooks
cd apps/desktop
pnpm install --ignore-scripts
pnpm tauri dev
```

The first line turns on the repository's pre-commit hook. It blocks staged files over 5,000 tokens (bytes / 4) and explains how to split them. Lockfiles, generated files, binaries and vendored code are skipped. Files already over the limit are listed in [large_files_baseline.txt](scripts/large_files_baseline.txt), which may only lose entries.

`pnpm tauri dev` starts the frontend and native host. `pnpm run dev` starts only the browser UI. `pnpm run build` checks TypeScript and creates the frontend production bundle. It does not build a native application.

On CachyOS/Hyprland, `pnpm run bundle:linux-wayland` builds the tested AppImage. The [desktop guide](apps/desktop/README.md) explains its packaging workaround and compatibility limits.

The desktop guide covers selecting a local model or endpoint, configuring Ollama or cloud cleanup, shortcuts, Linux insertion helpers, retention and native builds. No personal API keys or recordings belong in this repository.

## What has been verified

| Area               | Evidence and limits                                                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Frontend           | Dependency installation and production build passed on Ubuntu and CachyOS. ESLint, translations for all 25 locales and model-language checks passed                                                                                                                                                                                                                                                                  |
| Rust               | `cargo fmt --check`, clippy with no new warnings and all 354 library tests passed in a clean Ubuntu sandbox. Clippy and the 354 tests passed again on Linux after the December dependency update. Earlier native builds passed `cargo check --locked`, `cargo build --locked` and a production `tauri build --no-bundle` on the CachyOS PC                                                                           |
| Native application | The revised Wayland AppImage built and runs on the PC without a development server. Its startup log confirms Enigo and the nonblocking Wayland shortcut manager initialized. An earlier Hyprland check found a centered, floating 680×570 settings window. Cross-distribution portability remains untested                                                                                                           |
| Desktop behaviour  | Bundled Whisper Tiny transcribed a synthetic WAV on Vulkan and CPU. A synthetic key press started microphone capture and showed a layer-shell indicator, which disappeared on key release. Text insertion, actual spoken dictation and native credential-store transactions remain unverified                                                                                                                        |
| Other platforms    | The Android bubble and four-ABI native Whisper runtime built a debug APK. JVM tests and lint passed. An earlier Android 14 emulator run verified the popup, microphone recording, mock STT insertion and password-field exclusion. Downloaded-model inference, lecture audio and expanded cleanup need device tests. No Windows/macOS native build, iOS app, signed installer or store submission has been completed |

The [Linux smoke record](docs/performance-smoke.md) gives the inference setup, timings and native-Wayland shortcut result. Windows and macOS retain the upstream native integrations and need validation in this fork. The [roadmap](docs/roadmap.md) defines the physical-device and application tests required before release.

## Design and research

The research covers all eight requested projects and five additional repositories. Design documents describe the full intended product, including behaviour beyond the current MVP. The [desktop guide](apps/desktop/README.md) describes the implementation as it stands.

| Document                                            | Contents                                                                                             |
| --------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| [Comparison and recommendation](docs/comparison.md) | Repository comparison and reasons for the Handy desktop base                                         |
| [Requirements](docs/requirements.md)                | Five-platform scope and acceptance criteria                                                          |
| [Architecture](docs/architecture.md)                | Native clients, processing stages, provider boundaries and proposed managed service                  |
| [Roadmap](docs/roadmap.md)                          | Remaining implementation work, device tests and release gates                                        |
| [Statistics and data](docs/data-and-stats.md)       | Proposed durable activity statistics, retention, privacy and cost accounting                         |
| [Licensing and reuse](docs/licensing-and-reuse.md)  | Recorded Handy import, retained notices, replaced branding and unresolved redistribution obligations |

Detailed audits cover [core repositories](docs/research/core-repositories.md), [product repositories](docs/research/product-repositories.md), [additional repositories](docs/research/additional-repositories.md), [platform constraints](docs/research/platforms.md), [models and cleanup](docs/research/models-and-cleanup.md), and [costs and commercial service](docs/research/costs-and-service.md). Source claims link to pinned code or primary documentation. The single synthetic inference smoke does not establish representative model quality or end-to-end performance.

The mobile approach uses a Swift iOS recorder and keyboard extension, plus a Kotlin Android app. The [Android prototype](apps/android/README.md) has a compact dictation bubble beside the user's existing keyboard on Android 13+. It offers a configured speech endpoint, the phone's installed on-device recogniser, or a selectable downloaded Whisper or Parakeet model. The downloaded model also transcribes recorded lectures and imported audio. Optional separate transcript cleanup has provider presets, model discovery, filler removal, custom instructions and five formality levels. Android also has a preferred-spelling dictionary, text history, retained-history word and pace statistics, and optional device noise suppression. Lecture audio stays on the phone for retry and sharing. New Android installs start with on-phone recognition and offer a Whisper Tiny download. Existing installations keep their settings. [OpenRouter Whisper Large V3 Turbo](https://openrouter.ai/openai/whisper-large-v3-turbo/api) remains a prefilled hosted option. Stats shows OpenRouter key usage. After the Android app updates itself, Android can turn the voice bubble off. To bring it back, open Settings, Apps, Murmur, tap the three-dot menu, choose "Allow restricted settings", then switch Murmur voice bubble on again in Accessibility. Embedded cleanup and a per-dictation cost ledger remain future work, and the new paths need physical-device testing. The [Android design and checks](docs/android.md) track those gaps. The proposed managed service would let customers use hosted transcription and cleanup without supplying keys, with usage accounting and spending controls. The iOS client and service do not exist yet.

The [landing page](apps/site/index.html) is plain HTML and CSS with no build step. A small script cuts the tape when it opens, drops the cut words off the page as you scroll, puts the spelt-out letters into place and copies the Linux command. The two GitHub addresses are the `box` links in the Get Murmur section. When its wording changes, change `index.md` and `llms.txt` beside it too. It follows the browser's light or dark setting. Open the file in a browser to see it.

### After each release

The landing page also links to a copy of each file on `fileshare.semyon.ie`. A share doesn't follow new releases, so put the new file in the same share, which keeps the link:

| File | Share |
| --- | --- |
| `Murmur-linux-x86_64.AppImage` | `share-DF_NA9GWSNL1w-WgLkSsZrOn` |
| `murmur-<version>.apk` | `share-doWisAOqD5HCwDyaSlAXkNlK` |

1. Download the published file from the GitHub release. Don't use a local build, because it can differ from the release.
2. In `~/server-stacks` on the server, run this with a title such as "Murmur 0.1.30 for Linux":

   ```sh
   python3 fileshare/publish-file.py --expires-days 36500 --replace-share <share> --title "<title>" <file>
   ```

   Always pass `--expires-days`, because the default is 7 days.
3. Download it again from the page's link and compare its SHA-256 with the one on the GitHub release.
4. Change the version beside the link in `index.html`, and in `index.md` and `llms.txt`.

Two older Murmur shares hold test builds. Leave those alone.

## Research workspace

The 13 pinned source references are under `research/upstream/`, excluded from Git. [repositories.json](research/repositories.json) records their identities and [sources.lock.json](research/sources.lock.json) records exact revisions. Checkouts are shallow and exclude submodule contents and LFS objects. The desktop is a separate copied and adapted Handy application under `apps/desktop/`, while the research checkouts remain references.

Python 3.10+ and Git suffice for the research tools. They use the Python standard library. Reproduce the locked references and check the workspace:

```sh
python3 scripts/fetch_references.py
python3 scripts/verify_workspace.py --write-report
```

Fetching preserves the locked revisions and refuses to overwrite modified reference checkouts. Verification checks the file size baseline, reference revisions, clean trees, source paths, document links, JSON fixtures and calculator tests. It does not run the desktop or upstream applications. Its latest saved report is [verification.json](research/verification.json).

[product.example.json](config/product.example.json) contains proposed product settings and separate stage policies. It does not configure the desktop. The [cleanup fixtures](evals/README.md) contain 35 synthetic cases, and the [benchmark](docs/cleanup-benchmark.md) records 230 OpenRouter requests across five models and two prompt versions.

## Cost calculator

The calculator estimates provider costs without making API calls:

```sh
python3 scripts/cost_model.py --minutes 300
python3 scripts/cost_model.py --minutes 300 --session-seconds 5
python3 scripts/cost_model.py --minutes 300 --stt openai-mini --cleanup openai-4.1-mini
python3 -m unittest discover -s scripts -p 'test_*.py' -v
```

At the 26 September 2026 list prices and documented token assumptions, 300 audio minutes in 30-second clips cost about $0.2945 for Groq Turbo STT plus GPT-OSS 20B cleanup. Five-second clips raise that estimate to $0.8545 through minimum audio charges and repeated cleanup overhead. These figures exclude retries, hosting, payments, tax, profit and other operating costs. They do not establish equivalent model quality. See the [assumptions and primary price sources](docs/research/costs-and-service.md).

Use `--sessions-json` with a JSON array of individual clip durations to model a real usage distribution. The [price snapshot](config/pricing.snapshot.json) is a planning input. The desktop does not yet connect these estimates to its history, and a production billing ledger remains to be built.

## License and provenance

The imported desktop code retains Handy's [MIT license and copyright notice](apps/desktop/LICENSE). The [licensing record](docs/licensing-and-reuse.md) identifies its exact source revision, local changes and remaining dependency, model and sound-asset checks. Murmur's app and tray icons have been replaced. Other research repositories retain their own licenses and are not blanket permission to copy their code.

There is no repository-wide public distribution license yet. The desktop's MIT metadata does not relicense its dependencies, model weights or the separate research references.
