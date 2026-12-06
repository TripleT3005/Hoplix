import argparse
import ctypes
import os
import random
import shutil
import string
import struct
import subprocess
import sys
import tempfile
import time
import uuid
import zlib
from ctypes import wintypes
from datetime import datetime, timedelta
from pathlib import Path

# Settings

CONTAINER = "hoplix-test-servers"
SERVER_ROOT = "/home/demo/hoplix-demo"
SSH_PORT = 2222
DOWNLOAD_LIMIT_MIB = 2
TRANSFER_SECONDS = 7
START_SECONDS = 4
DEMO_TIME = datetime(2026, 3, 15, 13, 0, 0)

WEBSITE_FILES = [
    ("css", None, 0),
    ("images", None, 5),
    ("js", None, 12),
    ("about.html", 8806, -1440),
    ("checkout.html", 11469, -1380),
    ("contact.html", 6144, -2880),
    ("favicon.ico", 14950, -10080),
    ("index.html", 14234, 20),
    ("products.html", 21913, 18),
    ("robots.txt", 120, -20160),
    ("sitemap.xml", 3277, 25),
    ("css/style.css", 18431, 0),
    ("images/logo.svg", 4096, 5),
    ("js/shop.js", 27648, 12),
]

SERVER_ONLY_FILES = [
    ("catalog-2026.pdf", 3565158, 35),
    ("price-list.csv", 47104, 32),
    ("product-video.mp4", 50331648, 40),
]

BLOG_FILES = [
    ("images", None, -300),
    ("posts", None, -240),
    ("about.md", 2150, -4320),
    ("feed.xml", 9830, -240),
    ("index.html", 12698, -240),
]

DEMO_NAMES = {
    "en": {"shop": "Demo shop", "blog": "Demo blog"},
    "de": {"shop": "Demo-Shop", "blog": "Demo-Blog"},
}

EDIT_SITE = {"en": "edit site: demo shop", "de": "server bearbeiten: demo-shop"}
CONTEXT_ROW = 4

MANAGER_FOLDERS = {
    "en": {"customers": "Customers", "project": "Customers/Project", "private": "Private", "work": "Work"},
    "de": {"customers": "Kunden", "project": "Kunden/Projekt", "private": "Privat", "work": "Arbeit"},
}

MANAGER_SITES = [
    {"en": "Bakery website", "de": "Bäckerei-Website", "folder": "customers", "protocol": "ftpes", "host": "ftp.bakery.example.test", "port": 21, "user": "bakery"},
    {"en": "Demo shop", "de": "Demo-Shop", "folder": "project", "protocol": "sftp", "host": "files.example.test", "port": 22, "user": "demo", "auth": "key"},
    {"en": "Media storage", "de": "Medienspeicher", "folder": "project", "protocol": "s3", "host": "s3.example.test", "port": 443, "user": "DEMOACCESSKEY", "bucket": "demo-media"},
    {"en": "Shared documents", "de": "Gemeinsame Dokumente", "folder": "project", "protocol": "davs", "host": "dav.example.test", "port": 443, "user": "demo"},
    {"en": "Home NAS", "de": "NAS zu Hause", "folder": "private", "protocol": "sftp", "host": "nas.example.test", "port": 22, "user": "demo", "auth": "agent"},
    {"en": "Photo backup", "de": "Fotosicherung", "folder": "private", "protocol": "s3", "host": "storage.example.test", "port": 443, "user": "DEMOACCESSKEY", "bucket": "photos"},
    {"en": "Build server", "de": "Build-Server", "folder": "work", "protocol": "sftp", "host": "build.example.test", "port": 22, "user": "deploy", "auth": "key"},
    {"en": "Intranet files", "de": "Intranet-Dateien", "folder": "work", "protocol": "davs", "host": "intranet.example.test", "port": 443, "user": "demo"},
    {"en": "Legacy archive", "de": "Altes Archiv", "folder": "work", "protocol": "ftps", "host": "archive.example.test", "port": 990, "user": "demo"},
]

# Native

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
dwmapi = ctypes.WinDLL("dwmapi")
ntdll = ctypes.WinDLL("ntdll")

WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_CHAR = 0x0102
VK_CONTROL = 0x11
VK_LCONTROL = 0xA2
KEYS = {"enter": 0x0D, "down": 0x28, "menu": 0x5D, "k": 0x4B, "w": 0x57}
PREVIOUS_TAB = [("ctrl", "k")] + [("press", "down")] * 6 + [("press", "enter")]
DWMWA_EXTENDED_FRAME_BOUNDS = 9
PW_RENDERFULLCONTENT = 2
PROCESS_SUSPEND_RESUME = 0x0800
DIB_RGB_COLORS = 0
ENUM_WINDOWS = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


