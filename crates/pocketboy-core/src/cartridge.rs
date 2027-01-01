//! Cartridge header parsing and memory-bank controllers (MBC1/MBC2/MBC3/MBC5).
//! Written from public hardware documentation; no third-party code.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mbc {
    RomOnly,
    Mbc1,
    Mbc2,
    Mbc3,
    Mbc5,
}

#[derive(Clone)]
pub struct Cartridge {
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub mbc: Mbc,
    pub title: String,
    pub cgb_flag: u8, // 0x80 = CGB enhanced, 0xC0 = CGB only
    pub has_battery: bool,
    pub has_rtc: bool,
    pub ram_enabled: bool,
    // MBC state
    pub rom_bank: usize,   // switchable bank (full value for MBC3/MBC5)
    pub bank_low: u8,      // MBC1 low 5 bits
    pub bank_high: u8,     // MBC1 upper 2 bits / RAM bank
    pub banking_mode: u8,  // MBC1 mode
    pub ram_bank: usize,   // MBC3/MBC5 RAM bank (or RTC reg select >= 0x08 for MBC3)
    pub rtc: [u8; 5],      // S, M, H, DL, DH (latched copy is what games read)
    pub rtc_latched: [u8; 5],
    pub rtc_subsec_cycles: u64,
    pub latch_prev: u8,
    pub rom_bank_high_bit: u8, // MBC5 9th bit
}

impl Cartridge {
    pub fn new(rom: Vec<u8>) -> Result<Self, String> {
        if rom.len() < 0x150 {
            return Err(format!("ROM too small ({} bytes)", rom.len()));
        }
        let cart_type = rom[0x147];
        let (mbc, has_ram, has_battery, has_rtc) = match cart_type {
            0x00 => (Mbc::RomOnly, false, false, false),
            0x01 => (Mbc::Mbc1, false, false, false),
            0x02 => (Mbc::Mbc1, true, false, false),
            0x03 => (Mbc::Mbc1, true, true, false),
            0x05 => (Mbc::Mbc2, true, false, false),
            0x06 => (Mbc::Mbc2, true, true, false),
            0x08 => (Mbc::RomOnly, true, false, false),
            0x09 => (Mbc::RomOnly, true, true, false),
            0x0F => (Mbc::Mbc3, false, true, true),
            0x10 => (Mbc::Mbc3, true, true, true),
            0x11 => (Mbc::Mbc3, false, false, false),
            0x12 => (Mbc::Mbc3, true, false, false),
            0x13 => (Mbc::Mbc3, true, true, false),
            0x19 => (Mbc::Mbc5, false, false, false),
            0x1A => (Mbc::Mbc5, true, false, false),
            0x1B => (Mbc::Mbc5, true, true, false),
            0x1C => (Mbc::Mbc5, false, false, false), // + rumble (ignored)
            0x1D => (Mbc::Mbc5, true, false, false),
            0x1E => (Mbc::Mbc5, true, true, false),
            other => return Err(format!("unsupported cartridge type 0x{other:02X}")),
        };
        let ram_size = if mbc == Mbc::Mbc2 {
            512
        } else if !has_ram {
            0
        } else {
            match rom[0x149] {
                0x00 => 0,
                0x01 => 2 * 1024,
                0x02 => 8 * 1024,
                0x03 => 32 * 1024,
                0x04 => 128 * 1024,
                0x05 => 64 * 1024,
                _ => 8 * 1024,
            }
        };
        let title: String = rom[0x134..0x144]
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' })
            .collect();
        let cgb_flag = rom[0x143];
        Ok(Self {
            rom,
            ram: vec![0; ram_size],
            mbc,
            title: title.trim().to_string(),
            cgb_flag,
            has_battery,
            has_rtc,
            ram_enabled: false,
            rom_bank: 1,
            bank_low: 1,
            bank_high: 0,
            banking_mode: 0,
            ram_bank: 0,
            rtc: [0; 5],
            rtc_latched: [0; 5],
            rtc_subsec_cycles: 0,
            latch_prev: 0xFF,
            rom_bank_high_bit: 0,
        })
    }

    pub fn is_cgb(&self) -> bool {
        self.cgb_flag == 0x80 || self.cgb_flag == 0xC0
    }

    fn rom_banks(&self) -> usize {
        (self.rom.len() / 0x4000).max(1)
    }

    fn bank_offset(&self, bank: usize) -> usize {
        (bank % self.rom_banks()) * 0x4000
    }

