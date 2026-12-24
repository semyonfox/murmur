# Inserting text as an input method

**Status:** proposal, 24 December 2026. Nothing here is built.

Murmur puts text into other apps by faking key presses or by pasting through the clipboard. Both can go wrong. A paste can use the wrong keys or lose what was on the clipboard, and typed line breaks act as Enter. An input method hands the text straight to the focused field, with no keys and no clipboard.

## Recommendation

On Hyprland, let Murmur speak the compositor's own input method protocol, [`zwp_input_method_v2`](https://wayland.app/protocols/input-method-unstable-v2). It needs nothing installed. fcitx5 and IBus come later, for desktops that do not offer the protocol to ordinary apps.

| Route | Install needed on the test PC | Works on | Main cost |
| --- | --- | --- | --- |
| Compositor protocol | Nothing. Hyprland 0.57.2 there includes it | Hyprland, and other compositors that offer it | Only one input method can run at a time |
| fcitx5 add-on | `fcitx5` (about 18 MiB) and a compiled Murmur add-on, plus autostart | Most desktops, once set up | A C++ add-on to build and ship for each distribution |
| IBus engine | `ibus` is already installed but not running. It also needs an engine file in a system folder and autostart | Mainly GNOME | Murmur must become the active engine, or switch to it and back for each dictation |

The protocol was found in the installed Hyprland program. Nobody has connected to it from Murmur yet.

## How it would work

1. Murmur connects when it starts and asks for the input method. If the compositor answers `unavailable`, something else such as fcitx5 has it. Murmur leaves it alone and keeps using the current insertion setting.
2. The compositor says when a text field gains or loses focus, and what kind of field it is.
3. When the text is ready, Murmur checks that the field active at the start of the dictation is still the active one. It then sends the text with `commit_string` and `commit`.
4. The protocol allows 4,000 bytes per message, so longer text goes in parts, split between characters.
5. If no field is active, Murmur falls back to the current setting. Once anything has been sent it never falls back, because the text could arrive twice.

Murmur would not grab the keyboard or draw a popup, so ordinary typing stays as it is.

## Rules

- It is a new insertion method that the user picks. Existing settings do not change.
- Fields marked as a password or PIN get nothing. The text stays in History.
- Line breaks go in as text. Murmur never sends Enter.
- The protocol has no receipt. The result is "sent", not "inserted", as the [architecture](architecture.md) already requires.
- The protocol can also share the text around the cursor. This work ignores it. Reading context is a separate feature that is off by default.

## What could stop it

- **Apps that do not take part.** The app must support Wayland text input. Electron and Chromium apps may need a launch flag, and XWayland apps will not work. These fall back to the current method.
- **Other input methods.** Someone who types Chinese or Japanese through fcitx5 needs the fcitx5 route instead.
- **Other dictation apps.** Another app may already hold the input method. Whether Wispr Flow or Superwhisper does this on Hyprland is not known.
- **An unstable protocol.** Its authors mark it as experimental, so it needs a fallback for good.

## Build order

1. Write a small test program that connects, commits one fixed sentence and exits. Try it in kitty, Zen, VS Code, Discord and a GTK app. This decides whether the rest is worth doing.
2. Add the insertion method to Murmur, with one worker thread owning the connection. `wayland-client` is already in the lockfile. The protocol bindings would need `wayland-protocols-misc`.
3. Test focus changes during a dictation, password fields, line breaks, emoji, text over 4,000 bytes, and a compositor restart.
4. Look at fcitx5 only if step 1 fails in the apps that matter, or when another desktop needs it. That is the first step that needs anything installed.
