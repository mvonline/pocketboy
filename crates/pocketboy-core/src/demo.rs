//! A tiny homebrew demo ROM generated programmatically at runtime.
//!
//! The program is hand-assembled here (original code, written for this
//! project) and draws a title screen with a bouncing sprite. It exists so
//! the emulator can be tried and screenshotted without any commercial ROM:
//! no ROM file is committed to the repository, this generator is the source.

fn glyph(c: char) -> [&'static str; 8] {
    match c {
        'A' => ["  ##    ", " #  #   ", "#    #  ", "######  ", "#    #  ", "#    #  ", "#    #  ", "        "],
        'B' => ["#####   ", "#    #  ", "#    #  ", "#####   ", "#    #  ", "#    #  ", "#####   ", "        "],
        'C' => ["  ####  ", " #    # ", "#       ", "#       ", "#       ", " #    # ", "  ####  ", "        "],
        'D' => ["####    ", "#   #   ", "#    #  ", "#    #  ", "#    #  ", "#   #   ", "####    ", "        "],
        'E' => ["######  ", "#       ", "#       ", "#####   ", "#       ", "#       ", "######  ", "        "],
        'G' => ["  ####  ", " #    # ", "#       ", "#  ###  ", "#    #  ", " #    # ", "  ### # ", "        "],
        'I' => ["  ###   ", "   #    ", "   #    ", "   #    ", "   #    ", "   #    ", "  ###   ", "        "],
        'K' => ["#    #  ", "#   #   ", "#  #    ", "###     ", "#  #    ", "#   #   ", "#    #  ", "        "],
        'M' => ["#    #  ", "##  ##  ", "# ## #  ", "#    #  ", "#    #  ", "#    #  ", "#    #  ", "        "],
        'N' => ["#    #  ", "##   #  ", "# #  #  ", "#  # #  ", "#   ##  ", "#    #  ", "#    #  ", "        "],
        'O' => ["  ####  ", " #    # ", "#    #  ", "#    #  ", "#    #  ", " #    # ", "  ####  ", "        "],
        'P' => ["#####   ", "#    #  ", "#    #  ", "#####   ", "#       ", "#       ", "#       ", "        "],
        'R' => ["#####   ", "#    #  ", "#    #  ", "#####   ", "#  #    ", "#   #   ", "#    #  ", "        "],
        'S' => ["  ####  ", " #    # ", "#       ", "  ###   ", "     #  ", "#    #  ", "  ####  ", "        "],
        'T' => ["######  ", "   #    ", "   #    ", "   #    ", "   #    ", "   #    ", "   #    ", "        "],
        'U' => ["#    #  ", "#    #  ", "#    #  ", "#    #  ", "#    #  ", "#    #  ", "  ####  ", "        "],
        'W' => ["#    #  ", "#    #  ", "#    #  ", "#    #  ", "# ## #  ", "##  ##  ", "#    #  ", "        "],
        'Y' => ["#    #  ", "#    #  ", " #  #   ", "  ##    ", "   #    ", "   #    ", "   #    ", "        "],
        '!' => ["   #    ", "   #    ", "   #    ", "   #    ", "   #    ", "        ", "   #    ", "        "],
        _ => ["        "; 8],
    }
}

const TEXT_CHARS: &str = " ABCDEFGIKMNOPRSTUWY!";

fn tile_index(c: char) -> u8 {
    // Tiles 0..2 are pattern tiles; glyphs start at 3.
    3 + TEXT_CHARS.find(c).unwrap_or(0) as u8
}

