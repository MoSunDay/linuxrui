#pragma once

#define _GNU_SOURCE
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <wayland-client.h>
#include <xkbcommon/xkbcommon.h>

#include "proto/xdg-shell-client-protocol.h"
#include "proto/virtual-keyboard-v1-client.h"
#include "proto/input-method-v1-client.h"
#include "proto/text-input-v3-client.h"
#include "proto/text-input-v1-client.h"

typedef struct {
    struct wl_display *display;
    struct wl_registry *registry;
    struct wl_compositor *compositor;
    struct wl_shm *shm;
    struct wl_seat *seat;
    struct xdg_wm_base *wm_base;
    struct zwp_virtual_keyboard_manager_v1 *vkbd_mgr;
    struct zwp_input_method_v1 *im_v1;
    struct zwp_text_input_manager_v3 *ti3_mgr;
    struct zwp_text_input_manager_v1 *ti1_mgr;
    uint32_t seat_caps;
} wf_client_t;

typedef struct {
    struct wl_surface *surface;
    struct xdg_surface *xdg_surface;
    struct xdg_toplevel *toplevel;
    struct wl_buffer *buffer;
    bool configured;
} wf_window_t;

typedef struct {
    struct wl_keyboard *kbd;
    int keymap_count;
    uint32_t last_keymap_size;
    bool last_keymap_is_minimal;
    int enter_count;
    int leave_count;
    int key_count;
    uint32_t last_key;
    uint32_t last_state;
} wf_kbd_log_t;

static inline int make_memfd(const void *data, size_t size) {
    int fd = (int)syscall(SYS_memfd_create, "wf-verify", MFD_CLOEXEC);
    assert(fd >= 0);
    assert(ftruncate(fd, (off_t)size) == 0);
    if (data && size > 0) {
        ssize_t n = write(fd, data, size);
        assert(n == (ssize_t)size);
        lseek(fd, 0, SEEK_SET);
    }
    return fd;
}

static inline void wm_base_ping(void *data, struct xdg_wm_base *wm_base, uint32_t serial) {
    (void)data;
    xdg_wm_base_pong(wm_base, serial);
}

static const struct xdg_wm_base_listener g_wm_base_listener = {
    .ping = wm_base_ping,
};

static inline void seat_caps_cb(void *data, struct wl_seat *seat, uint32_t caps) {
    (void)seat;
    ((wf_client_t *)data)->seat_caps = caps;
}

static inline void seat_name_cb(void *data, struct wl_seat *seat, const char *name) {
    (void)data; (void)seat; (void)name;
}

static const struct wl_seat_listener g_seat_listener = {
    .capabilities = seat_caps_cb,
    .name = seat_name_cb,
};

static inline void registry_global_cb(void *data, struct wl_registry *reg,
                                      uint32_t name, const char *iface, uint32_t ver) {
    wf_client_t *c = (wf_client_t *)data;
    if (strcmp(iface, wl_compositor_interface.name) == 0) {
        c->compositor = wl_registry_bind(reg, name, &wl_compositor_interface, ver < 4 ? ver : 4);
    } else if (strcmp(iface, wl_shm_interface.name) == 0) {
        c->shm = wl_registry_bind(reg, name, &wl_shm_interface, 1);
    } else if (strcmp(iface, wl_seat_interface.name) == 0) {
        c->seat = wl_registry_bind(reg, name, &wl_seat_interface, ver < 7 ? ver : 7);
        wl_seat_add_listener(c->seat, &g_seat_listener, c);
    } else if (strcmp(iface, xdg_wm_base_interface.name) == 0) {
        c->wm_base = wl_registry_bind(reg, name, &xdg_wm_base_interface, 1);
        xdg_wm_base_add_listener(c->wm_base, &g_wm_base_listener, c);
    } else if (strcmp(iface, zwp_virtual_keyboard_manager_v1_interface.name) == 0) {
        c->vkbd_mgr = wl_registry_bind(reg, name, &zwp_virtual_keyboard_manager_v1_interface, 1);
    } else if (strcmp(iface, zwp_text_input_manager_v3_interface.name) == 0) {
        c->ti3_mgr = wl_registry_bind(reg, name, &zwp_text_input_manager_v3_interface, 1);
    } else if (strcmp(iface, zwp_text_input_manager_v1_interface.name) == 0) {
        c->ti1_mgr = wl_registry_bind(reg, name, &zwp_text_input_manager_v1_interface, 1);
    }
}

