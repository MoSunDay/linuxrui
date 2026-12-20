// Thin Wayfire 0.9 plugin entry point for `m0-decor` (pure-Rust renderer & layout core).

#include "m0_decor_node.hpp"

#include <functional>
#include <unordered_map>
#include <wayfire/matcher.hpp>
#include <wayfire/option-wrapper.hpp>
#include <wayfire/output.hpp>
#include <wayfire/plugin.hpp>
#include <wayfire/scene-operations.hpp>
#include <wayfire/txn/transaction-manager.hpp>
#include <wayfire/util.hpp>
#include <wayfire/workarea.hpp>

namespace m0_decor
{
template<typename T>
static inline void try_load_opt(
    wf::option_wrapper_t<T>& opt, const char *name, std::function<void()> cb)
{
    try
    {
        opt.load_option(name);
        opt.set_callback(std::move(cb));
    }
    catch (...)
    {
    }
}

template<typename T>
static inline T read_opt_or(const wf::option_wrapper_t<T>& opt, const T& fallback)
{
    try
    {
        return opt.value();
    }
    catch (...)
    {
        return fallback;
    }
}

struct decor_plugin_t : wf::plugin_interface_t
{
    wf::option_wrapper_t<int> opt_title_height;
    wf::option_wrapper_t<int> opt_border_size;
    wf::option_wrapper_t<int> opt_font_size;
    wf::option_wrapper_t<bool> opt_dark;
    wf::option_wrapper_t<int> opt_opacity;
    wf::option_wrapper_t<bool> opt_blur;
    wf::option_wrapper_t<std::string> opt_icon_theme;
    std::unique_ptr<wf::view_matcher_t> ignore_views;

    std::shared_ptr<decor_config_t> cfg = std::make_shared<decor_config_t>();
    std::unordered_map<wf::toplevel_view_interface_t *, std::shared_ptr<decor_node_t>> nodes;
    wf::wl_idle_call idle_restyle;
    bool pending_margins = false;

    wf::signal::connection_t<wf::txn::new_transaction_signal> on_new_tx;
    wf::signal::connection_t<wf::view_decoration_state_updated_signal> on_decor_state;
    wf::signal::connection_t<wf::view_mapped_signal> on_mapped;
    wf::signal::connection_t<wf::view_unmapped_signal> on_unmapped;

    bool wants_decor(wayfire_toplevel_view v)
    {
        if (!v || !v->should_be_decorated()) return false;
        return !(ignore_views && ignore_views->matches(v));
    }

    void sync_cfg()
    {
        cfg->title_height = read_opt_or<int>(opt_title_height, 28);
        cfg->border_size = read_opt_or<int>(opt_border_size, 2);
        cfg->font_size = read_opt_or<int>(opt_font_size, 13);
        cfg->dark = read_opt_or<bool>(opt_dark, true);
        cfg->opacity = read_opt_or<int>(opt_opacity, 78);
        cfg->blur = read_opt_or<bool>(opt_blur, true);
        cfg->icon_theme = read_opt_or<std::string>(opt_icon_theme, std::string("Papirus-Dark"));
        cfg->gen++;
    }

    void attach(wayfire_toplevel_view v)
    {
        if (!v || nodes.count(v.get())) return;
        auto node = std::make_shared<decor_node_t>(v, cfg);
        wf::scene::add_back(v->get_surface_root_node(), node);
        nodes.emplace(v.get(), std::move(node));
    }

    void detach(wayfire_toplevel_view v)
    {
        if (!v) return;
        auto it = nodes.find(v.get());
        if (it == nodes.end()) return;
        wf::scene::remove_child(it->second);
        nodes.erase(it);
    }

    void schedule_restyle(bool reschedule_margins)
    {
        pending_margins = pending_margins || reschedule_margins;
        if (!idle_restyle.is_connected())
        {
            idle_restyle.run_once([this]()
            {
                bool margins = pending_margins;
                pending_margins = false;
                restyle_all(margins);
            });
        }
    }

    void restyle_all(bool reschedule_margins)
    {
        sync_cfg();
        for (auto& view : wf::get_core().get_all_views())
        {
            auto tl = wf::toplevel_cast(view);
            if (!tl || !tl->is_mapped()) continue;
            if (wants_decor(tl))
            {
                attach(tl);
                if (reschedule_margins) wf::get_core().tx_manager->schedule_object(tl->toplevel());
                if (auto it = nodes.find(tl.get()); it != nodes.end())
                {
                    wf::scene::damage_node(it->second, it->second->get_decor_region());
                }
            }
            else if (nodes.count(tl.get()))
            {
                detach(tl);
                wf::get_core().tx_manager->schedule_object(tl->toplevel());
            }
        }
    }

