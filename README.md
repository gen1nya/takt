<p align="center">
  <img src="data/local.takt.Player.svg" alt="" width="68">
</p>
<h1 align="center">Takt · Такт</h1>
<p align="center">A small desktop audio player for the moment you just want to hear a file.</p>
<p align="center">
  <a href="https://github.com/gen1nya/takt/releases">Downloads</a> ·
  <a href="#controls">Controls</a> ·
  <a href="README.ru.md">По-русски</a>
</p>
<p align="center">
  <img src="data/takt.gif" alt="Compact Takt player showing a live 48-band spectrum" width="416">
</p>

Open a track, play a folder or drop a few files into the queue. Close the window and the queue disappears. Takt remembers only your volume. The interface is currently in Russian.

## Get Takt

| Platform | [Release archive](https://github.com/gen1nya/takt/releases) | How to run |
| --- | --- | --- |
| Linux x86_64 | `takt-linux-x86_64.tar.gz` | Extract and run `./takt`. For desktop integration run `sh install.sh --binary` in the extracted folder. |
| Windows x64 · experimental | `takt-windows-x64.zip` | Extract and open `takt.exe`. The unsigned portable build includes its own decoders. |

The Linux build uses GTK 4.12+ and GStreamer 1.24+. Install the **base**, **good** and **libav** plugins for WAV, FLAC, MP3, Vorbis, Opus and AAC in M4A. On Arch Linux the corresponding packages are `gtk4 gstreamer gst-plugins-base gst-plugins-good gst-libav`. The Windows build supports those six formats, with a different set of additional codecs.

## One window, two ways to open files

- **Play now** replaces the queue. Open a file normally or drop it on the left half of the player.
- **Append** keeps the current track and pause state. Drop files on the right half or run `takt --enqueue`. If the player is idle, the first file starts playing.
- **Folders** expand in natural filename order (1, 2, 10). Hidden files and subfolders are skipped. To hear the rest of the folder after opening a single track, press **Q** and choose **Продолжить из папки**.

The KDE installer adds both actions to Dolphin. You can also use the command line on either platform.

```sh
takt "01 - First track.flac" "02 - Second track.flac"
takt --enqueue "Another album/"
```

![Full view with cover art, audio details and frequency labels](data/playback.png)

## Controls

| Action | Shortcut |
| --- | --- |
| Play or pause | Space |
| Open files / folder | Ctrl+O / Ctrl+L |
| Append files / folder | Ctrl+Shift+O / Ctrl+Shift+L |
| Show or hide the queue | Q |
| Previous or next track | Shift+← / Shift+→ |
| Seek five seconds / restart | ← or → / Home |
| Volume / mute | ↑ or ↓ / M |
| Repeat current track | R |
| Compact or full view | Ctrl+M |
| Quit | Ctrl+Q |

Click a queue entry to play it, drag it to reorder, or click its × to remove it. With just one track the transport buttons skip ten seconds in either direction.

![The queue in compact view](data/queue.png)

## What stays small

There is no library scan, account, playlist database or listening history. Artwork comes from tags or a landscape generated from the filename. Both window sizes share a hand-drawn interface. The compact view is 416 × 166 logical pixels.

The spectrum follows the decoded audio before volume control. A 4,096-sample Hamming window moves forward by 256 samples per step. The analyzer groups 256 frequency bands into 48 weighted bars and timestamps each frame at the center of the window. The frequency table and visual response are adapted from [stream-overlay](https://github.com/gen1nya/stream-overlay) with the author's permission. The preview above is a silent render from the same analyzer.

## Build from source

Use a current stable Rust toolchain. The Linux backend uses GTK, Cairo, Pango and GStreamer. The Windows backend uses winit, raqote, Symphonia and WASAPI through rodio and CPAL.

### Linux

On Ubuntu 24.04 install the build and runtime dependencies, then run Cargo.

```sh
sudo apt install build-essential pkg-config libgtk-4-dev libpango1.0-dev libgstreamer1.0-dev \
    gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav desktop-file-utils
cargo build --release --locked
./target/release/takt
```

For a per-user installation from source, run `sh install.sh`. It installs to `~/.local` and preserves existing default applications.

### Arch Linux

The [takt-player recipe](packaging/aur/PKGBUILD) builds the tagged release from source. It is not published on the AUR yet. With `base-devel` installed, run these commands from the repository root.

```sh
mkdir -p target/arch
cp packaging/aur/PKGBUILD target/arch/
cd target/arch
makepkg -si
```

The packaged command is `takt-player`, including `takt-player --enqueue`. The package adds the application launcher and both Dolphin actions. It leaves audio file associations alone. A [weekly build](.github/workflows/arch.yml) tests the release against the latest Arch packages.

### Windows

Use Rust for MSVC with the Visual Studio C++ Build Tools and Windows SDK.

```powershell
cargo build --locked --profile portable --target x86_64-pc-windows-msvc
```

The executable is in `target/x86_64-pc-windows-msvc/portable/`. For a cross-build from Linux use `cargo xwin build` with the same arguments.

### Tests and packaging

Run `cargo test --locked` for the default tests. The [build workflow](.github/workflows/build.yml) also runs Linux playback and window tests with virtual audio and a virtual display. For the Windows audio integration test, set `TAKT_TEST_AUDIO` to a non-silent local track over two seconds long and run `cargo test --locked windows_playback -- --ignored` with an audio endpoint.

After building, `python3 scripts/package.py linux` or `python scripts/package.py windows` creates the corresponding archive in `dist/`.

## License

[MIT](LICENSE). Release archives include third-party notices and links to the corresponding crate sources.
