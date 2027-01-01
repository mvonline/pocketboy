//! Audio processing unit: two square channels (one with sweep), wave and
//! noise, mixed to a stereo f32 sample buffer at 44.1 kHz.
//! Basic envelope/sweep/length behaviour; not cycle-exact (see docs/accuracy.md).

pub const SAMPLE_RATE: u32 = 44_100;
const CPU_HZ: f64 = 4_194_304.0;

#[derive(Clone, Default)]
struct Envelope {
    period: u8,
    add: bool,
    initial: u8,
    volume: u8,
    timer: u8,
}
impl Envelope {
    fn trigger(&mut self) {
        self.volume = self.initial;
        self.timer = self.period;
    }
    fn clock(&mut self) {
        if self.period == 0 {
            return;
        }
        if self.timer > 0 {
            self.timer -= 1;
        }
        if self.timer == 0 {
            self.timer = self.period;
            if self.add && self.volume < 15 {
                self.volume += 1;
            } else if !self.add && self.volume > 0 {
                self.volume -= 1;
            }
        }
    }
}

#[derive(Clone, Default)]
struct Square {
    enabled: bool,
    dac: bool,
    duty: u8,
    length: u16,
    length_enabled: bool,
    freq: u16,
    timer: i32,
    phase: u8,
    env: Envelope,
    // sweep (channel 1 only)
    sweep_period: u8,
    sweep_negate: bool,
    sweep_shift: u8,
    sweep_timer: u8,
    sweep_enabled: bool,
    shadow_freq: u16,
}
impl Square {
    fn period_cycles(&self) -> i32 {
        (2048 - self.freq as i32) * 4
    }
    fn tick(&mut self, cycles: u32) {
        if !self.enabled {
            return;
        }
        self.timer -= cycles as i32;
        while self.timer <= 0 {
            self.timer += self.period_cycles().max(4);
            self.phase = (self.phase + 1) & 7;
        }
    }
    fn output(&self) -> f32 {
        if !self.enabled || !self.dac {
            return 0.0;
        }
        const DUTY: [[u8; 8]; 4] = [
            [0, 0, 0, 0, 0, 0, 0, 1],
            [1, 0, 0, 0, 0, 0, 0, 1],
            [1, 0, 0, 0, 0, 1, 1, 1],
            [0, 1, 1, 1, 1, 1, 1, 0],
        ];
        if DUTY[self.duty as usize & 3][self.phase as usize] == 1 {
            self.env.volume as f32 / 15.0
        } else {
            0.0
        }
    }
    fn clock_length(&mut self) {
        if self.length_enabled && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
    fn sweep_calc(&self) -> u16 {
        let delta = self.shadow_freq >> self.sweep_shift;
        if self.sweep_negate {
            self.shadow_freq.wrapping_sub(delta)
        } else {
            self.shadow_freq.wrapping_add(delta)
        }
    }
    fn clock_sweep(&mut self) {
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            self.sweep_timer = if self.sweep_period == 0 { 8 } else { self.sweep_period };
            if self.sweep_enabled && self.sweep_period != 0 {
                let f = self.sweep_calc();
                if f > 2047 {
                    self.enabled = false;
                } else if self.sweep_shift != 0 {
                    self.shadow_freq = f;
                    self.freq = f;
                    if self.sweep_calc() > 2047 {
                        self.enabled = false;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Default)]
struct Wave {
    enabled: bool,
    dac: bool,
    length: u16,
    length_enabled: bool,
    freq: u16,
    timer: i32,
    pos: u8,
    volume_code: u8,
    ram: [u8; 16],
}
impl Wave {
    fn tick(&mut self, cycles: u32) {
        if !self.enabled {
            return;
        }
        self.timer -= cycles as i32;
        while self.timer <= 0 {
            self.timer += ((2048 - self.freq as i32) * 2).max(2);
            self.pos = (self.pos + 1) & 31;
        }
    }
    fn output(&self) -> f32 {
        if !self.enabled || !self.dac || self.volume_code == 0 {
            return 0.0;
        }
        let byte = self.ram[(self.pos / 2) as usize];
        let nibble = if self.pos % 2 == 0 { byte >> 4 } else { byte & 0x0F };
        let shift = [4, 0, 1, 2][self.volume_code as usize & 3];
        (nibble >> shift) as f32 / 15.0
    }
    fn clock_length(&mut self) {
        if self.length_enabled && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
}

#[derive(Clone)]
struct Noise {
    enabled: bool,
    dac: bool,
    length: u16,
    length_enabled: bool,
    env: Envelope,
    clock_shift: u8,
    width_mode: bool,
    divisor_code: u8,
    timer: i32,
    lfsr: u16,
}
impl Default for Noise {
    fn default() -> Self {
        Self {
            enabled: false, dac: false, length: 0, length_enabled: false,
            env: Envelope::default(), clock_shift: 0, width_mode: false,
            divisor_code: 0, timer: 0, lfsr: 0x7FFF,
        }
    }
}
impl Noise {
    fn period(&self) -> i32 {
        let divisor = [8, 16, 32, 48, 64, 80, 96, 112][self.divisor_code as usize & 7];
        divisor << self.clock_shift
    }
    fn tick(&mut self, cycles: u32) {
        if !self.enabled {
            return;
        }
        self.timer -= cycles as i32;
        while self.timer <= 0 {
            self.timer += self.period().max(8);
            let xor = (self.lfsr & 1) ^ ((self.lfsr >> 1) & 1);
            self.lfsr = (self.lfsr >> 1) | (xor << 14);
            if self.width_mode {
                self.lfsr = (self.lfsr & !(1 << 6)) | (xor << 6);
            }
        }
    }
    fn output(&self) -> f32 {
        if !self.enabled || !self.dac {
            return 0.0;
        }
        if self.lfsr & 1 == 0 {
            self.env.volume as f32 / 15.0
        } else {
            0.0
        }
    }
    fn clock_length(&mut self) {
        if self.length_enabled && self.length > 0 {
            self.length -= 1;
            if self.length == 0 {
                self.enabled = false;
            }
        }
    }
}

#[derive(Clone)]
pub struct Apu {
    pub regs: [u8; 0x30], // 0xFF10..=0xFF3F stored values
    ch1: Square,
    ch2: Square,
    ch3: Wave,
    ch4: Noise,
    pub powered: bool,
    nr50: u8,
    nr51: u8,
    frame_seq_timer: u32,
    frame_seq_step: u8,
    sample_acc: f64,
    pub buffer: Vec<f32>, // interleaved stereo
}

impl Default for Apu {
    fn default() -> Self {
        Self::new()
    }
}

impl Apu {
    pub fn new() -> Self {
        Self {
            regs: [0; 0x30],
            ch1: Square::default(),
            ch2: Square::default(),
            ch3: Wave::default(),
            ch4: Noise::default(),
            powered: true,
            nr50: 0x77,
            nr51: 0xF3,
            frame_seq_timer: 8192,
            frame_seq_step: 0,
            sample_acc: 0.0,
            buffer: Vec::with_capacity(4096),
        }
    }

    pub fn read(&self, addr: u16) -> u8 {
        if (0xFF30..=0xFF3F).contains(&addr) {
            return self.ch3.ram[(addr - 0xFF30) as usize];
        }
        if addr == 0xFF26 {
            let mut v = 0x70 | if self.powered { 0x80 } else { 0 };
            if self.ch1.enabled { v |= 1; }
            if self.ch2.enabled { v |= 2; }
            if self.ch3.enabled { v |= 4; }
            if self.ch4.enabled { v |= 8; }
            return v;
        }
        // Read masks for write-only bits (commonly documented values).
        const MASKS: [u8; 0x17] = [
            0x80, 0x3F, 0x00, 0xFF, 0xBF, // NR10-14
            0xFF, 0x3F, 0x00, 0xFF, 0xBF, // NR20-24
            0x7F, 0xFF, 0x9F, 0xFF, 0xBF, // NR30-34
            0xFF, 0xFF, 0x00, 0x00, 0xBF, // NR40-44
            0x00, 0x00, 0x70,             // NR50-52
        ];
        let i = (addr - 0xFF10) as usize;
        if i < MASKS.len() {
            self.regs[i] | MASKS[i]
        } else {
            0xFF
        }
    }

    pub fn write(&mut self, addr: u16, val: u8) {
        if (0xFF30..=0xFF3F).contains(&addr) {
            self.ch3.ram[(addr - 0xFF30) as usize] = val;
            self.regs[(addr - 0xFF10) as usize] = val;
            return;
        }
        if addr == 0xFF26 {
            let on = val & 0x80 != 0;
            if !on && self.powered {
                let wave = self.ch3.ram;
                *self = Apu::new();
                self.ch3.ram = wave;
                self.powered = false;
            } else if on && !self.powered {
                self.powered = true;
                self.frame_seq_step = 0;
                self.frame_seq_timer = 8192;
            }
            return;
        }
        if !self.powered {
            // Length registers remain writable on DMG; keep it simple and
            // accept length writes only.
            match addr {
                0xFF11 | 0xFF16 | 0xFF20 => self.regs[(addr - 0xFF10) as usize] = val & 0x3F,
                0xFF1B => self.regs[(addr - 0xFF10) as usize] = val,
                _ => {}
            }
            return;
        }
        self.regs[(addr - 0xFF10) as usize] = val;
        match addr {
            0xFF10 => {
                self.ch1.sweep_period = (val >> 4) & 7;
                self.ch1.sweep_negate = val & 0x08 != 0;
                self.ch1.sweep_shift = val & 7;
            }
            0xFF11 => {
                self.ch1.duty = val >> 6;
                self.ch1.length = 64 - (val & 0x3F) as u16;
            }
            0xFF12 => {
                self.ch1.env.initial = val >> 4;
                self.ch1.env.add = val & 0x08 != 0;
                self.ch1.env.period = val & 7;
                self.ch1.dac = val & 0xF8 != 0;
                if !self.ch1.dac { self.ch1.enabled = false; }
            }
            0xFF13 => self.ch1.freq = (self.ch1.freq & 0x700) | val as u16,
            0xFF14 => {
                self.ch1.freq = (self.ch1.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.ch1.length_enabled = val & 0x40 != 0;
                if val & 0x80 != 0 { self.trigger_square1(); }
            }
            0xFF16 => {
                self.ch2.duty = val >> 6;
                self.ch2.length = 64 - (val & 0x3F) as u16;
            }
            0xFF17 => {
                self.ch2.env.initial = val >> 4;
                self.ch2.env.add = val & 0x08 != 0;
                self.ch2.env.period = val & 7;
                self.ch2.dac = val & 0xF8 != 0;
                if !self.ch2.dac { self.ch2.enabled = false; }
            }
            0xFF18 => self.ch2.freq = (self.ch2.freq & 0x700) | val as u16,
            0xFF19 => {
                self.ch2.freq = (self.ch2.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.ch2.length_enabled = val & 0x40 != 0;
                if val & 0x80 != 0 {
                    if self.ch2.length == 0 { self.ch2.length = 64; }
                    self.ch2.enabled = self.ch2.dac;
                    self.ch2.timer = self.ch2.period_cycles();
                    self.ch2.env.trigger();
                }
            }
            0xFF1A => {
                self.ch3.dac = val & 0x80 != 0;
                if !self.ch3.dac { self.ch3.enabled = false; }
            }
            0xFF1B => self.ch3.length = 256 - val as u16,
            0xFF1C => self.ch3.volume_code = (val >> 5) & 3,
            0xFF1D => self.ch3.freq = (self.ch3.freq & 0x700) | val as u16,
            0xFF1E => {
                self.ch3.freq = (self.ch3.freq & 0xFF) | (((val & 7) as u16) << 8);
                self.ch3.length_enabled = val & 0x40 != 0;
                if val & 0x80 != 0 {
                    if self.ch3.length == 0 { self.ch3.length = 256; }
                    self.ch3.enabled = self.ch3.dac;
                    self.ch3.timer = ((2048 - self.ch3.freq as i32) * 2).max(2);
                    self.ch3.pos = 0;
                }
            }
            0xFF20 => self.ch4.length = 64 - (val & 0x3F) as u16,
            0xFF21 => {
                self.ch4.env.initial = val >> 4;
                self.ch4.env.add = val & 0x08 != 0;
                self.ch4.env.period = val & 7;
                self.ch4.dac = val & 0xF8 != 0;
                if !self.ch4.dac { self.ch4.enabled = false; }
            }
            0xFF22 => {
                self.ch4.clock_shift = val >> 4;
                self.ch4.width_mode = val & 0x08 != 0;
                self.ch4.divisor_code = val & 7;
            }
            0xFF23 => {
                self.ch4.length_enabled = val & 0x40 != 0;
                if val & 0x80 != 0 {
                    if self.ch4.length == 0 { self.ch4.length = 64; }
                    self.ch4.enabled = self.ch4.dac;
                    self.ch4.timer = self.ch4.period();
                    self.ch4.lfsr = 0x7FFF;
                    self.ch4.env.trigger();
                }
            }
            0xFF24 => self.nr50 = val,
            0xFF25 => self.nr51 = val,
            _ => {}
        }
    }

    fn trigger_square1(&mut self) {
        if self.ch1.length == 0 {
            self.ch1.length = 64;
        }
        self.ch1.enabled = self.ch1.dac;
        self.ch1.timer = self.ch1.period_cycles();
        self.ch1.env.trigger();
        self.ch1.shadow_freq = self.ch1.freq;
        self.ch1.sweep_timer = if self.ch1.sweep_period == 0 { 8 } else { self.ch1.sweep_period };
        self.ch1.sweep_enabled = self.ch1.sweep_period != 0 || self.ch1.sweep_shift != 0;
        if self.ch1.sweep_shift != 0 && self.ch1.sweep_calc() > 2047 {
            self.ch1.enabled = false;
        }
    }

    pub fn tick(&mut self, cycles: u32) {
        if self.powered {
            self.ch1.tick(cycles);
            self.ch2.tick(cycles);
            self.ch3.tick(cycles);
            self.ch4.tick(cycles);
            // Frame sequencer at 512 Hz.
            let mut c = cycles;
            while c >= self.frame_seq_timer {
                c -= self.frame_seq_timer;
                self.frame_seq_timer = 8192;
                match self.frame_seq_step {
                    0 | 4 => self.clock_lengths(),
                    2 | 6 => {
                        self.clock_lengths();
                        self.ch1.clock_sweep();
                    }
                    7 => {
                        self.ch1.env.clock();
                        self.ch2.env.clock();
                        self.ch4.env.clock();
                    }
                    _ => {}
                }
                self.frame_seq_step = (self.frame_seq_step + 1) & 7;
            }
            self.frame_seq_timer -= c;
        }
        // Sample generation.
        self.sample_acc += cycles as f64 * SAMPLE_RATE as f64 / CPU_HZ;
        while self.sample_acc >= 1.0 {
            self.sample_acc -= 1.0;
            let (l, r) = self.mix();
            self.buffer.push(l);
            self.buffer.push(r);
        }
        if self.buffer.len() > SAMPLE_RATE as usize * 2 {
            let excess = self.buffer.len() - SAMPLE_RATE as usize;
            self.buffer.drain(..excess);
        }
    }

    fn clock_lengths(&mut self) {
        self.ch1.clock_length();
        self.ch2.clock_length();
        self.ch3.clock_length();
        self.ch4.clock_length();
    }

    fn mix(&self) -> (f32, f32) {
        if !self.powered {
            return (0.0, 0.0);
        }
        let outs = [self.ch1.output(), self.ch2.output(), self.ch3.output(), self.ch4.output()];
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for (i, &o) in outs.iter().enumerate() {
            // DAC output is centred: 0..1 -> -1..1 scaled down.
            let v = (o * 2.0 - if o > 0.0 || self.channel_dac(i) { 1.0 } else { 0.0 }) * 0.25;
            if self.nr51 & (1 << (i + 4)) != 0 {
                l += v;
            }
            if self.nr51 & (1 << i) != 0 {
                r += v;
            }
        }
        let vol_l = ((self.nr50 >> 4) & 7) as f32 + 1.0;
        let vol_r = (self.nr50 & 7) as f32 + 1.0;
        ((l * vol_l / 8.0).clamp(-1.0, 1.0), (r * vol_r / 8.0).clamp(-1.0, 1.0))
    }

    fn channel_dac(&self, i: usize) -> bool {
        match i {
            0 => self.ch1.dac,
            1 => self.ch2.dac,
            2 => self.ch3.dac,
            _ => self.ch4.dac,
        }
    }

    pub fn drain(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.buffer)
    }

    // --- save-state support (simple field dump) ---
    pub fn serialize(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.regs);
        out.push(self.powered as u8);
        out.push(self.nr50);
        out.push(self.nr51);
        out.extend_from_slice(&self.frame_seq_timer.to_le_bytes());
        out.push(self.frame_seq_step);
        for ch in [&self.ch1, &self.ch2] {
            out.push(ch.enabled as u8);
            out.push(ch.dac as u8);
            out.push(ch.duty);
            out.extend_from_slice(&ch.length.to_le_bytes());
            out.push(ch.length_enabled as u8);
            out.extend_from_slice(&ch.freq.to_le_bytes());
            out.extend_from_slice(&ch.timer.to_le_bytes());
            out.push(ch.phase);
            out.push(ch.env.volume);
            out.push(ch.env.timer);
            out.push(ch.sweep_timer);
            out.push(ch.sweep_enabled as u8);
            out.extend_from_slice(&ch.shadow_freq.to_le_bytes());
        }
        out.push(self.ch3.enabled as u8);
        out.push(self.ch3.dac as u8);
        out.extend_from_slice(&self.ch3.length.to_le_bytes());
        out.push(self.ch3.length_enabled as u8);
        out.extend_from_slice(&self.ch3.freq.to_le_bytes());
        out.extend_from_slice(&self.ch3.timer.to_le_bytes());
        out.push(self.ch3.pos);
        out.push(self.ch3.volume_code);
        out.extend_from_slice(&self.ch3.ram);
        out.push(self.ch4.enabled as u8);
        out.push(self.ch4.dac as u8);
        out.extend_from_slice(&self.ch4.length.to_le_bytes());
        out.push(self.ch4.length_enabled as u8);
        out.push(self.ch4.env.volume);
        out.push(self.ch4.env.timer);
        out.extend_from_slice(&self.ch4.timer.to_le_bytes());
        out.extend_from_slice(&self.ch4.lfsr.to_le_bytes());
    }

    pub fn deserialize(&mut self, r: &mut crate::Reader) -> Result<(), String> {
        let regs = r.bytes(0x30)?;
        // Re-apply register writes to rebuild derived fields, then overlay
        // dynamic state. Wave RAM lives in regs[0x20..].
        let wave: [u8; 16] = regs[0x20..0x30].try_into().unwrap();
        let powered = r.u8()? != 0;
        let nr50 = r.u8()?;
        let nr51 = r.u8()?;
        let fst = r.u32()?;
        let fss = r.u8()?;
        *self = Apu::new();
        self.powered = true;
        for i in 0..0x17 {
            if i == 0x16 {
                continue; // NR52 handled separately
            }
            let v = regs[i];
            // Avoid triggers during restore.
            let v = if [0x04, 0x09, 0x0E, 0x13].contains(&i) { v & 0x7F } else { v };
            self.write(0xFF10 + i as u16, v);
        }
        self.ch3.ram = wave;
        self.regs.copy_from_slice(&regs);
        self.powered = powered;
        self.nr50 = nr50;
        self.nr51 = nr51;
        self.frame_seq_timer = fst;
        self.frame_seq_step = fss;
        for ch in [&mut self.ch1, &mut self.ch2] {
            ch.enabled = r.u8()? != 0;
            ch.dac = r.u8()? != 0;
            ch.duty = r.u8()?;
            ch.length = r.u16()?;
            ch.length_enabled = r.u8()? != 0;
            ch.freq = r.u16()?;
            ch.timer = r.i32()?;
            ch.phase = r.u8()?;
            ch.env.volume = r.u8()?;
            ch.env.timer = r.u8()?;
            ch.sweep_timer = r.u8()?;
            ch.sweep_enabled = r.u8()? != 0;
            ch.shadow_freq = r.u16()?;
        }
        self.ch3.enabled = r.u8()? != 0;
        self.ch3.dac = r.u8()? != 0;
        self.ch3.length = r.u16()?;
        self.ch3.length_enabled = r.u8()? != 0;
        self.ch3.freq = r.u16()?;
        self.ch3.timer = r.i32()?;
        self.ch3.pos = r.u8()?;
        self.ch3.volume_code = r.u8()?;
        let ram = r.bytes(16)?;
        self.ch3.ram.copy_from_slice(&ram);
        self.ch4.enabled = r.u8()? != 0;
        self.ch4.dac = r.u8()? != 0;
        self.ch4.length = r.u16()?;
        self.ch4.length_enabled = r.u8()? != 0;
        self.ch4.env.volume = r.u8()?;
        self.ch4.env.timer = r.u8()?;
        self.ch4.timer = r.i32()?;
        self.ch4.lfsr = r.u16()?;
        Ok(())
    }
}
