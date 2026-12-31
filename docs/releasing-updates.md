# Releasing updates for the Linux AppImage

Murmur can replace its own AppImage when the user chooses About, then Check for updates, or runs `murmur --update`. It never checks by itself. Other packages and platforms are not covered.

No release uses this yet. A build without a key hides the option, so nothing changes until the steps below are done.

## Set up once

1. On a computer you trust, run `minisign -G -p murmur.pub -s murmur.key` and choose a password.
2. Keep `murmur.key` and the password out of this repository and off build servers. Anyone who has both can publish an update that every copy will accept. If the key is lost, people have to install the next version by hand.
3. The public key is the second line of `murmur.pub`. It is safe to share.

## For each release

1. Raise the version in `apps/desktop/src-tauri/Cargo.toml` and `tauri.conf.json`.
2. Build with the public key set: `MURMUR_UPDATE_PUBLIC_KEY=<second line of murmur.pub> pnpm tauri build --bundles appimage`.
3. Sign the file. The comment must match exactly, because Murmur reads the version from it:

   ```bash
   minisign -S -s murmur.key -m Murmur.AppImage -t "murmur 0.2.0 x86_64"
   ```

4. Write `linux-update.json`:

   ```json
   {
     "version": "0.2.0",
     "url": "https://github.com/semyonfox/murmur/releases/download/v0.2.0/Murmur.AppImage",
     "signature": "<the whole of Murmur.AppImage.minisig>"
   }
   ```

5. Add both files to the GitHub release. Copies look for `linux-update.json` in the latest release.

## What a copy does with it

1. It refuses a version that is not higher than its own, a comment that does not match, and a file whose signature does not check out.
2. It keeps itself beside the new file as `.previous`, then quits.
3. The old copy backs up the history database and settings, starts the new version and waits up to 60 seconds for it to answer on the status socket, then 5 more to see that it stays up.
4. If that fails, it puts the old version, history and settings back, starts it and says so.
