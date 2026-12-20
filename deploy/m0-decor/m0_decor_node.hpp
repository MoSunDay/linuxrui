#pragma once
// Scenegraph node & render instance bridging Wayfire (0.8/0.9 OpenGL or 0.11+ render_pass)
// to `m0-decor-core` (Rust).

#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include <linux/input-event-codes.h>
#include <wayfire/core.hpp>
#include <wayfire/plugin.hpp>
#include <wayfire/region.hpp>
#include <wayfire/scene-input.hpp>
#include <wayfire/scene-render.hpp>
#include <wayfire/scene.hpp>
#include <wayfire/signal-definitions.hpp>
#include <wayfire/toplevel-view.hpp>
#include <wayfire/toplevel.hpp>
#include <wayfire/window-manager.hpp>

#ifdef WAYFIRE_API_ABI_VERSION_MACRO
    #define M0_DECOR_WF_RENDER_PASS 1
    #include <drm_fourcc.h>
    #include <wayfire/render.hpp>
#else
    #include <wayfire/opengl.hpp>
    #include <wayfire/plugins/common/simple-texture.hpp>
#endif

extern "C" {
#include <wlr/xcursor.h>
#ifdef M0_DECOR_WF_RENDER_PASS
    #include <wlr/render/wlr_texture.h>
#endif

uint32_t m0_decor_hit_test(
    uint32_t width, uint32_t height, uint32_t title_h, uint32_t border, int32_t x, int32_t y);

uint8_t *m0_decor_render_titlebar(
    const char *title, const char *app_id, const char *icon_theme,
    uint32_t width, uint32_t title_h, uint32_t border, uint32_t scale,
    uint8_t active, uint32_t hover_hit, uint8_t dark, uint8_t opacity,
    uint8_t blur, uint32_t font_px, size_t *out_len);

void m0_decor_free_buf(uint8_t *ptr, size_t len);
void m0_decor_preload(const char *icon_theme);
}

namespace m0_decor
{
#ifdef M0_DECOR_WF_RENDER_PASS
using decor_region_t = wf::regionf_t;
#else
using decor_region_t = wf::region_t;
#endif
constexpr uint32_t HIT_NONE = 0;
constexpr uint32_t HIT_TITLE = 1;
constexpr uint32_t HIT_MINIMIZE = 2;
constexpr uint32_t HIT_MAXIMIZE = 3;
constexpr uint32_t HIT_CLOSE = 4;
constexpr uint32_t HIT_RESIZE_BASE = 0x10;
constexpr uint32_t DBLCLICK_MS = 350;

struct decor_config_t
{
    int title_height = 28;
    int border_size = 2;
    int font_size = 13;
    bool dark = true;
    int opacity = 78;
    bool blur = true;
    std::string icon_theme = "Papirus-Dark";
    uint64_t gen = 1;
};

static inline wf::decoration_margins_t compute_margins(
    const decor_config_t& cfg, const wf::toplevel_state_t& state)
{
    if (state.fullscreen) return {0, 0, 0, 0};
    int b = (state.tiled_edges == wf::TILED_EDGES_ALL) ? 0 : std::max(0, cfg.border_size);
    int th = std::max(18, cfg.title_height);
#ifdef M0_DECOR_WF_RENDER_PASS
    return {
        static_cast<double>(b), static_cast<double>(b),
        static_cast<double>(b), static_cast<double>(th + b),
    };
#else
    return {b, b, b, th + b};
#endif
}

static inline wf::color_t border_glass_color(const decor_config_t& cfg, bool active)
{
    // Wayfire blends with premultiplied alpha (GL_ONE, GL_ONE_MINUS_SRC_ALPHA).
    if (cfg.dark)
    {
        return active ? wf::color_t(0.15, 0.19, 0.26, 0.32) : wf::color_t(0.08, 0.10, 0.14, 0.18);
    }
    return active ? wf::color_t(0.05, 0.07, 0.11, 0.24) : wf::color_t(0.03, 0.04, 0.07, 0.14);
}

static inline uint32_t visual_hover_hit(uint32_t hit)
{
    return (hit == HIT_MINIMIZE || hit == HIT_MAXIMIZE || hit == HIT_CLOSE) ? hit : HIT_NONE;
}

#ifdef M0_DECOR_WF_RENDER_PASS
static inline void upload_bgra_texture(
    std::shared_ptr<wf::texture_t>& dst, const uint8_t *pixels, int bw, int bh)
{
    if (bw <= 0 || bh <= 0)
    {
        dst.reset();
        return;
    }
    auto *wlr_tex = wlr_texture_from_pixels(
        wf::get_core().renderer, DRM_FORMAT_ARGB8888,
        static_cast<uint32_t>(bw * 4), static_cast<uint32_t>(bw),
        static_cast<uint32_t>(bh), pixels);
    dst = wlr_tex ? wf::texture_t::from_texture(wlr_tex) : nullptr;
}
#else
static inline void upload_bgra_texture(
    wf::simple_texture_t& dst, const uint8_t *pixels, int bw, int bh)
{
    bool reuse = (dst.tex != (GLuint)-1 && dst.width == bw && dst.height == bh);
    if (dst.tex == (GLuint)-1) GL_CALL(glGenTextures(1, &dst.tex));
    dst.width = bw;
    dst.height = bh;
    GL_CALL(glBindTexture(GL_TEXTURE_2D, dst.tex));
    if (reuse)
    {
        GL_CALL(glTexSubImage2D(GL_TEXTURE_2D, 0, 0, 0, bw, bh, GL_RGBA, GL_UNSIGNED_BYTE, pixels));
    }
    else
    {
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR));
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR));
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE));
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE));
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_R, GL_BLUE));
        GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_SWIZZLE_B, GL_RED));
        GL_CALL(glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, bw, bh, 0, GL_RGBA, GL_UNSIGNED_BYTE, pixels));
    }
    GL_CALL(glBindTexture(GL_TEXTURE_2D, 0));
}
#endif

