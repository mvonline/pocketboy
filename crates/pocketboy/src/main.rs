//! pocketboy desktop shell: eframe/egui front-end for pocketboy-core.
//! Bring your own ROM files — none are included or downloaded.

use eframe::egui;
use pocketboy_core::{Buttons, GameBoy, RewindBuffer, HEIGHT, WIDTH};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const BUTTON_NAMES: [&str; 8] = ["Right", "Left", "Up", "Down", "A", "B", "Select", "Start"];

#[derive(Clone, Copy, PartialEq)]
enum Palette {
    Original,
    Grayscale,
    Amber,
    Inverted,
}
impl Palette {
    fn label(self) -> &'static str {
        match self {
            Palette::Original => "LCD green",
            Palette::Grayscale => "Grayscale",
            Palette::Amber => "Amber",
            Palette::Inverted => "Inverted",
        }
    }
    /// Remap the four DMG shades produced by the core; CGB colours pass
    /// through untouched (except Inverted).
    fn remap(self, px: [u8; 4]) -> [u8; 4] {
        const SHADES: [[u8; 3]; 4] = [
            [0xE0, 0xF8, 0xD0],
            [0x88, 0xC0, 0x70],
            [0x34, 0x68, 0x56],
            [0x08, 0x18, 0x20],
        ];
        if self == Palette::Inverted {
            return [255 - px[0], 255 - px[1], 255 - px[2], 255];
        }
        if self == Palette::Original {
            return px;
        }
        for (i, shade) in SHADES.iter().enumerate() {
            if px[..3] == shade[..] {
                let table: [[u8; 3]; 4] = match self {
                    Palette::Grayscale => [
                        [0xF8, 0xF8, 0xF8],
                        [0xA8, 0xA8, 0xA8],
                        [0x58, 0x58, 0x58],
                        [0x10, 0x10, 0x10],
                    ],
                    Palette::Amber => [
                        [0xFF, 0xE8, 0xB0],
                        [0xE0, 0xA8, 0x48],
                        [0x90, 0x58, 0x18],
                        [0x28, 0x14, 0x04],
                    ],
                    _ => SHADES,
                };
                let c = table[i];
                return [c[0], c[1], c[2], 255];
            }
        }
        px
    }
}

struct AudioOut {
    _stream: cpal::Stream,
    queue: Arc<Mutex<VecDeque<f32>>>,
    device_rate: u32,
}

fn start_audio() -> Option<AudioOut> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let config = device.default_output_config().ok()?;
    let device_rate = config.sample_rate().0;
    let channels = config.channels() as usize;
    let queue: Arc<Mutex<VecDeque<f32>>> = Arc::new(Mutex::new(VecDeque::new()));
    let q = queue.clone();
    let mut phase = 0.0f64;
    let step = 44_100.0 / device_rate as f64;
    let stream = device
        .build_output_stream(
            &config.into(),
            move |data: &mut [f32], _| {
                let mut q = q.lock().unwrap();
                for frame in data.chunks_mut(channels) {
                    // Simple nearest-neighbour resample from 44.1 kHz.
                    phase += step;
                    let mut sample = [0.0f32; 2];
                    while phase >= 1.0 {
                        phase -= 1.0;
                        sample[0] = q.pop_front().unwrap_or(0.0);
                        sample[1] = q.pop_front().unwrap_or(sample[0]);
                    }
                    for (i, out) in frame.iter_mut().enumerate() {
                        *out = sample[i.min(1)] * 0.8;
                    }
                }
            },
            |err| eprintln!("audio error: {err}"),
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some(AudioOut { _stream: stream, queue, device_rate })
}

struct App {
    gb: Option<GameBoy>,
    rom_path: Option<PathBuf>,
    rom_bytes: Option<Vec<u8>>,
    texture: Option<egui::TextureHandle>,
    paused: bool,
    palette: Palette,
    scale: u32, // 0 = auto integer fit
    run_ahead: u32,
    rewind: RewindBuffer,
    keys: [egui::Key; 8],
    rebinding: Option<usize>,
    slot: u32,
    recent: Vec<PathBuf>,
    status: String,
    fps: f32,
    fps_frames: u32,
    fps_since: Instant,
    last_tick: Instant,
    accumulator: f64,
    audio: Option<AudioOut>,
    last_sav_write: Instant,
}

fn config_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        PathBuf::from(x).join("pocketboy")
    } else if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(".config/pocketboy")
    } else {
        PathBuf::from(".pocketboy")
    }
}

