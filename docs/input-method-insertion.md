# Inserting text as an input method

**Status:** the compositor protocol route is built as the "No clipboard (Wayland)" insertion method. It was tested in kitty and Zen on Hyprland 0.57.2 on 25 December 2026. fcitx5 and IBus are not built.

Murmur puts text into other apps by faking key presses or by pasting through the clipboard. Both can go wrong. A paste can use the wrong keys or lose what was on the clipboard, and typed line breaks act as Enter. An input method hands the text straight to the focused field, with no keys and no clipboard.

## Recommendation

On Hyprland, let Murmur speak the compositor's own input method protocol, [`zwp_input_method_v2`](https://wayland.app/protocols/input-method-unstable-v2). It needs nothing installed. fcitx5 and IBus come later, for desktops that do not offer the protocol to ordinary apps.

| Route | Install needed on the test PC | Works on | Main cost |
| --- | --- | --- | --- |
| Compositor protocol | Nothing. Hyprland 0.57.2 there includes it | Hyprland, and other compositors that offer it | Only one input method can run at a time |
| fcitx5 add-on | `fcitx5` (about 18 MiB) and a compiled Murmur add-on, plus autostart | Most desktops, once set up | A C++ add-on to build and ship for each distribution |
| IBus engine | `ibus` is already installed but not running. It also needs an engine file in a system folder and autostart | Mainly GNOME | Murmur must become the active engine, or switch to it and back for each dictation |

Murmur connects for each insertion and disconnects straight after, so it never holds the input method while you type. It took about 12 ms in the test.

## How it would work

1. When the text is ready, Murmur connects and asks for the input method. If the compositor answers `unavailable`, something else such as fcitx5 has it, so Murmur pastes with Clipboard (Auto) instead.
2. The compositor says whether a text field has focus, and what kind of field it is. If none answers within 150 ms, Murmur pastes instead.
3. Murmur sends the text with `commit_string` and `commit`. The protocol allows 4,000 bytes per message, so longer text goes in parts, split between characters.
4. Once anything has been sent, Murmur never falls back, because the text could arrive twice.

Murmur does not grab the keyboard or draw a popup, so ordinary typing stays as it is.

## Rules

- It is a new insertion method that the user picks. Existing settings do not change.
- Fields marked as a password or PIN get nothing. The text stays in History.
- Line breaks go in as text. A terminal would treat a raw line break as a command to run, so text with line breaks is pasted into terminals instead. Murmur never sends Enter.
- The protocol has no receipt. The result is "sent", not "inserted", as the [architecture](architecture.md) already requires.
- The protocol can also share the text around the cursor. This work ignores it. Reading context is a separate feature that is off by default.

## What could stop it

- **Apps that do not take part.** The app must support Wayland text input. Electron and Chromium apps may need a launch flag, and XWayland apps will not work. These fall back to the current method.
- **Other input methods.** Someone who types Chinese or Japanese through fcitx5 needs the fcitx5 route instead.
- **Other dictation apps.** Another app may already hold the input method. Whether Wispr Flow or Superwhisper does this on Hyprland is not known.
- **An unstable protocol.** Its authors mark it as experimental, so it needs a fallback for good.

## Still to check

VS Code, Discord, a GTK app, a real desktop session, and what happens while Wispr Flow or Superwhisper is running. Look at fcitx5 only if those fail, or when another desktop needs it.