class BitmapInfoHeader(ctypes.Structure):
    _fields_ = [
        ("biSize", wintypes.DWORD),
        ("biWidth", wintypes.LONG),
        ("biHeight", wintypes.LONG),
        ("biPlanes", wintypes.WORD),
        ("biBitCount", wintypes.WORD),
        ("biCompression", wintypes.DWORD),
        ("biSizeImage", wintypes.DWORD),
        ("biXPelsPerMeter", wintypes.LONG),
        ("biYPelsPerMeter", wintypes.LONG),
        ("biClrUsed", wintypes.DWORD),
        ("biClrImportant", wintypes.DWORD),
    ]


user32.SetProcessDpiAwarenessContext.argtypes = [wintypes.HANDLE]
user32.EnumWindows.argtypes = [ENUM_WINDOWS, wintypes.LPARAM]
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetWindowThreadProcessId.restype = wintypes.DWORD
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.MapVirtualKeyW.argtypes = [wintypes.UINT, wintypes.UINT]
user32.MapVirtualKeyW.restype = wintypes.UINT
user32.VkKeyScanW.argtypes = [wintypes.WCHAR]
user32.VkKeyScanW.restype = ctypes.c_short
user32.AttachThreadInput.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.BOOL]
user32.GetKeyboardState.argtypes = [ctypes.POINTER(ctypes.c_ubyte)]
user32.SetKeyboardState.argtypes = [ctypes.POINTER(ctypes.c_ubyte)]
user32.GetDC.argtypes = [wintypes.HWND]
user32.GetDC.restype = wintypes.HDC
user32.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
user32.PrintWindow.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]
gdi32.CreateCompatibleDC.argtypes = [wintypes.HDC]
gdi32.CreateCompatibleDC.restype = wintypes.HDC
gdi32.CreateCompatibleBitmap.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = wintypes.HBITMAP
gdi32.SelectObject.argtypes = [wintypes.HDC, wintypes.HGDIOBJ]
gdi32.SelectObject.restype = wintypes.HGDIOBJ
gdi32.GetDIBits.argtypes = [wintypes.HDC, wintypes.HBITMAP, wintypes.UINT, wintypes.UINT, ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT]
gdi32.DeleteObject.argtypes = [wintypes.HGDIOBJ]
gdi32.DeleteDC.argtypes = [wintypes.HDC]
kernel32.GetCurrentThreadId.restype = wintypes.DWORD
kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
dwmapi.DwmGetWindowAttribute.argtypes = [wintypes.HWND, wintypes.DWORD, ctypes.c_void_p, wintypes.DWORD]
ntdll.NtSuspendProcess.argtypes = [wintypes.HANDLE]
ntdll.NtResumeProcess.argtypes = [wintypes.HANDLE]


