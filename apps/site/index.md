# Murmur

You talk. Murmur types. The ums end up on the floor.

Dictation for Linux and Android. It can run entirely on your own device, and the text lands in the app you were already typing in.

Said: "Um, can we meet at the library on Thursday, sorry, Friday at six?"
Typed: "Can we meet at the library on Friday at six?"

That's cleanup, and it's off until you switch it on. A text model you choose does the tidying, and it's told to leave your phrasing alone. The dictation on this page is made up. The results are what Murmur 0.1.30 gave back with Qwen3.7 Flash.

## You choose how far your voice goes

Murmur has no servers and no account. Speech recognition and cleanup each run where you choose.

| Place | What it means |
| --- | --- |
| Your device | Download a speech model and it runs here. Cleanup can too, through Ollama. History stays here until you delete it. On Linux that includes the recordings |
| Your own server | Run the model on a machine you control and give Murmur its address. Murmur sends straight to it. It needs HTTPS and an OpenAI-style API |
| An online service | OpenAI, Groq, OpenRouter or another, only with your own key. Their privacy rules apply and they may charge you |

If speech recognition runs elsewhere, your recording goes there. If cleanup runs elsewhere, the text and your saved words go there. With both on your device, nothing you say leaves it.

### When you first open it

- **Linux** is set to this device, with cleanup off. Download a speech model and you can start.
- **Android** is set to OpenRouter, an online service. It can't send anything until you add a key. To stay on the phone, pick a downloaded model in Recognition instead.
- **Neither** switches to an online service by itself, even if a model on the device fails. Usage reports are off. The Android app does check GitHub for updates when it opens.

## Spell a name out loud

Said: "Ask Eefa, spelt A-O-I-F-E about the van"
Typed: "Ask Aoife about the van"

Cleanup puts the letters together. If you use a name a lot, save it in Murmur once and it will use your spelling.

## This is all you see

- **On Linux, hold Ctrl+Space.** Speak, then let go. Streaming models show your words. Others show a waveform.
- **On Android, tap the bubble.** Tap again when you're done. It sits beside the text field, and your own keyboard stays put.

## Your original words are kept

History shows them beside the cleaned-up text. Record a lecture or import an audio file, and the transcript stays with the audio.

## Get Murmur

On [GitHub releases](https://github.com/semyonfox/murmur/releases), some versions carry only one of the two files, so take the newest that lists yours.

### Linux, x86-64

Newest AppImage when this was written: version 0.1.30.

```sh
curl -LO https://github.com/semyonfox/murmur/releases/download/v0.1.30/Murmur-linux-x86_64.AppImage
chmod +x Murmur-linux-x86_64.AppImage
./Murmur-linux-x86_64.AppImage
```

The [file share](https://fileshare.semyon.ie/shares/share-DF_NA9GWSNL1w-WgLkSsZrOn/Murmur-linux-x86_64.AppImage) has the same 0.1.30 file.

1. In Models, download a speech model or add an online service.
2. Click into an empty note and try it.

Version 0.1.28 has been run on CachyOS with Wayland. Other distributions haven't been tested. On Wayland, the shortcut needs permission to read the keyboard under `/dev/input`. The [Linux guide](https://github.com/semyonfox/murmur/blob/v0.1.30/apps/desktop/README.md) covers this.

### Android

Newest APK when this was written: [murmur-0.1.31.apk](https://github.com/semyonfox/murmur/releases/download/v0.1.31/murmur-0.1.31.apk). It installs on Android 8.0 or later. The voice bubble needs Android 13 or later. The [file share](https://fileshare.semyon.ie/app.apk.php?share=share-doWisAOqD5HCwDyaSlAXkNlK) has the same 0.1.31 file.

1. Download the APK on the phone and install it.
2. In Recognition, download a model or add an online service.
3. Allow the microphone, then turn on the voice bubble.

If Android blocks the bubble, open Android's settings for Murmur, open the ⋮ menu and choose Allow restricted settings. The [Android guide](https://github.com/semyonfox/murmur/blob/v0.1.31/apps/android/README.md) has every step.

## Links

- [Source on GitHub](https://github.com/semyonfox/murmur)
- [Licensing](https://github.com/semyonfox/murmur/blob/main/docs/licensing-and-reuse.md)
- [For AI agents](https://murmur.semyon.ie/llms.txt)
- [More projects](https://semyon.ie/projects)
