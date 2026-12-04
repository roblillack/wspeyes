//! wspeyes: speyes, the South Park eyes dockapp, as a Wayland iconlet.
//!
//! The window is declared an iconlet through xx-iconlet-v1, so the
//! compositor keeps it minimized and never shows it, and wspeyes draws its
//! icon with a surface of its own. The icon's eyes follow the pointer, which
//! Wayland only reports over a client's own surfaces: wspeyes learns where it
//! is anywhere from ext-image-copy-capture-v1 cursor sessions, one per
//! output, and where the icon is from xx-iconlet-v1.
//!
//! Where the compositor has xx-iconlet-v1, the icon's tooltip
//! has the dude say what he's known for, its menu picks another dude, and
//! the dude opens his mouth while the icon is selected.
//!
//! Without xx-iconlet-v1, wspeyes asks to be minimized after mapping and
//! whenever it gets activated, and sets a still icon through
//! xdg-toplevel-icon-v1.

mod face;

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use iconlets::protocol::{
    xx_icon_menu_v1, xx_icon_surface_v1, xx_iconic_toplevel_v1, xx_iconlet_manager_v1,
};
use iconlets::{Image, parse_color};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_output, delegate_pointer, delegate_registry, delegate_seat,
    delegate_shm, delegate_xdg_shell, delegate_xdg_window,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{
            EventLoop,
            timer::{TimeoutAction, Timer},
        },
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, Dispatch, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
        },
        protocols::{
            ext::{
                image_capture_source::v1::client::{
                    ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
                    ext_output_image_capture_source_manager_v1::{
                        self, ExtOutputImageCaptureSourceManagerV1,
                    },
                },
                image_copy_capture::v1::client::{
                    ext_image_copy_capture_cursor_session_v1::{
                        self, ExtImageCopyCaptureCursorSessionV1,
                    },
                    ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1},
                },
            },
            xdg::toplevel_icon::v1::client::{
                xdg_toplevel_icon_manager_v1::{self, XdgToplevelIconManagerV1},
                xdg_toplevel_icon_v1::{self, XdgToplevelIconV1},
            },
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{PointerEvent, PointerHandler},
    },
    shell::{
        WaylandSurface,
        xdg::{
            XdgShell,
            window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
        },
    },
    shm::{
        Shm, ShmHandler,
        slot::{Buffer, SlotPool},
    },
};

use face::{Doze, Faces, Pupils, SIZE};

const APP_ID: &str = "wspeyes";
/// speyes' default update interval.
const DEFAULT_INTERVAL: u64 = 125;
/// Pixel sizes of the still icon: the native one and twice that.
const STILL_ICON_SIZES: [i32; 2] = [SIZE as i32, 2 * SIZE as i32];
const WHITE: u32 = 0xFFFF_FFFF;

fn usage() -> ! {
    eprintln!("usage: {APP_ID} [-d display] [-f face] [-p color] [-t msec]");
    std::process::exit(1);
}

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("{APP_ID}: {msg}");
    std::process::exit(1);
}

struct Options {
    display: Option<String>,
    who: Option<usize>,
    pupil: u32,
    interval: Duration,
}

fn parse_args(faces: &Faces) -> Options {
    let mut options = Options {
        display: None,
        who: None,
        pupil: 0xFF00_0000,
        interval: Duration::from_millis(DEFAULT_INTERVAL),
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut chars = arg.chars();
        let (Some('-'), Some(opt)) = (chars.next(), chars.next()) else {
            usage();
        };
        let attached: String = chars.collect();
        let value = if attached.is_empty() {
            args.next().unwrap_or_else(|| usage())
        } else {
            attached
        };
        match opt {
            'd' => options.display = Some(value),
            'f' => options.who = Some(faces.find(&value).unwrap_or_else(|| usage())),
            'p' => options.pupil = parse_color(&value).unwrap_or_else(|| usage()),
            't' => match value.parse() {
                Ok(ms) if ms > 0 => options.interval = Duration::from_millis(ms),
                _ => usage(),
            },
            _ => usage(),
        }
    }
    options
}

