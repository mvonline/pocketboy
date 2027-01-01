//! Synthetic tests: every ROM here is assembled in code. No commercial or
//! third-party test ROMs are used or bundled.

use pocketboy_core::demo::demo_rom;
use pocketboy_core::{Buttons, GameBoy, RewindBuffer};

/// Build a 32 KiB ROM-only image with `code` at 0x0100 and a valid header.
fn rom_with_code(code: &[u8]) -> Vec<u8> {
    rom_custom(code, 0x00, 0x00, 0x00, 0x8000)
}

fn rom_custom(code: &[u8], cgb: u8, cart_type: u8, ram_size: u8, size: usize) -> Vec<u8> {
    let mut rom = vec![0u8; size];
    rom[0x100..0x100 + code.len()].copy_from_slice(code);
    rom[0x134..0x138].copy_from_slice(b"TEST");
    rom[0x143] = cgb;
    rom[0x147] = cart_type;
    rom[0x148] = match size {
        0x8000 => 0,
        0x10000 => 1,
        0x20000 => 2,
        0x40000 => 3,
        0x80000 => 4,
        _ => 5,
    };
    rom[0x149] = ram_size;
    rom
}

fn run_steps(gb: &mut GameBoy, n: usize) {
    for _ in 0..n {
        gb.step();
    }
}

#[test]
fn cpu_arithmetic_and_flags() {
    // LD A,0x3A; ADD 0xC6 -> 0x00, Z=1,H=1,C=1 ; LD B,A ; LD A,0x10; SUB 0x01 -> 0x0F,N=1,H=1
    let code = [0x3E, 0x3A, 0xC6, 0xC6, 0x47, 0x3E, 0x10, 0xD6, 0x01, 0x76];
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 5);
    let r = gb.registers();
    assert_eq!(r.b, 0x00);
    // After SUB: A=0x0F, flags N|H = 0x60
    assert_eq!(r.a, 0x0F);
    assert_eq!(r.f, 0x60);
}

#[test]
fn cpu_adc_sbc_carry_chain() {
    // SCF; LD A,0xFF; ADC 0x00 -> 0x00 C=1; SBC 0x00 -> 0xFF (0-0-1), N=1,H=1,C=1
    let code = [0x37, 0x3E, 0xFF, 0xCE, 0x00, 0xDE, 0x00, 0x76];
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 4);
    let r = gb.registers();
    assert_eq!(r.a, 0xFF);
    assert_eq!(r.f, 0x70); // N|H|C
}

#[test]
fn cpu_daa() {
    // LD A,0x15; ADD 0x27 (=0x3C); DAA -> 0x42
    let code = [0x3E, 0x15, 0xC6, 0x27, 0x27, 0x76];
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 3);
    assert_eq!(gb.registers().a, 0x42);
    assert!(!gb.registers().carry());
}

#[test]
fn cpu_cb_ops() {
    // LD B,0x81; RLC B -> 0x03 C=1; SWAP B -> 0x30; BIT 5,B -> Z=0; RES 5,B -> 0x10; SET 0,B -> 0x11; SRL B -> 0x08 C=1
    let code = [
        0x06, 0x81, 0xCB, 0x00, 0xCB, 0x30, 0xCB, 0x68, 0xCB, 0xA8, 0xCB, 0xC0, 0xCB, 0x38, 0x76,
    ];
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 3);
    assert_eq!(gb.registers().b, 0x30);
    run_steps(&mut gb, 1); // BIT 5
    assert!(!gb.registers().z());
    assert!(gb.registers().h_flag());
    run_steps(&mut gb, 3);
    assert_eq!(gb.registers().b, 0x08);
    assert!(gb.registers().carry());
}

#[test]
fn cpu_stack_call_ret_and_16bit() {
    // LD SP,0xFFFE; LD HL,0x1234; PUSH HL; LD HL,0; POP BC; CALL sub; HALT
    // sub: LD A,0x42; RET
    let mut code = vec![
        0x31, 0xFE, 0xFF, 0x21, 0x34, 0x12, 0xE5, 0x21, 0x00, 0x00, 0xC1, 0xCD, 0x0F, 0x01,
        0x76,
    ];
    code.extend_from_slice(&[0x3E, 0x42, 0xC9]); // at 0x010F
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 20);
    let r = gb.registers();
    assert_eq!(r.bc(), 0x1234);
    assert_eq!(r.a, 0x42);
    assert_eq!(r.sp, 0xFFFE);
}

