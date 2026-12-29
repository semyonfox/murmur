# Murmur

You talk. Murmur types. The ums end up on the floor.

Murmur is dictation for Linux and Android. Hold a key or tap a bubble, say what you mean, and the text lands in the app you were already typing in.

Said: "Um, can we meet at the library on Thursday, sorry, Friday at six?"
Typed: "Can we meet at the library on Friday at six?"

That's cleanup at work. A text model you choose drops the filler and goes with your second thought. It's off until you switch it on. All the dictation on this page is made up.

## This is all you see

- **On Linux, hold Ctrl+Space.** Speak, then let go. Speech models marked Streaming show the words as you say them. The rest show the waveform.
- **On Android, tap the bubble.** It sits beside the text field and you can drag it out of the way. Tap again when you're done. Your own keyboard stays put.

## Why not use the mic on your keyboard?

For a quick "on my way", do. Murmur is for when you ramble, change your mind, or want to know where the recording went.

| You say | Murmur types |
| --- | --- |
| Send it Tuesday, oh no, Thursday before lunch | Send it Thursday before lunch |
| Ask Eefa, spelt A-O-I-F-E about the van | Ask Aoife about the van |

Both need cleanup switched on. The cleaned-up text on this page came from Murmur 0.1.30 with Qwen3.7 Flash. Other models can give different results.

- **Your words, not a rewrite.** Cleanup is told to fix punctuation and slips and leave your phrasing alone. Five settings run from very casual to formal.
- **It spells your names right.** Add the names, places and jargon you use, and Murmur uses your spelling when it hears them.
- **It does long recordings too.** Record a lecture or import an audio file on either device. The transcript stays with the audio.
- **You pick the engine.** Use a model downloaded to your device, your own server, or an online service with your own key.

## The master tape is kept

History holds both the original and the cleaned-up text. If cleanup fails, you get your raw words. If a paste misses, the text is still in History to copy.

- Raw transcript: "um the plumber is coming at nine, no, half nine, on Monday"
- Cleaned transcript: "The plumber is coming at half nine on Monday."

## What leaves the room

| You choose | What goes out |
| --- | --- |
| Speech model on your device | Nothing you say leaves |
| The same, plus online cleanup | The text and your saved words. No audio |
| Online speech service | The audio, and the text too if cleanup is online |

- Murmur never switches to an online service by itself, even if the model on your device fails.
- On Android the online service is selected first and needs your key. To stay on the phone, download a model under Recognition.
- There is no Murmur account. Online services run on your own key and may charge you.
- History stays on the device until you delete it or set a time limit. On Linux that includes the recordings.

## Get Murmur

Both downloads are on the [GitHub releases page](https://github.com/semyonfox/murmur/releases). Some releases carry only one of them, so take the newest that lists your file.

### Linux, x86-64

Newest AppImage when this was written: version 0.1.30.

```sh
curl -LO https://github.com/semyonfox/murmur/releases/download/v0.1.30/Murmur-linux-x86_64.AppImage
chmod +x Murmur-linux-x86_64.AppImage
./Murmur-linux-x86_64.AppImage
```

1. In Models, download a speech model or add an online service.
2. Click into an empty note, hold `Ctrl+Space` and talk. Let go to finish. `Escape` cancels.

Version 0.1.28 has been run on CachyOS with Wayland. Other distributions haven't been tested. On Wayland, the shortcut needs permission to read the keyboard under `/dev/input`. The [Linux guide](https://github.com/semyonfox/murmur/blob/v0.1.30/apps/desktop/README.md) covers this.

### Android

Newest APK when this was written: [murmur-0.1.31.apk](https://github.com/semyonfox/murmur/releases/download/v0.1.31/murmur-0.1.31.apk). It installs on Android 8.0 or later. The voice bubble needs Android 13 or later.

1. Download the APK on the phone and install it.
2. In Recognition, download a model or add an online service.
3. Allow the microphone, turn on the voice bubble, then tap it beside a text field.

If Android blocks the bubble, open Android's settings for Murmur, open the ⋮ menu and choose Allow restricted settings. The [Android guide](https://github.com/semyonfox/murmur/blob/v0.1.31/apps/android/README.md) has every step.

There are no Windows, macOS or iOS downloads yet.

## Links

- [Source on GitHub](https://github.com/semyonfox/murmur)
- [Licensing](https://github.com/semyonfox/murmur/blob/main/docs/licensing-and-reuse.md)
- [For AI agents](https://murmur.semyon.ie/llms.txt)
- [More projects](https://semyon.ie/projects)