def find_window(process_id):
    found = []

    def visit(window, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(window, ctypes.byref(owner))
        if owner.value == process_id and user32.IsWindowVisible(window):
            rect = wintypes.RECT()
            user32.GetWindowRect(window, ctypes.byref(rect))
            found.append(((rect.right - rect.left) * (rect.bottom - rect.top), window))
        return True

    user32.EnumWindows(ENUM_WINDOWS(visit), 0)
    found.sort(reverse=True)
    return found[0][1] if found and found[0][0] > 300 * 300 else None


def key_data(key, up):
    data = 1 | (user32.MapVirtualKeyW(key, 0) << 16)
    if up:
        data |= 0xC0000000
    return data


class Keyboard:
    def __init__(self, window, process_id):
        self.window = window
        self.process = kernel32.OpenProcess(PROCESS_SUSPEND_RESUME, False, process_id)

    def close(self):
        kernel32.CloseHandle(self.process)

    def down(self, key):
        user32.PostMessageW(self.window, WM_KEYDOWN, key, key_data(key, False))

    def up(self, key):
        user32.PostMessageW(self.window, WM_KEYUP, key, key_data(key, True))

    def suspended(self, action):
        ntdll.NtSuspendProcess(self.process)
        try:
            action()
        finally:
            ntdll.NtResumeProcess(self.process)

    def press(self, key):
        self.suspended(lambda: (self.down(key), self.up(key)))

    def type(self, text):
        def send():
            for character in text:
                key = user32.VkKeyScanW(character) & 0xFF
                self.down(key)
                user32.PostMessageW(self.window, WM_CHAR, ord(character), key_data(key, False))
                self.up(key)

        self.suspended(send)

    def chord(self, key):
        target = user32.GetWindowThreadProcessId(self.window, None)
        own = kernel32.GetCurrentThreadId()
        user32.AttachThreadInput(own, target, True)
        try:
            state = (ctypes.c_ubyte * 256)()
            user32.GetKeyboardState(state)
            original = (ctypes.c_ubyte * 256)(*state)
            state[VK_CONTROL] = state[VK_LCONTROL] = 0x80
            user32.SetKeyboardState(state)
            self.down(VK_CONTROL)
            self.down(key)
            self.up(key)
            time.sleep(0.5)
            user32.SetKeyboardState(original)
            self.up(VK_CONTROL)
            time.sleep(0.2)
        finally:
            user32.AttachThreadInput(own, target, False)


def capture(window):
    outer = wintypes.RECT()
    user32.GetWindowRect(window, ctypes.byref(outer))
    frame = wintypes.RECT()
    dwmapi.DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, ctypes.byref(frame), ctypes.sizeof(frame))
    width, height = outer.right - outer.left, outer.bottom - outer.top
    screen = user32.GetDC(None)
    memory = gdi32.CreateCompatibleDC(screen)
    bitmap = gdi32.CreateCompatibleBitmap(screen, width, height)
    previous = gdi32.SelectObject(memory, bitmap)
    try:
        user32.PrintWindow(window, memory, PW_RENDERFULLCONTENT)
        header = BitmapInfoHeader(ctypes.sizeof(BitmapInfoHeader), width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        pixels = ctypes.create_string_buffer(width * height * 4)
        gdi32.SelectObject(memory, previous)
        gdi32.GetDIBits(memory, bitmap, 0, height, pixels, ctypes.byref(header), DIB_RGB_COLORS)
    finally:
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(memory)
        user32.ReleaseDC(None, screen)
    left = frame.left - outer.left + 1
    top = frame.top - outer.top + 1
    crop_width = frame.right - frame.left - 2
    crop_height = frame.bottom - frame.top - 2
    rows = []
    raw = pixels.raw
    for y in range(top, top + crop_height):
        start = (y * width + left) * 4
        row = raw[start:start + crop_width * 4]
        rgb = bytearray(crop_width * 3)
        rgb[0::3] = row[2::4]
        rgb[1::3] = row[1::4]
        rgb[2::3] = row[0::4]
        rows.append(bytes(rgb))
    return crop_width, crop_height, rows


def write_png(path, width, height, rows):
    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    raw = b"".join(b"\x00" + row for row in rows)
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    Path(path).write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")
    )


def edge_report(width, height, rows):
    def black(x, y):
        pixel = rows[y][x * 3:x * 3 + 3]
        return all(value < 8 for value in pixel)

    edges = [(x, 0) for x in range(width)] + [(x, height - 1) for x in range(width)]
    edges += [(0, y) for y in range(height)] + [(width - 1, y) for y in range(height)]
    return f"{sum(black(x, y) for x, y in edges)} of {len(edges)} edge pixels black"


# Demo data

def demo_time(minutes):
    return DEMO_TIME + timedelta(minutes=minutes)


def create_local_tree(root, files):
    root.mkdir(parents=True, exist_ok=True)
    for name, size, minutes in files:
        path = root / name
        if size is None:
            path.mkdir(parents=True, exist_ok=True)
            continue
        path.write_bytes(random.Random(size).randbytes(size))
        stamp = demo_time(minutes).timestamp()
        os.utime(path, (stamp, stamp))
    for name, size, minutes in files:
        if size is None:
            stamp = demo_time(minutes).timestamp()
            os.utime(root / name, (stamp, stamp))


def remote_tree_lines(root, files):
    lines = [f"mkdir -p '{root}'"]
    for name, size, minutes in files:
        path = f"{root}/{name}"
        if size is None:
            lines.append(f"mkdir -p '{path}'")
            continue
        lines.append(f"head -c {size} /dev/urandom > '{path}'")
        lines.append(f"touch -d @{int(demo_time(minutes).timestamp())} '{path}'")
    for name, size, minutes in files:
        if size is None:
            lines.append(f"touch -d @{int(demo_time(minutes).timestamp())} '{root}/{name}'")
    lines.append(f"touch -d @{int(demo_time(40).timestamp())} '{root}'")
    return lines