struct decor_node_t : wf::scene::node_t, wf::pointer_interaction_t
{
    std::weak_ptr<wf::toplevel_view_interface_t> view_ref;
    std::shared_ptr<decor_config_t> cfg;
#ifdef M0_DECOR_WF_RENDER_PASS
    std::shared_ptr<wf::texture_t> title_tex;
#else
    wf::simple_texture_t title_tex;
#endif

    int tex_w = 0, tex_th = 0, tex_b = 0;
    uint32_t tex_scale = 0, tex_hover = 0;
    bool tex_active = false;
    uint64_t tex_gen = 0;
    std::string tex_title, tex_app_id;

    uint32_t hover_hit = HIT_NONE, pressed_hit = HIT_NONE, last_title_click_ms = 0;

    wf::signal::connection_t<wf::view_title_changed_signal> on_title;
    wf::signal::connection_t<wf::view_activated_state_signal> on_active;
    wf::signal::connection_t<wf::view_geometry_changed_signal> on_geom;
    wf::signal::connection_t<wf::view_tiled_signal> on_tiled;
    wf::signal::connection_t<wf::view_fullscreen_signal> on_fullscreen;

    decor_node_t(wayfire_toplevel_view v, std::shared_ptr<decor_config_t> config)
        : wf::scene::node_t(false), view_ref(v->weak_from_this()), cfg(std::move(config))
    {
        auto dmg_decor = [this]() { wf::scene::damage_node(shared_from_this(), get_decor_region()); };
        auto dmg_title = [this]() { wf::scene::damage_node(shared_from_this(), get_titlebar_box()); };
        auto relayout = [this]()
        {
            wf::scene::update(shared_from_this(), wf::scene::update_flag::GEOMETRY);
            wf::scene::damage_node(shared_from_this(), get_decor_region());
        };
        on_title = [dmg_title](wf::view_title_changed_signal *) { dmg_title(); };
        on_active = [dmg_decor](wf::view_activated_state_signal *) { dmg_decor(); };
        on_geom = [relayout](wf::view_geometry_changed_signal *) { relayout(); };
        on_tiled = [relayout](wf::view_tiled_signal *) { relayout(); };
        on_fullscreen = [relayout](wf::view_fullscreen_signal *) { relayout(); };
        v->connect(&on_title);
        v->connect(&on_active);
        v->connect(&on_geom);
        v->connect(&on_tiled);
        v->connect(&on_fullscreen);
    }

    wf::pointer_interaction_t& pointer_interaction() override { return *this; }
    std::string stringify() const override { return "m0-decor"; }

