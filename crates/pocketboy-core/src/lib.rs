//! pocketboy-core: a clean-room Game Boy / Game Boy Color emulator core.
//!
//! No ROM or BIOS is included or required: the machine starts in the
//! documented post-boot state and runs cartridge images supplied by the user.
//! The core has no GUI dependencies and is fully deterministic, which is what
//! save states, rewind and run-ahead in the desktop shell build on.

pub mod apu;
pub mod bus;
pub mod cartridge;
pub mod cpu;
pub mod demo;

pub use bus::{Buttons, HEIGHT, WIDTH};
pub use cartridge::Cartridge;
pub use cpu::Registers;

use bus::Bus;
use cpu::Cpu;
use std::collections::VecDeque;

/// T-cycles per frame at normal speed (154 lines * 456 dots).
pub const CYCLES_PER_FRAME: u32 = 70_224;
pub const FPS: f64 = 4_194_304.0 / CYCLES_PER_FRAME as f64;

pub struct GameBoy {
    cpu: Cpu,
    pub bus: Bus,
    pub total_cycles: u64,
    rom_fingerprint: u64,
}

fn fingerprint(rom: &[u8]) -> u64 {
    // FNV-1a over the whole image; used to refuse save states from other ROMs.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in rom {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl GameBoy {
    pub fn new(rom: Vec<u8>) -> Result<Self, String> {
        let fp = fingerprint(&rom);
        let cart = Cartridge::new(rom)?;
        let cgb = cart.is_cgb();
        Ok(Self {
            cpu: Cpu::new(cgb),
            bus: Bus::new(cart),
            total_cycles: 0,
            rom_fingerprint: fp,
        })
    }

    pub fn title(&self) -> &str {
        &self.bus.cart.title
    }
    pub fn is_cgb(&self) -> bool {
        self.bus.cgb
    }
    pub fn has_battery(&self) -> bool {
        self.bus.cart.has_battery
    }
    pub fn registers(&self) -> Registers {
        self.cpu.regs
    }
    pub fn framebuffer(&self) -> &[u8] {
        &*self.bus.framebuffer
    }
    pub fn set_buttons(&mut self, b: Buttons) {
        self.bus.set_buttons(b);
    }
    pub fn read(&self, addr: u16) -> u8 {
        self.bus.read_raw(addr)
    }
    pub fn write(&mut self, addr: u16, val: u8) {
        self.bus.write(addr, val);
    }
    pub fn drain_audio(&mut self) -> Vec<f32> {
        self.bus.apu.drain()
    }

    /// Execute one CPU instruction and advance peripherals.
    pub fn step(&mut self) -> u32 {
        let cycles = self.cpu.step(&mut self.bus);
        self.bus.tick(cycles);
        self.total_cycles += cycles as u64;
        cycles
    }

    /// Run until the PPU enters VBlank (one full frame), or a safety bound.
    pub fn run_frame(&mut self) {
        self.bus.frame_ready = false;
        let speed = if self.bus.double_speed { 2 } else { 1 };
        let budget = CYCLES_PER_FRAME * speed + 456 * 4;
        let mut spent = 0u32;
        while !self.bus.frame_ready && spent < budget {
            spent += self.step();
        }
        // If the LCD is off there is no VBlank; run a frame's worth anyway.
        while spent < CYCLES_PER_FRAME * speed {
            spent += self.step();
        }
    }

    pub fn save_ram(&self) -> Vec<u8> {
        self.bus.cart.save_ram()
    }
    pub fn load_ram(&mut self, data: &[u8]) {
        self.bus.cart.load_ram(data);
    }

    // --- save states ---
    pub fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(180_000);
        out.extend_from_slice(b"PBST");
        out.extend_from_slice(&1u32.to_le_bytes()); // format version
        out.extend_from_slice(&self.rom_fingerprint.to_le_bytes());
        out.extend_from_slice(&self.total_cycles.to_le_bytes());
        self.cpu.serialize(&mut out);
        self.bus.serialize(&mut out);
        out
    }

    pub fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let mut r = Reader::new(data);
        if r.bytes(4)? != b"PBST" {
            return Err("not a pocketboy save state".into());
        }
        let version = r.u32()?;
        if version != 1 {
            return Err(format!("unsupported save-state version {version}"));
        }
        if r.u64()? != self.rom_fingerprint {
            return Err("save state belongs to a different ROM".into());
        }
        self.total_cycles = r.u64()?;
        self.cpu.deserialize(&mut r)?;
        self.bus.deserialize(&mut r)?;
        Ok(())
    }
}

/// Bounds-checked little-endian reader for save-state deserialization.
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn bytes(&mut self, n: usize) -> Result<Vec<u8>, String> {
        if self.pos + n > self.data.len() {
            return Err("truncated save state".into());
        }
        let v = self.data[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(v)
    }
    pub fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }
    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    pub fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }
    pub fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
}

/// Ring buffer of save-state snapshots for rewind. The shell pushes a
/// snapshot every N frames and pops while the rewind key is held.
pub struct RewindBuffer {
    snapshots: VecDeque<Vec<u8>>,
    capacity: usize,
    pub interval_frames: u32,
    frames_since: u32,
}

impl RewindBuffer {
    pub fn new(capacity: usize, interval_frames: u32) -> Self {
        Self {
            snapshots: VecDeque::new(),
            capacity: capacity.max(1),
            interval_frames: interval_frames.max(1),
            frames_since: 0,
        }
    }
    /// Call once per emulated frame; stores a snapshot when due.
    pub fn on_frame(&mut self, gb: &GameBoy) {
        self.frames_since += 1;
        if self.frames_since >= self.interval_frames {
            self.frames_since = 0;
            self.push(gb.save_state());
        }
    }
    pub fn push(&mut self, state: Vec<u8>) {
        if self.snapshots.len() >= self.capacity {
            self.snapshots.pop_front();
        }
        self.snapshots.push_back(state);
    }
    /// Pop the most recent snapshot (one rewind step). Returns false at the
    /// oldest snapshot, which is kept so the user can still see it.
    pub fn rewind_one(&mut self, gb: &mut GameBoy) -> bool {
        if self.snapshots.len() <= 1 {
            if let Some(state) = self.snapshots.front().cloned() {
                let _ = gb.load_state(&state);
            }
            return false;
        }
        self.snapshots.pop_back();
        if let Some(state) = self.snapshots.back().cloned() {
            let _ = gb.load_state(&state);
        }
        true
    }
    pub fn len(&self) -> usize {
        self.snapshots.len()
    }
    pub fn is_empty(&self) -> bool {
        self.snapshots.is_empty()
    }
    pub fn clear(&mut self) {
        self.snapshots.clear();
        self.frames_since = 0;
    }
    /// Approximate seconds of rewind history currently buffered.
    pub fn seconds(&self) -> f64 {
        self.snapshots.len() as f64 * self.interval_frames as f64 / FPS
    }
}
