#define _WIN32_WINNT 0x0A00
#define UNICODE
#define _UNICODE
#include <windows.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <dwmapi.h>
#include <psapi.h>
#include <stdbool.h>
#include <math.h>
#include <stdlib.h>
#include <wchar.h>

typedef void (*Notify)(int);
enum { TRAY = WM_APP + 17 };
static HWND host;
static NOTIFYICONDATAW icon;
static Notify notify;
static UINT recreated;
static int active, pending;
static bool visible, wanted;
static float editor_width, editor_height, full_height;
static HWND last_quick;
static int last_width;

void oce_alert(const WCHAR *message) {
    MessageBoxW(NULL, message, L"OCE", MB_ICONERROR | MB_OK);
}

// Only consider eframe windows on this UI thread, even with several OCE copies.
typedef struct { const WCHAR *title; HWND found; } Search;
static BOOL CALLBACK match_title(HWND hwnd, LPARAM data) {
    Search *search = (Search *)data;
    WCHAR name[64];
    if (GetWindowTextW(hwnd, name, 64) && !wcscmp(name, search->title)) {
        search->found = hwnd;
        return FALSE;
    }
    return TRUE;
}
static HWND window(bool quick) {
    Search s = {quick ? L"OCE Quick" : L"OCE", NULL};
    EnumThreadWindows(GetCurrentThreadId(), match_title, (LPARAM)&s);
    return s.found;
}

HWND oce_main_window(void) {
    return window(false);
}

static bool add_icon(void) {
    visible = Shell_NotifyIconW(NIM_ADD, &icon) != FALSE;
    return visible;
}

static LRESULT CALLBACK dispatch(HWND hwnd, UINT msg, WPARAM w, LPARAM l) {
    if (msg == WM_HOTKEY && active && w == (WPARAM)active) {
        notify(1);
        return 0;
    }
    if (msg == TRAY) {
        if (l == WM_LBUTTONUP) notify(1);
        if (l == WM_RBUTTONUP) {
            POINT pos;
            GetCursorPos(&pos);
            HMENU menu = CreatePopupMenu();
            AppendMenuW(menu, MF_STRING, 1, L"快捷查询");
            AppendMenuW(menu, MF_STRING, 2, L"打开主窗口");
            AppendMenuW(menu, MF_SEPARATOR, 0, NULL);
            AppendMenuW(menu, MF_STRING, 3, L"退出 OCE…");
            SetForegroundWindow(hwnd);
            int action = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON,
                                        pos.x, pos.y, 0, hwnd, NULL);
            DestroyMenu(menu);
            PostMessageW(hwnd, WM_NULL, 0, 0);
            if (action) notify(action);
        }
        return 0;
    }
    if (recreated && msg == recreated && wanted) {
        add_icon();
        return 0;
    }
    return DefWindowProcW(hwnd, msg, w, l);
}

int oce_start(Notify callback, float width, float height, float full) {
    notify = callback;
    editor_width = width;
    editor_height = height;
    full_height = full;
    recreated = RegisterWindowMessageW(L"TaskbarCreated");
    WNDCLASSW wc = {0};
    wc.lpfnWndProc = dispatch;
    wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"OCE.Tray";
    if (!RegisterClassW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return -1;
    host = CreateWindowExW(WS_EX_TOOLWINDOW, wc.lpszClassName, L"", WS_POPUP,
                           0, 0, 0, 0, NULL, NULL, wc.hInstance, NULL);
    if (!host) return -1;
    icon.cbSize = sizeof(icon);
    icon.hWnd = host;
    icon.uID = 1;
    icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    icon.uCallbackMessage = TRAY;
    wcscpy_s(icon.szTip, ARRAYSIZE(icon.szTip), L"OCE");
    return 0;
}

void oce_forget_icon(void) {
    if (visible) Shell_NotifyIconW(NIM_DELETE, &icon);
    wanted = visible = false;
}
void oce_icon(bool enabled, const unsigned char *png, size_t length) {
    if (!enabled) { oce_forget_icon(); return; }
    if (visible) return;
    wanted = true;
    if (!icon.hIcon) {
        icon.hIcon = (HICON)LoadImageW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(1),
                                     IMAGE_ICON, 32, 32, LR_DEFAULTCOLOR);
        if (!icon.hIcon) icon.hIcon = CreateIconFromResourceEx((PBYTE)png, (DWORD)length, TRUE,
                                              0x00030000, 32, 32, LR_DEFAULTCOLOR);
        if (!icon.hIcon) icon.hIcon = CopyIcon((HICON)SendMessageW(window(false), WM_GETICON, ICON_BIG, 0));
    }
    if (!host || !icon.hIcon || !add_icon()) oce_alert(L"无法创建 OCE 托盘图标。");
}

