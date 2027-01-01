//! Sharp SM83 CPU: all base and CB-prefixed opcodes, flags and cycle counts.
//! Memory accesses happen within the instruction; per-access bus timing is
//! approximated by ticking the bus once per instruction (see docs/accuracy.md).

use crate::bus::Bus;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Registers {
    pub a: u8,
    pub f: u8, // Z N H C in bits 7..4
    pub b: u8,
    pub c: u8,
    pub d: u8,
    pub e: u8,
    pub h: u8,
    pub l: u8,
    pub sp: u16,
    pub pc: u16,
}

impl Registers {
    pub fn af(&self) -> u16 { ((self.a as u16) << 8) | (self.f & 0xF0) as u16 }
    pub fn bc(&self) -> u16 { ((self.b as u16) << 8) | self.c as u16 }
    pub fn de(&self) -> u16 { ((self.d as u16) << 8) | self.e as u16 }
    pub fn hl(&self) -> u16 { ((self.h as u16) << 8) | self.l as u16 }
    pub fn set_af(&mut self, v: u16) { self.a = (v >> 8) as u8; self.f = (v as u8) & 0xF0; }
    pub fn set_bc(&mut self, v: u16) { self.b = (v >> 8) as u8; self.c = v as u8; }
    pub fn set_de(&mut self, v: u16) { self.d = (v >> 8) as u8; self.e = v as u8; }
    pub fn set_hl(&mut self, v: u16) { self.h = (v >> 8) as u8; self.l = v as u8; }
    pub fn z(&self) -> bool { self.f & 0x80 != 0 }
    pub fn n(&self) -> bool { self.f & 0x40 != 0 }
    pub fn h_flag(&self) -> bool { self.f & 0x20 != 0 }
    pub fn carry(&self) -> bool { self.f & 0x10 != 0 }
}

pub struct Cpu {
    pub regs: Registers,
    pub ime: bool,
    ime_delay: u8, // EI takes effect after the following instruction
    pub halted: bool,
    halt_bug: bool,
}

impl Cpu {
    pub fn new(cgb: bool) -> Self {
        let mut regs = Registers {
            sp: 0xFFFE,
            pc: 0x0100,
            ..Default::default()
        };
        if cgb {
            regs.set_af(0x1180);
            regs.set_bc(0x0000);
            regs.set_de(0xFF56);
            regs.set_hl(0x000D);
        } else {
            regs.set_af(0x01B0);
            regs.set_bc(0x0013);
            regs.set_de(0x00D8);
            regs.set_hl(0x014D);
        }
        Self { regs, ime: false, ime_delay: 0, halted: false, halt_bug: false }
    }

    fn set_flags(&mut self, z: bool, n: bool, h: bool, c: bool) {
        self.regs.f = ((z as u8) << 7) | ((n as u8) << 6) | ((h as u8) << 5) | ((c as u8) << 4);
    }