impl App {
    fn new(args: &[String]) -> Self {
        let mut app = Self {
            gb: None,
            rom_path: None,
            rom_bytes: None,
            texture: None,
            paused: false,
            palette: Palette::Original,
            scale: 0,
            run_ahead: 0,
            rewind: RewindBuffer::new(720, 6), // ~72 s at 6-frame intervals
            keys: [
                egui::Key::ArrowRight,
                egui::Key::ArrowLeft,
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::X,
                egui::Key::Z,
                egui::Key::Tab,
                egui::Key::Enter,
            ],
            rebinding: None,
            slot: 1,
            recent: Vec::new(),
            status: "Open a ROM file, or try the built-in demo.".into(),
            fps: 0.0,
            fps_frames: 0,
            fps_since: Instant::now(),
            last_tick: Instant::now(),
            accumulator: 0.0,
            audio: start_audio(),
            last_sav_write: Instant::now(),
        };
        if let Ok(text) = std::fs::read_to_string(config_dir().join("recent.txt")) {
            app.recent = text.lines().map(PathBuf::from).filter(|p| p.exists()).collect();
        }
        if args.iter().any(|a| a == "--demo") {
            app.load_rom_bytes(pocketboy_core::demo::demo_rom(), None);
        } else if let Some(path) = args.iter().find(|a| !a.starts_with('-')) {
            app.open_path(PathBuf::from(path));
        }
        app
    }