bool oce_tray_visible(void) { return visible; }

int oce_prepare_key(unsigned char key, unsigned char mask) {
    UINT mods = MOD_NOREPEAT;
    if (mask & 1) mods |= MOD_CONTROL;
    if (mask & 2) mods |= MOD_ALT;
    if (mask & 4) mods |= MOD_SHIFT;
    if (mask & 8) mods |= MOD_WIN;
    int id = active == 1 ? 2 : 1;
    if (!host) return -1;
    if (!RegisterHotKey(host, id, mods, key))
        return GetLastError() == ERROR_HOTKEY_ALREADY_REGISTERED ? -9878 : -1;
    pending = id;
    return 0;
}
void oce_finish_key(bool commit) {
    if (commit) {
        if (active) UnregisterHotKey(host, active);
        active = pending;
    } else if (pending) UnregisterHotKey(host, pending);
    pending = 0;
}

void oce_stop(void) {
    oce_forget_icon();
    if (icon.hIcon) DestroyIcon(icon.hIcon);
    icon.hIcon = NULL;
    if (active) UnregisterHotKey(host, active);
    if (pending) UnregisterHotKey(host, pending);
    active = pending = 0;
    if (host) DestroyWindow(host);
    host = NULL;
}

static RECT work_area(float *scale) {
    POINT point;
    GetCursorPos(&point);
    HWND quick = window(true);
    HMONITOR screen = quick && IsWindowVisible(quick)
        ? MonitorFromWindow(quick, MONITOR_DEFAULTTONEAREST)
        : MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    MONITORINFO info = {0};
    info.cbSize = sizeof(info);
    GetMonitorInfoW(screen, &info);
    UINT x = 96, y = 96;
    GetDpiForMonitor(screen, MDT_EFFECTIVE_DPI, &x, &y);
    *scale = (float)x / 96;
    return info.rcWork;
}

float oce_quick_height(void) {
    float scale;
    RECT r = work_area(&scale);
    return fminf(full_height, (r.bottom - r.top) / scale - 24);
}

bool oce_reduce_motion(void) {
    BOOL animate = TRUE;
    SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &animate, 0);
    return !animate;
}

void oce_background(void) {
    ShowWindow(window(false), SW_HIDE);
}

static void place(HWND hwnd) {
    RECT bounds;
    if (!GetWindowRect(hwnd, &bounds)) return;
    float scale;
    RECT work = work_area(&scale);
    int width = bounds.right - bounds.left, height = bounds.bottom - bounds.top;
    int x = (work.left + work.right - width) / 2;
    int y = (work.top + work.bottom - height) / 2;
    if (abs(width - (int)roundf(editor_width * scale)) <= 1)
        y = min(y, work.bottom - (int)roundf((oce_quick_height() + 12) * scale));
    SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
}

void oce_focus(bool quick) {
    HWND hwnd = window(quick);
    if (!hwnd) return;
    if (quick) place(hwnd);
    ShowWindow(hwnd, IsIconic(hwnd) ? SW_RESTORE : SW_SHOW);
    SetForegroundWindow(hwnd);
    SetFocus(hwnd);
}