def run_in_container(work, lines):
    script = work / "container.sh"
    script.write_bytes(("\n".join(lines) + "\n").encode())
    subprocess.run(["docker", "cp", str(script), f"{CONTAINER}:/tmp/hoplix-screenshots.sh"], check=True, capture_output=True)
    try:
        subprocess.run(["docker", "exec", CONTAINER, "sh", "-e", "/tmp/hoplix-screenshots.sh"], check=True)
    finally:
        subprocess.run(["docker", "exec", CONTAINER, "rm", "-f", "/tmp/hoplix-screenshots.sh"], capture_output=True)
        script.unlink()


def host_key():
    output = subprocess.run(
        ["docker", "exec", CONTAINER, "cat", "/etc/ssh/ssh_host_ed25519_key.pub"],
        check=True, capture_output=True, text=True,
    ).stdout
    return " ".join(output.split()[:2])


def free_drive():
    used = {letter for letter in string.ascii_uppercase if os.path.exists(f"{letter}:\\")}
    for letter in "XWVUTSRQPONM":
        if letter not in used:
            return f"{letter}:"
    raise SystemExit("No free drive letter for the demo folder")


# Configuration

def site_text(sites, folders):
    text = "# Hoplix sites\n" + "".join(f"folder = {folder}\n" for folder in folders)
    for index, site in enumerate(sites, start=1):
        text += (
            f"\n[site]\nid = demo-{index}\nname = {site['name']}\nfolder = {site.get('folder', '')}\n"
            f"protocol = {site['protocol']}\nhost = {site['host']}\nport = {site['port']}\n"
            f"username = {site['user']}\nauth = {site.get('auth', 'password')}\nkey_path = {site.get('key', '')}\n"
            f"remote_path = {site.get('remote', '')}\nlocal_path = {site.get('local', '')}\nnotes =\nsave_secrets = false\n"
        )
        if site["protocol"] == "s3":
            text += f"s3_bucket = {site['bucket']}\ns3_region = eu-central-1\ns3_path_style = false\ns3_http = false\n"
    return text


def session_text(tabs, focused_pane):
    text = f"focused_pane = {focused_pane}\npreview.open = false\n"
    for pane, path in tabs:
        text += f"\n[tab]\npane = {pane}\nkind = local\nsite =\npath = {path}\nactive = true\n"
    return text


def new_config(work, language, theme, layout, sites, session, known_host):
    config = work / f"config-{uuid.uuid4().hex[:8]}"
    config.mkdir()
    settings = (
        f"theme = {theme}\nlanguage = {language}\nlayout = {layout}\nupdate_check = off\nparallel_transfers = 2\n"
        f"download_limit = {DOWNLOAD_LIMIT_MIB}\ndownload_limit_unit = mib\nrestore_unfinished_transfers = false\n"
        "remember_recent_connections = false\n"
    )
    files = {
        "settings.conf": settings,
        "sites.conf": sites,
        "session.conf": session,
        "known_hosts": f"[127.0.0.1]:{SSH_PORT} {known_host}\n",
    }
    for name, content in files.items():
        (config / name).write_text(content, encoding="utf-8", newline="\n")
    return config


# Shots

def take_shot(exe, work, output, config, theme, name, steps, settle):
    environment = dict(os.environ, HOPLIX_CONFIG_DIR=str(config), ICED_THEME=theme.title())
    process = subprocess.Popen([str(exe)], cwd=work, env=environment)
    keyboard = None
    try:
        window = None
        for _ in range(100):
            time.sleep(0.2)
            window = find_window(process.pid)
            if window:
                break
        if not window:
            raise SystemExit("Hoplix did not open a window")
        time.sleep(START_SECONDS)
        keyboard = Keyboard(window, process.pid)
        for step in steps:
            kind, value = step
            if kind == "press":
                keyboard.press(KEYS[value])
            elif kind == "type":
                keyboard.type(value)
            elif kind == "ctrl":
                keyboard.chord(KEYS[value])
            elif kind == "wait":
                time.sleep(value)
            time.sleep(0.3)
        time.sleep(settle)
        width, height, rows = capture(window)
        write_png(output / name, width, height, rows)
        print(f"{name} {width}x{height}, {edge_report(width, height, rows)}", flush=True)
    finally:
        if keyboard:
            keyboard.close()
        process.kill()
        process.wait()
        time.sleep(0.5)
        shutil.rmtree(config, ignore_errors=True)


