//! Memory bus, PPU scanline renderer, timer, joypad, DMA and serial stub.

use crate::apu::Apu;
use crate::cartridge::Cartridge;

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Buttons {
    pub right: bool,
    pub left: bool,
    pub up: bool,
    pub down: bool,
    pub a: bool,
    pub b: bool,
    pub select: bool,
    pub start: bool,
}

pub struct Bus {
    pub cart: Cartridge,
    pub cgb: bool,
    pub vram: Box<[[u8; 0x2000]; 2]>,
    pub wram: Box<[[u8; 0x1000]; 8]>,
    pub oam: [u8; 0xA0],
    pub hram: [u8; 0x7F],
    pub ie: u8,
    pub if_reg: u8,
    pub joypad: Buttons,
    joyp_select: u8,
    // serial
    sb: u8,
    sc: u8,
    serial_cycles: i32,
    // timer
    pub div_counter: u16,
    pub tima: u8,
    pub tma: u8,
    pub tac: u8,
    // PPU
    pub lcdc: u8,
    stat_ien: u8,
    scy: u8,
    scx: u8,
    pub ly: u8,
    lyc: u8,
    bgp: u8,
    obp0: u8,
    obp1: u8,
    wy: u8,
    wx: u8,
    ppu_dot: u16,
    pub mode: u8,
    window_line: u8,
    window_triggered: bool,
    stat_line: bool,
    pub framebuffer: Box<[u8; WIDTH * HEIGHT * 4]>,
    pub frame_ready: bool,
    // CGB
    pub vram_bank: usize,
    pub wram_bank: usize,
    pub double_speed: bool,
    pub speed_prepare: bool,
    bg_pal: [u8; 64],
    obj_pal: [u8; 64],
    bcps: u8,
    ocps: u8,
    // DMA
    dma_src: u16,
    dma_idx: usize,
    dma_timer: u32,
    dma_active: bool,
    dma_reg: u8,
    hdma_src: u16,
    hdma_dst: u16,
    hdma_len: u16, // remaining blocks-1 style counter in bytes
    hdma_hblank: bool,
    hdma_active: bool,
    pub apu: Apu,
    undoc: [u8; 8],
}

impl Bus {
    pub fn new(cart: Cartridge) -> Self {
        let cgb = cart.is_cgb();
        let mut bus = Self {
            cart,
            cgb,
            vram: Box::new([[0; 0x2000]; 2]),
            wram: Box::new([[0; 0x1000]; 8]),
            oam: [0; 0xA0],
            hram: [0; 0x7F],
            ie: 0,
            if_reg: 0xE1,
            joypad: Buttons::default(),
            joyp_select: 0x30,
            sb: 0,
            sc: 0x7E,
            serial_cycles: 0,
            div_counter: 0xABCC,
            tima: 0,
            tma: 0,
            tac: 0xF8,
            lcdc: 0x91,
            stat_ien: 0,
            scy: 0,
            scx: 0,
            ly: 0,
            lyc: 0,
            bgp: 0xFC,
            obp0: 0xFF,
            obp1: 0xFF,
            wy: 0,
            wx: 0,
            ppu_dot: 0,
            mode: 2,
            window_line: 0,
            window_triggered: false,
            stat_line: false,
            framebuffer: Box::new([0xFF; WIDTH * HEIGHT * 4]),
            frame_ready: false,
            vram_bank: 0,
            wram_bank: 1,
            double_speed: false,
            speed_prepare: false,
            bg_pal: [0xFF; 64],
            obj_pal: [0xFF; 64],
            bcps: 0,
            ocps: 0,
            dma_src: 0,
            dma_idx: 0,
            dma_timer: 0,
            dma_active: false,
            dma_reg: 0xFF,
            hdma_src: 0,
            hdma_dst: 0,
            hdma_len: 0,
            hdma_hblank: false,
            hdma_active: false,
            apu: Apu::new(),
            undoc: [0; 8],
        };
        // Post-boot APU register defaults (approximate, no BIOS is run).
        for (addr, val) in [
            (0xFF10, 0x80), (0xFF11, 0xBF), (0xFF12, 0xF3), (0xFF14, 0xBF),
            (0xFF16, 0x3F), (0xFF17, 0x00), (0xFF19, 0xBF), (0xFF1A, 0x7F),
            (0xFF1B, 0xFF), (0xFF1C, 0x9F), (0xFF1E, 0xBF), (0xFF20, 0xFF),
            (0xFF21, 0x00), (0xFF22, 0x00), (0xFF23, 0xBF), (0xFF24, 0x77),
            (0xFF25, 0xF3),
        ] {
            bus.apu.write(addr, val);
        }
        let wave = [0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF,
                    0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF, 0x00, 0xFF];
        for (i, b) in wave.iter().enumerate() {
            bus.apu.write(0xFF30 + i as u16, *b);
        }
        bus
    }