    pub fn read_rom(&self, addr: u16) -> u8 {
        match self.mbc {
            Mbc::RomOnly | Mbc::Mbc2 => self.rom.get(addr as usize).copied().unwrap_or(0xFF),
            Mbc::Mbc1 => {
                if addr < 0x4000 {
                    let bank = if self.banking_mode == 1 {
                        (self.bank_high as usize) << 5
                    } else {
                        0
                    };
                    self.rom[self.bank_offset(bank) + addr as usize]
                } else {
                    let bank = ((self.bank_high as usize) << 5) | (self.bank_low as usize & 0x1F);
                    self.rom[self.bank_offset(bank) + (addr as usize - 0x4000)]
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => {
                if addr < 0x4000 {
                    self.rom[addr as usize % self.rom.len()]
                } else {
                    self.rom[self.bank_offset(self.rom_bank) + (addr as usize - 0x4000)]
                }
            }
        }
    }

    pub fn write_rom(&mut self, addr: u16, val: u8) {
        match self.mbc {
            Mbc::RomOnly => {}
            Mbc::Mbc1 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = val & 0x0F == 0x0A,
                0x2000..=0x3FFF => {
                    self.bank_low = val & 0x1F;
                    if self.bank_low == 0 {
                        self.bank_low = 1;
                    }
                }
                0x4000..=0x5FFF => self.bank_high = val & 0x03,
                _ => self.banking_mode = val & 1,
            },
            Mbc::Mbc2 => {
                if addr < 0x4000 {
                    if addr & 0x0100 == 0 {
                        self.ram_enabled = val & 0x0F == 0x0A;
                    } else {
                        self.rom_bank = (val & 0x0F).max(1) as usize;
                    }
                }
            }
            Mbc::Mbc3 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = val & 0x0F == 0x0A,
                0x2000..=0x3FFF => self.rom_bank = (val & 0x7F).max(1) as usize,
                0x4000..=0x5FFF => self.ram_bank = val as usize,
                _ => {
                    // RTC latch: 0x00 then 0x01
                    if self.latch_prev == 0 && val == 1 {
                        self.rtc_latched = self.rtc;
                    }
                    self.latch_prev = val;
                }
            },
            Mbc::Mbc5 => match addr {
                0x0000..=0x1FFF => self.ram_enabled = val & 0x0F == 0x0A,
                0x2000..=0x2FFF => {
                    self.rom_bank = (self.rom_bank & 0x100) | val as usize;
                }
                0x3000..=0x3FFF => {
                    self.rom_bank_high_bit = val & 1;
                    self.rom_bank = (self.rom_bank & 0xFF) | ((val as usize & 1) << 8);
                }
                0x4000..=0x5FFF => self.ram_bank = (val & 0x0F) as usize,
                _ => {}
            },
        }
    }

    pub fn read_ram(&self, addr: u16) -> u8 {
        if !self.ram_enabled {
            return 0xFF;
        }
        if self.mbc == Mbc::Mbc3 && self.ram_bank >= 0x08 {
            return self.rtc_latched.get(self.ram_bank - 0x08).copied().unwrap_or(0xFF);
        }
        if self.ram.is_empty() {
            return 0xFF;
        }
        let bank = match self.mbc {
            Mbc::Mbc1 => {
                if self.banking_mode == 1 {
                    self.bank_high as usize
                } else {
                    0
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => self.ram_bank,
            _ => 0,
        };
        let idx = bank * 0x2000 + (addr as usize - 0xA000);
        let v = self.ram[idx % self.ram.len()];
        if self.mbc == Mbc::Mbc2 {
            v | 0xF0
        } else {
            v
        }
    }

    pub fn write_ram(&mut self, addr: u16, val: u8) {
        if !self.ram_enabled {
            return;
        }
        if self.mbc == Mbc::Mbc3 && self.ram_bank >= 0x08 {
            let i = self.ram_bank - 0x08;
            if i < 5 {
                self.rtc[i] = val;
                self.rtc_latched[i] = val;
            }
            return;
        }
        if self.ram.is_empty() {
            return;
        }
        let bank = match self.mbc {
            Mbc::Mbc1 => {
                if self.banking_mode == 1 {
                    self.bank_high as usize
                } else {
                    0
                }
            }
            Mbc::Mbc3 | Mbc::Mbc5 => self.ram_bank,
            _ => 0,
        };
        let idx = bank * 0x2000 + (addr as usize - 0xA000);
        let len = self.ram.len();
        self.ram[idx % len] = if self.mbc == Mbc::Mbc2 { val & 0x0F } else { val };
    }

    /// Advance the MBC3 real-time clock by CPU T-cycles (at 4.194304 MHz).
    pub fn tick_rtc(&mut self, cycles: u32) {
        if !self.has_rtc || self.rtc[4] & 0x40 != 0 {
            return; // halted
        }
        self.rtc_subsec_cycles += cycles as u64;
        while self.rtc_subsec_cycles >= 4_194_304 {
            self.rtc_subsec_cycles -= 4_194_304;
            self.rtc[0] = (self.rtc[0] + 1) % 60;
            if self.rtc[0] == 0 {
                self.rtc[1] = (self.rtc[1] + 1) % 60;
                if self.rtc[1] == 0 {
                    self.rtc[2] = (self.rtc[2] + 1) % 24;
                    if self.rtc[2] == 0 {
                        let mut day = self.rtc[3] as u16 | (((self.rtc[4] & 1) as u16) << 8);
                        day += 1;
                        if day > 511 {
                            day = 0;
                            self.rtc[4] |= 0x80; // day carry
                        }
                        self.rtc[3] = day as u8;
                        self.rtc[4] = (self.rtc[4] & !1) | ((day >> 8) as u8 & 1);
                    }
                }
            }
        }
    }

    /// Battery-backed RAM contents for a `.sav` file (plus a small RTC trailer
    /// for MBC3 carts, in the common 48-byte layout used by other emulators).
    pub fn save_ram(&self) -> Vec<u8> {
        let mut out = self.ram.clone();
        if self.has_rtc {
            for i in 0..5 {
                out.extend_from_slice(&(self.rtc[i] as u32).to_le_bytes());
            }
            for i in 0..5 {
                out.extend_from_slice(&(self.rtc_latched[i] as u32).to_le_bytes());
            }
            out.extend_from_slice(&0u64.to_le_bytes()); // unix timestamp placeholder
        }
        out
    }

    pub fn load_ram(&mut self, data: &[u8]) {
        let n = self.ram.len().min(data.len());
        self.ram[..n].copy_from_slice(&data[..n]);
        if self.has_rtc && data.len() >= self.ram.len() + 40 {
            let base = self.ram.len();
            for i in 0..5 {
                let o = base + i * 4;
                self.rtc[i] = u32::from_le_bytes(data[o..o + 4].try_into().unwrap()) as u8;
                let o = base + 20 + i * 4;
                self.rtc_latched[i] =
                    u32::from_le_bytes(data[o..o + 4].try_into().unwrap()) as u8;
            }
        }
    }
}
