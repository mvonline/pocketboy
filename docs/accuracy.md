# Accuracy status

pocketboy aims to be playable and correct in the behaviours games rely on,
and to say plainly where it is not yet cycle-exact.

## What is verified today

- 20 synthetic integration tests (`crates/pocketboy-core/tests/core_tests.rs`)
  covering CPU arithmetic/flags (including ADC/SBC carry chains, DAA, CB
  rotate/shift/bit ops, `ADD SP,e8` flags), stack/call/return, interrupt
  dispatch with EI delay and HALT wake-up, timer overflow + reload,
  MBC1/MBC3(+RTC)/MBC5 banking and battery-save roundtrips, PPU rendering of
  synthetic tile/sprite/window scenes with framebuffer pixel assertions,
  joypad, OAM DMA, APU sample production, save-state roundtrip determinism
  (run → save → run → load → rerun gives an identical frame hash), rewind,
  and CGB VRAM/WRAM banking.
- The built-in demo (hand-assembled in `demo.rs`) renders its title screen
  and moving sprite; see `docs/screenshot.svg`.

## What is NOT verified yet

- **Blargg and Mooneye test ROMs have not been run.** No test ROMs are
  bundled with this repository, so no pass/fail numbers are claimed. Running
  the freely available hardware test suites and publishing per-release
  results is the next accuracy milestone.
- Commercial-game compatibility has not been systematically tested.

## Known approximations / gaps

- **Instruction-level bus timing**: the bus is ticked once per instruction
  with the instruction's total cycle count, not per memory access. Effects
  that depend on the exact cycle of a mid-instruction read/write (some
  raster tricks, precise STAT/LY races) can be off by a few cycles.
- **PPU**: scanline renderer — a whole line is drawn when mode 3 starts.
  Mid-scanline register changes (SCX/LCDC/palette writes during mode 3),
  the pixel FIFO, sprite fetch penalties, window internal-line-counter edge
  cases and the DMG "sprite priority by X coordinate" rule are not modelled
  (OAM order is used, which matches CGB). Mode 3 length is fixed.
- **APU**: envelope/sweep/length behaviour is implemented at frame-sequencer
  granularity; DAC quirks, the "zombie" envelope mode, wave-RAM access
  corruption and exact channel retrigger timing are not. Mixing is a simple
  centred approximation without analogue filtering.
- **Timer**: TIMA overflow reloads immediately instead of after the
  4-cycle delay; writing TIMA during that window behaves differently.
- **DMA**: OAM DMA copies progressively but does not block CPU bus access;
  HDMA general-purpose transfers complete instantly instead of stalling the
  CPU for their duration.
- **Serial**: no link cable; internal-clock transfers complete with `0xFF`.
- **Boot**: no BIOS/boot ROM is run; the machine starts in the documented
  post-boot register/IO state. Games that depend on boot-ROM side effects
  (e.g. exact DIV phase) may differ slightly.
- **MBC3 RTC**: advances with emulated time while running; wall-clock
  catch-up while the emulator is closed is not applied on `.sav` load.
- Invalid opcodes are treated as NOPs instead of locking the CPU.
- No gamepad support yet (keyboard only, remappable); no netplay, cheats or
  debugger.
