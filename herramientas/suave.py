"""Ejecuta un programa con prioridad mínima y solo en los ocho últimos núcleos; sus procesos hijos lo heredan."""
import ctypes, os, subprocess, sys
from ctypes import wintypes
k = ctypes.WinDLL('kernel32', use_last_error=True)
k.GetCurrentProcess.restype = wintypes.HANDLE
k.SetPriorityClass.argtypes = [wintypes.HANDLE, wintypes.DWORD]
k.SetProcessAffinityMask.argtypes = [wintypes.HANDLE, ctypes.c_size_t]
me, n = k.GetCurrentProcess(), os.cpu_count() or 2
ok = k.SetPriorityClass(me, 0x40) and k.SetProcessAffinityMask(me, 255 << max(n - 8, 0))
if not ok:
    sys.exit('No se pudo bajar la prioridad; no se ejecuta nada.')
env = dict(os.environ, CARGO_BUILD_JOBS='8', RUST_TEST_THREADS='4')
sys.exit(subprocess.run(sys.argv[1:], env=env).returncode)