/// A dude picked at random, as speyes does without `-f`.
fn random_dude(faces: &Faces) -> usize {
    use std::hash::{BuildHasher, RandomState};
    (RandomState::new().hash_one(std::process::id()) % faces.len() as u64) as usize
}

/// Writes premultiplied ARGB pixels into a `wl_shm` buffer.
fn write_argb(canvas: &mut [u8], pixels: &[u32]) {
    for (dst, &px) in canvas.as_chunks_mut::<4>().0.iter_mut().zip(pixels) {
        *dst = px.to_le_bytes();
    }
}

/// A face drawn `side` pixels wide, centered in a `width` x `height` buffer
/// on `background`, as premultiplied pixels.
fn render(face: &Image, width: u32, height: u32, background: u32) -> Vec<u32> {
    let side = width.min(height);
    let mut pixels = vec![background; (width * height) as usize];
    let face = face.premultiplied(side as usize, side as usize);
    let (x0, y0) = ((width - side) / 2, (height - side) / 2);
    for y in 0..side {
        for x in 0..side {
            let p = face[(y * side + x) as usize];
            let dst = &mut pixels[((y0 + y) * width + x0 + x) as usize];
            // Faces are opaque or transparent, apart from shrunk edges.
            let a = p >> 24;
            *dst = if a == 0xFF {
                p
            } else {
                let under = |shift: u32| (*dst >> shift & 0xFF) * (255 - a) / 255;
                p + (under(24) << 24 | under(16) << 16 | under(8) << 8 | under(0))
            };
        }
    }
    pixels
}

/// What a canvas shows: the dude, the eyelids, the pupils and whether the
/// mouth is open.
type Look = (usize, usize, Pupils, bool);

/// A surface the face is drawn on, redrawn at most once per frame callback.
struct Canvas {
    surface: wl_surface::WlSurface,
    pool: SlotPool,
    buffer: Option<Buffer>,
    /// Size in logical pixels; nothing is drawn while it is zero.
    width: u32,
    height: u32,
    scale: i32,
    background: u32,
    frame_pending: bool,
    /// What the last drawing showed.
    drawn: Option<(u32, u32, i32, Look)>,
}

impl Canvas {
    fn new(surface: wl_surface::WlSurface, shm: &Shm, background: u32) -> Canvas {
        Canvas {
            surface,
            pool: SlotPool::new(SIZE * SIZE * 4, shm)
                .unwrap_or_else(|e| die(format!("failed to create shm pool: {e}"))),
            buffer: None,
            width: 0,
            height: 0,
            scale: 1,
            background,
            frame_pending: false,
            drawn: None,
        }
    }

    /// Draws `look` unless that would show the same as last time or the
    /// compositor hasn't asked for the next frame yet. Returns whether it
    /// drew, which then needs a commit.
    fn draw(&mut self, qh: &QueueHandle<App>, faces: &Faces, look: Look, pupil: u32) -> bool {
        if self.width == 0 || self.height == 0 || self.frame_pending {
            return false;
        }
        let scale = self.scale.max(1);
        let (w, h) = (self.width * scale as u32, self.height * scale as u32);
        let key = (w, h, scale, look);
        if self.drawn == Some(key) {
            return false;
        }
        let (who, eyelid, pupils, mouth_open) = look;
        let face = faces.draw(who, eyelid, &pupils, pupil, mouth_open);
        let pixels = render(&face, w, h, self.background);

        let stride = w as i32 * 4;
        let pool = &mut self.pool;
        let new_buffer = |pool: &mut SlotPool| {
            pool.create_buffer(w as i32, h as i32, stride, wl_shm::Format::Argb8888)
                .unwrap_or_else(|e| die(format!("failed to create buffer: {e}")))
                .0
        };
        let buffer = match self.buffer.take() {
            Some(b) if b.height() == h as i32 && b.stride() == stride => b,
            _ => new_buffer(pool),
        };
        // The previous buffer may still be held by the compositor.
        let buffer = if buffer.canvas(pool).is_some() {
            buffer
        } else {
            new_buffer(pool)
        };
        write_argb(buffer.canvas(pool).unwrap(), &pixels);

        self.surface.set_buffer_scale(scale);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        self.surface.frame(qh, self.surface.clone());
        buffer
            .attach_to(&self.surface)
            .unwrap_or_else(|e| die(format!("buffer attach: {e}")));
        self.buffer = Some(buffer);
        self.frame_pending = true;
        self.drawn = Some(key);
        true
    }
}