fn build_tiles() -> Vec<u8> {
    let mut tiles = Vec::new();
    // Tile 0: blank.
    tiles.extend_from_slice(&[0; 16]);
    // Tile 1: checkerboard of colours 1 and 2.
    for row in 0..8 {
        let (lo, hi) = if row % 2 == 0 { (0xAA, 0x55) } else { (0x55, 0xAA) };
        tiles.push(lo);
        tiles.push(hi);
    }
    // Tile 2: solid colour 3 with a colour-0 centre dot pattern (sprite/border).
    for row in 0..8 {
        let bits: u8 = match row {
            0 | 7 => 0xFF,
            1 | 6 => 0x81,
            3 | 4 => 0xBD,
            _ => 0x81,
        };
        tiles.push(bits);
        tiles.push(bits);
    }
    // Glyph tiles: colour 3 on colour 0.
    for c in TEXT_CHARS.chars() {
        for row in glyph(c) {
            let mut bits = 0u8;
            for (i, px) in row.chars().enumerate() {
                if px == '#' {
                    bits |= 0x80 >> i;
                }
            }
            tiles.push(bits);
            tiles.push(bits);
        }
    }
    tiles
}

fn build_tilemap() -> Vec<u8> {
    let mut map = vec![tile_index(' '); 32 * 32];
    // Checkerboard frame around the visible 20x18 area.
    for x in 0..20 {
        map[x] = 1;
        map[17 * 32 + x] = 1;
    }
    for y in 0..18 {
        map[y * 32] = 1;
        map[y * 32 + 19] = 1;
    }
    let mut put_text = |row: usize, text: &str| {
        let start = (20usize.saturating_sub(text.len())) / 2;
        for (i, c) in text.chars().enumerate() {
            map[row * 32 + start + i] = tile_index(c);
        }
    };
    put_text(4, "POCKETBOY");
    put_text(7, "BRING YOUR");
    put_text(8, "OWN ROM!");
    put_text(11, "DEMO SCREEN");
    put_text(13, "PRESS START");
    map
}