    pub fn set_buttons(&mut self, b: Buttons) {
        let pressed = (b.right && !self.joypad.right)
            || (b.left && !self.joypad.left)
            || (b.up && !self.joypad.up)
            || (b.down && !self.joypad.down)
            || (b.a && !self.joypad.a)
            || (b.b && !self.joypad.b)
            || (b.select && !self.joypad.select)
            || (b.start && !self.joypad.start);
        self.joypad = b;
        if pressed {
            self.if_reg |= 0x10;
        }
    }

    fn joyp_read(&self) -> u8 {
        let mut nibble = 0x0F;
        if self.joyp_select & 0x10 == 0 {
            if self.joypad.right { nibble &= !1; }
            if self.joypad.left { nibble &= !2; }
            if self.joypad.up { nibble &= !4; }
            if self.joypad.down { nibble &= !8; }
        }
        if self.joyp_select & 0x20 == 0 {
            if self.joypad.a { nibble &= !1; }
            if self.joypad.b { nibble &= !2; }
            if self.joypad.select { nibble &= !4; }
            if self.joypad.start { nibble &= !8; }
        }
        0xC0 | self.joyp_select | nibble
    }

    pub fn read(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x7FFF => self.cart.read_rom(addr),
            0x8000..=0x9FFF => {
                if self.lcd_on() && self.mode == 3 {
                    0xFF
                } else {
                    self.vram[self.vram_bank][(addr - 0x8000) as usize]
                }
            }
            0xA000..=0xBFFF => self.cart.read_ram(addr),
            0xC000..=0xCFFF => self.wram[0][(addr - 0xC000) as usize],
            0xD000..=0xDFFF => self.wram[self.wram_bank][(addr - 0xD000) as usize],
            0xE000..=0xEFFF => self.wram[0][(addr - 0xE000) as usize],
            0xF000..=0xFDFF => self.wram[self.wram_bank][(addr - 0xF000) as usize],
            0xFE00..=0xFE9F => {
                if self.lcd_on() && (self.mode == 2 || self.mode == 3) {
                    0xFF
                } else {
                    self.oam[(addr - 0xFE00) as usize]
                }
            }
            0xFEA0..=0xFEFF => 0xFF,
            0xFF00..=0xFF7F => self.read_io(addr),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize],
            0xFFFF => self.ie,
        }
    }

    /// Read bypassing PPU access restrictions (DMA, debugger, tests).
    pub fn read_raw(&self, addr: u16) -> u8 {
        match addr {
            0x8000..=0x9FFF => self.vram[self.vram_bank][(addr - 0x8000) as usize],
            0xFE00..=0xFE9F => self.oam[(addr - 0xFE00) as usize],
            _ => self.read(addr),
        }
    }

    fn read_io(&self, addr: u16) -> u8 {
        match addr {
            0xFF00 => self.joyp_read(),
            0xFF01 => self.sb,
            0xFF02 => self.sc | 0x7C,
            0xFF04 => (self.div_counter >> 8) as u8,
            0xFF05 => self.tima,
            0xFF06 => self.tma,
            0xFF07 => self.tac | 0xF8,
            0xFF0F => self.if_reg | 0xE0,
            0xFF10..=0xFF3F => self.apu.read(addr),
            0xFF40 => self.lcdc,
            0xFF41 => {
                0x80 | self.stat_ien
                    | if self.ly == self.lyc { 0x04 } else { 0 }
                    | if self.lcd_on() { self.mode } else { 0 }
            }
            0xFF42 => self.scy,
            0xFF43 => self.scx,
            0xFF44 => {
                if self.lcd_on() { self.ly } else { 0 }
            }
            0xFF45 => self.lyc,
            0xFF46 => self.dma_reg,
            0xFF47 => self.bgp,
            0xFF48 => self.obp0,
            0xFF49 => self.obp1,
            0xFF4A => self.wy,
            0xFF4B => self.wx,
            0xFF4D => {
                if self.cgb {
                    0x7E | if self.double_speed { 0x80 } else { 0 }
                        | self.speed_prepare as u8
                } else {
                    0xFF
                }
            }
            0xFF4F => {
                if self.cgb { 0xFE | self.vram_bank as u8 } else { 0xFF }
            }
            0xFF51 => (self.hdma_src >> 8) as u8,
            0xFF52 => self.hdma_src as u8,
            0xFF53 => (self.hdma_dst >> 8) as u8,
            0xFF54 => self.hdma_dst as u8,
            0xFF55 => {
                if !self.cgb {
                    0xFF
                } else if self.hdma_active {
                    ((self.hdma_len / 16).saturating_sub(1)) as u8 & 0x7F
                } else {
                    0xFF
                }
            }
            0xFF68 => self.bcps | 0x40,
            0xFF69 => self.bg_pal[(self.bcps & 0x3F) as usize],
            0xFF6A => self.ocps | 0x40,
            0xFF6B => self.obj_pal[(self.ocps & 0x3F) as usize],
            0xFF70 => {
                if self.cgb { 0xF8 | self.wram_bank as u8 } else { 0xFF }
            }
            0xFF72..=0xFF77 => self.undoc[(addr - 0xFF72) as usize],
            _ => 0xFF,
        }
    }

    pub fn write(&mut self, addr: u16, val: u8) {
        match addr {
            0x0000..=0x7FFF => self.cart.write_rom(addr, val),
            0x8000..=0x9FFF => {
                if !(self.lcd_on() && self.mode == 3) {
                    self.vram[self.vram_bank][(addr - 0x8000) as usize] = val;
                }
            }
            0xA000..=0xBFFF => self.cart.write_ram(addr, val),
            0xC000..=0xCFFF => self.wram[0][(addr - 0xC000) as usize] = val,
            0xD000..=0xDFFF => self.wram[self.wram_bank][(addr - 0xD000) as usize] = val,
            0xE000..=0xEFFF => self.wram[0][(addr - 0xE000) as usize] = val,
            0xF000..=0xFDFF => self.wram[self.wram_bank][(addr - 0xF000) as usize] = val,
            0xFE00..=0xFE9F => {
                if !(self.lcd_on() && (self.mode == 2 || self.mode == 3)) {
                    self.oam[(addr - 0xFE00) as usize] = val;
                }
            }
            0xFEA0..=0xFEFF => {}
            0xFF00..=0xFF7F => self.write_io(addr, val),
            0xFF80..=0xFFFE => self.hram[(addr - 0xFF80) as usize] = val,
            0xFFFF => self.ie = val,
        }
    }

    fn write_io(&mut self, addr: u16, val: u8) {
        match addr {
            0xFF00 => self.joyp_select = val & 0x30,
            0xFF01 => self.sb = val,
            0xFF02 => {
                self.sc = val;
                if val & 0x81 == 0x81 {
                    // Internal clock, no link partner: receive 0xFF.
                    self.serial_cycles = if val & 0x02 != 0 && self.cgb {
                        128 // fast clock
                    } else {
                        4096
                    };
                }
            }
            0xFF04 => {
                // DIV write: falling edge of timer signal may tick TIMA.
                let before = self.timer_signal();
                self.div_counter = 0;
                if before {
                    self.increment_tima();
                }
            }
            0xFF05 => self.tima = val,
            0xFF06 => self.tma = val,
            0xFF07 => {
                let before = self.timer_signal();
                self.tac = val & 0x07;
                if before && !self.timer_signal() {
                    self.increment_tima();
                }
            }
            0xFF0F => self.if_reg = val & 0x1F,
            0xFF10..=0xFF3F => self.apu.write(addr, val),
            0xFF40 => {
                let was_on = self.lcd_on();
                self.lcdc = val;
                if was_on && !self.lcd_on() {
                    self.ly = 0;
                    self.ppu_dot = 0;
                    self.mode = 0;
                    self.window_line = 0;
                    self.window_triggered = false;
                    for px in self.framebuffer.chunks_exact_mut(4) {
                        px.copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
                    }
                } else if !was_on && self.lcd_on() {
                    self.ppu_dot = 0;
                    self.ly = 0;
                    self.mode = 2;
                }
            }
            0xFF41 => { self.stat_ien = val & 0x78; self.update_stat_interrupt(); }
            0xFF42 => self.scy = val,
            0xFF43 => self.scx = val,
            0xFF44 => {}
            0xFF45 => { self.lyc = val; self.update_stat_interrupt(); }
            0xFF46 => {
                self.dma_reg = val;
                self.dma_src = (val as u16) << 8;
                self.dma_idx = 0;
                self.dma_timer = 0;
                self.dma_active = true;
            }
            0xFF47 => self.bgp = val,
            0xFF48 => self.obp0 = val,
            0xFF49 => self.obp1 = val,
            0xFF4A => self.wy = val,
            0xFF4B => self.wx = val,
            0xFF4D => {
                if self.cgb {
                    self.speed_prepare = val & 1 != 0;
                }
            }
            0xFF4F => {
                if self.cgb {
                    self.vram_bank = (val & 1) as usize;
                }
            }
            0xFF51 => self.hdma_src = ((val as u16) << 8) | (self.hdma_src & 0xF0),
            0xFF52 => self.hdma_src = (self.hdma_src & 0xFF00) | (val as u16 & 0xF0),
            0xFF53 => self.hdma_dst = 0x8000 | (((val as u16) & 0x1F) << 8) | (self.hdma_dst & 0xF0),
            0xFF54 => self.hdma_dst = (self.hdma_dst & 0xFF00) | (val as u16 & 0xF0),
            0xFF55 => {
                if self.cgb {
                    if self.hdma_active && self.hdma_hblank && val & 0x80 == 0 {
                        self.hdma_active = false; // cancel HBlank DMA
                    } else {
                        self.hdma_len = ((val & 0x7F) as u16 + 1) * 16;
                        self.hdma_hblank = val & 0x80 != 0;
                        self.hdma_active = true;
                        if !self.hdma_hblank {
                            self.hdma_copy(self.hdma_len);
                            self.hdma_active = false;
                            self.hdma_len = 0;
                        } else if self.mode == 0 || !self.lcd_on() {
                            self.hdma_hblank_block();
                        }
                    }
                }
            }
            0xFF68 => self.bcps = val,
            0xFF69 => {
                let i = (self.bcps & 0x3F) as usize;
                self.bg_pal[i] = val;
                if self.bcps & 0x80 != 0 {
                    self.bcps = (self.bcps & 0x80) | ((self.bcps + 1) & 0x3F);
                }
            }
            0xFF6A => self.ocps = val,
            0xFF6B => {
                let i = (self.ocps & 0x3F) as usize;
                self.obj_pal[i] = val;
                if self.ocps & 0x80 != 0 {
                    self.ocps = (self.ocps & 0x80) | ((self.ocps + 1) & 0x3F);
                }
            }
            0xFF70 => {
                if self.cgb {
                    self.wram_bank = (val & 7).max(1) as usize;
                }
            }
            0xFF72..=0xFF77 => self.undoc[(addr - 0xFF72) as usize] = val,
            _ => {}
        }
    }

    fn hdma_copy(&mut self, bytes: u16) {
        for _ in 0..bytes {
            let v = self.read_raw(self.hdma_src);
            let dst = self.hdma_dst;
            self.vram[self.vram_bank][(dst - 0x8000) as usize & 0x1FFF] = v;
            self.hdma_src = self.hdma_src.wrapping_add(1);
            self.hdma_dst = 0x8000 | ((self.hdma_dst.wrapping_add(1)) & 0x1FFF);
        }
    }

    fn hdma_hblank_block(&mut self) {
        if !self.hdma_active || !self.hdma_hblank {
            return;
        }
        let n = self.hdma_len.min(16);
        self.hdma_copy(n);
        self.hdma_len -= n;
        if self.hdma_len == 0 {
            self.hdma_active = false;
        }
    }

    pub fn lcd_on(&self) -> bool {
        self.lcdc & 0x80 != 0
    }

    fn timer_signal(&self) -> bool {
        if self.tac & 0x04 == 0 {
            return false;
        }
        let bit = [9u16, 3, 5, 7][(self.tac & 3) as usize];
        self.div_counter & (1 << bit) != 0
    }

    fn increment_tima(&mut self) {
        let (v, overflow) = self.tima.overflowing_add(1);
        if overflow {
            self.tima = self.tma;
            self.if_reg |= 0x04;
        } else {
            self.tima = v;
        }
    }

    /// Advance peripherals. `cycles` are CPU T-cycles; in CGB double-speed
    /// mode the PPU/APU/serial/RTC run at half the CPU rate, the timer does not.
    pub fn tick(&mut self, cycles: u32) {
        // Timer (full CPU rate).
        for _ in 0..cycles {
            let before = self.timer_signal();
            self.div_counter = self.div_counter.wrapping_add(1);
            if before && !self.timer_signal() {
                self.increment_tima();
            }
        }
        let slow = if self.double_speed { cycles / 2 } else { cycles };
        // Serial.
        if self.serial_cycles > 0 {
            self.serial_cycles -= slow as i32;
            if self.serial_cycles <= 0 {
                self.sb = 0xFF;
                self.sc &= !0x80;
                self.if_reg |= 0x08;
            }
        }
        // OAM DMA: one byte every 4 cycles.
        if self.dma_active {
            self.dma_timer += slow;
            while self.dma_timer >= 4 && self.dma_idx < 0xA0 {
                self.dma_timer -= 4;
                let v = self.read_raw(self.dma_src + self.dma_idx as u16);
                self.oam[self.dma_idx] = v;
                self.dma_idx += 1;
            }
            if self.dma_idx >= 0xA0 {
                self.dma_active = false;
            }
        }
        self.cart.tick_rtc(slow);
        self.apu.tick(slow);
        self.tick_ppu(slow);
    }

    fn tick_ppu(&mut self, cycles: u32) {
        if !self.lcd_on() {
            return;
        }
        for _ in 0..cycles {
            self.ppu_dot += 1;
            if self.ly < 144 {
                match self.ppu_dot {
                    80 => {
                        self.mode = 3;
                        self.render_scanline();
                        self.update_stat_interrupt();
                    }
                    252 => {
                        self.mode = 0;
                        self.hdma_hblank_block();
                        self.update_stat_interrupt();
                    }
                    _ => {}
                }
            }
            if self.ppu_dot >= 456 {
                self.ppu_dot = 0;
                self.ly += 1;
                if self.ly == 144 {
                    self.mode = 1;
                    self.if_reg |= 0x01;
                    self.frame_ready = true;
                } else if self.ly > 153 {
                    self.ly = 0;
                    self.window_line = 0;
                    self.window_triggered = false;
                    self.mode = 2;
                } else if self.ly < 144 {
                    self.mode = 2;
                }
                if self.ly == self.wy {
                    self.window_triggered = true;
                }
                self.update_stat_interrupt();
            }
        }
    }

    fn update_stat_interrupt(&mut self) {
        if !self.lcd_on() {
            self.stat_line = false;
            return;
        }
        let line = (self.stat_ien & 0x08 != 0 && self.mode == 0)
            || (self.stat_ien & 0x10 != 0 && self.mode == 1)
            || (self.stat_ien & 0x20 != 0 && self.mode == 2)
            || (self.stat_ien & 0x40 != 0 && self.ly == self.lyc);
        if line && !self.stat_line {
            self.if_reg |= 0x02;
        }
        self.stat_line = line;
    }

    fn dmg_shade(&self, palette: u8, color: u8) -> [u8; 4] {
        // Classic green-tinted DMG shades; the shell can remap.
        const SHADES: [[u8; 4]; 4] = [
            [0xE0, 0xF8, 0xD0, 0xFF],
            [0x88, 0xC0, 0x70, 0xFF],
            [0x34, 0x68, 0x56, 0xFF],
            [0x08, 0x18, 0x20, 0xFF],
        ];
        SHADES[((palette >> (color * 2)) & 3) as usize]
    }

    fn cgb_color(&self, pal: &[u8; 64], palette: usize, color: u8) -> [u8; 4] {
        let i = palette * 8 + color as usize * 2;
        let v = pal[i] as u16 | ((pal[i + 1] as u16) << 8);
        let r = (v & 0x1F) as u8;
        let g = ((v >> 5) & 0x1F) as u8;
        let b = ((v >> 10) & 0x1F) as u8;
        // Simple 5->8 bit expansion with slight cross-channel correction.
        [
            (r << 3) | (r >> 2),
            (g << 3) | (g >> 2),
            (b << 3) | (b >> 2),
            0xFF,
        ]
    }

    fn tile_pixel(&self, bank: usize, tile_addr: usize, row: usize, col: usize) -> u8 {
        let lo = self.vram[bank][tile_addr + row * 2];
        let hi = self.vram[bank][tile_addr + row * 2 + 1];
        let bit = 7 - col;
        (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1)
    }

    fn render_scanline(&mut self) {
        let y = self.ly as usize;
        if y >= HEIGHT {
            return;
        }
        let bg_enabled = self.cgb || self.lcdc & 0x01 != 0;
        let window_enabled = bg_enabled
            && self.lcdc & 0x20 != 0
            && self.window_triggered
            && self.ly >= self.wy
            && self.wx <= 166;
        let mut bg_colors = [0u8; WIDTH];
        let mut bg_priority = [false; WIDTH];
        // Background / window layer.
        for x in 0..WIDTH {
            let in_window = window_enabled && (x as i32) >= self.wx as i32 - 7;
            let (map_base, tx, ty) = if in_window {
                let base = if self.lcdc & 0x40 != 0 { 0x1C00 } else { 0x1800 };
                (
                    base,
                    (x as i32 - (self.wx as i32 - 7)) as usize,
                    self.window_line as usize,
                )
            } else {
                let base = if self.lcdc & 0x08 != 0 { 0x1C00 } else { 0x1800 };
                (base, (x + self.scx as usize) & 0xFF, (y + self.scy as usize) & 0xFF)
            };
            let map_idx = map_base + (ty / 8) * 32 + (tx / 8);
            let tile_id = self.vram[0][map_idx];
            let attr = if self.cgb { self.vram[1][map_idx] } else { 0 };
            let mut row = ty % 8;
            let mut col = tx % 8;
            if attr & 0x40 != 0 {
                row = 7 - row;
            }
            if attr & 0x20 != 0 {
                col = 7 - col;
            }
            let tile_addr = if self.lcdc & 0x10 != 0 {
                tile_id as usize * 16
            } else {
                (0x1000i32 + (tile_id as i8 as i32) * 16) as usize
            };
            let bank = if attr & 0x08 != 0 { 1 } else { 0 };
            let color = if bg_enabled {
                self.tile_pixel(bank, tile_addr, row, col)
            } else {
                0
            };
            bg_colors[x] = color;
            bg_priority[x] = attr & 0x80 != 0;
            let px = if self.cgb {
                self.cgb_color(&self.bg_pal, (attr & 7) as usize, color)
            } else {
                self.dmg_shade(self.bgp, color)
            };
            let o = (y * WIDTH + x) * 4;
            self.framebuffer[o..o + 4].copy_from_slice(&px);
        }
        if window_enabled {
            self.window_line = self.window_line.wrapping_add(1);
        }
        // Sprites.
        if self.lcdc & 0x02 == 0 {
            return;
        }
        let sprite_h: i32 = if self.lcdc & 0x04 != 0 { 16 } else { 8 };
        let mut drawn = 0;
        let mut sprite_px: [Option<(u8, usize)>; WIDTH] = [None; WIDTH]; // (color, oam index)
        for i in 0..40 {
            if drawn >= 10 {
                break;
            }
            let sy = self.oam[i * 4] as i32 - 16;
            if (y as i32) < sy || (y as i32) >= sy + sprite_h {
                continue;
            }
            drawn += 1;
            let sx = self.oam[i * 4 + 1] as i32 - 8;
            let mut tile = self.oam[i * 4 + 2];
            let attr = self.oam[i * 4 + 3];
            if sprite_h == 16 {
                tile &= 0xFE;
            }
            let mut row = (y as i32 - sy) as usize;
            if attr & 0x40 != 0 {
                row = (sprite_h as usize - 1) - row;
            }
            let bank = if self.cgb && attr & 0x08 != 0 { 1 } else { 0 };
            for col in 0..8usize {
                let x = sx + col as i32;
                if x < 0 || x >= WIDTH as i32 {
                    continue;
                }
                let x = x as usize;
                // DMG: lower OAM index wins; CGB: draw order = OAM order too
                // (later sprites must not overwrite earlier ones here).
                if sprite_px[x].is_some() {
                    continue;
                }
                let src_col = if attr & 0x20 != 0 { 7 - col } else { col };
                let color = self.tile_pixel(bank, tile as usize * 16, row, src_col);
                if color == 0 {
                    continue;
                }
                sprite_px[x] = Some((color, i));
                // Priority: BG color 0 always loses; otherwise OBJ-to-BG
                // priority bit (and CGB BG priority attribute) decides.
                let bg_wins = bg_colors[x] != 0
                    && (attr & 0x80 != 0 || (self.cgb && bg_priority[x] && self.lcdc & 1 != 0));
                if bg_wins {
                    continue;
                }
                let px = if self.cgb {
                    self.cgb_color(&self.obj_pal, (attr & 7) as usize, color)
                } else {
                    let pal = if attr & 0x10 != 0 { self.obp1 } else { self.obp0 };
                    self.dmg_shade(pal, color)
                };
                let o = (y * WIDTH + x) * 4;
                self.framebuffer[o..o + 4].copy_from_slice(&px);
            }
        }
    }

    // --- save-state support ---
    pub fn serialize(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.vram[0]);
        out.extend_from_slice(&self.vram[1]);
        for bank in self.wram.iter() {
            out.extend_from_slice(bank);
        }
        out.extend_from_slice(&self.oam);
        out.extend_from_slice(&self.hram);
        out.push(self.ie);
        out.push(self.if_reg);
        out.push(self.joyp_select);
        out.push(self.sb);
        out.push(self.sc);
        out.extend_from_slice(&self.serial_cycles.to_le_bytes());
        out.extend_from_slice(&self.div_counter.to_le_bytes());
        out.push(self.tima);
        out.push(self.tma);
        out.push(self.tac);
        out.push(self.lcdc);
        out.push(self.stat_ien);
        out.push(self.scy);
        out.push(self.scx);
        out.push(self.ly);
        out.push(self.lyc);
        out.push(self.bgp);
        out.push(self.obp0);
        out.push(self.obp1);
        out.push(self.wy);
        out.push(self.wx);
        out.extend_from_slice(&self.ppu_dot.to_le_bytes());
        out.push(self.mode);
        out.push(self.window_line);
        out.push(self.window_triggered as u8);
        out.push(self.stat_line as u8);
        out.extend_from_slice(&*self.framebuffer);
        out.push(self.vram_bank as u8);
        out.push(self.wram_bank as u8);
        out.push(self.double_speed as u8);
        out.push(self.speed_prepare as u8);
        out.extend_from_slice(&self.bg_pal);
        out.extend_from_slice(&self.obj_pal);
        out.push(self.bcps);
        out.push(self.ocps);
        out.extend_from_slice(&self.dma_src.to_le_bytes());
        out.extend_from_slice(&(self.dma_idx as u32).to_le_bytes());
        out.extend_from_slice(&self.dma_timer.to_le_bytes());
        out.push(self.dma_active as u8);
        out.push(self.dma_reg);
        out.extend_from_slice(&self.hdma_src.to_le_bytes());
        out.extend_from_slice(&self.hdma_dst.to_le_bytes());
        out.extend_from_slice(&self.hdma_len.to_le_bytes());
        out.push(self.hdma_hblank as u8);
        out.push(self.hdma_active as u8);
        out.extend_from_slice(&self.undoc);
        self.apu.serialize(out);
        // Cartridge dynamic state.
        let c = &self.cart;
        out.extend_from_slice(&(c.ram.len() as u32).to_le_bytes());
        out.extend_from_slice(&c.ram);
        out.push(c.ram_enabled as u8);
        out.extend_from_slice(&(c.rom_bank as u32).to_le_bytes());
        out.push(c.bank_low);
        out.push(c.bank_high);
        out.push(c.banking_mode);
        out.extend_from_slice(&(c.ram_bank as u32).to_le_bytes());
        out.extend_from_slice(&c.rtc);
        out.extend_from_slice(&c.rtc_latched);
        out.extend_from_slice(&c.rtc_subsec_cycles.to_le_bytes());
        out.push(c.latch_prev);
        out.push(c.rom_bank_high_bit);
    }

    pub fn deserialize(&mut self, r: &mut crate::Reader) -> Result<(), String> {
        self.vram[0].copy_from_slice(&r.bytes(0x2000)?);
        self.vram[1].copy_from_slice(&r.bytes(0x2000)?);
        for bank in self.wram.iter_mut() {
            bank.copy_from_slice(&r.bytes(0x1000)?);
        }
        self.oam.copy_from_slice(&r.bytes(0xA0)?);
        self.hram.copy_from_slice(&r.bytes(0x7F)?);
        self.ie = r.u8()?;
        self.if_reg = r.u8()?;
        self.joyp_select = r.u8()?;
        self.sb = r.u8()?;
        self.sc = r.u8()?;
        self.serial_cycles = r.i32()?;
        self.div_counter = r.u16()?;
        self.tima = r.u8()?;
        self.tma = r.u8()?;
        self.tac = r.u8()?;
        self.lcdc = r.u8()?;
        self.stat_ien = r.u8()?;
        self.scy = r.u8()?;
        self.scx = r.u8()?;
        self.ly = r.u8()?;
        self.lyc = r.u8()?;
        self.bgp = r.u8()?;
        self.obp0 = r.u8()?;
        self.obp1 = r.u8()?;
        self.wy = r.u8()?;
        self.wx = r.u8()?;
        self.ppu_dot = r.u16()?;
        self.mode = r.u8()?;
        self.window_line = r.u8()?;
        self.window_triggered = r.u8()? != 0;
        self.stat_line = r.u8()? != 0;
        let fb = r.bytes(WIDTH * HEIGHT * 4)?;
        self.framebuffer.copy_from_slice(&fb);
        self.vram_bank = (r.u8()? & 1) as usize;
        self.wram_bank = (r.u8()? & 7).max(1) as usize;
        self.double_speed = r.u8()? != 0;
        self.speed_prepare = r.u8()? != 0;
        self.bg_pal.copy_from_slice(&r.bytes(64)?);
        self.obj_pal.copy_from_slice(&r.bytes(64)?);
        self.bcps = r.u8()?;
        self.ocps = r.u8()?;
        self.dma_src = r.u16()?;
        self.dma_idx = r.u32()? as usize;
        self.dma_timer = r.u32()?;
        self.dma_active = r.u8()? != 0;
        self.dma_reg = r.u8()?;
        self.hdma_src = r.u16()?;
        self.hdma_dst = r.u16()?;
        self.hdma_len = r.u16()?;
        self.hdma_hblank = r.u8()? != 0;
        self.hdma_active = r.u8()? != 0;
        self.undoc.copy_from_slice(&r.bytes(8)?);
        self.apu.deserialize(r)?;
        let ram_len = r.u32()? as usize;
        let ram = r.bytes(ram_len)?;
        if ram_len == self.cart.ram.len() {
            self.cart.ram.copy_from_slice(&ram);
        }
        self.cart.ram_enabled = r.u8()? != 0;
        self.cart.rom_bank = r.u32()? as usize;
        self.cart.bank_low = r.u8()?;
        self.cart.bank_high = r.u8()?;
        self.cart.banking_mode = r.u8()?;
        self.cart.ram_bank = r.u32()? as usize;
        self.cart.rtc.copy_from_slice(&r.bytes(5)?);
        self.cart.rtc_latched.copy_from_slice(&r.bytes(5)?);
        self.cart.rtc_subsec_cycles = r.u64()?;
        self.cart.latch_prev = r.u8()?;
        self.cart.rom_bank_high_bit = r.u8()?;
        Ok(())
    }
}