/// A rectangle as x, y, width and height.
type Rect = (i32, i32, i32, i32);

/// The pointer as one output's cursor session reports it.
struct CursorSession {
    output: wl_output::WlOutput,
    source: ExtImageCaptureSourceV1,
    session: ExtImageCopyCaptureCursorSessionV1,
}

/// The iconlet's icon, through xx-iconlet-v1.
struct Icon {
    /// For the icon's menus.
    manager: xx_iconlet_manager_v1::XxIconletManagerV1,
    /// Destroyed only on exit, since that undoes the iconlet.
    iconic: xx_iconic_toplevel_v1::XxIconicToplevelV1,
    /// The icon surface's role object; kept for the role's lifetime.
    _role: xx_icon_surface_v1::XxIconSurfaceV1,
    canvas: Canvas,
    /// Where the icon is shown: its output and its rectangle on it.
    shown: Option<(Option<wl_output::WlOutput>, Rect)>,
    /// The icon is selected, and the dude has his mouth open.
    selected: bool,
}

struct App {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,
    shm: Shm,
    qh: QueueHandle<App>,
    exit: bool,

    faces: Faces,
    who: usize,
    pupil: u32,
    doze: Doze,

    window: Window,
    configured: bool,
    /// Without xx-iconlet-v1, the window shows the face, and asks to be
    /// minimized after mapping and whenever activated.
    fallback: Option<Canvas>,
    activated: bool,
    /// With xx-iconlet-v1, the window only has a transparent pixel.
    pixel: Option<Buffer>,

    pointer: Option<wl_pointer::WlPointer>,
    sources: Option<ExtOutputImageCaptureSourceManagerV1>,
    capture: Option<ExtImageCopyCaptureManagerV1>,
    cursors: Vec<CursorSession>,
    /// The output the pointer is on and where on it, in logical pixels.
    on_output: Option<(wl_output::WlOutput, (f64, f64))>,

    icon: Option<Icon>,
    toplevel_icon: Option<XdgToplevelIconManagerV1>,
    still_icon: Vec<Buffer>,
    still_icon_pool: Option<SlotPool>,
}

impl App {
    /// Where an output is in the compositor's global layout, and the ratio
    /// of its logical size to its size in buffer pixels as captured.
    fn output_geometry(&self, output: &wl_output::WlOutput) -> Option<((f64, f64), (f64, f64))> {
        let info = self.output_state.info(output)?;
        let mode = info.modes.iter().find(|m| m.current)?;
        let (mut pw, mut ph) = mode.dimensions;
        if matches!(
            info.transform,
            wl_output::Transform::_90
                | wl_output::Transform::_270
                | wl_output::Transform::Flipped90
                | wl_output::Transform::Flipped270
        ) {
            std::mem::swap(&mut pw, &mut ph);
        }
        let scale = info.scale_factor.max(1);
        let (lw, lh) = info.logical_size.unwrap_or((pw / scale, ph / scale));
        let (lx, ly) = info.logical_position.unwrap_or(info.location);
        Some((
            (lx as f64, ly as f64),
            (lw as f64 / pw as f64, lh as f64 / ph as f64),
        ))
    }

    /// Where the pointer is on the icon's face, in the face's 64x64 pixels,
    /// if we know where both are.
    fn target(&self) -> Option<(i32, i32)> {
        let icon = self.icon.as_ref()?;
        let (Some(output), (x, y, w, h)) = icon.shown.as_ref()? else {
            return None;
        };
        let ((ox, oy), _) = self.output_geometry(output)?;
        let (pointer_output, (px, py)) = self.on_output.as_ref()?;
        let ((pox, poy), _) = self.output_geometry(pointer_output)?;
        // The face is drawn as a square in the middle of the icon.
        let side = (*w).min(*h) as f64;
        if side <= 0.0 {
            return None;
        }
        let left = ox + *x as f64 + (*w as f64 - side) / 2.0;
        let top = oy + *y as f64 + (*h as f64 - side) / 2.0;
        let to_face = |v: f64| (v * SIZE as f64 / side).floor() as i32;
        Some((to_face(pox + px - left), to_face(poy + py - top)))
    }

