//! The whole app without a window, for the tests in `tests/` (#34). Debug
//! builds only.
//!
//! It prints `{"ready":true,"http":"127.0.0.1:…"}`, then does what each line
//! of JSON on stdin says, replying with a line for each: `look` (what's on
//! screen), `shot` (the same as a picture), `click` a button by its label, `menu`
//! (right-click it), `type` text, `press` a key,
//! `run` one of the editor's commands by its id. It
//! ends when stdin does. Run it with a `HOME` of its own: it uses the
//! settings there.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use eframe::egui_wgpu::{self, wgpu};
use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId};
use egui::{Event, Modifiers, RawInput, Rect, ViewportId, pos2};
use serde_json::{Value, json};

use crate::app::AckyDevelop;

struct Headless {
    ctx: egui::Context,
    app: AckyDevelop,
    started: Instant,
    /// What's on screen, as a screen reader is told.
    nodes: Vec<(NodeId, Node)>,
    /// What a picture needs: the shapes, and textures since the last one.
    shapes: Vec<egui::epaint::ClippedShape>,
    textures: egui::TexturesDelta,
    painter: Option<Painter>,
}

/// Points, and pixels for each: a Retina window the app's usual size.
const SIZE: [f32; 2] = [1280.0, 840.0];
const SCALE: f32 = 2.0;

pub fn run(project: Option<PathBuf>) {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let app = AckyDevelop::without_menu(&ctx, project);
    let mut this = Headless {
        ctx,
        app,
        started: Instant::now(),
        nodes: Vec::new(),
        shapes: Vec::new(),
        textures: Default::default(),
        painter: None,
    };
    for _ in 0..3 {
        this.frame(Vec::new());
    }
    let http = this.app.mcp.http().and_then(Result::ok);
    say(&json!({"ready": true, "http": http.map(|at| at.to_string())}));
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                return;
            }
        }
    });
    loop {
        match lines.recv_timeout(Duration::from_millis(10)) {
            Ok(line) => {
                let reply = this.act(&line);
                say(&reply.unwrap_or_else(|e| json!({"error": e})));
            }
            Err(RecvTimeoutError::Timeout) => this.frame(Vec::new()),
            Err(RecvTimeoutError::Disconnected) => {
                this.textures.clear();
                return;
            }
        }
    }
}

fn say(line: &Value) {
    println!("{line}");
    let _ = std::io::stdout().flush();
}