    fn fetch(&mut self, bus: &Bus) -> u8 {
        let v = bus.read(self.regs.pc);
        if self.halt_bug {
            self.halt_bug = false; // PC does not advance: byte read twice
        } else {
            self.regs.pc = self.regs.pc.wrapping_add(1);
        }
        v
    }
    fn fetch16(&mut self, bus: &Bus) -> u16 {
        let lo = self.fetch(bus) as u16;
        let hi = self.fetch(bus) as u16;
        (hi << 8) | lo
    }
    fn push16(&mut self, bus: &mut Bus, v: u16) {
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        bus.write(self.regs.sp, (v >> 8) as u8);
        self.regs.sp = self.regs.sp.wrapping_sub(1);
        bus.write(self.regs.sp, v as u8);
    }
    fn pop16(&mut self, bus: &Bus) -> u16 {
        let lo = bus.read(self.regs.sp) as u16;
        self.regs.sp = self.regs.sp.wrapping_add(1);
        let hi = bus.read(self.regs.sp) as u16;
        self.regs.sp = self.regs.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    fn get_r(&self, bus: &Bus, i: u8) -> u8 {
        match i {
            0 => self.regs.b,
            1 => self.regs.c,
            2 => self.regs.d,
            3 => self.regs.e,
            4 => self.regs.h,
            5 => self.regs.l,
            6 => bus.read(self.regs.hl()),
            _ => self.regs.a,
        }
    }
    fn set_r(&mut self, bus: &mut Bus, i: u8, v: u8) {
        match i {
            0 => self.regs.b = v,
            1 => self.regs.c = v,
            2 => self.regs.d = v,
            3 => self.regs.e = v,
            4 => self.regs.h = v,
            5 => self.regs.l = v,
            6 => bus.write(self.regs.hl(), v),
            _ => self.regs.a = v,
        }
    }
    fn get_rp(&self, i: u8) -> u16 {
        match i {
            0 => self.regs.bc(),
            1 => self.regs.de(),
            2 => self.regs.hl(),
            _ => self.regs.sp,
        }
    }
    fn set_rp(&mut self, i: u8, v: u16) {
        match i {
            0 => self.regs.set_bc(v),
            1 => self.regs.set_de(v),
            2 => self.regs.set_hl(v),
            _ => self.regs.sp = v,
        }
    }
    fn get_rp2(&self, i: u8) -> u16 {
        match i {
            0 => self.regs.bc(),
            1 => self.regs.de(),
            2 => self.regs.hl(),
            _ => self.regs.af(),
        }
    }
    fn set_rp2(&mut self, i: u8, v: u16) {
        match i {
            0 => self.regs.set_bc(v),
            1 => self.regs.set_de(v),
            2 => self.regs.set_hl(v),
            _ => self.regs.set_af(v),
        }
    }
    fn condition(&self, i: u8) -> bool {
        match i {
            0 => !self.regs.z(),
            1 => self.regs.z(),
            2 => !self.regs.carry(),
            _ => self.regs.carry(),
        }
    }

    fn alu(&mut self, op: u8, val: u8) {
        let a = self.regs.a;
        match op {
            0 => { // ADD
                let r = a as u16 + val as u16;
                self.set_flags(r as u8 == 0, false, (a & 0xF) + (val & 0xF) > 0xF, r > 0xFF);
                self.regs.a = r as u8;
            }
            1 => { // ADC
                let c = self.regs.carry() as u16;
                let r = a as u16 + val as u16 + c;
                self.set_flags(r as u8 == 0, false,
                    (a & 0xF) as u16 + (val & 0xF) as u16 + c > 0xF, r > 0xFF);
                self.regs.a = r as u8;
            }
            2 => { // SUB
                let r = a.wrapping_sub(val);
                self.set_flags(r == 0, true, (a & 0xF) < (val & 0xF), a < val);
                self.regs.a = r;
            }
            3 => { // SBC
                let c = self.regs.carry() as u16;
                let r = a as i32 - val as i32 - c as i32;
                self.set_flags(r as u8 == 0, true,
                    (a & 0xF) as i32 - (val & 0xF) as i32 - (c as i32) < 0, r < 0);
                self.regs.a = r as u8;
            }
            4 => { self.regs.a = a & val; let z = self.regs.a == 0; self.set_flags(z, false, true, false); }
            5 => { self.regs.a = a ^ val; let z = self.regs.a == 0; self.set_flags(z, false, false, false); }
            6 => { self.regs.a = a | val; let z = self.regs.a == 0; self.set_flags(z, false, false, false); }
            _ => { // CP
                let r = a.wrapping_sub(val);
                self.set_flags(r == 0, true, (a & 0xF) < (val & 0xF), a < val);
            }
        }
    }

    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        let c = self.regs.carry();
        self.set_flags(r == 0, false, (v & 0xF) == 0xF, c);
        r
    }
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        let c = self.regs.carry();
        self.set_flags(r == 0, true, (v & 0xF) == 0, c);
        r
    }

    fn add_hl(&mut self, v: u16) {
        let hl = self.regs.hl();
        let r = hl as u32 + v as u32;
        let z = self.regs.z();
        self.set_flags(z, false, (hl & 0xFFF) + (v & 0xFFF) > 0xFFF, r > 0xFFFF);
        self.regs.set_hl(r as u16);
    }

    fn add_sp_e8(&mut self, e: i8) -> u16 {
        let sp = self.regs.sp;
        let eu = e as u16; // sign-extended via i8->i16->u16 path below
        let _ = eu;
        let r = sp.wrapping_add(e as i16 as u16);
        self.set_flags(false, false,
            (sp & 0xF) + ((e as u8) & 0xF) as u16 > 0xF,
            (sp & 0xFF) + (e as u8) as u16 > 0xFF);
        r
    }

    /// Execute one instruction (or service an interrupt / halt tick).
    /// Returns T-cycles consumed; caller ticks the bus.
    pub fn step(&mut self, bus: &mut Bus) -> u32 {
        let pending = bus.ie & bus.if_reg & 0x1F;
        if pending != 0 {
            self.halted = false;
            if self.ime {
                self.ime = false;
                self.ime_delay = 0;
                let bit = pending.trailing_zeros();
                bus.if_reg &= !(1 << bit);
                let pc = self.regs.pc;
                self.push16(bus, pc);
                self.regs.pc = 0x40 + (bit as u16) * 8;
                return 20;
            }
        }
        if self.halted {
            return 4;
        }
        if self.ime_delay > 0 {
            self.ime_delay -= 1;
            if self.ime_delay == 0 {
                self.ime = true;
            }
        }
        let op = self.fetch(bus);
        self.execute(bus, op)
    }

    fn execute(&mut self, bus: &mut Bus, op: u8) -> u32 {
        match op {
            0x00 => 4, // NOP
            0x10 => { // STOP
                let _ = self.fetch(bus);
                if bus.cgb && bus.speed_prepare {
                    bus.double_speed = !bus.double_speed;
                    bus.speed_prepare = false;
                } else if !bus.cgb {
                    self.halted = true;
                }
                4
            }
            0x76 => { // HALT
                let pending = bus.ie & bus.if_reg & 0x1F;
                if pending != 0 && !self.ime {
                    self.halt_bug = true;
                } else {
                    self.halted = true;
                }
                4
            }
            0xF3 => { self.ime = false; self.ime_delay = 0; 4 } // DI
            0xFB => { self.ime_delay = 2; 4 } // EI (after next instruction)
            0xCB => {
                let cb = self.fetch(bus);
                self.execute_cb(bus, cb)
            }
            // LD r,r' / HALT handled above
            0x40..=0x7F => {
                let dst = (op >> 3) & 7;
                let src = op & 7;
                let v = self.get_r(bus, src);
                self.set_r(bus, dst, v);
                if dst == 6 || src == 6 { 8 } else { 4 }
            }
            // ALU A,r
            0x80..=0xBF => {
                let src = op & 7;
                let v = self.get_r(bus, src);
                self.alu((op >> 3) & 7, v);
                if src == 6 { 8 } else { 4 }
            }
            // LD r,d8 / INC r / DEC r
            _ if op & 0xC7 == 0x06 => {
                let dst = (op >> 3) & 7;
                let v = self.fetch(bus);
                self.set_r(bus, dst, v);
                if dst == 6 { 12 } else { 8 }
            }
            _ if op & 0xC7 == 0x04 => {
                let dst = (op >> 3) & 7;
                let v = self.get_r(bus, dst);
                let r = self.inc8(v);
                self.set_r(bus, dst, r);
                if dst == 6 { 12 } else { 4 }
            }
            _ if op & 0xC7 == 0x05 => {
                let dst = (op >> 3) & 7;
                let v = self.get_r(bus, dst);
                let r = self.dec8(v);
                self.set_r(bus, dst, r);
                if dst == 6 { 12 } else { 4 }
            }
            // LD rp,d16 / INC rp / DEC rp / ADD HL,rp
            _ if op & 0xCF == 0x01 => {
                let v = self.fetch16(bus);
                self.set_rp((op >> 4) & 3, v);
                12
            }
            _ if op & 0xCF == 0x03 => {
                let i = (op >> 4) & 3;
                let v = self.get_rp(i).wrapping_add(1);
                self.set_rp(i, v);
                8
            }
            _ if op & 0xCF == 0x0B => {
                let i = (op >> 4) & 3;
                let v = self.get_rp(i).wrapping_sub(1);
                self.set_rp(i, v);
                8
            }
            _ if op & 0xCF == 0x09 => {
                let v = self.get_rp((op >> 4) & 3);
                self.add_hl(v);
                8
            }
            // JR cc,e8 / JR e8
            0x18 => {
                let e = self.fetch(bus) as i8;
                self.regs.pc = self.regs.pc.wrapping_add(e as i16 as u16);
                12
            }
            0x20 | 0x28 | 0x30 | 0x38 => {
                let e = self.fetch(bus) as i8;
                if self.condition((op >> 3) & 3) {
                    self.regs.pc = self.regs.pc.wrapping_add(e as i16 as u16);
                    12
                } else {
                    8
                }
            }
            // Indirect loads
            0x02 => { bus.write(self.regs.bc(), self.regs.a); 8 }
            0x12 => { bus.write(self.regs.de(), self.regs.a); 8 }
            0x0A => { self.regs.a = bus.read(self.regs.bc()); 8 }
            0x1A => { self.regs.a = bus.read(self.regs.de()); 8 }
            0x22 => { let hl = self.regs.hl(); bus.write(hl, self.regs.a); self.regs.set_hl(hl.wrapping_add(1)); 8 }
            0x2A => { let hl = self.regs.hl(); self.regs.a = bus.read(hl); self.regs.set_hl(hl.wrapping_add(1)); 8 }
            0x32 => { let hl = self.regs.hl(); bus.write(hl, self.regs.a); self.regs.set_hl(hl.wrapping_sub(1)); 8 }
            0x3A => { let hl = self.regs.hl(); self.regs.a = bus.read(hl); self.regs.set_hl(hl.wrapping_sub(1)); 8 }
            0x08 => {
                let addr = self.fetch16(bus);
                bus.write(addr, self.regs.sp as u8);
                bus.write(addr.wrapping_add(1), (self.regs.sp >> 8) as u8);
                20
            }
            // Accumulator / flag ops
            0x07 => { // RLCA
                let c = self.regs.a >> 7;
                self.regs.a = (self.regs.a << 1) | c;
                self.set_flags(false, false, false, c != 0);
                4
            }
            0x0F => { // RRCA
                let c = self.regs.a & 1;
                self.regs.a = (self.regs.a >> 1) | (c << 7);
                self.set_flags(false, false, false, c != 0);
                4
            }
            0x17 => { // RLA
                let c = self.regs.a >> 7;
                self.regs.a = (self.regs.a << 1) | self.regs.carry() as u8;
                self.set_flags(false, false, false, c != 0);
                4
            }
            0x1F => { // RRA
                let c = self.regs.a & 1;
                self.regs.a = (self.regs.a >> 1) | ((self.regs.carry() as u8) << 7);
                self.set_flags(false, false, false, c != 0);
                4
            }
            0x27 => { // DAA
                let mut a = self.regs.a;
                let mut carry = self.regs.carry();
                if !self.regs.n() {
                    if carry || a > 0x99 {
                        a = a.wrapping_add(0x60);
                        carry = true;
                    }
                    if self.regs.h_flag() || (a & 0x0F) > 0x09 {
                        a = a.wrapping_add(0x06);
                    }
                } else {
                    if carry {
                        a = a.wrapping_sub(0x60);
                    }
                    if self.regs.h_flag() {
                        a = a.wrapping_sub(0x06);
                    }
                }
                self.regs.a = a;
                self.set_flags(a == 0, self.regs.n(), false, carry);
                4
            }
            0x2F => { // CPL
                self.regs.a = !self.regs.a;
                let z = self.regs.z();
                let c = self.regs.carry();
                self.set_flags(z, true, true, c);
                4
            }
            0x37 => { // SCF
                let z = self.regs.z();
                self.set_flags(z, false, false, true);
                4
            }
            0x3F => { // CCF
                let z = self.regs.z();
                let c = self.regs.carry();
                self.set_flags(z, false, false, !c);
                4
            }
            // ALU A,d8
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.fetch(bus);
                self.alu((op >> 3) & 7, v);
                8
            }
            // RET cc / RET / RETI
            0xC0 | 0xC8 | 0xD0 | 0xD8 => {
                if self.condition((op >> 3) & 3) {
                    self.regs.pc = self.pop16(bus);
                    20
                } else {
                    8
                }
            }
            0xC9 => { self.regs.pc = self.pop16(bus); 16 }
            0xD9 => { self.regs.pc = self.pop16(bus); self.ime = true; 16 }
            // POP / PUSH
            _ if op & 0xCF == 0xC1 => {
                let v = self.pop16(bus);
                self.set_rp2((op >> 4) & 3, v);
                12
            }
            _ if op & 0xCF == 0xC5 => {
                let v = self.get_rp2((op >> 4) & 3);
                self.push16(bus, v);
                16
            }
            // JP cc / JP / JP HL / CALL cc / CALL
            0xC2 | 0xCA | 0xD2 | 0xDA => {
                let addr = self.fetch16(bus);
                if self.condition((op >> 3) & 3) {
                    self.regs.pc = addr;
                    16
                } else {
                    12
                }
            }
            0xC3 => { self.regs.pc = self.fetch16(bus); 16 }
            0xE9 => { self.regs.pc = self.regs.hl(); 4 }
            0xC4 | 0xCC | 0xD4 | 0xDC => {
                let addr = self.fetch16(bus);
                if self.condition((op >> 3) & 3) {
                    let pc = self.regs.pc;
                    self.push16(bus, pc);
                    self.regs.pc = addr;
                    24
                } else {
                    12
                }
            }
            0xCD => {
                let addr = self.fetch16(bus);
                let pc = self.regs.pc;
                self.push16(bus, pc);
                self.regs.pc = addr;
                24
            }
            // RST
            _ if op & 0xC7 == 0xC7 => {
                let pc = self.regs.pc;
                self.push16(bus, pc);
                self.regs.pc = (op & 0x38) as u16;
                16
            }
            // High-memory / absolute loads
            0xE0 => { let a = 0xFF00 + self.fetch(bus) as u16; bus.write(a, self.regs.a); 12 }
            0xF0 => { let a = 0xFF00 + self.fetch(bus) as u16; self.regs.a = bus.read(a); 12 }
            0xE2 => { bus.write(0xFF00 + self.regs.c as u16, self.regs.a); 8 }
            0xF2 => { self.regs.a = bus.read(0xFF00 + self.regs.c as u16); 8 }
            0xEA => { let a = self.fetch16(bus); bus.write(a, self.regs.a); 16 }
            0xFA => { let a = self.fetch16(bus); self.regs.a = bus.read(a); 16 }
            0xE8 => {
                let e = self.fetch(bus) as i8;
                self.regs.sp = self.add_sp_e8(e);
                16
            }
            0xF8 => {
                let e = self.fetch(bus) as i8;
                let r = self.add_sp_e8(e);
                self.regs.set_hl(r);
                12
            }
            0xF9 => { self.regs.sp = self.regs.hl(); 8 }
            // Invalid opcodes: treat as NOP (hardware locks up; staying alive
            // is friendlier and documented).
            0xD3 | 0xDB | 0xDD | 0xE3 | 0xE4 | 0xEB | 0xEC | 0xED | 0xF4 | 0xFC | 0xFD => 4,
            _ => 4,
        }
    }

    fn execute_cb(&mut self, bus: &mut Bus, op: u8) -> u32 {
        let idx = op & 7;
        let bit = (op >> 3) & 7;
        match op >> 6 {
            0 => {
                let v = self.get_r(bus, idx);
                let (r, carry) = match bit {
                    0 => ((v << 1) | (v >> 7), v >> 7 != 0),                    // RLC
                    1 => ((v >> 1) | (v << 7), v & 1 != 0),                     // RRC
                    2 => ((v << 1) | self.regs.carry() as u8, v >> 7 != 0),     // RL
                    3 => ((v >> 1) | ((self.regs.carry() as u8) << 7), v & 1 != 0), // RR
                    4 => (v << 1, v >> 7 != 0),                                 // SLA
                    5 => ((v >> 1) | (v & 0x80), v & 1 != 0),                   // SRA
                    6 => ((v << 4) | (v >> 4), false),                          // SWAP
                    _ => (v >> 1, v & 1 != 0),                                  // SRL
                };
                self.set_flags(r == 0, false, false, carry);
                self.set_r(bus, idx, r);
                if idx == 6 { 16 } else { 8 }
            }
            1 => { // BIT
                let v = self.get_r(bus, idx);
                let c = self.regs.carry();
                self.set_flags(v & (1 << bit) == 0, false, true, c);
                if idx == 6 { 12 } else { 8 }
            }
            2 => { // RES
                let v = self.get_r(bus, idx) & !(1 << bit);
                self.set_r(bus, idx, v);
                if idx == 6 { 16 } else { 8 }
            }
            _ => { // SET
                let v = self.get_r(bus, idx) | (1 << bit);
                self.set_r(bus, idx, v);
                if idx == 6 { 16 } else { 8 }
            }
        }
    }

    pub fn serialize(&self, out: &mut Vec<u8>) {
        let r = &self.regs;
        out.extend_from_slice(&[r.a, r.f, r.b, r.c, r.d, r.e, r.h, r.l]);
        out.extend_from_slice(&r.sp.to_le_bytes());
        out.extend_from_slice(&r.pc.to_le_bytes());
        out.push(self.ime as u8);
        out.push(self.ime_delay);
        out.push(self.halted as u8);
        out.push(self.halt_bug as u8);
    }
    pub fn deserialize(&mut self, r: &mut crate::Reader) -> Result<(), String> {
        let b = r.bytes(8)?;
        self.regs.a = b[0];
        self.regs.f = b[1] & 0xF0;
        self.regs.b = b[2];
        self.regs.c = b[3];
        self.regs.d = b[4];
        self.regs.e = b[5];
        self.regs.h = b[6];
        self.regs.l = b[7];
        self.regs.sp = r.u16()?;
        self.regs.pc = r.u16()?;
        self.ime = r.u8()? != 0;
        self.ime_delay = r.u8()?;
        self.halted = r.u8()? != 0;
        self.halt_bug = r.u8()? != 0;
        Ok(())
    }
}