    fn start_cursor_session(&mut self, output: &wl_output::WlOutput) {
        let (Some(sources), Some(capture), Some(pointer)) =
            (&self.sources, &self.capture, &self.pointer)
        else {
            return;
        };
        if self.cursors.iter().any(|c| &c.output == output) {
            return;
        }
        let source = sources.create_source(output, &self.qh, ());
        let session =
            capture.create_pointer_cursor_session(&source, pointer, &self.qh, output.clone());
        self.cursors.push(CursorSession {
            output: output.clone(),
            source,
            session,
        });
    }

    fn stop_cursor_session(&mut self, output: &wl_output::WlOutput) {
        self.cursors.retain(|c| {
            if &c.output != output {
                return true;
            }
            c.session.destroy();
            c.source.destroy();
            false
        });
        if self.on_output.as_ref().is_some_and(|(o, _)| o == output) {
            self.on_output = None;
        }
    }

    /// A timer tick: speyes' doze mode.
    fn tick(&mut self) {
        let target = self.target();
        self.doze.tick(target);
    }

    /// Shows what changed since the last round of events.
    fn draw(&mut self) {
        let eyelid = self.doze.eyelid;
        let selected = self.icon.as_ref().is_some_and(|i| i.selected);
        let look = (
            self.who,
            eyelid,
            self.faces.look(self.who, self.target()),
            selected,
        );
        if let Some(icon) = &mut self.icon
            && icon.canvas.draw(&self.qh, &self.faces, look, self.pupil)
        {
            icon.canvas.surface.commit();
        }
        if self.configured
            && let Some(canvas) = &mut self.fallback
        {
            let look = (self.who, eyelid, self.faces.look(self.who, None), false);
            if canvas.draw(&self.qh, &self.faces, look, self.pupil) {
                self.window.commit();
            }
        }
    }

    /// The user activated the icon: on to the next dude, as speyes does on
    /// a middle or right click.
    fn activate(&mut self) {
        self.switch_to((self.who + 1) % self.faces.len());
    }

    /// Shows dude `who`, wide awake.
    fn switch_to(&mut self, who: usize) {
        self.who = who;
        self.doze.wake();
        self.window.set_title(self.faces.name(self.who));
        self.set_still_icon();
        self.set_tooltip_and_menu();
        self.window.commit();
    }

    /// Lets the dude say his phrase as the icon's tooltip, and offers the
    /// dudes in its menu, him checked. Item ids are the dudes' indexes.
    fn set_tooltip_and_menu(&self) {
        let Some(icon) = &self.icon else {
            return;
        };
        icon.iconic
            .set_tooltip(self.faces.phrase(self.who).to_owned());
        let menu = icon.manager.create_menu(&self.qh, ());
        for who in 0..self.faces.len() {
            let state = if who == self.who {
                xx_icon_menu_v1::State::Checked
            } else {
                xx_icon_menu_v1::State::empty()
            };
            menu.add_item(
                who as u32,
                self.faces.name(who).to_owned(),
                xx_icon_menu_v1::Kind::Radio,
                state,
            );
        }
        icon.iconic.set_menu(Some(&menu));
        menu.destroy();
    }