def main():
    parser = argparse.ArgumentParser(description="Creates the README screenshots of Hoplix from demo data.")
    parser.add_argument("--exe", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--work-root", type=Path, default=Path(tempfile.gettempdir()))
    parser.add_argument("--key", required=True, type=Path)
    parser.add_argument("--languages", nargs="+", default=["en", "de"], choices=["en", "de"])
    arguments = parser.parse_args()

    user32.SetProcessDpiAwarenessContext(wintypes.HANDLE(-4))
    known_host = host_key()
    work = arguments.work_root / f"hoplix-screenshots-{uuid.uuid4().hex[:8]}"
    work.mkdir(parents=True)
    drive = None
    try:
        app = work / "app"
        app.mkdir()
        exe = app / arguments.exe.name
        shutil.copyfile(arguments.exe, exe)
        shutil.copytree(Path(__file__).resolve().parent.parent / "lang", app / "lang")
        drive = free_drive()
        subprocess.run(["subst", drive, str(work)], check=True)
        demo = Path(f"{drive}\\Demo")
        website = demo / "Website"
        create_local_tree(demo / "Blog", BLOG_FILES)
        key = Path(f"{drive}\\demo_ed25519")
        shutil.copyfile(arguments.key, key)
        run_in_container(
            work,
            [f"rm -rf '{SERVER_ROOT}'"]
            + remote_tree_lines(f"{SERVER_ROOT}/shop", WEBSITE_FILES + SERVER_ONLY_FILES)
            + remote_tree_lines(f"{SERVER_ROOT}/blog", BLOG_FILES)
            + [f"chown -R demo:demo '{SERVER_ROOT}'"],
        )

        for language in arguments.languages:
            suffix = "" if language == "en" else f"-{language}"
            names = DEMO_NAMES[language]
            server = {"folder": "", "protocol": "sftp", "host": "127.0.0.1", "port": SSH_PORT, "user": "demo", "auth": "key", "key": str(key)}
            server_sites = site_text(
                [
                    dict(server, name=names["shop"], remote=f"{SERVER_ROOT}/shop", local=str(website)),
                    dict(server, name=names["blog"], remote=f"{SERVER_ROOT}/blog"),
                ],
                [],
            )
            folders = MANAGER_FOLDERS[language]
            manager_sites = [dict(site, name=site[language], folder=folders[site["folder"]]) for site in MANAGER_SITES]
            manager_text = site_text(manager_sites, [folders[key] for key in ("customers", "project", "private", "work")])

            for theme in ("light", "dark"):
                shutil.rmtree(website, ignore_errors=True)
                create_local_tree(website, WEBSITE_FILES)
                config = new_config(work, language, theme, "modern", server_sites, session_text([(0, website)], 0), known_host)
                take_shot(exe, work, arguments.output, config, theme, f"screenshot-{theme}{suffix}.png", [
                    ("ctrl", "k"), ("type", "demo shop"), ("press", "enter"), ("wait", 3),
                    ("ctrl", "k"), ("type", "synchron"), ("press", "enter"), ("wait", 2.5),
                    ("press", "enter"), ("wait", 1.5),
                    ("ctrl", "k"), ("type", "demo blog"), ("press", "enter"), ("wait", 5),
                    *PREVIOUS_TAB, ("wait", TRANSFER_SECONDS),
                    *[("press", "down")] * CONTEXT_ROW, ("press", "menu"),
                ], 1)

                shutil.rmtree(website, ignore_errors=True)
                create_local_tree(website, WEBSITE_FILES)
                config = new_config(work, language, theme, "classic", server_sites, session_text([(0, website), (1, demo)], 1), known_host)
                take_shot(exe, work, arguments.output, config, theme, f"classic-{theme}{suffix}.png", [
                    ("ctrl", "k"), ("type", "demo shop"), ("press", "enter"), ("wait", 3),
                    *PREVIOUS_TAB, ("ctrl", "w"),
                ], 2)

            config = new_config(work, language, "light", "modern", manager_text, session_text([(0, website)], 0), known_host)
            take_shot(exe, work, arguments.output, config, "light", f"sites-light{suffix}.png", [
                ("ctrl", "k"), ("type", EDIT_SITE[language]), ("press", "enter"),
            ], 2)
    finally:

        # Cleanup

        subprocess.run(["docker", "exec", CONTAINER, "rm", "-rf", SERVER_ROOT], capture_output=True)
        if drive:
            subprocess.run(["subst", drive, "/D"], capture_output=True)
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    if sys.platform != "win32":
        raise SystemExit("This script needs Windows.")
    main()
