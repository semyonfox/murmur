# Android starts on the phone

Home offers Whisper Tiny (44 MB) on new installs. Download it once to dictate and transcribe lectures offline without an account. **Choose another model or service** opens Recognition. Transcript cleanup starts off and has its own settings.

Each download asks for confirmation with the file size, free storage needed and source. Only a mobile data connection shows a charge warning. Murmur checks processor support and memory before download, then checks the available space, file size and SHA-256 digest. If the download or transcription fails, Murmur keeps the selected model and does not send audio to an online service.

## Existing installations

Changing a preference's fallback value would change old installations which never saved it. Instead, the app initialises the starter selection only when the Murmur preferences are empty and Android reports matching first-install and last-update timestamps. An updated installation with empty preferences keeps its previous implicit OpenRouter choice. Existing settings keep their selected phone service, downloaded model or endpoint, including their provider model and encrypted keys.

The legacy package's settings import also clears a local-model selection when the imported setup used an endpoint or the phone service. This prevents a fresh target's starter model from overriding that choice.

## Model choice and limits

Tiny was the least accurate multilingual Whisper model on LibriSpeech test-clean in [table 9 of the Whisper paper](https://arxiv.org/pdf/2212.04356#page=22). Word error rates were 6.7% for Tiny, 4.9% for Base and 3.3% for Small. These are published results for the original models. They do not measure the quantised files on Android. Try Base if it runs comfortably on your phone.

Tiny has the smallest download. Its pinned file is 43,537,433 bytes. Base is 81,768,585 bytes, while the smallest Parakeet file is 355,615,679 bytes and requires the next RAM tier. The app checks total RAM and native processor support before enabling a model download.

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

## Checks on the first version, 29 December 2026

The APKs were built from a clean code export with Android SDK 37 on a disposable build machine. The old APK is a debug-signed rebuild of tag `v0.1.31`, with only its stale instrumentation benchmark adapted to the current ML Kit session API. Both APKs use the same throwaway test key generated on that machine. No release key, personal recording, existing user history or real provider key was used. This verifies Android's in-place update behaviour, not the release-signing or updater-installation flow.

Five synthetic setups kept their data during an in-place update.

| Old setup | Result after update |
| --- | --- |
| OpenRouter with a custom model ID and synthetic encrypted key | Provider, model ID and decrypted key unchanged |
| Custom HTTPS server with a model ID and synthetic encrypted key | URL, model ID and decrypted key unchanged |
| Downloaded Whisper Tiny selected | Selection and installed model retained |
| Phone speech service selected | Selection retained |
| No recognition preferences saved | Implicit OpenRouter choice retained |

A clean candidate install selected Tiny with cleanup off and no model downloaded. Cancelling the confirmation left that state unchanged. Wi-Fi and mobile-data confirmations were inspected in the running app. The mobile connection showed **Download using data**. The settings-import check failed on the old implementation when restoring an endpoint over a local selection, then passed on the candidate. A missing Base model was rejected while the selected local ID stayed unchanged despite a saved remote endpoint.

The app downloaded Tiny through its Wi-Fi confirmation, verified it, and moved Home on to microphone permission. The installed file was 43,537,433 bytes and its SHA-256 matched the pinned catalogue value.

The debug app, instrumentation APK, all 73 JVM tests and Android lint passed. Lint reported 46 warnings and three hints, including the repository's existing preference-edit suggestions and a synchronous-write suggestion for the new initialisation marker. The stale speech benchmark's removed `cached` calls initially prevented instrumentation compilation. Its test adapter now obtains live sessions through `startLive`. Google's speech implementation and UI copy are unchanged.

Light and dark Home and Recognition captures were taken before and after the change. The QA builds disable update checks, Sentry and Murmur telemetry through build properties. No physical phone, release build, battery test, long lecture or microphone-to-editor insertion was tested here.

## Android 16 emulator, 31 December 2026

A fresh installation on the API 36 x86-64 emulator offered Tiny before microphone access. Switching from Wi-Fi to mobile data while the confirmation was open added the charge warning. At 200% text the card and confirmation stayed readable, including both actions. The app’s bottom navigation clipped its labels at that size.

| Screen | Light | Dark |
| --- | --- | --- |
| Home before | [OpenRouter](screenshots/android-first-start/before-light.png) | [OpenRouter](screenshots/android-first-start/before-dark.png) |
| Home after | [Offline setup](screenshots/android-first-start/after-light.png) | [Offline setup](screenshots/android-first-start/after-dark.png) |

Compare the download confirmation on [Wi-Fi](screenshots/android-first-start/wifi.png) and [mobile data](screenshots/android-first-start/mobile-data.png).

Aeroplane mode interrupted two downloads with 13,153,872 and 8,844,880 bytes saved. The first interruption exposed a socket error on Home. After the fix, Home explained how to resume. Both downloads resumed and matched the pinned size and SHA-256.

On the first run, with aeroplane mode back on and no active network, the app’s dictation client transcribed a 3.975-second synthetic WAV. Tiny recognised “nine” in this example but heard “notebook” as “note button”. A temporary instrumentation check requested a model larger than the available storage and confirmed that Murmur refused it before downloading.

Two downward flicks on the right of the language picker’s top bar closed it (90 px in 80 ms and 170 px in 95 ms). Enter first focused the handle, then closed the picker. In the download confirmation, Enter focused Cancel and a second Enter cancelled. Focus moved to Back in both cases. Tab traversal, a physical keyboard, microphone capture and insertion into another app remain unverified.
