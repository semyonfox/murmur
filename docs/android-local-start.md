# Android starts on the phone

New installs select Whisper Tiny Q8 before any audio is recorded. Home offers its 44 MB download, explains offline dictation and lectures, and lists the 2 GB RAM and 88 MB free-storage requirements. Recognition remains one tap away for other models, the phone speech service, online services or a custom server. Transcript cleanup remains a separate choice and starts off.

Every Murmur model download now needs confirmation. The confirmation explains the source, size, free storage, RAM and mobile-data cost. Metered connections get a stronger warning and a **Download using data** action. Existing CPU, RAM, storage, pinned revision, byte-size and SHA-256 checks remain in place. A missing model, failed download or failed inference never selects an endpoint.

The Linux onboarding also starts with downloadable models and exposes an endpoint choice. Android keeps that structure in its existing Home and Recognition screens, with phone memory/CPU checks and a data warning instead of desktop model recommendations.

## Existing installations

Changing a preference's fallback value would change old installations which never saved it. Instead, the app initialises the starter selection only when the Murmur preferences are empty and Android reports matching first-install and last-update timestamps. An updated installation with empty preferences keeps its previous implicit OpenRouter choice. Existing settings keep their selected phone service, downloaded model or endpoint, including their provider model and encrypted keys.

The legacy package's settings import also clears a local-model selection when the imported setup used an endpoint or the phone service. This prevents a fresh target's starter model from overriding that choice.

## Model choice and limits

Whisper Tiny is a compact starting point rather than an accuracy recommendation. Its pinned file is 43,537,433 bytes. Base is 81,768,585 bytes, while the smallest Parakeet file is 355,615,679 bytes and requires the next RAM tier. The app checks total RAM and native processor support before enabling a model download.

The 2 GB Android 14 QA emulator supports Tiny and Base under those checks. Physical ARM phone latency, battery use, accents and noisy speech have not been measured in this change. Entry-level and older supported CPUs may take longer than the recording to return text. Unsupported older ARM64 processors are refused by the existing CPU check. Increasing RAM does not make a processor faster.

### Emulator timing, 29 December 2026

The production native runtime transcribed one 7.0365625-second, 16 kHz mono PCM clip generated from made-up text with espeak-ng. The Android 14 x86-64 emulator exposed four virtual CPUs and reported 2,534,120 kB total RAM. Its host process was restricted to two host CPU cores during this run, then its original affinity was restored. The host was shared with other work. Each model was loaded once and transcribed the same clip three times.

| Model | Download bytes | Load | Inference runs | Median |
| --- | ---: | ---: | --- | ---: |
| Tiny Q8 | 43,537,433 | 120 ms | 3,476 / 2,871 / 4,134 ms | 3,476 ms |
| Base Q8 | 81,768,585 | 188 ms | 4,721 / 4,432 / 5,323 ms | 4,721 ms |

Tiny's smaller download and shorter wait support it as the starter. Neither model recognised “nine” correctly in this clip. This single synthetic example does not rank model accuracy or establish phone latency. Budget phones built around Cortex-A55 efficiency cores are expected to be slow, especially during long recordings. That expectation still needs physical-device measurement. Cortex-A53-era phones without the native engine's required features are refused by the existing CPU check.

## Google's phone speech option

This change leaves the option and its description intact. Recognition describes an offline phone recogniser, or Google's newer on-device model where available. Home says that audio stays on the phone. `OnDeviceSpeechSession` explicitly creates an on-device recogniser instead of the platform's general recogniser. `MlKitSpeech` tries advanced and basic on-device modes, can download a model through Play services, and feeds the microphone stream to that local recogniser.

Google's [ML Kit privacy terms](https://developers.google.com/ml-kit/terms) say inputs and recognition outputs are processed locally and are not sent to Google's servers. The SDK can still contact Google for models, fixes and compatibility information, and sends performance and usage metrics. Google's [Android data disclosure](https://developers.google.com/ml-kit/android-data-disclosure) includes device/app details, identifiers, timings, configuration, input/output sizes, feature events and errors. The current Murmur UI describes the local audio processing accurately, but does not explain that separate SDK traffic. Murmur's anonymous-reporting switch does not control the ML Kit calls in this code.

The [ML Kit speech guide](https://developers.google.com/ml-kit/genai/speech-recognition/android) distinguishes its advanced and basic on-device modes. The general [Android SpeechRecognizer documentation](https://developer.android.com/reference/android/speech/SpeechRecognizer) warns that its usual implementation can stream audio to servers. That warning must not be used to claim Murmur's explicitly requested on-device recogniser uploads dictation. These are documented API boundaries, not a packet capture of every Google system component.

## Verification

The APKs were built from a clean code export with Android SDK 37 on a disposable build machine. The old APK is a debug-signed rebuild of tag `v0.1.31`, with only its stale instrumentation benchmark adapted to the current ML Kit session API. Both APKs use the same throwaway test key generated on that machine. No release key, personal recording, existing user history or real provider key was used. This verifies Android's in-place update behaviour, not the release-signing or updater-installation flow.

Five independent synthetic setups were seeded in the old app and updated to the candidate with app data retained:

| Old setup | Result after update |
| --- | --- |
| OpenRouter with a custom model ID and synthetic encrypted key | Provider, model ID and decrypted key unchanged |
| Custom HTTPS server with a model ID and synthetic encrypted key | URL, model ID and decrypted key unchanged |
| Downloaded Whisper Tiny selected | Selection and installed model retained |
| Phone speech service selected | Selection retained |
| No recognition preferences saved | Implicit OpenRouter choice retained |

A clean candidate install selected Tiny with cleanup off and no model downloaded. Cancelling the confirmation left that state unchanged. Wi-Fi and mobile-data confirmations were inspected in the running app. The mobile connection showed **Download using data**. The settings-import check failed on the old implementation when restoring an endpoint over a local selection, then passed on the candidate. A missing Base model was rejected while the selected local ID stayed unchanged despite a saved remote endpoint.

The app downloaded Tiny through its Wi-Fi confirmation, verified it, and moved Home on to microphone permission. The installed file was 43,537,433 bytes and its SHA-256 matched the pinned catalog value.

The debug app, instrumentation APK, all 73 JVM tests and Android lint passed. Lint reported 46 warnings and three hints, including the repository's existing preference-edit suggestions and a synchronous-write suggestion for the new initialisation marker. The stale speech benchmark's removed `cached` calls initially prevented instrumentation compilation. Its test adapter now obtains live sessions through `startLive`. Google's speech implementation and UI copy are unchanged.

Light and dark Home and Recognition captures were taken before and after the change. The QA builds disable update checks, Sentry and Murmur telemetry through build properties. No physical phone, release build, battery test, long lecture or microphone-to-editor insertion was tested here.
