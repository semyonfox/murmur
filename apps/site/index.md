# Murmur

You talk. Murmur types. The ums end up on the floor.

Murmur is dictation for Linux and Android. The text lands in the app you were already typing in.

Said: "Um, can we meet at the library on Thursday, sorry, Friday at six?"
Typed: "Can we meet at the library on Friday at six?"

That's cleanup, and it's off until you switch it on. A text model you choose does the tidying, and it's told to leave your phrasing alone. The dictation on this page is made up. The results are what Murmur 0.1.30 gave back with Qwen3.7 Flash.

## This is all you see

- **On Linux, hold Ctrl+Space.** Speak, then let go. Streaming models show your words. Others show a waveform.
- **On Android, tap the bubble.** Tap again when you're done. It sits beside the text field, and your own keyboard stays put.

## Spell a name out loud

Said: "Ask Eefa, spelt A-O-I-F-E about the van"
Typed: "Ask Aoife about the van"

Cleanup puts the letters together. If you use a name a lot, save it in Murmur once and it will use your spelling.

## The master tape is kept

History keeps your original words beside the cleaned-up text. It stays on your device until you delete it or set a time limit. On Linux that includes the recordings.

You can also record a lecture or import an audio file, and the transcript stays with the audio.

## What leaves the room

Speech can be turned into text on your device, on your own server, or by an online service with your own key.

| You choose | What goes out |
| --- | --- |
| Speech model on your device | Nothing you say leaves |
| The same, plus online cleanup | The text and your saved words. No audio |
| Online speech service | The audio, and the text too if cleanup is online |

- Murmur never switches to an online service by itself, even if the model on your device fails. There is no Murmur account, but online services may charge you.
- On Android an online service is selected first. To stay on the phone, download a model before you start.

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
2. Click into an empty note and try it.

Version 0.1.28 has been run on CachyOS with Wayland. Other distributions haven't been tested. On Wayland, the shortcut needs permission to read the keyboard under `/dev/input`. The [Linux guide](https://github.com/semyonfox/murmur/blob/v0.1.30/apps/desktop/README.md) covers this.

### Android

Newest APK when this was written: [murmur-0.1.31.apk](https://github.com/semyonfox/murmur/releases/download/v0.1.31/murmur-0.1.31.apk). It installs on Android 8.0 or later. The voice bubble needs Android 13 or later.

1. Download the APK on the phone and install it.
2. In Recognition, download a model or add an online service.
3. Allow the microphone, then turn on the voice bubble.

If Android blocks the bubble, open Android's settings for Murmur, open the ⋮ menu and choose Allow restricted settings. The [Android guide](https://github.com/semyonfox/murmur/blob/v0.1.31/apps/android/README.md) has every step.

## Links

- [Source on GitHub](https://github.com/semyonfox/murmur)
- [Licensing](https://github.com/semyonfox/murmur/blob/main/docs/licensing-and-reuse.md)
- [For AI agents](https://murmur.semyon.ie/llms.txt)
- [More projects](https://semyon.ie/projects)