static inline void registry_global_remove_cb(void *data, struct wl_registry *reg, uint32_t name) {
    (void)data; (void)reg; (void)name;
}

static const struct wl_registry_listener g_registry_listener = {
    .global = registry_global_cb,
    .global_remove = registry_global_remove_cb,
};

static inline wf_client_t *connect_client(void) {
    wf_client_t *c = calloc(1, sizeof(*c));
    assert(c);
    c->display = wl_display_connect(NULL);
    assert(c->display);
    c->registry = wl_display_get_registry(c->display);
    wl_registry_add_listener(c->registry, &g_registry_listener, c);
    assert(wl_display_roundtrip(c->display) >= 0);
    assert(wl_display_roundtrip(c->display) >= 0);
    return c;
}

static inline void pump_clients(wf_client_t **clients, size_t count, int rounds) {
    for (int r = 0; r < rounds; ++r) {
        for (size_t i = 0; i < count; ++i) {
            if (clients[i] && clients[i]->display) {
                assert(wl_display_flush(clients[i]->display) >= 0);
            }
        }
        usleep(15000);
        for (size_t i = 0; i < count; ++i) {
            if (clients[i] && clients[i]->display) {
                assert(wl_display_roundtrip(clients[i]->display) >= 0);
            }
        }
    }
}

static inline void xdg_surface_configure_cb(void *data, struct xdg_surface *xs, uint32_t serial) {
    wf_window_t *w = (wf_window_t *)data;
    xdg_surface_ack_configure(xs, serial);
    w->configured = true;
}

static const struct xdg_surface_listener g_xdg_surface_listener = {
    .configure = xdg_surface_configure_cb,
};

static inline void toplevel_configure_cb(void *data, struct xdg_toplevel *tl,
                                         int32_t w, int32_t h, struct wl_array *states) {
    (void)data; (void)tl; (void)w; (void)h; (void)states;
}

static inline void toplevel_close_cb(void *data, struct xdg_toplevel *tl) {
    (void)data; (void)tl;
}

static const struct xdg_toplevel_listener g_toplevel_listener = {
    .configure = toplevel_configure_cb,
    .close = toplevel_close_cb,
};

static inline wf_window_t create_mapped_window(wf_client_t *c, const char *title) {
    wf_window_t w = {0};
    w.surface = wl_compositor_create_surface(c->compositor);
    w.xdg_surface = xdg_wm_base_get_xdg_surface(c->wm_base, w.surface);
    xdg_surface_add_listener(w.xdg_surface, &g_xdg_surface_listener, &w);
    w.toplevel = xdg_surface_get_toplevel(w.xdg_surface);
    xdg_toplevel_add_listener(w.toplevel, &g_toplevel_listener, &w);
    xdg_toplevel_set_title(w.toplevel, title);
    wl_surface_commit(w.surface);
    while (!w.configured) {
        assert(wl_display_roundtrip(c->display) >= 0);
    }
    int width = 128, height = 128, stride = width * 4;
    size_t sz = (size_t)(stride * height);
    int fd = make_memfd(NULL, sz);
    struct wl_shm_pool *pool = wl_shm_create_pool(c->shm, fd, (int32_t)sz);
    w.buffer = wl_shm_pool_create_buffer(pool, 0, width, height, stride, WL_SHM_FORMAT_XRGB8888);
    wl_shm_pool_destroy(pool);
    close(fd);
    wl_surface_attach(w.surface, w.buffer, 0, 0);
    wl_surface_damage(w.surface, 0, 0, width, height);
    wl_surface_commit(w.surface);
    assert(wl_display_roundtrip(c->display) >= 0);
    return w;
}

static inline void destroy_window(wf_client_t *c, wf_window_t *w) {
    if (w->toplevel) xdg_toplevel_destroy(w->toplevel);
    if (w->xdg_surface) xdg_surface_destroy(w->xdg_surface);
    if (w->surface) wl_surface_destroy(w->surface);
    if (w->buffer) wl_buffer_destroy(w->buffer);
    memset(w, 0, sizeof(*w));
    assert(wl_display_roundtrip(c->display) >= 0);
}

static inline void kbd_keymap_cb(void *data, struct wl_keyboard *kbd,
                                 uint32_t format, int32_t fd, uint32_t size) {
    (void)kbd;
    wf_kbd_log_t *log = (wf_kbd_log_t *)data;
    log->keymap_count++;
    log->last_keymap_size = size;
    log->last_keymap_is_minimal = false;
    if (format == WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1 && size > 0) {
        void *mem = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
        if (mem != MAP_FAILED) {
            if (size < 2000 && memmem(mem, size, "<V>", 3) != NULL &&
                memmem(mem, size, "<AC01>", 6) == NULL) {
                log->last_keymap_is_minimal = true;
            }
            munmap(mem, size);
        }
    }
    close(fd);
}