    fn open_path(&mut self, path: PathBuf) {
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.load_rom_bytes(bytes, Some(path.clone()));
                self.recent.retain(|p| p != &path);
                self.recent.insert(0, path);
                self.recent.truncate(12);
                let dir = config_dir();
                let _ = std::fs::create_dir_all(&dir);
                let text: Vec<String> =
                    self.recent.iter().map(|p| p.display().to_string()).collect();
                let _ = std::fs::write(dir.join("recent.txt"), text.join("\n"));
            }
            Err(e) => self.status = format!("Could not read {}: {e}", path.display()),
        }
    }

    fn load_rom_bytes(&mut self, bytes: Vec<u8>, path: Option<PathBuf>) {
        self.flush_sav();
        match GameBoy::new(bytes.clone()) {
            Ok(mut gb) => {
                if let Some(p) = &path {
                    let sav = p.with_extension("sav");
                    if let Ok(data) = std::fs::read(&sav) {
                        gb.load_ram(&data);
                    }
                }
                self.status = format!(
                    "Running {} ({})",
                    if gb.title().is_empty() { "untitled" } else { gb.title() },
                    if gb.is_cgb() { "GBC" } else { "DMG" }
                );
                self.gb = Some(gb);
                self.rom_bytes = Some(bytes);
                self.rom_path = path;
                self.paused = false;
                self.rewind.clear();
                self.accumulator = 0.0;
            }
            Err(e) => self.status = format!("Could not load ROM: {e}"),
        }
    }

    fn flush_sav(&mut self) {
        if let (Some(gb), Some(path)) = (&self.gb, &self.rom_path) {
            if gb.has_battery() {
                let _ = std::fs::write(path.with_extension("sav"), gb.save_ram());
            }
        }
    }

    fn reset(&mut self) {
        if let Some(bytes) = self.rom_bytes.clone() {
            let path = self.rom_path.clone();
            self.load_rom_bytes(bytes, path);
        }
    }

    fn state_path(&self) -> Option<PathBuf> {
        self.rom_path
            .as_ref()
            .map(|p| p.with_extension(format!("pbstate{}", self.slot)))
    }

    fn save_state(&mut self) {
        if let (Some(gb), Some(path)) = (&self.gb, self.state_path()) {
            match std::fs::write(&path, gb.save_state()) {
                Ok(()) => self.status = format!("Saved state slot {}", self.slot),
                Err(e) => self.status = format!("Save failed: {e}"),
            }
        } else {
            self.status = "Save states need a ROM opened from a file.".into();
        }
    }

    fn load_state(&mut self) {
        let path = self.state_path();
        if let (Some(gb), Some(path)) = (&mut self.gb, path) {
            match std::fs::read(&path) {
                Ok(data) => match gb.load_state(&data) {
                    Ok(()) => {
                        self.status = format!("Loaded state slot {}", self.slot);
                        self.rewind.clear();
                    }
                    Err(e) => self.status = format!("Load failed: {e}"),
                },
                Err(_) => self.status = format!("No save in slot {}", self.slot),
            }
        }
    }

    fn current_buttons(&self, ctx: &egui::Context) -> Buttons {
        ctx.input(|i| Buttons {
            right: i.key_down(self.keys[0]),
            left: i.key_down(self.keys[1]),
            up: i.key_down(self.keys[2]),
            down: i.key_down(self.keys[3]),
            a: i.key_down(self.keys[4]),
            b: i.key_down(self.keys[5]),
            select: i.key_down(self.keys[6]),
            start: i.key_down(self.keys[7]),
        })
    }

    fn emulate(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        let elapsed = now.duration_since(self.last_tick).as_secs_f64();
        self.last_tick = now;
        if self.gb.is_none() || self.paused {
            return;
        }
        // Hold Backspace to rewind.
        if ctx.input(|i| i.key_down(egui::Key::Backspace)) {
            if let Some(gb) = &mut self.gb {
                self.rewind.rewind_one(gb);
            }
            self.status = format!("Rewinding… {:.0}s buffered", self.rewind.seconds());
            return;
        }
        self.accumulator += elapsed.min(0.25);
        let frame_time = 1.0 / pocketboy_core::FPS;
        let buttons = self.current_buttons(ctx);
        let mut ran = 0;
        while self.accumulator >= frame_time && ran < 4 {
            self.accumulator -= frame_time;
            ran += 1;
            if let Some(gb) = &mut self.gb {
                gb.set_buttons(buttons);
                gb.run_frame();
                self.rewind.on_frame(gb);
                let audio = gb.drain_audio();
                if let Some(out) = &self.audio {
                    let mut q = out.queue.lock().unwrap();
                    // Keep latency bounded (~0.25 s).
                    if q.len() < 44_100 / 2 {
                        q.extend(audio);
                    }
                }
            }
            self.fps_frames += 1;
        }
        if ran == 4 {
            self.accumulator = 0.0;
        }
        if self.fps_since.elapsed() >= Duration::from_secs(1) {
            self.fps = self.fps_frames as f32
                / self.fps_since.elapsed().as_secs_f32();
            self.fps_frames = 0;
            self.fps_since = Instant::now();
        }
        if self.last_sav_write.elapsed() >= Duration::from_secs(5) {
            self.last_sav_write = Instant::now();
            self.flush_sav();
        }
    }

    fn display_framebuffer(&mut self, ctx: &egui::Context) -> Vec<u8> {
        // Run-ahead: clone via save state, run extra frames, show that
        // frame, then restore. Cuts input latency by 1–2 frames.
        if self.run_ahead > 0 && !self.paused {
            let buttons = self.current_buttons(ctx);
            if let Some(gb) = &mut self.gb {
                let saved = gb.save_state();
                gb.set_buttons(buttons);
                for _ in 0..self.run_ahead {
                    gb.run_frame();
                }
                let fb = gb.framebuffer().to_vec();
                let _ = gb.drain_audio();
                let _ = gb.load_state(&saved);
                return fb;
            }
        }
        match &self.gb {
            Some(gb) => gb.framebuffer().to_vec(),
            None => vec![0xE0; WIDTH * HEIGHT * 4],
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Drag & drop ROMs.
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(path) = dropped.into_iter().next() {
            self.open_path(path);
        }
        // Rebinding capture.
        if let Some(idx) = self.rebinding {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key, pressed: true, .. } => Some(*key),
                    _ => None,
                })
            });
            if let Some(key) = pressed {
                if key != egui::Key::Escape {
                    self.keys[idx] = key;
                }
                self.rebinding = None;
            }
        }
        // Hotkeys.
        ctx.input(|i| {
            if i.key_pressed(egui::Key::P) {
                self.paused = !self.paused;
            }
            if i.key_pressed(egui::Key::F5) {
                self.save_state();
            }
            if i.key_pressed(egui::Key::F8) {
                self.load_state();
            }
        });

        self.emulate(ctx);

        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Open ROM…").clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Game Boy ROM", &["gb", "gbc"])
                        .pick_file()
                    {
                        self.open_path(path);
                    }
                }
                if ui.button("Demo").clicked() {
                    self.load_rom_bytes(pocketboy_core::demo::demo_rom(), None);
                }
                ui.separator();
                let pause_label = if self.paused { "Resume (P)" } else { "Pause (P)" };
                if ui.button(pause_label).clicked() {
                    self.paused = !self.paused;
                }
                if ui.button("Reset").clicked() {
                    self.reset();
                }
                ui.separator();
                ui.label("Slot:");
                for s in 1..=4 {
                    if ui.selectable_label(self.slot == s, s.to_string()).clicked() {
                        self.slot = s;
                    }
                }
                if ui.button("Save (F5)").clicked() {
                    self.save_state();
                }
                if ui.button("Load (F8)").clicked() {
                    self.load_state();
                }
                ui.separator();
                egui::ComboBox::from_id_salt("palette")
                    .selected_text(self.palette.label())
                    .show_ui(ui, |ui| {
                        for p in [
                            Palette::Original,
                            Palette::Grayscale,
                            Palette::Amber,
                            Palette::Inverted,
                        ] {
                            ui.selectable_value(&mut self.palette, p, p.label());
                        }
                    });
                egui::ComboBox::from_id_salt("scale")
                    .selected_text(if self.scale == 0 {
                        "Auto".to_string()
                    } else {
                        format!("{}×", self.scale)
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.scale, 0, "Auto (integer)");
                        for s in 1..=6 {
                            ui.selectable_value(&mut self.scale, s, format!("{s}×"));
                        }
                    });
                egui::ComboBox::from_id_salt("run_ahead")
                    .selected_text(format!("Run-ahead: {}", self.run_ahead))
                    .show_ui(ui, |ui| {
                        for n in 0..=2 {
                            ui.selectable_value(&mut self.run_ahead, n, format!("{n} frame(s)"));
                        }
                    });
                ui.separator();
                ui.label(format!("{:.0} FPS", self.fps));
            });
        });

        egui::SidePanel::left("library")
            .resizable(false)
            .default_width(210.0)
            .show(ctx, |ui| {
                ui.heading("Library");
                if self.recent.is_empty() {
                    ui.label("Recently opened ROMs appear here.\nDrag & drop a .gb/.gbc file anywhere.");
                }
                let mut open = None;
                for path in &self.recent {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if ui.button(name).clicked() {
                        open = Some(path.clone());
                    }
                }
                if let Some(path) = open {
                    self.open_path(path);
                }
                ui.separator();
                ui.heading("Controls");
                ui.label("Click a key to rebind it:");
                for i in 0..8 {
                    ui.horizontal(|ui| {
                        ui.label(format!("{:>6}", BUTTON_NAMES[i]));
                        let label = if self.rebinding == Some(i) {
                            "press a key…".to_string()
                        } else {
                            format!("{:?}", self.keys[i])
                        };
                        if ui.button(label).clicked() {
                            self.rebinding = Some(i);
                        }
                    });
                }
                ui.separator();
                ui.label("P pause · F5/F8 state\nHold Backspace to rewind");
                if self.audio.is_none() {
                    ui.label("⚠ No audio device found");
                } else if let Some(out) = &self.audio {
                    ui.label(format!("Audio {} Hz", out.device_rate));
                }
            });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.label(&self.status);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let fb = self.display_framebuffer(ctx);
            let mut rgba = Vec::with_capacity(WIDTH * HEIGHT * 4);
            for px in fb.chunks_exact(4) {
                rgba.extend_from_slice(&self.palette.remap([px[0], px[1], px[2], px[3]]));
            }
            let image = egui::ColorImage::from_rgba_unmultiplied([WIDTH, HEIGHT], &rgba);
            let texture = self.texture.get_or_insert_with(|| {
                ctx.load_texture("screen", image.clone(), egui::TextureOptions::NEAREST)
            });
            texture.set(image, egui::TextureOptions::NEAREST);
            let avail = ui.available_size();
            let auto = ((avail.x / WIDTH as f32).floor())
                .min((avail.y / HEIGHT as f32).floor())
                .max(1.0);
            let scale = if self.scale == 0 { auto } else { self.scale as f32 };
            let size = egui::vec2(WIDTH as f32 * scale, HEIGHT as f32 * scale);
            ui.centered_and_justified(|ui| {
                ui.add(egui::Image::new((texture.id(), size)));
            });
        });

        ctx.request_repaint();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_sav();
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1120.0, 740.0])
            .with_title("pocketboy"),
        ..Default::default()
    };
    eframe::run_native(
        "pocketboy",
        options,
        Box::new(|_cc| Ok(Box::new(App::new(&args)))),
    )
}
