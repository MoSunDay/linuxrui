#include "wl_helpers.h"

typedef struct {
    wf_client_t *base;
    struct zwp_input_method_v1 *im;
    struct zwp_input_method_context_v1 *ctx;
    wf_kbd_log_t grab_kbd;
    int activate_count;
    int deactivate_count;
    int commit_state_count;
} im_state_t;

typedef struct {
    struct zwp_text_input_v3 *ti;
    int enter_count;
    int leave_count;
    char last_commit[128];
    int done_count;
} ti3_state_t;

typedef struct {
    struct zwp_text_input_v1 *ti;
    char last_commit[128];
} ti1_state_t;

static void im_ctx_surrounding(void *d, struct zwp_input_method_context_v1 *c,
                               const char *t, uint32_t cur, uint32_t anc) {
    (void)d; (void)c; (void)t; (void)cur; (void)anc;
}
static void im_ctx_reset(void *d, struct zwp_input_method_context_v1 *c) { (void)d; (void)c; }
static void im_ctx_content_type(void *d, struct zwp_input_method_context_v1 *c, uint32_t h, uint32_t p) {
    (void)d; (void)c; (void)h; (void)p;
}
static void im_ctx_invoke(void *d, struct zwp_input_method_context_v1 *c, uint32_t b, uint32_t i) {
    (void)d; (void)c; (void)b; (void)i;
}
static void im_ctx_commit_state(void *d, struct zwp_input_method_context_v1 *c, uint32_t serial) {
    (void)c; (void)serial;
    ((im_state_t *)d)->commit_state_count++;
}
static void im_ctx_lang(void *d, struct zwp_input_method_context_v1 *c, const char *l) {
    (void)d; (void)c; (void)l;
}

static const struct zwp_input_method_context_v1_listener g_im_ctx_listener = {
    .surrounding_text = im_ctx_surrounding,
    .reset = im_ctx_reset,
    .content_type = im_ctx_content_type,
    .invoke_action = im_ctx_invoke,
    .commit_state = im_ctx_commit_state,
    .preferred_language = im_ctx_lang,
};

static void im_activate_cb(void *data, struct zwp_input_method_v1 *im,
                           struct zwp_input_method_context_v1 *ctx) {
    (void)im;
    im_state_t *s = (im_state_t *)data;
    s->activate_count++;
    s->ctx = ctx;
    zwp_input_method_context_v1_add_listener(ctx, &g_im_ctx_listener, s);
    memset(&s->grab_kbd, 0, sizeof(s->grab_kbd));
    s->grab_kbd.kbd = zwp_input_method_context_v1_grab_keyboard(ctx);
    wl_keyboard_add_listener(s->grab_kbd.kbd, &g_kbd_listener, &s->grab_kbd);
}

static void im_deactivate_cb(void *data, struct zwp_input_method_v1 *im,
                             struct zwp_input_method_context_v1 *ctx) {
    (void)im;
    im_state_t *s = (im_state_t *)data;
    s->deactivate_count++;
    if (s->grab_kbd.kbd) {
        wl_keyboard_destroy(s->grab_kbd.kbd);
        s->grab_kbd.kbd = NULL;
    }
    zwp_input_method_context_v1_destroy(ctx);
    if (s->ctx == ctx) {
        s->ctx = NULL;
    }
}

static const struct zwp_input_method_v1_listener g_im_listener = {
    .activate = im_activate_cb,
    .deactivate = im_deactivate_cb,
};

static void im_reg_global(void *data, struct wl_registry *reg,
                          uint32_t name, const char *iface, uint32_t ver) {
    im_state_t *s = (im_state_t *)data;
    if (strcmp(iface, zwp_input_method_v1_interface.name) == 0) {
        s->im = wl_registry_bind(reg, name, &zwp_input_method_v1_interface, 1);
        zwp_input_method_v1_add_listener(s->im, &g_im_listener, s);
    } else {
        registry_global_cb(s->base, reg, name, iface, ver);
    }
}

static const struct wl_registry_listener g_im_reg_listener = {
    .global = im_reg_global,
    .global_remove = registry_global_remove_cb,
};