#[test]
fn cpu_add_sp_e8_flags() {
    // LD SP,0xFFF8; ADD SP,-8 -> 0xFFF0, H=0? (0x8+0x8>0xF => H=1), C=1 (0xF8+0xF8>0xFF)
    let code = [0x31, 0xF8, 0xFF, 0xE8, 0xF8, 0x76];
    let mut gb = GameBoy::new(rom_with_code(&code)).unwrap();
    run_steps(&mut gb, 2);
    let r = gb.registers();
    assert_eq!(r.sp, 0xFFF0);
    assert_eq!(r.f, 0x30);
}

#[test]
fn interrupt_dispatch_and_ei_delay() {
    // Program: LD A,1; LDH (0xFF),A is IE via LD (0xFFFF),A; EI; NOP; HALT
    // VBlank handler at 0x40: LD A,0x77; LD (0xC000),A; RETI
    let mut rom = rom_with_code(&[]);
    rom[0x40..0x40 + 6].copy_from_slice(&[0x3E, 0x77, 0xEA, 0x00, 0xC0, 0xD9]);
    let code = [
        0x3E, 0x01, 0xEA, 0xFF, 0xFF, // LD A,1; LD (0xFFFF),A
        0xFB, 0x00, // EI; NOP
        0x76, // HALT (wakes on VBlank interrupt)
        0x18, 0xFD, // JR -3 -> HALT again
    ];
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    let mut gb = GameBoy::new(rom).unwrap();
    for _ in 0..3 {
        gb.run_frame();
    }
    assert_eq!(gb.read(0xC000), 0x77);
}

#[test]
fn timer_overflow_interrupt() {
    // TAC = enable + 262144 Hz (bit 3), TIMA=0xFE, TMA=0x42, IE=timer, EI, HALT loop.
    // Handler at 0x50 increments 0xC000.
    let mut rom = rom_with_code(&[]);
    rom[0x50..0x50 + 7].copy_from_slice(&[0xFA, 0x00, 0xC0, 0x3C, 0xEA, 0x00, 0xC0]);
    rom[0x57] = 0xD9; // RETI
    let code = [
        0x3E, 0xFE, 0xE0, 0x05, // TIMA=0xFE
        0x3E, 0x42, 0xE0, 0x06, // TMA=0x42
        0x3E, 0x05, 0xE0, 0x07, // TAC=0b101
        0x3E, 0x04, 0xEA, 0xFF, 0xFF, // IE=timer
        0xFB, 0x76, 0x18, 0xFD,
    ];
    rom[0x100..0x100 + code.len()].copy_from_slice(&code);
    let mut gb = GameBoy::new(rom).unwrap();
    gb.run_frame();
    assert!(gb.read(0xC000) > 10, "timer fired {} times", gb.read(0xC000));
    // TIMA reloads from TMA on overflow, so it is always >= 0x42 after start.
    assert!(gb.read(0xFF05) >= 0x42);
}

#[test]
fn mbc1_banking() {
    // 128 KiB MBC1+RAM+battery. Bank markers: byte at start of each 16K bank = bank no.
    let mut rom = rom_custom(&[0x76], 0, 0x03, 0x03, 0x20000);
    for bank in 0..8 {
        rom[bank * 0x4000] = bank as u8;
    }
    let mut gb = GameBoy::new(rom).unwrap();
    assert_eq!(gb.read(0x4000), 1);
    gb.write(0x2000, 5); // select bank 5
    assert_eq!(gb.read(0x4000), 5);
    gb.write(0x2000, 0); // bank 0 -> 1
    assert_eq!(gb.read(0x4000), 1);
    // RAM banking in mode 1
    gb.write(0x0000, 0x0A);
    gb.write(0x6000, 1);
    gb.write(0x4000, 2);
    gb.write(0xA000, 0xAB);
    gb.write(0x4000, 0);
    assert_eq!(gb.read(0xA000), 0x00);
    gb.write(0x4000, 2);
    assert_eq!(gb.read(0xA000), 0xAB);
    // Battery save roundtrip
    let sav = gb.save_ram();
    assert_eq!(sav.len(), 32 * 1024);
    let mut gb2 = GameBoy::new(rom_custom(&[0x76], 0, 0x03, 0x03, 0x20000)).unwrap();
    gb2.load_ram(&sav);
    gb2.write(0x0000, 0x0A);
    gb2.write(0x6000, 1);
    gb2.write(0x4000, 2);
    assert_eq!(gb2.read(0xA000), 0xAB);
}

