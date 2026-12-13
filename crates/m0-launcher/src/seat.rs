//! Seat, keyboard (with full UTF-8 character input + IME), and pointer protocol handlers.

use slint::platform::{PointerEventButton, WindowEvent};
use slint::LogicalPosition;
use smithay_client_toolkit::seat::keyboard::{KeyboardHandler, Keysym};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::touch::TouchHandler;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use wayland_client::protocol::{wl_keyboard, wl_pointer, wl_seat, wl_surface, wl_touch};
use wayland_client::{Connection, QueueHandle};

use crate::backdrop::{self, PointerRouting};
use crate::wayland::App;

const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;
const BTN_MIDDLE: u32 = 274;

impl SeatHandler for App {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.bind_text_input_for_seat(&seat, qh);
    }

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            match self.seat_state.get_keyboard(qh, &seat, None) {
                Ok(keyboard) => {
                    self.keyboard = Some(keyboard);
                    self.seat = Some(seat.clone());
                    self.bind_text_input_for_seat(&seat, qh);
                }
                Err(err) => eprintln!("m0-launcher: seat has no usable keyboard ({err})"),
            }
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat_state.get_pointer(qh, &seat) {
                Ok(pointer) => {
                    self.pointer = Some(pointer);
                    if self.seat.is_none() {
                        self.seat = Some(seat.clone());
                    }
                }
                Err(err) => eprintln!("m0-launcher: seat has no usable pointer ({err})"),
            }
        }
        if capability == Capability::Touch && self.touch.is_none() {
            match self.seat_state.get_touch(qh, &seat) {
                Ok(touch) => {
                    self.touch = Some(touch);
                    if self.seat.is_none() {
                        self.seat = Some(seat);
                    }
                }
                Err(err) => eprintln!("m0-launcher: seat has no usable touch ({err})"),
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard {
            self.keyboard = None;
            self.keyboard_focus = false;
        }
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
        }
        if capability == Capability::Touch {
            self.active_touch = None;
            if let Some(touch) = self.touch.take() {
                touch.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
        self.seat = None;
    }
}

impl KeyboardHandler for App {
    fn enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        serial: u32,
        _raw: &[u32],
        _keysyms: &[Keysym],
    ) {
        self.keyboard_focus = true;
        self.focus_dirty = true;
        self.last_input_serial = Some(serial);
    }

    fn leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _surface: &wl_surface::WlSurface,
        _serial: u32,
    ) {
        self.keyboard_focus = false;
        self.focus_dirty = true;
    }

    fn press_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        serial: u32,
        event: smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
        self.last_input_serial = Some(serial);
        let raw_sym = u32::from(event.keysym);
        if let Some(action) = crate::keys::action_from_keysym(raw_sym) {
            self.key_queue.push(action);
            return;
        }
        // Tab cycles down through search results cleanly.
        if raw_sym == xkeysym::key::Tab {
            self.key_queue.push(crate::keys::KeyAction::Down);
            return;
        }
        if raw_sym == xkeysym::key::ISO_Left_Tab {
            self.key_queue.push(crate::keys::KeyAction::Up);
            return;
        }
        // Do not type characters when Ctrl/Alt/Super shortcut chords are held.
        if self.modifiers.ctrl || self.modifiers.alt || self.modifiers.logo {
            return;
        }
        // Forward real printable UTF-8 text from wl_keyboard to Slint's search box.
        if let Some(utf8) = event.utf8 {
            let printable: String = utf8.chars().filter(|c| !c.is_control()).collect();
            if !printable.is_empty() {
                self.text_queue.push(printable);
            }
        }
    }

    fn release_key(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        _event: smithay_client_toolkit::seat::keyboard::KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _keyboard: &wl_keyboard::WlKeyboard,
        _serial: u32,
        modifiers: smithay_client_toolkit::seat::keyboard::Modifiers,
        _layout: u32,
    ) {
        self.modifiers = modifiers;
    }
}