static void ti3_enter(void *d, struct zwp_text_input_v3 *t, struct wl_surface *s) {
    (void)t; (void)s;
    ((ti3_state_t *)d)->enter_count++;
}
static void ti3_leave(void *d, struct zwp_text_input_v3 *t, struct wl_surface *s) {
    (void)t; (void)s;
    ((ti3_state_t *)d)->leave_count++;
}
static void ti3_preedit(void *d, struct zwp_text_input_v3 *t, const char *txt, int32_t b, int32_t e) {
    (void)d; (void)t; (void)txt; (void)b; (void)e;
}
static void ti3_commit_str(void *d, struct zwp_text_input_v3 *t, const char *txt) {
    (void)t;
    ti3_state_t *s = (ti3_state_t *)d;
    snprintf(s->last_commit, sizeof(s->last_commit), "%s", txt ? txt : "");
}
static void ti3_del(void *d, struct zwp_text_input_v3 *t, uint32_t b, uint32_t a) {
    (void)d; (void)t; (void)b; (void)a;
}
static void ti3_done(void *d, struct zwp_text_input_v3 *t, uint32_t serial) {
    (void)t; (void)serial;
    ((ti3_state_t *)d)->done_count++;
}

static const struct zwp_text_input_v3_listener g_ti3_listener = {
    .enter = ti3_enter,
    .leave = ti3_leave,
    .preedit_string = ti3_preedit,
    .commit_string = ti3_commit_str,
    .delete_surrounding_text = ti3_del,
    .done = ti3_done,
};

static void ti1_enter(void *d, struct zwp_text_input_v1 *t, struct wl_surface *s) { (void)d; (void)t; (void)s; }
static void ti1_leave(void *d, struct zwp_text_input_v1 *t) { (void)d; (void)t; }
static void ti1_modmap(void *d, struct zwp_text_input_v1 *t, struct wl_array *m) { (void)d; (void)t; (void)m; }
static void ti1_panel(void *d, struct zwp_text_input_v1 *t, uint32_t st) { (void)d; (void)t; (void)st; }
static void ti1_preedit(void *d, struct zwp_text_input_v1 *t, uint32_t s, const char *txt, const char *c) {
    (void)d; (void)t; (void)s; (void)txt; (void)c;
}
static void ti1_pstyle(void *d, struct zwp_text_input_v1 *t, uint32_t i, uint32_t l, uint32_t st) {
    (void)d; (void)t; (void)i; (void)l; (void)st;
}
static void ti1_pcur(void *d, struct zwp_text_input_v1 *t, int32_t i) { (void)d; (void)t; (void)i; }
static void ti1_commit(void *d, struct zwp_text_input_v1 *t, uint32_t s, const char *txt) {
    (void)t; (void)s;
    snprintf(((ti1_state_t *)d)->last_commit, sizeof(((ti1_state_t *)d)->last_commit), "%s", txt ? txt : "");
}
static void ti1_curpos(void *d, struct zwp_text_input_v1 *t, int32_t i, int32_t a) { (void)d; (void)t; (void)i; (void)a; }
static void ti1_del(void *d, struct zwp_text_input_v1 *t, int32_t i, uint32_t l) { (void)d; (void)t; (void)i; (void)l; }
static void ti1_keysym(void *d, struct zwp_text_input_v1 *t, uint32_t s, uint32_t tm, uint32_t sym, uint32_t st, uint32_t m) {
    (void)d; (void)t; (void)s; (void)tm; (void)sym; (void)st; (void)m;
}
static void ti1_lang(void *d, struct zwp_text_input_v1 *t, uint32_t s, const char *l) { (void)d; (void)t; (void)s; (void)l; }
static void ti1_dir(void *d, struct zwp_text_input_v1 *t, uint32_t s, uint32_t dir) { (void)d; (void)t; (void)s; (void)dir; }

static const struct zwp_text_input_v1_listener g_ti1_listener = {
    .enter = ti1_enter,
    .leave = ti1_leave,
    .modifiers_map = ti1_modmap,
    .input_panel_state = ti1_panel,
    .preedit_string = ti1_preedit,
    .preedit_styling = ti1_pstyle,
    .preedit_cursor = ti1_pcur,
    .commit_string = ti1_commit,
    .cursor_position = ti1_curpos,
    .delete_surrounding_text = ti1_del,
    .keysym = ti1_keysym,
    .language = ti1_lang,
    .text_direction = ti1_dir,
};

