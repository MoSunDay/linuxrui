#include "wl_helpers.h"

static void assert_fresh_client_gets_full_keymap(const char *label) {
    wf_client_t *late = connect_client();
    assert((late->seat_caps & WL_SEAT_CAPABILITY_KEYBOARD) != 0);
    wf_kbd_log_t log;
    attach_kbd_log(late, &log);
    if (log.keymap_count < 1 || log.last_keymap_is_minimal || log.last_keymap_size < 2000) {
        fprintf(stderr, "FAIL [%s]: late client keymap_count=%d minimal=%d size=%u\n",
                label, log.keymap_count, log.last_keymap_is_minimal, log.last_keymap_size);
        exit(1);
    }
    wl_keyboard_destroy(log.kbd);
    wl_display_disconnect(late->display);
    free(late);
    printf("PASS [%s]: fresh client received full keymap (size=%u)\n", label, log.last_keymap_size);
}

int main(void) {
    char *full_km = build_full_us_keymap();

    wf_client_t *primary = connect_client();
    assert(primary->vkbd_mgr);
    struct zwp_virtual_keyboard_v1 *vkbd_primary =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(primary->vkbd_mgr, primary->seat);
    upload_keymap_str(vkbd_primary, full_km);
    wl_display_roundtrip(primary->display);

    wf_client_t *app = connect_client();
    wf_window_t win = create_mapped_window(app, "seat-test-app");
    wf_kbd_log_t app_kbd;
    attach_kbd_log(app, &app_kbd);

    wf_client_t *copyr = connect_client();
    assert(copyr->vkbd_mgr);

    wf_client_t *all[] = { primary, app, copyr };
    pump_clients(all, 3, 3);

    /* Ensure primary keyboard is active and app has focus + full keymap */
    zwp_virtual_keyboard_v1_key(vkbd_primary, 100, 30, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_primary, 101, 30, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 3, 2);
    assert(app_kbd.enter_count >= 1);
    assert(!app_kbd.last_keymap_is_minimal);
    assert(app_kbd.key_count >= 2);
    int base_keymaps = app_kbd.keymap_count;

    /* Subtest 1a: virtual keyboard keymap probe (create + 3-key keymap + destroy, no key events) */
    struct zwp_virtual_keyboard_v1 *vkbd_probe =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(copyr->vkbd_mgr, copyr->seat);
    upload_keymap_str(vkbd_probe, minimal_paste_keymap());
    pump_clients(all, 3, 2);
    assert(app_kbd.keymap_count == base_keymaps);
    assert(!app_kbd.last_keymap_is_minimal);
    zwp_virtual_keyboard_v1_destroy(vkbd_probe);
    pump_clients(all, 3, 2);
    assert_fresh_client_gets_full_keymap("1a-probe-destroy");

    /* Subtest 1b: paste + primary keystroke BEFORE destroy (non-current keyboard removal race) */
    struct zwp_virtual_keyboard_v1 *vkbd_paste =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(copyr->vkbd_mgr, copyr->seat);
    upload_keymap_str(vkbd_paste, minimal_paste_keymap());
    zwp_virtual_keyboard_v1_modifiers(vkbd_paste, 4, 0, 0, 0);
    zwp_virtual_keyboard_v1_key(vkbd_paste, 200, 47, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_paste, 201, 47, WL_KEYBOARD_KEY_STATE_RELEASED);
    zwp_virtual_keyboard_v1_modifiers(vkbd_paste, 0, 0, 0, 0);
    pump_clients(all, 3, 2);

    zwp_virtual_keyboard_v1_key(vkbd_primary, 210, 30, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_primary, 211, 30, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 3, 2);

    zwp_virtual_keyboard_v1_destroy(vkbd_paste);
    pump_clients(all, 3, 2);
    assert_fresh_client_gets_full_keymap("1b-noncurrent-vkbd-destroy");

    int keys_before = app_kbd.key_count;
    zwp_virtual_keyboard_v1_key(vkbd_primary, 220, 31, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_primary, 221, 31, WL_KEYBOARD_KEY_STATE_RELEASED);
    pump_clients(all, 3, 2);
    assert(app_kbd.key_count == keys_before + 2);
    assert(!app_kbd.last_keymap_is_minimal);
    printf("PASS [1b-subsequent-keys]: app kept full keymap and received keys\n");

    /* Subtest 1c: destroy ACTIVE virtual keyboard -> must immediately restore primary full keymap */
    struct zwp_virtual_keyboard_v1 *vkbd_active =
        zwp_virtual_keyboard_manager_v1_create_virtual_keyboard(copyr->vkbd_mgr, copyr->seat);
    upload_keymap_str(vkbd_active, minimal_paste_keymap());
    zwp_virtual_keyboard_v1_modifiers(vkbd_active, 4, 0, 0, 0);
    zwp_virtual_keyboard_v1_key(vkbd_active, 300, 47, WL_KEYBOARD_KEY_STATE_PRESSED);
    zwp_virtual_keyboard_v1_key(vkbd_active, 301, 47, WL_KEYBOARD_KEY_STATE_RELEASED);
    zwp_virtual_keyboard_v1_modifiers(vkbd_active, 0, 0, 0, 0);
    pump_clients(all, 3, 2);
    assert(app_kbd.last_keymap_is_minimal);

    zwp_virtual_keyboard_v1_destroy(vkbd_active);
    pump_clients(all, 3, 2);
    assert(!app_kbd.last_keymap_is_minimal);
    assert_fresh_client_gets_full_keymap("1c-active-vkbd-destroy-restore");

    destroy_window(app, &win);
    wl_keyboard_destroy(app_kbd.kbd);
    zwp_virtual_keyboard_v1_destroy(vkbd_primary);
    wl_display_disconnect(copyr->display);
    wl_display_disconnect(app->display);
    wl_display_disconnect(primary->display);
    free(copyr); free(app); free(primary); free(full_km);
    printf("ALL SEAT/VKBD TESTS PASSED\n");
    return 0;
}