impl PointerHandler for App {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let is_press = matches!(event.kind, PointerEventKind::Press { .. });
            match backdrop::route_pointer_event(
                event.surface == self.surface,
                backdrop::is_backdrop_surface(self.backdrop.as_ref(), &event.surface),
                is_press,
            ) {
                PointerRouting::DismissOutside => {
                    self.session.ime.commit_preedit();
                    self.request_quit(0);
                    return;
                }
                PointerRouting::Ignore => continue,
                PointerRouting::Popup => {}
            }
            let pos = LogicalPosition::new(event.position.0 as f32, event.position.1 as f32);
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.pointer_events
                        .push(WindowEvent::PointerMoved { position: pos });
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_events.push(WindowEvent::PointerExited);
                }
                PointerEventKind::Press { button, serial, .. } => {
                    self.last_input_serial = Some(serial);
                    self.pointer_events.push(WindowEvent::PointerPressed {
                        position: pos,
                        button: map_button(button),
                    });
                }
                PointerEventKind::Release { button, .. } => {
                    self.pointer_events.push(WindowEvent::PointerReleased {
                        position: pos,
                        button: map_button(button),
                    });
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } => {
                    let dx = if horizontal.discrete != 0 {
                        -(horizontal.discrete as f32) * 32.0
                    } else {
                        -(horizontal.absolute as f32) * 2.5
                    };
                    let dy = if vertical.discrete != 0 {
                        -(vertical.discrete as f32) * 44.0
                    } else {
                        -(vertical.absolute as f32) * 2.5
                    };
                    if dx.abs() > 0.1 || dy.abs() > 0.1 {
                        self.pointer_events.push(WindowEvent::PointerScrolled {
                            position: pos,
                            delta_x: dx,
                            delta_y: dy,
                        });
                    }
                }
            }
        }
    }
}

fn map_button(button: u32) -> PointerEventButton {
    match button {
        BTN_LEFT => PointerEventButton::Left,
        BTN_RIGHT => PointerEventButton::Right,
        BTN_MIDDLE => PointerEventButton::Middle,
        _ => PointerEventButton::Other,
    }
}

impl TouchHandler for App {
    fn down(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        serial: u32,
        _time: u32,
        surface: wl_surface::WlSurface,
        id: i32,
        position: (f64, f64),
    ) {
        match backdrop::route_pointer_event(
            surface == self.surface,
            backdrop::is_backdrop_surface(self.backdrop.as_ref(), &surface),
            true,
        ) {
            PointerRouting::DismissOutside => {
                self.session.ime.commit_preedit();
                self.request_quit(0);
            }
            PointerRouting::Popup => {
                self.last_input_serial = Some(serial);
                let (x, y) = (position.0 as f32, position.1 as f32);
                self.active_touch = Some((id, x, y));
                let pos = LogicalPosition::new(x, y);
                self.pointer_events.push(WindowEvent::PointerPressed {
                    position: pos,
                    button: PointerEventButton::Left,
                });
            }
            PointerRouting::Ignore => {}
        }
    }

    fn up(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _serial: u32,
        _time: u32,
        id: i32,
    ) {
        if let Some((active_id, x, y)) = self.active_touch {
            if active_id == id {
                self.active_touch = None;
                self.pointer_events.push(WindowEvent::PointerReleased {
                    position: LogicalPosition::new(x, y),
                    button: PointerEventButton::Left,
                });
            }
        }
    }

    fn motion(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _time: u32,
        id: i32,
        position: (f64, f64),
    ) {
        if let Some((active_id, _, _)) = self.active_touch {
            if active_id == id {
                let (x, y) = (position.0 as f32, position.1 as f32);
                self.active_touch = Some((id, x, y));
                self.pointer_events.push(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(x, y),
                });
            }
        }
    }

    fn shape(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _id: i32,
        _major: f64,
        _minor: f64,
    ) {
    }

    fn orientation(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _id: i32,
        _orientation: f64,
    ) {
    }

    fn cancel(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _touch: &wl_touch::WlTouch) {
        self.active_touch = None;
        self.pointer_events.push(WindowEvent::PointerExited);
    }
}