int main(void) {
    char *full_km = build_full_us_keymap();

    im_state_t im = {0};
    im.base = calloc(1, sizeof(wf_client_t));
    im.base->display = wl_display_connect(NULL);
    assert(im.base->display);
    im.base->registry = wl_display_get_registry(im.base->display);
    wl_registry_add_listener(im.base->registry, &g_im_reg_listener, &im);
    assert(wl_display_roundtrip(im.base->display) >= 0);
    assert(wl_display_roundtrip(im.base->display) >= 0);
    assert(im.im != NULL);

    wf_client_t *kbd_c = connect_client();
    struct zwp_virtual_keyboard_v1 *vkbd =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(kbd_c->vkbd_mgr, kbd_c->seat);
    upload_keymap_str(vkbd, full_km);
    wl_display_roundtrip(kbd_c->display);

    wf_client_t *app1 = connect_client();
    assert(app1->ti3_mgr && app1->ti1_mgr);
    wf_window_t win1 = create_mapped_window(app1, "im-app1");
    wf_kbd_log_t app1_kbd;
    attach_kbd_log(app1, &app1_kbd);

    ti3_state_t ti3_a = {0};
    ti3_a.ti = zwp_text_input_manager_v3_get_text_input(app1->ti3_mgr, app1->seat);
    zwp_text_input_v3_add_listener(ti3_a.ti, &g_ti3_listener, &ti3_a);

    wf_client_t *app2 = connect_client();
    wf_client_t *all[] = { im.base, kbd_c, app1, app2 };
    pump_clients(all, 4, 3);
    assert(ti3_a.enter_count == 1);

    /* 2a: enable ti3_a -> leave via app2 -> return WITHOUT disable -> must reactivate */
    zwp_text_input_v3_enable(ti3_a.ti);
    zwp_text_input_v3_commit(ti3_a.ti);
    pump_clients(all, 4, 3);
    assert(im.activate_count == 1 && im.ctx != NULL && im.commit_state_count >= 1);

    wf_window_t win2 = create_mapped_window(app2, "im-app2");
    pump_clients(all, 4, 3);
    assert(ti3_a.leave_count == 1 && im.deactivate_count == 1 && im.ctx == NULL);

    destroy_window(app2, &win2);
    pump_clients(all, 4, 3);
    assert(ti3_a.enter_count == 2);
    assert(im.activate_count == 2 && im.ctx != NULL);

    int cs_before = im.commit_state_count;
    zwp_text_input_v3_enable(ti3_a.ti);
    zwp_text_input_v3_commit(ti3_a.ti);
    pump_clients(all, 4, 3);
    assert(im.commit_state_count > cs_before);
    zwp_input_method_context_v1_commit_string(im.ctx, 1, "hello-2a");
    pump_clients(all, 4, 3);
    assert(strcmp(ti3_a.last_commit, "hello-2a") == 0);
    printf("PASS [2a-leave-enter-reactivate]: IM reactivated and committed 'hello-2a'\n");

    /* 2b: second text_input_v3 enables while ti3_a is still active -> must replace */
    ti3_state_t ti3_b = {0};
    ti3_b.ti = zwp_text_input_manager_v3_get_text_input(app1->ti3_mgr, app1->seat);
    zwp_text_input_v3_add_listener(ti3_b.ti, &g_ti3_listener, &ti3_b);
    pump_clients(all, 4, 2);
    assert(ti3_b.enter_count == 1);

    zwp_text_input_v3_enable(ti3_b.ti);
    zwp_text_input_v3_commit(ti3_b.ti);
    pump_clients(all, 4, 3);
    assert(im.activate_count == 3 && im.ctx != NULL);
    zwp_input_method_context_v1_commit_string(im.ctx, 2, "hello-2b");
    pump_clients(all, 4, 3);
    assert(strcmp(ti3_b.last_commit, "hello-2b") == 0);
    printf("PASS [2b-multi-ti3-switch]: replaced active context and committed 'hello-2b'\n");

    /* 2c: text_input_v1 created AFTER window already focused */
    ti1_state_t ti1 = {0};
    ti1.ti = zwp_text_input_manager_v1_create_text_input(app1->ti1_mgr);
    zwp_text_input_v1_add_listener(ti1.ti, &g_ti1_listener, &ti1);
    zwp_text_input_v1_activate(ti1.ti, app1->seat, win1.surface);
    pump_clients(all, 4, 3);
    assert(im.activate_count == 4 && im.ctx != NULL);
    zwp_input_method_context_v1_commit_string(im.ctx, 3, "hello-2c");
    pump_clients(all, 4, 3);
    assert(strcmp(ti1.last_commit, "hello-2c") == 0);
    printf("PASS [2c-late-ti1-activate]: late-created text-input-v1 activated and committed 'hello-2c'\n");

    /* 2d: IM self-destroys context while holding grab_keyboard -> keys must NOT be swallowed */
    zwp_input_method_context_v1_destroy(im.ctx);
    im.ctx = NULL;
    pump_clients(all, 4, 3);

    int keys_before = app1_kbd.key_count;
    zwp_virtual_keyboard_v1_key(vkbd, 500, 32, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd, 501, 32, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 4, 3);
    assert(app1_kbd.key_count == keys_before + 2);
    printf("PASS [2d-im-ctx-destroy-ungrabs]: keys delivered directly to app1 after IM ctx destroy\n");

    zwp_text_input_v3_enable(ti3_b.ti);
    zwp_text_input_v3_commit(ti3_b.ti);
    pump_clients(all, 4, 3);
    assert(im.activate_count == 5 && im.ctx != NULL);
    printf("PASS [2d-re-enable-after-ctx-destroy]: fresh IM context activated cleanly\n");

    /* 2e: transient vkbd with 3-key keymap while IM holds grab -> destroy -> full keymap restored */
    zwp_virtual_keyboard_v1_key(vkbd, 600, 30, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd, 601, 30, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 4, 2);
    assert(!im.grab_kbd.last_keymap_is_minimal && im.grab_kbd.key_count >= 2);

    struct zwp_virtual_keyboard_v1 *vkbd_copyr =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(kbd_c->vkbd_mgr, kbd_c->seat);
    upload_keymap_str(vkbd_copyr, minimal_paste_keymap());
    zwp_virtual_keyboard_v1_modifiers(vkbd_copyr, 4, 0, 0, 0);
    zwp_virtual_keyboard_v1_key(vkbd_copyr, 610, 47, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_copyr, 611, 47, WL_KEYBOARD_KEY_STATE_RELEASED);
    zwp_virtual_keyboard_v1_modifiers(vkbd_copyr, 0, 0, 0, 0);
    pump_clients(all, 4, 2);
    assert(im.grab_kbd.last_keymap_is_minimal);

    zwp_virtual_keyboard_v1_destroy(vkbd_copyr);
    pump_clients(all, 4, 2);

    int im_keys_before = im.grab_kbd.key_count;
    zwp_virtual_keyboard_v1_key(vkbd, 620, 31, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd, 621, 31, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 4, 2);
    assert(im.grab_kbd.key_count == im_keys_before + 2);
    assert(!im.grab_kbd.last_keymap_is_minimal);
    printf("PASS [2e-im-grab-keymap-after-vkbd-destroy]: IM grab restored full keymap & received keys\n");

    /* 2f: destroy focused surface while text_input_v3 is active -> clean deactivate without crash */
    int deact_before = im.deactivate_count;
    destroy_window(app1, &win1);
    pump_clients(all, 4, 3);
    assert(im.deactivate_count > deact_before && im.ctx == NULL);
    printf("PASS [2f-destroy-focused-surface]: compositor cleanly deactivated IM without assert/crash\n");

    zwp_text_input_v1_destroy(ti1.ti);
    zwp_text_input_v3_destroy(ti3_b.ti);
    zwp_text_input_v3_destroy(ti3_a.ti);
    wl_keyboard_destroy(app1_kbd.kbd);
    zwp_virtual_keyboard_v1_destroy(vkbd);
    if (im.grab_kbd.kbd) wl_keyboard_destroy(im.grab_kbd.kbd);
    if (im.ctx) zwp_input_method_context_v1_destroy(im.ctx);
    zwp_input_method_v1_destroy(im.im);
    wl_display_disconnect(app2->display);
    wl_display_disconnect(app1->display);
    wl_display_disconnect(kbd_c->display);
    wl_display_disconnect(im.base->display);
    free(app2); free(app1); free(kbd_c); free(im.base); free(full_km);
    printf("ALL INPUT-METHOD-V1 TESTS PASSED\n");
    return 0;
}