/// Assemble the demo ROM image (32 KiB, ROM-only cartridge).
pub fn demo_rom() -> Vec<u8> {
    let tiles = build_tiles();
    let tilemap = build_tilemap();
    let mut rom = vec![0u8; 0x8000];

    // Entry point at 0x0100: NOP; JP 0x0150. The logo area (0x0104..0x0134)
    // is left blank on purpose: no third-party logo is reproduced.
    rom[0x100] = 0x00;
    rom[0x101] = 0xC3;
    rom[0x102] = 0x50;
    rom[0x103] = 0x01;
    let title = b"POCKETBOY DEMO";
    rom[0x134..0x134 + title.len()].copy_from_slice(title);
    rom[0x143] = 0x00; // DMG
    rom[0x147] = 0x00; // ROM only
    rom[0x148] = 0x00; // 32 KiB
    rom[0x149] = 0x00; // no RAM

    // --- program at 0x0150, hand-assembled with label fixups ---
    let base = 0x150usize;
    let mut code: Vec<u8> = Vec::new();
    macro_rules! emit { ($b:expr) => { code.extend_from_slice($b) } }
    // DI; LD SP,0xFFFE
    emit!(&[0xF3, 0x31, 0xFE, 0xFF]);
    // XOR A; LDH (0x40),A   ; LCD off
    emit!(&[0xAF, 0xE0, 0x40]);
    // LD HL,0x8000; LD DE,tiles; LD BC,tiles.len; CALL copy
    let tiles_addr = 0x4000u16;
    emit!(&[0x21, 0x00, 0x80]);
    emit!(&[0x11, tiles_addr as u8, (tiles_addr >> 8) as u8]);
    emit!(&[0x01, tiles.len() as u8, (tiles.len() >> 8) as u8]);
    let call1 = code.len();
    emit!(&[0xCD, 0, 0]);
    // LD HL,0x9800; LD DE,map; LD BC,1024; CALL copy
    let map_addr = tiles_addr + tiles.len() as u16;
    emit!(&[0x21, 0x00, 0x98]);
    emit!(&[0x11, map_addr as u8, (map_addr >> 8) as u8]);
    emit!(&[0x01, 0x00, 0x04]);
    let call2 = code.len();
    emit!(&[0xCD, 0, 0]);
    // LD A,0xE4; LDH (0x47),A ; BGP identity palette
    emit!(&[0x3E, 0xE4, 0xE0, 0x47]);
    // LDH (0x48),A ; OBP0
    emit!(&[0xE0, 0x48]);
    // XOR A; LDH (0x42),A; LDH (0x43),A ; scroll 0,0
    emit!(&[0xAF, 0xE0, 0x42, 0xE0, 0x43]);
    // LD A,0x93; LDH (0x40),A ; LCD on, BG + sprites, unsigned tiles
    emit!(&[0x3E, 0x93, 0xE0, 0x40]);
    // XOR A; LD (0xC000),A ; frame counter = 0
    emit!(&[0xAF, 0xEA, 0x00, 0xC0]);

    // main loop:
    let main_loop = code.len();
    // wait_vblank: LDH A,(0x44); CP 144; JR C,wait_vblank
    let wait_vb = code.len();
    emit!(&[0xF0, 0x44, 0xFE, 144]);
    emit!(&[0x38, 0]); // JR C, rel (patched)
    code[wait_vb + 5] = (wait_vb as i32 - (wait_vb as i32 + 6)) as i8 as u8;
    // LD A,(0xC000); INC A; LD (0xC000),A
    emit!(&[0xFA, 0x00, 0xC0, 0x3C, 0xEA, 0x00, 0xC0]);
    // Sprite Y = 80 + (counter & 0x1F): AND 0x1F; ADD 80; LD (0xFE00),A
    emit!(&[0xE6, 0x1F, 0xC6, 80, 0xEA, 0x00, 0xFE]);
    // Sprite X = 24 + counter (wraps): LD A,(0xC000); ADD 24; LD (0xFE01),A
    emit!(&[0xFA, 0x00, 0xC0, 0xC6, 24, 0xEA, 0x01, 0xFE]);
    // Sprite tile = 2, attr = 0
    emit!(&[0x3E, 0x02, 0xEA, 0x02, 0xFE]);
    emit!(&[0xAF, 0xEA, 0x03, 0xFE]);
    // wait_not_vblank: LDH A,(0x44); CP 144; JR NC,wait_not_vblank
    let wait_nvb = code.len();
    emit!(&[0xF0, 0x44, 0xFE, 144]);
    emit!(&[0x30, 0]);
    code[wait_nvb + 5] = (wait_nvb as i32 - (wait_nvb as i32 + 6)) as i8 as u8;
    // JR main_loop
    emit!(&[0x18, 0]);
    let jr_pos = code.len() - 1;
    code[jr_pos] = (main_loop as i32 - (jr_pos as i32 + 1)) as i8 as u8;

    // copy: LD A,(DE); LD (HL+),A; INC DE; DEC BC; LD A,B; OR C; JR NZ,copy; RET
    let copy_label = code.len();
    emit!(&[0x1A, 0x22, 0x13, 0x0B, 0x78, 0xB1]);
    emit!(&[0x20, 0]);
    let jr_pos = code.len() - 1;
    code[jr_pos] = (copy_label as i32 - (jr_pos as i32 + 1)) as i8 as u8;
    emit!(&[0xC9]);

    let copy_addr = (base + copy_label) as u16;
    for call in [call1, call2] {
        code[call + 1] = copy_addr as u8;
        code[call + 2] = (copy_addr >> 8) as u8;
    }
    rom[base..base + code.len()].copy_from_slice(&code);
    rom[tiles_addr as usize..tiles_addr as usize + tiles.len()].copy_from_slice(&tiles);
    rom[map_addr as usize..map_addr as usize + tilemap.len()].copy_from_slice(&tilemap);

    // Header checksum (0x014D) and global checksum (0x014E).
    let mut chk: u8 = 0;
    for &b in &rom[0x134..0x14D] {
        chk = chk.wrapping_sub(b).wrapping_sub(1);
    }
    rom[0x14D] = chk;
    let sum: u16 = rom
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 0x14E && *i != 0x14F)
        .map(|(_, &b)| b as u16)
        .sum();
    rom[0x14E] = (sum >> 8) as u8;
    rom[0x14F] = sum as u8;
    rom
}