static inline void kbd_enter_cb(void *data, struct wl_keyboard *kbd, uint32_t serial,
                                struct wl_surface *surface, struct wl_array *keys) {
    (void)kbd; (void)serial; (void)surface; (void)keys;
    ((wf_kbd_log_t *)data)->enter_count++;
}

static inline void kbd_leave_cb(void *data, struct wl_keyboard *kbd, uint32_t serial,
                                struct wl_surface *surface) {
    (void)kbd; (void)serial; (void)surface;
    ((wf_kbd_log_t *)data)->leave_count++;
}

static inline void kbd_key_cb(void *data, struct wl_keyboard *kbd, uint32_t serial,
                              uint32_t time, uint32_t key, uint32_t state) {
    (void)kbd; (void)serial; (void)time;
    wf_kbd_log_t *log = (wf_kbd_log_t *)data;
    log->key_count++;
    log->last_key = key;
    log->last_state = state;
}

static inline void kbd_modifiers_cb(void *data, struct wl_keyboard *kbd, uint32_t serial,
                                    uint32_t dep, uint32_t lat, uint32_t loc, uint32_t grp) {
    (void)data; (void)kbd; (void)serial; (void)dep; (void)lat; (void)loc; (void)grp;
}

static inline void kbd_repeat_cb(void *data, struct wl_keyboard *kbd, int32_t rate, int32_t delay) {
    (void)data; (void)kbd; (void)rate; (void)delay;
}

static const struct wl_keyboard_listener g_kbd_listener = {
    .keymap = kbd_keymap_cb,
    .enter = kbd_enter_cb,
    .leave = kbd_leave_cb,
    .key = kbd_key_cb,
    .modifiers = kbd_modifiers_cb,
    .repeat_info = kbd_repeat_cb,
};

static inline void attach_kbd_log(wf_client_t *c, wf_kbd_log_t *log) {
    memset(log, 0, sizeof(*log));
    log->kbd = wl_seat_get_keyboard(c->seat);
    wl_keyboard_add_listener(log->kbd, &g_kbd_listener, log);
    assert(wl_display_roundtrip(c->display) >= 0);
}

static inline void upload_keymap_str(struct zwp_virtual_keyboard_v1 *vkbd, const char *str) {
    size_t sz = strlen(str) + 1;
    int fd = make_memfd(str, sz);
    zwp_virtual_keyboard_v1_keymap(vkbd, WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1, fd, (uint32_t)sz);
    close(fd);
}

static inline char *build_full_us_keymap(void) {
    struct xkb_context *ctx = xkb_context_new(XKB_CONTEXT_NO_FLAGS);
    assert(ctx);
    struct xkb_rule_names names = { .layout = "us" };
    struct xkb_keymap *km = xkb_keymap_new_from_names(ctx, &names, XKB_KEYMAP_COMPILE_NO_FLAGS);
    assert(km);
    char *str = xkb_keymap_get_as_string(km, XKB_KEYMAP_FORMAT_TEXT_V1);
    assert(str);
    xkb_keymap_unref(km);
    xkb_context_unref(ctx);
    return str;
}

static inline const char *minimal_paste_keymap(void) {
    return
        "xkb_keymap {\n"
        "xkb_keycodes \"minimal\" {\n"
        "  minimum = 8; maximum = 255;\n"
        "  <LCTL> = 37;\n"
        "  <LFSH> = 50;\n"
        "  <V> = 55;\n"
        "};\n"
        "xkb_types \"minimal\" { virtual_modifiers Alt; type \"ONE_LEVEL\" { modifiers = none; }; };\n"
        "xkb_compatibility \"minimal\" { interpret Any+AnyOf(all) { action= SetMods(modifiers=modMapMods); }; };\n"
        "xkb_symbols \"minimal\" {\n"
        "  key <LCTL> { [ Control_L ] };\n"
        "  key <LFSH> { [ Shift_L ] };\n"
        "  key <V> { [ v, V ] };\n"
        "  modifier_map Control { <LCTL> };\n"
        "  modifier_map Shift { <LFSH> };\n"
        "};\n"
        "};\n";
}