    /// Sets an icon of the dude looking ahead, for compositors that show
    /// minimized windows' icons but don't let us draw them, and for until
    /// the icon surface has been drawn.
    fn set_still_icon(&mut self) {
        let Some(manager) = &self.toplevel_icon else {
            return;
        };
        let pool = self.still_icon_pool.get_or_insert_with(|| {
            SlotPool::new(4 * SIZE * SIZE * 4, &self.shm)
                .unwrap_or_else(|e| die(format!("failed to create shm pool: {e}")))
        });
        let face = self.faces.draw(
            self.who,
            0,
            &self.faces.look(self.who, None),
            self.pupil,
            false,
        );
        let icon = manager.create_icon(&self.qh, ());
        let old = std::mem::take(&mut self.still_icon);
        for size in STILL_ICON_SIZES {
            let (buffer, canvas) = pool
                .create_buffer(size, size, size * 4, wl_shm::Format::Argb8888)
                .unwrap_or_else(|e| die(format!("failed to create icon buffer: {e}")));
            write_argb(canvas, &render(&face, size as u32, size as u32, 0));
            icon.add_buffer(buffer.wl_buffer(), 1);
            // Icon buffers must stay unchanged and alive.
            self.still_icon.push(buffer);
        }
        // Takes effect on the next commit, which callers do.
        manager.set_icon(self.window.xdg_toplevel(), Some(&icon));
        icon.destroy();
        // Only now, so the new buffers can't have reused their memory.
        drop(old);
    }

    /// Gives the never shown window of an iconlet the buffer it needs.
    fn attach_pixel(&mut self) {
        if self.pixel.is_some() {
            return;
        }
        let mut pool = SlotPool::new(4, &self.shm)
            .unwrap_or_else(|e| die(format!("failed to create shm pool: {e}")));
        let (buffer, canvas) = pool
            .create_buffer(1, 1, 4, wl_shm::Format::Argb8888)
            .unwrap_or_else(|e| die(format!("failed to create buffer: {e}")));
        canvas.fill(0);
        buffer
            .attach_to(self.window.wl_surface())
            .unwrap_or_else(|e| die(format!("buffer attach: {e}")));
        self.pixel = Some(buffer);
    }
}

impl CompositorHandler for App {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        if let Some(icon) = self.icon.as_mut().filter(|i| &i.canvas.surface == surface) {
            icon.canvas.scale = new_factor;
        } else if let Some(canvas) = self.fallback.as_mut().filter(|c| &c.surface == surface) {
            canvas.scale = new_factor;
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(icon) = self.icon.as_mut().filter(|i| &i.canvas.surface == surface) {
            icon.canvas.frame_pending = false;
        } else if let Some(canvas) = self.fallback.as_mut().filter(|c| &c.surface == surface) {
            canvas.frame_pending = false;
        }
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, output: wl_output::WlOutput) {
        self.start_cursor_session(&output);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.stop_cursor_session(&output);
    }
}

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        // Cursor sessions follow a seat's pointer.
        if capability != Capability::Pointer || self.pointer.is_some() {
            return;
        }
        let Ok(pointer) = self.seat_state.get_pointer(qh, &seat) else {
            return;
        };
        self.pointer = Some(pointer);
        let outputs: Vec<_> = self.output_state.outputs().collect();
        for output in outputs {
            self.start_cursor_session(&output);
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability != Capability::Pointer {
            return;
        }
        for output in self
            .cursors
            .iter()
            .map(|c| c.output.clone())
            .collect::<Vec<_>>()
        {
            self.stop_cursor_session(&output);
        }
        if let Some(pointer) = self.pointer.take() {
            pointer.release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        _: &[PointerEvent],
    ) {
    }
}