    wf::geometry_t get_titlebar_box() const
    {
        auto v = view_ref.lock();
        if (!v) return {0, 0, 0, 0};
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0 || g.width <= 0 || g.height <= 0) return {0, 0, 0, 0};
        return {-m.left, -m.top, g.width, m.top};
    }

    decor_region_t get_decor_region() const
    {
        auto v = view_ref.lock();
        if (!v) return {};
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0 || g.width <= 0 || g.height <= 0) return {};
        decor_region_t reg;
        reg |= wf::geometry_t{-m.left, -m.top, g.width, m.top};
        auto side_h = std::max(decltype(g.height)(0), g.height - m.top - m.bottom);
        if (side_h > 0 && m.left > 0)
        {
            reg |= wf::geometry_t{-m.left, 0, m.left, side_h};
        }
        if (side_h > 0 && m.right > 0)
        {
            reg |= wf::geometry_t{-m.left + g.width - m.right, 0, m.right, side_h};
        }
        if (m.bottom > 0)
        {
            reg |= wf::geometry_t{-m.left, -m.top + g.height - m.bottom, g.width, m.bottom};
        }
        return reg;
    }

    wf::geometry_t get_bounding_box() override
    {
        auto v = view_ref.lock();
        if (!v) return {0, 0, 0, 0};
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0 || g.width <= 0 || g.height <= 0) return {0, 0, 0, 0};
        return {-m.left, -m.top, g.width, g.height};
    }

    uint32_t query_hit(const wf::pointf_t& local) const
    {
        auto v = view_ref.lock();
        if (!v) return HIT_NONE;
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0 || g.width <= 0 || g.height <= 0) return HIT_NONE;
        int b = std::max(0, static_cast<int>(std::lround(m.left)));
        int th = std::max(0, static_cast<int>(std::lround(m.top)) - b);
        int gw = static_cast<int>(std::lround(g.width));
        int gh = static_cast<int>(std::lround(g.height));
        if (gw <= 0 || gh <= 0) return HIT_NONE;
        int lx = static_cast<int>(std::floor(local.x + static_cast<double>(m.left)));
        int ly = static_cast<int>(std::floor(local.y + static_cast<double>(m.top)));
        return m0_decor_hit_test(
            static_cast<uint32_t>(gw), static_cast<uint32_t>(gh),
            static_cast<uint32_t>(th), static_cast<uint32_t>(b), lx, ly);
    }

    std::optional<wf::scene::input_node_t> find_node_at(const wf::pointf_t& at) override
    {
        if (query_hit(at) != HIT_NONE)
        {
            return wf::scene::input_node_t{.node = this, .local_coords = at};
        }
        return {};
    }

    void update_hover(uint32_t hit)
    {
        if (hit == hover_hit)
        {
            return;
        }
        uint32_t prev_visual = visual_hover_hit(hover_hit);
        hover_hit = hit;
        if (hit >= HIT_RESIZE_BASE)
        {
            wf::get_core().set_cursor(
                wlr_xcursor_get_resize_name(static_cast<wlr_edges>(hit & 0x0f)));
        }
        else
        {
            wf::get_core().set_cursor("default");
        }
        if (visual_hover_hit(hit) != prev_visual)
        {
            wf::scene::damage_node(shared_from_this(), get_titlebar_box());
        }
    }

    void handle_pointer_enter(wf::pointf_t pos) override { update_hover(query_hit(pos)); }
    void handle_pointer_motion(wf::pointf_t pos, uint32_t) override { update_hover(query_hit(pos)); }

    void handle_pointer_leave() override
    {
        pressed_hit = HIT_NONE;
        if (hover_hit != HIT_NONE)
        {
            uint32_t prev_visual = visual_hover_hit(hover_hit);
            hover_hit = HIT_NONE;
            if (prev_visual != HIT_NONE)
            {
                wf::scene::damage_node(shared_from_this(), get_titlebar_box());
            }
        }
    }

    void handle_pointer_button(const wlr_pointer_button_event& ev) override
    {
        if (ev.button != BTN_LEFT) return;
        auto v = view_ref.lock();
        if (!v) return;
        wayfire_toplevel_view tl{v.get()};
#ifdef M0_DECOR_WF_RENDER_PASS
        const bool is_pressed = (ev.state == WL_POINTER_BUTTON_STATE_PRESSED);
        const bool is_released = (ev.state == WL_POINTER_BUTTON_STATE_RELEASED);
#else
        const bool is_pressed = (ev.state == WLR_BUTTON_PRESSED);
        const bool is_released = (ev.state == WLR_BUTTON_RELEASED);
#endif
        if (is_pressed)
        {
            pressed_hit = hover_hit;
            if (pressed_hit == HIT_TITLE)
            {
                wf::get_core().default_wm->focus_request(tl);
                if (ev.time_msec - last_title_click_ms <= DBLCLICK_MS)
                {
                    last_title_click_ms = 0;
                    wf::get_core().default_wm->tile_request(
                        tl, tl->pending_tiled_edges() ? 0 : wf::TILED_EDGES_ALL);
                }
                else
                {
                    last_title_click_ms = ev.time_msec;
                    wf::get_core().default_wm->move_request(tl);
                }
            }
            else if (pressed_hit >= HIT_RESIZE_BASE)
            {
                wf::get_core().default_wm->focus_request(tl);
                wf::get_core().default_wm->resize_request(tl, pressed_hit & 0x0f);
            }
        }
        else if (is_released)
        {
            uint32_t action = (pressed_hit == hover_hit) ? pressed_hit : HIT_NONE;
            pressed_hit = HIT_NONE;
            if (action == HIT_CLOSE) tl->close();
            else if (action == HIT_MAXIMIZE)
            {
                wf::get_core().default_wm->tile_request(
                    tl, tl->pending_tiled_edges() ? 0 : wf::TILED_EDGES_ALL);
            }
            else if (action == HIT_MINIMIZE)
            {
                wf::get_core().default_wm->minimize_request(tl, true);
            }
        }
    }

    void gen_render_instances(
        std::vector<wf::scene::render_instance_uptr>& instances,
        wf::scene::damage_callback push_damage, wf::output_t *) override;
};