impl Headless {
    fn act(&mut self, line: &str) -> Result<Value, String> {
        let ask: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let given = |name: &str| ask[name].as_str().ok_or(format!("{name} is needed"));
        match given("do")? {
            "look" => {
                self.frame(Vec::new());
                let text = |n: &Node| n.label().or(n.value()).map(str::to_owned);
                let shown: Vec<_> = self.nodes.iter().filter_map(|(_, n)| text(n)).collect();
                let buttons = self.nodes.iter().filter(|(_, n)| is_button(n));
                let buttons: Vec<_> = buttons.filter_map(|(_, n)| text(n)).collect();
                return Ok(json!({"text": shown, "buttons": buttons}));
            }
            "click" => {
                let label = given("label")?;
                let named = |n: &Node| n.label() == Some(label) || n.value() == Some(label);
                let found = self.nodes.iter().find(|(_, n)| is_button(n) && named(n));
                let (node, _) = found.ok_or(format!("There's no “{label}” button"))?;
                self.frame(vec![Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node: *node,
                    data: None,
                })]);
            }
            "menu" => {
                // Right-click a button, for its context menu (Float, on a
                // bottom panel tab). AccessKit has no such action, so it's
                // the pointer, at the middle of the button.
                // Or, given `code` and `column`, the code in the editor: the
                // line starting with `code`, that many characters in.
                let pos = if let Ok(code) = given("code") {
                    let column = ask["column"].as_f64().unwrap_or(0.0);
                    let run = self.nodes.iter().find(|(_, n)| {
                        n.role() == Role::TextRun && n.value().is_some_and(|v| v.starts_with(code))
                    });
                    let (_, node) = run.ok_or(format!("There's no line starting “{code}”"))?;
                    let b = node.bounds().ok_or("The line has no place on screen")?;
                    let p = node.character_positions().unwrap_or(&[0.0, 8.0]);
                    let cell = p
                        .windows(2)
                        .map(|w| w[1] - w[0])
                        .filter(|d| *d > 0.0)
                        .fold(f32::MAX, f32::min);
                    pos2(
                        (b.x0 + (column + 0.3) * f64::from(cell)) as f32,
                        ((b.y0 + b.y1) / 2.) as f32,
                    )
                } else {
                    let label = given("label")?;
                    let named = |n: &Node| n.label() == Some(label) || n.value() == Some(label);
                    let found = self.nodes.iter().find(|(_, n)| is_button(n) && named(n));
                    let (_, node) = found.ok_or(format!("There's no “{label}” button"))?;
                    let b = node
                        .bounds()
                        .ok_or(format!("“{label}” has no place on screen"))?;
                    pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32)
                };
                for pressed in [true, false] {
                    self.frame(vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Secondary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ]);
                }
            }
            "shot" => {
                self.frame(Vec::new());
                std::fs::write(given("to")?, self.shot()?).map_err(|e| e.to_string())?;
                return Ok(json!({"done": true}));
            }
            "run" => {
                let id = given("id")?;
                let command = crate::commands::by_id(id).ok_or(format!("No command {id}"))?;
                self.app.queue(command.cmd);
                self.frame(Vec::new());
            }
            "type" => self.frame(vec![Event::Text(given("text")?.to_owned())]),
            "press" => {
                let name = given("key")?;
                let key = crate::commands::egui_shortcut(name)
                    .map(|s| (s.logical_key, s.modifiers))
                    .or_else(|| Some((egui::Key::from_name(name)?, Modifiers::NONE)));
                let (key, modifiers) = key.ok_or(format!("There's no key called {name}"))?;
                for pressed in [true, false] {
                    self.frame(vec![Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    }]);
                }
            }
            "scroll" => {
                // The wheel over a button, `by` points down (for pictures
                // of a page's lower half).
                let label = given("label")?;
                let named = |n: &Node| n.label() == Some(label) || n.value() == Some(label);
                let found = self.nodes.iter().find(|(_, n)| is_button(n) && named(n));
                let (_, node) = found.ok_or(format!("There's no “{label}” button"))?;
                let b = node.bounds().ok_or("The button has no place on screen")?;
                let at = pos2(((b.x0 + b.x1) / 2.) as f32, ((b.y0 + b.y1) / 2.) as f32);
                let by = ask["by"].as_f64().unwrap_or(400.0) as f32;
                self.frame(vec![Event::PointerMoved(at)]);
                for _ in 0..8 {
                    self.frame(vec![Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -by / 8.0),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: Modifiers::NONE,
                    }]);
                }
            }
            other => return Err(format!("Can't {other}")),
        }
        // What that did shows a frame later.
        self.frame(Vec::new());
        Ok(json!({"done": true}))
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), SIZE.into())),
            time: Some(self.started.elapsed().as_secs_f64()),
            events,
            ..Default::default()
        };
        let window = input.viewports.entry(ViewportId::ROOT).or_default();
        window.focused = Some(true);
        window.native_pixels_per_point = Some(SCALE);
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.frame(ui));
        let update = out.platform_output.accesskit_update.as_ref();
        self.nodes = update.map(|u| u.nodes.clone()).unwrap_or_default();
        self.shapes = std::mem::take(&mut out.shapes);
        self.textures
            .append(std::mem::take(&mut out.textures_delta));
    }

    /// The last frame as a PNG.
    fn shot(&mut self) -> Result<Vec<u8>, String> {
        let painter = match &mut self.painter {
            Some(painter) => painter,
            none => none.insert(Painter::new()?),
        };
        let shapes = self.ctx.tessellate(self.shapes.clone(), SCALE);
        painter.paint(&shapes, &mut self.textures)
    }
}

/// Draws without a window.
struct Painter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Painter {
    fn new() -> Result<Self, String> {
        let wait = tokio::runtime::Builder::new_current_thread().build();
        let wait = wait.map_err(|e| e.to_string())?;
        let none = |e: &dyn std::fmt::Display| format!("No graphics here: {e}");
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = wait
            .block_on(instance.request_adapter(&Default::default()))
            .map_err(|e| none(&e))?;
        let (device, queue) = wait
            .block_on(adapter.request_device(&Default::default()))
            .map_err(|e| none(&e))?;
        Ok(Self {
            renderer: egui_wgpu::Renderer::new(&device, FORMAT, Default::default()),
            device,
            queue,
        })
    }

    fn paint(
        &mut self,
        shapes: &[egui::ClippedPrimitive],
        textures: &mut egui::TexturesDelta,
    ) -> Result<Vec<u8>, String> {
        let (device, queue) = (&self.device, &self.queue);
        for (id, deltas) in textures.set.drain() {
            for delta in deltas {
                self.renderer.update_texture(device, queue, id, &delta);
            }
        }
        let [width, height] = SIZE.map(|n| (n * SCALE) as u32);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: SCALE,
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        // Rows of 2560 × 4 bytes are a multiple of 256, as copying needs.
        let row = width * 4;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut commands =
            self.renderer
                .update_buffers(device, queue, &mut encoder, shapes, &screen);
        let view = target.create_view(&Default::default());
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            ..Default::default()
        });
        self.renderer
            .render(&mut pass.forget_lifetime(), shapes, &screen);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            target.size(),
        );
        commands.push(encoder.finish());
        queue.submit(commands);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        for id in textures.free.drain() {
            self.renderer.free_texture(&id);
        }
        let rgba = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| e.to_string())?
            .to_vec();
        eframe::icon_data::IconDataExt::to_png_bytes(&egui::IconData {
            rgba,
            width,
            height,
        })
    }
}

/// One that can be pressed now.
fn is_button(node: &Node) -> bool {
    node.role() == Role::Button && !node.is_disabled()
}