impl WindowHandler for App {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &Window) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &Window,
        configure: WindowConfigure,
        _: u32,
    ) {
        let first = !self.configured;
        self.configured = true;
        if first {
            self.set_still_icon();
        }
        let Some(canvas) = &mut self.fallback else {
            self.attach_pixel();
            self.window.commit();
            return;
        };
        canvas.width = configure.new_size.0.map_or(SIZE as u32, |v| v.get());
        canvas.height = configure.new_size.1.map_or(SIZE as u32, |v| v.get());
        // A configure must be answered with a commit, so draw even if a frame
        // is still pending.
        canvas.frame_pending = false;
        canvas.drawn = None;
        self.draw();

        // Wayland has no initial iconic state, so ask right after mapping,
        // and whenever restoring the window activates it.
        let activated = configure.is_activated();
        if first || (activated && !self.activated) {
            self.window.set_minimized();
        }
        self.activated = activated;
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ExtOutputImageCaptureSourceManagerV1,
        _: ext_output_image_capture_source_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtImageCaptureSourceV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ExtImageCaptureSourceV1,
        _: ext_image_capture_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &ExtImageCopyCaptureManagerV1,
        _: ext_image_copy_capture_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, wl_output::WlOutput> for App {
    fn event(
        app: &mut Self,
        _: &ExtImageCopyCaptureCursorSessionV1,
        event: ext_image_copy_capture_cursor_session_v1::Event,
        output: &wl_output::WlOutput,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_image_copy_capture_cursor_session_v1::Event;
        match event {
            Event::Position { x, y } => {
                // Buffer pixels of the output's capture, made logical.
                if let Some((_, (rx, ry))) = app.output_geometry(output) {
                    app.on_output = Some((output.clone(), (x as f64 * rx, y as f64 * ry)));
                }
            }
            Event::Leave if app.on_output.as_ref().is_some_and(|(o, _)| o == output) => {
                app.on_output = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<XdgToplevelIconManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &XdgToplevelIconManagerV1,
        _: xdg_toplevel_icon_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgToplevelIconV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &XdgToplevelIconV1,
        _: xdg_toplevel_icon_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xx_iconlet_manager_v1::XxIconletManagerV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &xx_iconlet_manager_v1::XxIconletManagerV1,
        _: xx_iconlet_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xx_iconic_toplevel_v1::XxIconicToplevelV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &xx_iconic_toplevel_v1::XxIconicToplevelV1,
        event: xx_iconic_toplevel_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            xx_iconic_toplevel_v1::Event::IconGeometry {
                output,
                x,
                y,
                width,
                height,
            } => {
                if let Some(icon) = &mut app.icon {
                    icon.shown = Some((output, (x, y, width, height)));
                }
            }
            xx_iconic_toplevel_v1::Event::IconHidden => {
                if let Some(icon) = &mut app.icon {
                    icon.shown = None;
                }
            }
            xx_iconic_toplevel_v1::Event::Activate { .. } => app.activate(),
            xx_iconic_toplevel_v1::Event::Selected | xx_iconic_toplevel_v1::Event::Deselected => {
                if let Some(icon) = &mut app.icon {
                    icon.selected = matches!(event, xx_iconic_toplevel_v1::Event::Selected);
                }
                // Selecting him wakes him up, like moving the pointer does.
                app.doze.wake();
            }
            xx_iconic_toplevel_v1::Event::MenuAction { id, .. }
                if (id as usize) < app.faces.len() =>
            {
                app.switch_to(id as usize);
            }
            _ => {}
        }
    }
}

impl Dispatch<xx_icon_menu_v1::XxIconMenuV1, ()> for App {
    fn event(
        _: &mut Self,
        _: &xx_icon_menu_v1::XxIconMenuV1,
        _: xx_icon_menu_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<xx_icon_surface_v1::XxIconSurfaceV1, ()> for App {
    fn event(
        app: &mut Self,
        _: &xx_icon_surface_v1::XxIconSurfaceV1,
        event: xx_icon_surface_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(icon) = app.icon.as_mut() else {
            return;
        };
        if let xx_icon_surface_v1::Event::Configure { width, height } = event {
            icon.canvas.width = width.max(0) as u32;
            icon.canvas.height = height.max(0) as u32;
            // Draw the new size right away.
            icon.canvas.frame_pending = false;
            icon.canvas.drawn = None;
        }
    }
}

delegate_compositor!(App);
delegate_output!(App);
delegate_seat!(App);
delegate_pointer!(App);
delegate_shm!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
delegate_registry!(App);

fn connect(display: Option<&str>) -> Connection {
    let Some(display) = display else {
        return Connection::connect_to_env()
            .unwrap_or_else(|e| die(format!("can't connect to Wayland display: {e}")));
    };
    // Like Connection::connect_to_env(), but for this display.
    let path = Path::new(display);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .unwrap_or_else(|| die("XDG_RUNTIME_DIR is not set"));
        Path::new(&runtime_dir).join(path)
    };
    UnixStream::connect(&path)
        .map_err(|e| e.to_string())
        .and_then(|s| Connection::from_socket(s).map_err(|e| e.to_string()))
        .unwrap_or_else(|e| die(format!("can't connect to Wayland display {display}: {e}")))
}

fn main() {
    let faces = Faces::new();
    let options = parse_args(&faces);
    let who = options.who.unwrap_or_else(|| random_dude(&faces));
    let conn = connect(options.display.as_deref());
    let (globals, event_queue) = registry_queue_init::<App>(&conn).unwrap_or_else(|e| die(e));
    let qh = event_queue.handle();

    let compositor =
        CompositorState::bind(&globals, &qh).unwrap_or_else(|_| die("wl_compositor not available"));
    let xdg_shell =
        XdgShell::bind(&globals, &qh).unwrap_or_else(|_| die("xdg_wm_base not available"));
    let shm = Shm::bind(&globals, &qh).unwrap_or_else(|_| die("wl_shm not available"));
    let sources = globals
        .bind::<ExtOutputImageCaptureSourceManagerV1, _, _>(&qh, 1..=1, ())
        .ok();
    let capture = globals
        .bind::<ExtImageCopyCaptureManagerV1, _, _>(&qh, 1..=1, ())
        .ok();

    let surface = compositor.create_surface(&qh);
    let window = xdg_shell.create_window(surface, WindowDecorations::RequestServer, &qh);
    window.set_app_id(APP_ID);
    window.set_title(faces.name(who));

    // Declare the window an iconlet before its first commit, so that it is
    // never shown, and draw its icon.
    let icon = globals
        .bind::<xx_iconlet_manager_v1::XxIconletManagerV1, _, _>(&qh, 1..=1, ())
        .ok()
        .map(|manager| {
            let iconic = manager.get_iconic_toplevel(window.xdg_toplevel(), &qh, ());
            iconic.set_iconlet();
            let surface = compositor.create_surface(&qh);
            let role = iconic.get_icon_surface(&surface, &qh, ());
            Icon {
                manager,
                iconic,
                _role: role,
                canvas: Canvas::new(surface, &shm, 0),
                shown: None,
                selected: false,
            }
        });
    if icon.is_none() {
        eprintln!(
            "{APP_ID}: compositor lacks xx-iconlet-v1; \
             the icon can't follow the pointer"
        );
    } else if sources.is_none() || capture.is_none() {
        eprintln!(
            "{APP_ID}: compositor lacks ext-image-copy-capture-v1 output capture; \
             the eyes can't follow the pointer"
        );
    }
    let fallback = icon.is_none().then(|| {
        window.set_min_size(Some((SIZE as u32, SIZE as u32)));
        Canvas::new(window.wl_surface().clone(), &shm, WHITE)
    });

    let mut app = App {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        seat_state: SeatState::new(&globals, &qh),
        qh: qh.clone(),
        exit: false,
        faces,
        who,
        pupil: options.pupil,
        doze: Doze::default(),
        window,
        configured: false,
        fallback,
        activated: false,
        pixel: None,
        pointer: None,
        sources,
        capture,
        cursors: Vec::new(),
        on_output: None,
        icon,
        toplevel_icon: globals
            .bind::<XdgToplevelIconManagerV1, _, _>(&qh, 1..=1, ())
            .ok(),
        still_icon: Vec::new(),
        still_icon_pool: None,
        shm,
    };
    app.set_tooltip_and_menu();
    // Initial commit without a buffer; the compositor answers with a configure.
    app.window.commit();

    let mut event_loop: EventLoop<App> =
        EventLoop::try_new().unwrap_or_else(|e| die(format!("event loop: {e}")));
    let handle = event_loop.handle();
    WaylandSource::new(conn, event_queue)
        .insert(handle.clone())
        .unwrap_or_else(|e| die(format!("event loop: {e}")));
    let interval = options.interval;
    handle
        .insert_source(Timer::from_duration(interval), move |_, _, app| {
            app.tick();
            TimeoutAction::ToDuration(interval)
        })
        .unwrap_or_else(|e| die(format!("timer: {e}")));
    while !app.exit {
        event_loop
            .dispatch(None, &mut app)
            .unwrap_or_else(|e| die(format!("event loop: {e}")));
        app.draw();
    }
    if let Some(icon) = app.icon.take() {
        icon.iconic.destroy();
    }
}
