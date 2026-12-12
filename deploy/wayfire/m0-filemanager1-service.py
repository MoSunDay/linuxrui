#!/usr/bin/env python3
"""Session-aware org.freedesktop.FileManager1 D-Bus service.

Under Wayland (m0-glass): serves ShowFolders / ShowItems / ShowItemProperties
by launching lightweight non-XFCE pcmanfm and exits after 30s idle (0 MB resident),
preventing Chrome/Firefox/WeChat/Antigravity "Show in Folder" from D-Bus activating
Thunar + xfconfd.
Under X11 (XFCE): execs Thunar --gapplication-service transparently.
"""

import os
import shutil
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote, urlparse


def uri_to_dir(uri: str, parent_for_files: bool) -> str:
    parsed = urlparse(uri)
    path = Path(unquote(parsed.path)) if parsed.scheme == "file" else Path(uri)
    if parent_for_files and path.exists() and not path.is_dir():
        return str(path.parent)
    if parent_for_files and not path.exists() and path.parent.exists():
        return str(path.parent)
    return str(path)


def open_dirs(uris: list[str], parent_for_files: bool) -> None:
    fm = shutil.which("pcmanfm") or shutil.which("thunar")
    if not fm:
        return
    dirs: list[str] = []
    for u in uris:
        d = uri_to_dir(u, parent_for_files)
        if d and d not in dirs:
            dirs.append(d)
    if not dirs:
        dirs = [str(Path.home())]
    subprocess.Popen(
        [fm, *dirs],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def run_wayland_service() -> int:
    from gi.repository import Gio, GLib

    xml = """
    <node>
      <interface name="org.freedesktop.FileManager1">
        <method name="ShowFolders">
          <arg type="as" name="URIs" direction="in"/>
          <arg type="s" name="StartupId" direction="in"/>
        </method>
        <method name="ShowItems">
          <arg type="as" name="URIs" direction="in"/>
          <arg type="s" name="StartupId" direction="in"/>
        </method>
        <method name="ShowItemProperties">
          <arg type="as" name="URIs" direction="in"/>
          <arg type="s" name="StartupId" direction="in"/>
        </method>
      </interface>
    </node>
    """
    node_info = Gio.DBusNodeInfo.new_for_xml(xml)
    loop = GLib.MainLoop()
    timer_id = [0]

    def reset_idle() -> None:
        if timer_id[0]:
            GLib.source_remove(timer_id[0])
        timer_id[0] = GLib.timeout_add_seconds(30, lambda: (loop.quit(), False)[1])

    def on_method_call(_conn, _sender, _path, _iface, method, params, invocation):
        uris = list(params.unpack()[0])
        if method == "ShowFolders":
            open_dirs(uris, parent_for_files=False)
        elif method in ("ShowItems", "ShowItemProperties"):
            open_dirs(uris, parent_for_files=True)
        invocation.return_value(None)
        reset_idle()

    def on_bus_acquired(conn, _name):
        conn.register_object(
            "/org/freedesktop/FileManager1",
            node_info.interfaces[0],
            on_method_call,
            None,
            None,
        )
        reset_idle()

    Gio.bus_own_name(
        Gio.BusType.SESSION,
        "org.freedesktop.FileManager1",
        Gio.BusNameOwnerFlags.NONE,
        on_bus_acquired,
        None,
        lambda _conn, _name: loop.quit(),
    )
    loop.run()
    return 0


def main() -> int:
    if os.environ.get("WAYLAND_DISPLAY") or os.environ.get("XDG_SESSION_TYPE") == "wayland":
        return run_wayland_service()
    if os.path.exists("/usr/bin/Thunar"):
        os.execv("/usr/bin/Thunar", ["Thunar", "--gapplication-service"])
    return run_wayland_service()


if __name__ == "__main__":
    raise SystemExit(main())