// DWM accepts a region in physical pixels. Keep it aligned with the egui cards.
void oce_glass(const float *cards, size_t count, bool dark) {
    HWND hwnd = window(true);
    if (!hwnd) return;
    float scale = GetDpiForWindow(hwnd) / 96.f;
    // Reposition on picker -> editor transitions, but keep the top edge fixed
    // as the results drawer changes height or the user moves the window.
    RECT bounds;
    if (GetWindowRect(hwnd, &bounds)) {
        int width = bounds.right - bounds.left;
        if (hwnd != last_quick || width != last_width) {
            last_quick = hwnd;
            last_width = width;
            place(hwnd);
        }
    }
    HRGN region = CreateRectRgn(0, 0, 0, 0);
    int corner = (int)roundf(28 * scale);
    for (size_t i = 0; i < count; ++i) {
        const float *r = cards + i * 5;
        HRGN card = CreateRoundRectRgn((int)(r[0]*scale), (int)(r[1]*scale),
            (int)((r[0]+r[2])*scale), (int)((r[1]+r[3])*scale), corner, corner);
        CombineRgn(region, region, card, RGN_OR);
        DeleteObject(card);
    }
    DWM_BLURBEHIND blur = {DWM_BB_ENABLE | DWM_BB_BLURREGION, TRUE, region, FALSE};
    DwmEnableBlurBehindWindow(hwnd, &blur);
    DeleteObject(region);
    BOOL theme = dark;
    DwmSetWindowAttribute(hwnd, 20, &theme, sizeof(theme));
}

double oce_cpu(void) {
    FILETIME start, end, kernel, user;
    if (!GetProcessTimes(GetCurrentProcess(), &start, &end, &kernel, &user)) return -1;
    ULARGE_INTEGER k, u;
    k.LowPart = kernel.dwLowDateTime; k.HighPart = kernel.dwHighDateTime;
    u.LowPart = user.dwLowDateTime; u.HighPart = user.dwHighDateTime;
    return (k.QuadPart + u.QuadPart) * 1e-7;
}
ULONGLONG oce_memory(void) {
    PROCESS_MEMORY_COUNTERS counters;
    return GetProcessMemoryInfo(GetCurrentProcess(), &counters, sizeof(counters))
        ? counters.WorkingSetSize : 0;
}

#ifdef OCE_MIRROR
int oce_test(int action) {
    HWND quick = window(true);
    RECT r = {0};
    GetWindowRect(quick, &r);
    float scale = quick ? GetDpiForWindow(quick) / 96.f : 1;
    static POINT origin;
    switch (action) {
        case 1: if (!visible) return 0; dispatch(host, TRAY, 1, WM_LBUTTONUP); return 1;
        case 2: case 3: notify(action); return 1;
        case 4: if (!active) return 0; dispatch(host, WM_HOTKEY, active, 0); return 1;
        case 5: return IsWindowVisible(quick) && GetForegroundWindow() == quick;
        case 6: return IsWindowVisible(window(false)) != 0;
        case 7: return visible;
        case 8: case 13: {
            int key = action == 8 ? VK_RETURN : VK_ESCAPE;
            return quick && PostMessageW(quick, WM_KEYDOWN, key, 1) &&
                   PostMessageW(quick, WM_KEYUP, key, 0xC0000001);
        }
        case 9:
            if (!quick) return 0;
            for (const WCHAR *s = L"select 42 as answer;"; *s; ++s)
                if (!PostMessageW(quick, WM_CHAR, *s, 1)) return 0;
            return 1;
        case 10: oce_focus(false); return GetForegroundWindow() == window(false);
        case 11: return IsWindowVisible(quick) != 0;
        case 12:
            origin.x = r.left; origin.y = r.top;
            return abs(r.right-r.left-(int)roundf(editor_width*scale)) <= 1 &&
                   abs(r.bottom-r.top-(int)roundf(editor_height*scale)) <= 1;
        case 14: return IsWindowVisible(quick) && GetForegroundWindow() != quick;
        case 15: return RegisterHotKey(host, 8, MOD_CONTROL | MOD_ALT, '8') != 0;
        case 16: return IsWindowVisible(quick) && r.left == origin.x && r.top == origin.y &&
                        abs(r.bottom-r.top-(int)roundf(oce_quick_height()*scale)) <= 1;
        case 18: return PostMessageW(window(false), WM_CLOSE, 0, 0) != 0;
        default: return 0;
    }
}
#endif