static inline bool has_title_tex(const decor_node_t& node)
{
#ifdef M0_DECOR_WF_RENDER_PASS
    return node.title_tex != nullptr;
#else
    return node.title_tex.tex != (GLuint)-1;
#endif
}

static inline void refresh_titlebar_tex(
    decor_node_t& node, const std::shared_ptr<wf::toplevel_view_interface_t>& view,
    int width, int title_h, int border, uint32_t scale)
{
    std::string title = view->get_title();
    std::string app_id = view->get_app_id();
    bool active = view->activated;
    uint32_t vhover = visual_hover_hit(node.hover_hit);
    if (has_title_tex(node) && node.tex_w == width && node.tex_th == title_h &&
        node.tex_b == border && node.tex_scale == scale && node.tex_active == active &&
        node.tex_hover == vhover && node.tex_gen == node.cfg->gen &&
        node.tex_title == title && node.tex_app_id == app_id)
    {
        return;
    }

    size_t len = 0;
    uint8_t *pixels = m0_decor_render_titlebar(
        title.c_str(), app_id.c_str(), node.cfg->icon_theme.c_str(),
        static_cast<uint32_t>(width), static_cast<uint32_t>(title_h),
        static_cast<uint32_t>(border), scale, active ? 1 : 0, vhover,
        node.cfg->dark ? 1 : 0,
        static_cast<uint8_t>(std::clamp(node.cfg->opacity, 55, 95)),
        node.cfg->blur ? 1 : 0,
        static_cast<uint32_t>(std::clamp(node.cfg->font_size, 10, 22)), &len);
    if (!pixels) return;

    upload_bgra_texture(node.title_tex, pixels, width * (int)scale, (title_h + border) * (int)scale);
    m0_decor_free_buf(pixels, len);
    node.tex_w = width;
    node.tex_th = title_h;
    node.tex_b = border;
    node.tex_scale = scale;
    node.tex_active = active;
    node.tex_hover = vhover;
    node.tex_gen = node.cfg->gen;
    node.tex_title = std::move(title);
    node.tex_app_id = std::move(app_id);
}

struct decor_render_instance_t : wf::scene::render_instance_t
{
    std::shared_ptr<decor_node_t> node;
    wf::scene::damage_callback push_damage;
    wf::signal::connection_t<wf::scene::node_damage_signal> on_damage;

    decor_render_instance_t(std::shared_ptr<decor_node_t> n, wf::scene::damage_callback cb)
        : node(std::move(n)), push_damage(std::move(cb))
    {
        on_damage = [this](wf::scene::node_damage_signal *ev) { push_damage(ev->region); };
        node->connect(&on_damage);
    }

#ifdef M0_DECOR_WF_RENDER_PASS
    void schedule_instructions(
        std::vector<wf::scene::render_instruction_t>& instructions,
        const wf::render_target_t& target, wf::regionf_t& damage) override
    {
        wf::regionf_t our = damage & node->get_decor_region();
        if (!our.empty())
        {
            instructions.push_back(wf::scene::render_instruction_t{
                .instance = this, .target = target, .damage = std::move(our),
            });
        }
    }

    void render(const wf::scene::render_instruction_t& data) override
    {
        auto v = node->view_ref.lock();
        if (!v) return;
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0.0 || g.width <= 0.0 || g.height <= 0.0) return;