#[test]
fn mbc3_rtc_and_ram() {
    let mut rom = rom_custom(&[0x76], 0, 0x10, 0x03, 0x80000);
    for bank in 0..32 {
        rom[bank * 0x4000] = bank as u8;
    }
    let mut gb = GameBoy::new(rom).unwrap();
    gb.write(0x2000, 17);
    assert_eq!(gb.read(0x4000), 17);
    gb.write(0x0000, 0x0A);
    // Set RTC seconds=30 via register select 0x08, latch, read back.
    gb.write(0x4000, 0x08);
    gb.write(0xA000, 30);
    gb.write(0x6000, 0);
    gb.write(0x6000, 1);
    assert_eq!(gb.read(0xA000), 30);
    // RAM bank 3
    gb.write(0x4000, 3);
    gb.write(0xA123, 0x5A);
    gb.write(0x4000, 0);
    assert_eq!(gb.read(0xA123), 0);
    gb.write(0x4000, 3);
    assert_eq!(gb.read(0xA123), 0x5A);
    // .sav includes 48-byte RTC trailer
    assert_eq!(gb.save_ram().len(), 32 * 1024 + 48);
}

#[test]
fn mbc5_banking_9bit() {
    let mut rom = rom_custom(&[0x76], 0, 0x1B, 0x03, 0x100000);
    for bank in 0..64 {
        rom[bank * 0x4000] = bank as u8;
    }
    let mut gb = GameBoy::new(rom).unwrap();
    gb.write(0x2000, 0); // MBC5 bank 0 is allowed in switchable area
    assert_eq!(gb.read(0x4000), 0);
    gb.write(0x2000, 63);
    assert_eq!(gb.read(0x4000), 63);
    gb.write(0x0000, 0x0A);
    gb.write(0x4000, 1);
    gb.write(0xA000, 0x11);
    gb.write(0x4000, 2);
    assert_eq!(gb.read(0xA000), 0);
}

#[test]
fn ppu_renders_synthetic_tiles() {
    let mut gb = GameBoy::new(demo_rom()).unwrap();
    for _ in 0..10 {
        gb.run_frame();
    }
    let fb = gb.framebuffer();
    // Count distinct colours and non-background pixels.
    let mut colors = std::collections::HashSet::new();
    let mut dark = 0usize;
    for px in fb.chunks_exact(4) {
        colors.insert([px[0], px[1], px[2]]);
        if px[0] < 0x60 {
            dark += 1;
        }
    }
    assert!(colors.len() >= 3, "only {} colours", colors.len());
    assert!(dark > 500, "only {dark} dark pixels (text/border missing?)");
    // Top-left corner is the checkerboard border (not blank white).
    assert_ne!(&fb[0..3], &[0xFF, 0xFF, 0xFF]);
}

#[test]
fn ppu_sprite_and_window() {
    // Hand-built scene via direct VRAM/OAM writes with LCD off, then run.
    let mut gb = GameBoy::new(rom_with_code(&[0x76])).unwrap();
    gb.write(0xFF40, 0x00); // LCD off
    // Tile 1: solid colour 3. Tile 2: solid colour 2.
    for i in 0..8 {
        gb.write(0x8010 + i * 2, 0xFF);
        gb.write(0x8010 + i * 2 + 1, 0xFF);
        gb.write(0x8020 + i * 2, 0x00);
        gb.write(0x8020 + i * 2 + 1, 0xFF);
    }
    // BG map all tile 0; window map (0x9C00) all tile 2.
    for i in 0..0x400 {
        gb.write(0x9800 + i, 0);
        gb.write(0x9C00 + i, 2);
    }
    // Sprite 0 at (x=16,y=16) tile 1.
    gb.write(0xFE00, 16 + 16);
    gb.write(0xFE01, 16 + 8);
    gb.write(0xFE02, 1);
    gb.write(0xFE03, 0);
    gb.write(0xFF47, 0xE4);
    gb.write(0xFF48, 0xE4);
    gb.write(0xFF4A, 100); // WY
    gb.write(0xFF4B, 7); // WX
    gb.write(0xFF40, 0xF3); // LCD on, window map 0x9C00, window+BG+sprites on
    for _ in 0..3 {
        gb.run_frame();
    }
    let fb = gb.framebuffer();
    let px = |x: usize, y: usize| &fb[(y * 160 + x) * 4..(y * 160 + x) * 4 + 3];
    // Sprite pixel dark (colour 3 shade), BG elsewhere light (colour 0).
    assert!(px(17, 17)[0] < 0x60, "sprite missing: {:?}", px(17, 17));
    assert!(px(80, 20)[0] > 0xC0, "bg not light: {:?}", px(80, 20));
    // Window area (y>=100) is colour 2 shade (mid-dark green).
    assert_eq!(px(80, 120), &[0x34, 0x68, 0x56]);
}

#[test]
fn joypad_input() {
    let mut gb = GameBoy::new(rom_with_code(&[0x76])).unwrap();
    gb.write(0xFF00, 0x10); // select buttons
    gb.set_buttons(Buttons { a: true, start: true, ..Default::default() });
    assert_eq!(gb.read(0xFF00) & 0x0F, 0b0110);
    gb.write(0xFF00, 0x20); // select d-pad
    gb.set_buttons(Buttons { right: true, ..Default::default() });
    assert_eq!(gb.read(0xFF00) & 0x0F, 0b1110);
}

