# Query the _NET_WM_CM_S<n> selection owner (compositor present on screen n or not).
import ctypes, os
X = ctypes.CDLL("libX11.so.6")
X.XOpenDisplay.restype = ctypes.c_void_p
X.XOpenDisplay.argtypes = [ctypes.c_char_p]
X.XDefaultScreen.argtypes = [ctypes.c_void_p]
X.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
X.XInternAtom.restype = ctypes.c_ulong
X.XGetSelectionOwner.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
X.XGetSelectionOwner.restype = ctypes.c_ulong
d = X.XOpenDisplay(None)
assert d, "XOpenDisplay failed"
s = X.XDefaultScreen(d)
for name in ("_NET_WM_CM_S%d" % s, "_NET_WM_CM_S0", "WM_S%d" % s, "_NET_SYSTEM_TRAY_S%d" % s):
    a = X.XInternAtom(d, name.encode(), True)
    print("%s atom=%d owner=%d" % (name, a, X.XGetSelectionOwner(d, a) if a else -1))