        int b = std::max(0, static_cast<int>(std::lround(m.left)));
        int th = std::max(0, static_cast<int>(std::lround(m.top)) - b);
        int gw = static_cast<int>(std::lround(g.width));
        if (gw <= 0 || (th + b) <= 0) return;

        wf::geometry_t title_box{-m.left, -m.top, g.width, m.top};
        wf::regionf_t title_dmg = data.damage & title_box;
        if (!title_dmg.empty())
        {
            uint32_t scale = static_cast<uint32_t>(std::clamp<long>(std::lround(data.target.scale), 1, 4));
            refresh_titlebar_tex(*node, v, gw, th, b, scale);
            if (node->title_tex)
            {
                data.pass->add_texture(node->title_tex, data.target, title_box, title_dmg);
            }
        }
        if (m.left > 0.0 || m.right > 0.0 || m.bottom > 0.0)
        {
            wf::color_t bcol = border_glass_color(*node->cfg, v->activated);
            double side_h = std::max(0.0, g.height - m.top - m.bottom);
            if (side_h > 0.0 && m.left > 0.0)
            {
                wf::geometry_t lbox{-m.left, 0.0, m.left, side_h};
                wf::regionf_t ldmg = data.damage & lbox;
                if (!ldmg.empty()) data.pass->add_rect(bcol, data.target, lbox, ldmg);
            }
            if (side_h > 0.0 && m.right > 0.0)
            {
                wf::geometry_t rbox{-m.left + g.width - m.right, 0.0, m.right, side_h};
                wf::regionf_t rdmg = data.damage & rbox;
                if (!rdmg.empty()) data.pass->add_rect(bcol, data.target, rbox, rdmg);
            }
            if (m.bottom > 0.0)
            {
                wf::geometry_t bbox{-m.left, -m.top + g.height - m.bottom, g.width, m.bottom};
                wf::regionf_t bdmg = data.damage & bbox;
                if (!bdmg.empty()) data.pass->add_rect(bcol, data.target, bbox, bdmg);
            }
        }
    }
#else
    void schedule_instructions(
        std::vector<wf::scene::render_instruction_t>& instructions,
        const wf::render_target_t& target, wf::region_t& damage) override
    {
        wf::region_t our = damage & node->get_decor_region();
        if (!our.empty())
        {
            instructions.push_back(wf::scene::render_instruction_t{
                .instance = this, .target = target, .damage = std::move(our),
            });
        }
    }

    void render(const wf::render_target_t& target, const wf::region_t& region) override
    {
        auto v = node->view_ref.lock();
        if (!v) return;
        auto m = v->toplevel()->current().margins;
        auto g = v->get_geometry();
        if (m.top <= 0 || g.width <= 0 || g.height <= 0) return;

        int b = std::max(0, m.left);
        int th = std::max(0, m.top - b);
        uint32_t scale = static_cast<uint32_t>(std::clamp<long>(std::lround(target.scale), 1, 4));
        wf::geometry_t title_box{-m.left, -m.top, g.width, m.top};
        bool draw_title = !(region & title_box).empty();
        if (draw_title)
        {
            refresh_titlebar_tex(*node, v, g.width, th, b, scale);
        }
        wf::color_t bcol = border_glass_color(*node->cfg, v->activated);
        glm::mat4 ortho = target.get_orthographic_projection();

        OpenGL::render_begin(target);
        for (const auto& box : region)
        {
            target.logic_scissor(wlr_box_from_pixman_box(box));
            if (draw_title && node->title_tex.tex != (GLuint)-1)
            {
                OpenGL::render_texture(
                    wf::texture_t{node->title_tex.tex}, target, title_box,
                    glm::vec4(1.0f), OpenGL::TEXTURE_TRANSFORM_INVERT_Y);
            }
            if (b > 0)
            {
                int side_h = std::max(0, g.height - m.top - b);
                OpenGL::render_rectangle({-m.left, 0, b, side_h}, bcol, ortho);
                OpenGL::render_rectangle({-m.left + g.width - b, 0, b, side_h}, bcol, ortho);
                OpenGL::render_rectangle({-m.left, -m.top + g.height - b, g.width, b}, bcol, ortho);
            }
        }
        OpenGL::render_end();
    }
#endif
};

inline void decor_node_t::gen_render_instances(
    std::vector<wf::scene::render_instance_uptr>& instances,
    wf::scene::damage_callback push_damage, wf::output_t *)
{
    auto self = std::static_pointer_cast<decor_node_t>(shared_from_this());
    instances.push_back(std::make_unique<decor_render_instance_t>(self, std::move(push_damage)));
}
} // namespace m0_decor