#[test]
fn dma_copies_oam() {
    let mut gb = GameBoy::new(rom_with_code(&[0x76])).unwrap();
    for i in 0..0xA0u16 {
        gb.write(0xC000 + i, i as u8);
    }
    gb.write(0xFF46, 0xC0);
    run_steps(&mut gb, 300); // HALT ticks: DMA completes
    assert_eq!(gb.read(0xFE00), 0);
    assert_eq!(gb.read(0xFE9F), 0x9F);
}

#[test]
fn apu_produces_samples() {
    let mut gb = GameBoy::new(rom_with_code(&[0x76])).unwrap();
    // Square 1: duty 50%, volume 15, freq ~440Hz (reg 1750), trigger.
    gb.write(0xFF11, 0x80);
    gb.write(0xFF12, 0xF0);
    gb.write(0xFF13, (1750 & 0xFF) as u8);
    gb.write(0xFF14, 0x80 | (1750 >> 8) as u8);
    gb.write(0xFF24, 0x77);
    gb.write(0xFF25, 0x11);
    for _ in 0..10 {
        gb.run_frame();
    }
    let audio = gb.drain_audio();
    assert!(audio.len() > 10_000, "only {} samples", audio.len());
    let peak = audio.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.05, "silent audio, peak {peak}");
    assert!(gb.read(0xFF26) & 1 != 0, "channel 1 not reported active");
}

fn frame_hash(gb: &GameBoy) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in gb.framebuffer() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h ^ gb.total_cycles
}

#[test]
fn save_state_roundtrip_determinism() {
    let mut gb = GameBoy::new(demo_rom()).unwrap();
    for _ in 0..30 {
        gb.run_frame();
    }
    let state = gb.save_state();
    for _ in 0..20 {
        gb.run_frame();
    }
    let hash_a = frame_hash(&gb);
    gb.load_state(&state).unwrap();
    for _ in 0..20 {
        gb.run_frame();
    }
    assert_eq!(hash_a, frame_hash(&gb));
    // Wrong-ROM state is refused.
    let mut other = GameBoy::new(rom_with_code(&[0x76])).unwrap();
    assert!(other.load_state(&state).is_err());
}

#[test]
fn rewind_restores_earlier_frame() {
    let mut gb = GameBoy::new(demo_rom()).unwrap();
    let mut rewind = RewindBuffer::new(100, 5);
    let mut early_hash = 0;
    for frame in 0..60 {
        gb.run_frame();
        rewind.on_frame(&gb);
        if frame == 19 {
            early_hash = frame_hash(&gb);
        }
    }
    assert!(rewind.len() >= 10);
    // Rewind 8 steps of 5 frames = back to frame 20 snapshot.
    for _ in 0..8 {
        assert!(rewind.rewind_one(&mut gb));
    }
    assert_eq!(frame_hash(&gb), early_hash);
}

#[test]
fn cgb_palettes_and_banks() {
    let mut rom = rom_custom(&[0x76], 0xC0, 0x00, 0x00, 0x8000);
    rom[0x134..0x138].copy_from_slice(b"CGB!");
    let mut gb = GameBoy::new(rom).unwrap();
    assert!(gb.is_cgb());
    assert_eq!(gb.registers().a, 0x11);
    // VRAM bank switching
    gb.write(0xFF4F, 1);
    gb.write(0xFF40, 0x00);
    gb.write(0x8000, 0xAA);
    gb.write(0xFF4F, 0);
    assert_eq!(gb.read(0x8000), 0x00);
    gb.write(0xFF4F, 1);
    assert_eq!(gb.read(0x8000), 0xAA);
    // WRAM bank switching
    gb.write(0xFF70, 3);
    gb.write(0xD000, 0x33);
    gb.write(0xFF70, 1);
    assert_eq!(gb.read(0xD000), 0x00);
    gb.write(0xFF70, 3);
    assert_eq!(gb.read(0xD000), 0x33);
    // Double speed via KEY1 + STOP: program at 0x100 is HALT, drive manually.
    gb.write(0xFF4D, 1);
    assert_eq!(gb.read(0xFF4D) & 1, 1);
}

#[test]
fn demo_rom_header_valid() {
    let rom = demo_rom();
    assert_eq!(rom.len(), 0x8000);
    let mut chk: u8 = 0;
    for &b in &rom[0x134..0x14D] {
        chk = chk.wrapping_sub(b).wrapping_sub(1);
    }
    assert_eq!(chk, rom[0x14D]);
    // No third-party logo bytes are embedded.
    assert!(rom[0x104..0x134].iter().all(|&b| b == 0));
}