    void init() override
    {
        auto on_visual = [this]() { schedule_restyle(false); };
        auto on_layout = [this]() { schedule_restyle(true); };
        try_load_opt(opt_title_height, "m0-decor/title_height", on_layout);
        try_load_opt(opt_border_size, "m0-decor/border_size", on_layout);
        try_load_opt(opt_font_size, "m0-decor/font_size", on_visual);
        try_load_opt(opt_dark, "m0-decor/dark", on_visual);
        try_load_opt(opt_opacity, "m0-decor/opacity", on_visual);
        try_load_opt(opt_blur, "m0-decor/blur", on_visual);
        try_load_opt(opt_icon_theme, "m0-decor/icon_theme", on_visual);
        try
        {
            ignore_views = std::make_unique<wf::view_matcher_t>("m0-decor/ignore_views");
        }
        catch (...)
        {
        }
        sync_cfg();
        m0_decor_preload(cfg->icon_theme.c_str());

        on_new_tx = [this](wf::txn::new_transaction_signal *ev)
        {
            for (const auto& obj : ev->tx->get_objects())
            {
                auto tl_obj = std::dynamic_pointer_cast<wf::toplevel_t>(obj);
                if (!tl_obj) continue;
                auto v = wf::find_view_for_toplevel(tl_obj);
                if (!v) continue;

                const bool already_decorated = nodes.count(v.get()) > 0;
                const bool want = wants_decor(v);

                if (already_decorated && want)
                {
                    tl_obj->pending().margins = compute_margins(*cfg, tl_obj->pending());
                    continue;
                }
                if (already_decorated && !want)
                {
                    detach(v);
                    auto& pending = tl_obj->pending();
                    if (!pending.fullscreen && !pending.tiled_edges &&
                        pending.geometry.width > 0 && pending.geometry.height > 0)
                    {
                        pending.geometry = wf::shrink_geometry_by_margins(pending.geometry, pending.margins);
                    }
                    pending.margins = {0, 0, 0, 0};
                    continue;
                }
                if (!want || tl_obj->current().mapped || !tl_obj->pending().mapped)
                {
                    continue;
                }

                attach(v);
                auto& pending = tl_obj->pending();
                pending.margins = compute_margins(*cfg, pending);
                if (!pending.fullscreen && !pending.tiled_edges &&
                    pending.geometry.width > 0 && pending.geometry.height > 0)
                {
                    pending.geometry = wf::expand_geometry_by_margins(pending.geometry, pending.margins);
                    if (auto *out = v->get_output())
                    {
                        pending.geometry = wf::clamp(pending.geometry, out->workarea->get_workarea());
                    }
                }
            }
        };
        on_decor_state = [this](wf::view_decoration_state_updated_signal *ev)
        {
            if (ev->view) wf::get_core().tx_manager->schedule_object(ev->view->toplevel());
        };
        on_mapped = [this](wf::view_mapped_signal *ev)
        {
            auto tl = wf::toplevel_cast(ev->view);
            if (!tl || !wants_decor(tl)) return;
            attach(tl);
            if (auto it = nodes.find(tl.get()); it != nodes.end())
            {
                wf::scene::damage_node(it->second, it->second->get_decor_region());
            }
        };
        on_unmapped = [this](wf::view_unmapped_signal *ev)
        {
            if (auto tl = wf::toplevel_cast(ev->view)) detach(tl);
        };

        wf::get_core().tx_manager->connect(&on_new_tx);
        wf::get_core().connect(&on_decor_state);
        wf::get_core().connect(&on_mapped);
        wf::get_core().connect(&on_unmapped);
        restyle_all(true);
    }

    void fini() override
    {
        idle_restyle.disconnect();
        on_new_tx.disconnect();
        on_decor_state.disconnect();
        on_mapped.disconnect();
        on_unmapped.disconnect();
        auto existing = std::move(nodes);
        nodes.clear();
        for (auto& kv : existing)
        {
            wf::scene::remove_child(kv.second);
            if (auto v = kv.second->view_ref.lock())
            {
                v->toplevel()->pending().margins = {0, 0, 0, 0};
                wf::get_core().tx_manager->schedule_object(v->toplevel());
            }
        }
    }
};
} // namespace m0_decor

DECLARE_WAYFIRE_PLUGIN(m0_decor::decor_plugin_t);
