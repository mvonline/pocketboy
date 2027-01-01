# pocketboy

A fast Game Boy and Game Boy Color emulator in Rust with rewind, run-ahead
and save states — **bring your own ROMs**. No ROM or BIOS files are included,
linked or downloaded; pocketboy only runs cartridge images you supply
yourself (for example homebrew, or dumps of cartridges you own). A tiny
built-in demo screen (generated in code, see
`crates/pocketboy-core/src/demo.rs`) lets you try it without any ROM at all.

![pocketboy running its built-in demo](docs/screenshot.png)

## Features

- **Core** (`pocketboy-core`, no GUI dependencies, deterministic):
  - Full SM83 CPU — all base and CB-prefixed opcodes, correct flags,
    interrupts with EI delay and HALT behaviour
  - Cartridges: ROM-only, MBC1, MBC2, MBC3 (with real-time clock registers),
    MBC5; battery-backed RAM saved to `.sav` (with the common MBC3 RTC
    trailer)
  - PPU scanline renderer: background, window, 8×8 and 8×16 sprites with
    priority/flips, DMG palettes, GBC colour palettes, VRAM/WRAM banking and
    double-speed mode, OAM DMA and CGB HDMA (general + HBlank)
  - APU: two square channels (sweep on channel 1), wave and noise, with
    length counters and volume envelopes, mixed to a 44.1 kHz stereo buffer
  - Timer/DIV with falling-edge behaviour, joypad, serial stub (no link
    partner: transfers receive `0xFF`)
- **Save states** in 4 slots (F5 save / F8 load), fingerprinted per ROM
- **Rewind**: hold Backspace to step back through ~72 seconds of history
- **Run-ahead** of 1–2 frames to cut input latency
- **Desktop shell** (eframe/egui): open ROM dialog and drag & drop, integer
  scaling, LCD palette options (green / grayscale / amber / inverted),
  pause/reset, FPS counter, recently-opened library, remappable keys,
  audio output via cpal

Accuracy status is documented honestly in
[docs/accuracy.md](docs/accuracy.md) — in short: playable and tested with
synthetic tests, but Blargg/Mooneye test ROMs have **not** been run yet (none
are bundled), and several cycle-level behaviours are approximated.

## Install

Download a release binary for your platform from the
[Releases](../../releases) page (`pocketboy-<target-triple>`), verify it
against `SHA256SUMS.txt`, and run it. Or build from source:

```sh
git clone https://github.com/mvonline/pocketboy
cd pocketboy
cargo build --release
./target/release/pocketboy            # or: pocketboy --demo
./target/release/pocketboy game.gb    # your own ROM file
```

Linux build dependencies: a C compiler plus ALSA and X11/Wayland development
libraries (Debian/Ubuntu: `libasound2-dev libxkbcommon-dev libwayland-dev`).

## Usage

- **Open ROM…** button, drag & drop a `.gb`/`.gbc` file, or pass a path on
  the command line. Recently opened games appear in the Library panel.
- Battery saves are written next to the ROM as `<name>.sav` (periodically and
  on exit). Save states live next to the ROM as `<name>.pbstate1` … `4`.
- The **Demo** button runs the built-in generated demo screen.

### Default controls

| Button | Key |
|---|---|
| D-pad | Arrow keys |
| A | X |
| B | Z |
| Select | Right Shift |
| Start | Enter |
| Pause | P |
| Save / load state | F5 / F8 |
| Rewind (hold) | Backspace |

Every game key can be rebound from the Controls panel (click a key, press
the new one).

## Development

```sh
cargo test -p pocketboy-core   # synthetic CPU/MBC/PPU/APU/state tests
cargo build --release
```

All tests use ROMs assembled in code — no commercial or third-party test
ROMs are in this repository. Releases are built by GitHub Actions for
Linux/Windows/macOS (x86_64 and aarch64 where available) with SHA-256
checksums and build-provenance attestation.

## Legal

pocketboy is an original, clean-room implementation written from public
hardware documentation. It is not affiliated with or endorsed by Nintendo.
"Game Boy" and "Game Boy Color" are trademarks of Nintendo; they are used
here only descriptively to state compatibility. You must supply your own
legally obtained ROM files.

## License

MIT — see [LICENSE](LICENSE).
