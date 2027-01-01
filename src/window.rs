//! The window: the browser engine of Windows with Spotify's page in it. All of it is on one thread; what
//! has to be loaded and patched is on others, which leave their answers in a channel and wake this one.
use mystify::serve::{self, Answer, Source, Way};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, BOOL, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{HiDpi::*, Input::KeyboardAndMouse::ReleaseCapture, Shell::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("MystifyWindow");
/// An answer waits in the channel.
const ANSWERED: u32 = WM_APP + 1;
/// Something happened to the icon near the clock.
const TRAY: u32 = WM_APP + 2;
/// Another start of the app wants this one to show itself.
const SHOW: u32 = WM_APP + 3;
/// Timers.
const CHECK: usize = 1;
const PATIENCE: usize = 2;
/// What the menu of the icon near the clock offers.
const OPEN: usize = 1;
const PLAY: usize = 2;
const NEXT: usize = 3;
const PREVIOUS: usize = 4;
const QUIT: usize = 5;
/// The height of the title bar that the page draws, and the width of its buttons.
const BAR: i32 = 32;
const BUTTON: i32 = 46;

type Waiting = (ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral);
type Answered = (u64, Option<Answer>);
thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
    /// Where the window was before it filled the screen.
    static BEFORE: RefCell<Option<WINDOWPLACEMENT>> = const { RefCell::new(None) };
    /// What the window draws itself while there is no page to see.
    static COVER: Cell<Cover> = const { Cell::new(Cover::Loading) };
}
#[derive(Clone, Copy, PartialEq)]
enum Cover {
    None,
    Loading,
    Offline,
}

/// A string of the browser, which has to be given back.
fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut s = PWSTR::null();
    match read(&mut s) {
        Ok(()) => CoTaskMemPWSTR::from(s).to_string(),
        Err(_) => String::new(),
    }
}
fn browser(url: &str) {
    // Anything else could start a program.
    if url.starts_with("https://") || url.starts_with("http://") {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(url), None, None, SW_SHOWNORMAL) };
    }
}
fn complain(message: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(message), w!("Mystify"), MB_ICONERROR | MB_OK) };
}

fn create(place: Option<WINDOWPLACEMENT>) -> windows::core::Result<HWND> {
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(on_message),
            hInstance: module,
            hIcon: LoadIconW(Some(module), PCWSTR(1 as _)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(COLORREF(0)),
            lpszClassName: CLASS,
            ..Default::default()
        });
        let scale = GetDpiForSystem().max(96) as i32;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0), CLASS, w!("Mystify"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, CW_USEDEFAULT, 1280 * scale / 96, 800 * scale / 96, None, None, Some(module), None,
        )?;
        let (dark, black) = (BOOL(1), COLORREF(0));
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, size_of_val(&dark) as u32);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR, &black as *const _ as _, size_of_val(&black) as u32);
        // Windows asks for the edges again, now that they are answered differently.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        match place {
            Some(place) => {
                let _ = SetWindowPlacement(hwnd, &place);
            }
            None => {
                let _ = ShowWindow(hwnd, SW_SHOW);
            }
        }
        Ok(hwnd)
    }
}
/// The place of the last time, as `left top right bottom maximized`.
fn placement(file: &Path) -> Option<WINDOWPLACEMENT> {
    let text = fs::read_to_string(file).ok()?;
    let n: Vec<i32> = text.split_whitespace().map_while(|n| n.parse().ok()).collect();
    let [left, top, right, bottom, max] = n[..] else { return None };
    if right - left < 300 || bottom - top < 200 {
        return None;
    }
    let show = if max == 1 { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL };
    Some(WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, showCmd: show.0 as u32, rcNormalPosition: RECT { left, top, right, bottom }, ..Default::default() })
}
fn remember(hwnd: HWND, file: &Path) {
    let mut now = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let place = BEFORE.with_borrow(|b| *b).or_else(|| unsafe { GetWindowPlacement(hwnd, &mut now) }.is_ok().then_some(now));
    if let Some(p) = place {
        let (r, max) = (p.rcNormalPosition, p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || p.flags.contains(WPF_RESTORETOMAXIMIZED));
        let _ = fs::write(file, format!("{} {} {} {} {}", r.left, r.top, r.right, r.bottom, max as u8));
    }
}
fn fill_screen(hwnd: HWND, on: bool) {
    let before = BEFORE.take();
    unsafe {
        let visible = |style: WINDOW_STYLE| SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_CLIPCHILDREN | WS_VISIBLE).0 as isize);
        if on {
            let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let known = GetWindowPlacement(hwnd, &mut place).is_ok() && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool();
            BEFORE.set(before.or(known.then_some(place)));
            if known {
                let r = screen.rcMonitor;
                visible(WS_POPUP);
                let _ = SetWindowPos(hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
            }
        } else if let Some(place) = before {
            visible(WS_OVERLAPPEDWINDOW);
            let _ = SetWindowPlacement(hwnd, &place);
            let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
        }
    }
}

fn scaled(hwnd: HWND, n: i32) -> i32 {
    n * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 / 96
}
/// The point of a mouse message.
fn point(b: LPARAM) -> POINT {
    POINT { x: b.0 as i16 as i32, y: (b.0 >> 16) as i16 as i32 }
}
/// Whether a point is on the button that closes the window while the page is covered.
fn on_close(hwnd: HWND, p: POINT) -> bool {
    let mut r = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut r) };
    p.y < scaled(hwnd, BAR) && p.x >= r.right - scaled(hwnd, BUTTON)
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // The browser can call back into this window, so nothing stays borrowed meanwhile.
    let app = APP.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
    unsafe {
        match message {
            // The whole window belongs to the page. Only the edges to the sides and below stay, which
            // are invisible and there to change the size.
            WM_NCCALCSIZE if a.0 != 0 && BEFORE.with_borrow(|b| b.is_none()) => {
                let sizes = b.0 as *mut NCCALCSIZE_PARAMS;
                let top = (*sizes).rgrc[0].top;
                let result = DefWindowProcW(hwnd, message, a, b);
                // A maximized window reaches over the edge of the screen.
                let dpi = GetDpiForWindow(hwnd).max(96);
                let over = if IsZoomed(hwnd).as_bool() { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) } else { 0 };
                (*sizes).rgrc[0].top = top + over;
                return result;
            }
            WM_NCHITTEST if COVER.get() != Cover::None => {
                let hit = DefWindowProcW(hwnd, message, a, b);
                let mut p = point(b);
                let _ = ScreenToClient(hwnd, &mut p);
                let moves = hit.0 == HTCLIENT as isize && p.y < scaled(hwnd, BAR) && !on_close(hwnd, p);
                return if moves { LRESULT(HTCAPTION as isize) } else { hit };
            }
            WM_LBUTTONUP if COVER.get() != Cover::None => {
                if on_close(hwnd, point(b)) {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                } else if let (Cover::Offline, Some(app)) = (COVER.get(), app) {
                    app.cover(Cover::Loading);
                    let _ = app.view.Navigate(&HSTRING::from(serve::HOME));
                }
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => paint(hwnd),
            WM_SIZE => {
                if let Some(app) = app {
                    app.seen(a.0 != SIZE_MINIMIZED as usize);
                    app.fit();
                    let state = if a.0 == SIZE_MAXIMIZED as usize { w!("maximized") } else { w!("restored") };
                    let _ = app.view.PostWebMessageAsString(state);
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_MOVE => {
                if let Some(app) = app {
                    let _ = app.controller.NotifyParentWindowPositionChanged();
                }
            }
            WM_SETFOCUS => {
                if let Some(app) = app {
                    let _ = app.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            WM_GETMINMAXINFO => (*(b.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: scaled(hwnd, 480), y: scaled(hwnd, 360) },
            WM_DPICHANGED => {
                let r = *(b.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_TIMER if a.0 == PATIENCE => {
                let _ = KillTimer(Some(hwnd), PATIENCE);
                if let (Cover::Loading, Some(app)) = (COVER.get(), app) {
                    app.cover(Cover::None);
                }
            }
            ANSWERED => {
                if let Some(app) = app {
                    app.hand_over();
                }
            }
            SHOW => {
                if let Some(app) = app {
                    app.show();
                }
            }
            TRAY => match (b.0 as u32, app) {
                (WM_LBUTTONUP, Some(app)) => app.show(),
                (WM_RBUTTONUP, Some(app)) => app.menu(),
                _ => {}
            },
            WM_COMMAND => {
                if let Some(app) = app {
                    app.command(a.0);
                }
            }
            // The music goes on. The icon near the clock brings the window back or ends the app.
            WM_CLOSE => match app {
                Some(app) if app.tray.get() => app.hide(),
                _ => PostQuitMessage(0),
            },
            WM_ENDSESSION if a.0 != 0 => {
                if let Some(app) = app {
                    app.remember();
                }
            }
            _ => {
                // The bar of Windows started anew and has lost the icon.
                if message == RegisterWindowMessageW(w!("TaskbarCreated")) {
                    if let Some(app) = app.filter(|a| a.tray.get()) {
                        app.tray.set(app.icon(NIM_ADD, None));
                    }
                }
                return DefWindowProcW(hwnd, message, a, b);
            }
        }
    }
    LRESULT(0)
}

/// Draws what there is to see without the page: the sign of the app, and what to do without a connection.
fn paint(hwnd: HWND) {
    unsafe {
        let mut p = PAINTSTRUCT::default();
        let to = BeginPaint(hwnd, &mut p);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(to, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
        if COVER.get() != Cover::None {
            let size = scaled(hwnd, 96);
            let (x, y) = ((r.right - size) / 2, (r.bottom - size) / 2);
            if let Ok(module) = GetModuleHandleW(None) {
                if let Ok(icon) = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                    let _ = DrawIconEx(to, x, y, HICON(icon.0), size, size, 0, None, DI_NORMAL);
                    let _ = DestroyIcon(HICON(icon.0));
                }
            }
            SetBkMode(to, TRANSPARENT);
            SetTextColor(to, COLORREF(0x00b3b3b3));
            let font = |size: i32, name| CreateFontW(-scaled(hwnd, size), 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0, name);
            let write = |text: &str, font: HFONT, mut r: RECT| {
                let before = SelectObject(to, font.into());
                DrawTextW(to, &mut text.encode_utf16().collect::<Vec<_>>(), &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(to, before);
                let _ = DeleteObject(font.into());
            };
            if COVER.get() == Cover::Offline {
                let top = y + size + scaled(hwnd, 20);
                write("Spotify can’t be reached. Click to try again.", font(15, w!("Segoe UI")), RECT { top, bottom: top + scaled(hwnd, 24), ..r });
            }
            write("\u{e8bb}", font(10, w!("Segoe MDL2 Assets")), RECT { left: r.right - scaled(hwnd, BUTTON), bottom: scaled(hwnd, BAR), ..r });
        }
        let _ = EndPaint(hwnd, &p);
    }
}

/// Waits for something the browser does in the background.
fn made<T>(rx: mpsc::Receiver<T>, waited: webview2_com::Result<()>) -> std::result::Result<T, String> {
    waited.map_err(|e| format!("{e:?}"))?;
    rx.try_recv().map_err(|_| "no answer".to_owned())
}
fn open(hwnd: HWND, folder: &Path) -> std::result::Result<(ICoreWebView2Environment, ICoreWebView2Controller, ICoreWebView2), String> {
    let options = CoreWebView2EnvironmentOptions::default();
    // The music goes on while the window is minimized, and starts without a click on the page.
    unsafe {
        options.set_additional_browser_arguments("--disable-background-timer-throttling --disable-renderer-backgrounding --autoplay-policy=no-user-gesture-required".into());
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let data = folder.join("browser");
    let (tx, rx) = mpsc::channel();
    let environment: ICoreWebView2Environment = made(rx, CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |done| unsafe {
            CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(data.as_path()), &options, &done).map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(move |code, made| {
            code?;
            let _ = made.map(|e| tx.send(e));
            Ok(())
        }),
    ))?;
    let (tx, rx) = mpsc::channel();
    let from = environment.clone();
    let controller: ICoreWebView2Controller = made(rx, CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |done| unsafe { from.CreateCoreWebView2Controller(hwnd, &done).map_err(webview2_com::Error::WindowsError) }),
        Box::new(move |code, made| {
            code?;
            let _ = made.map(|c| tx.send(c));
            Ok(())
        }),
    ))?;
    let view = unsafe {
        if let Ok(c) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 0, G: 0, B: 0 });
        }
        let view = controller.CoreWebView2().map_err(|e| e.to_string())?;
        if let Ok(settings) = view.Settings() {
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetAreHostObjectsAllowed(false);
            // None of what belongs to a browser: its error pages, zoom, shortcuts and gestures.
            let _ = settings.SetIsBuiltInErrorPageEnabled(false);
            let _ = settings.SetIsZoomControlEnabled(false);
            if let Ok(s) = settings.cast::<ICoreWebView2Settings3>() {
                let _ = s.SetAreBrowserAcceleratorKeysEnabled(false);
            }
            if let Ok(s) = settings.cast::<ICoreWebView2Settings5>() {
                let _ = s.SetIsPinchZoomEnabled(false);
            }
            if let Ok(s) = settings.cast::<ICoreWebView2Settings6>() {
                let _ = s.SetIsSwipeNavigationEnabled(false);
            }
            // The bar at the top of the page moves the window.
            if let Ok(s) = settings.cast::<ICoreWebView2Settings9>() {
                let _ = s.SetIsNonClientRegionSupportEnabled(true);
            }
        }
        view
    };
    Ok((environment, controller, view))
}

struct App {
    hwnd: HWND,
    environment: ICoreWebView2Environment,
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    source: Arc<Source>,
    folder: PathBuf,
    started: Instant,
    /// What the page asks for and is still being made, by number.
    waiting: RefCell<HashMap<u64, Waiting>>,
    answers: mpsc::Receiver<Answered>,
    /// The page that was opened last.
    navigation: Cell<u64>,
    /// Whether there is an icon near the clock.
    tray: Cell<bool>,
}
impl App {
    fn hand_over(&self) {
        for (number, answer) in self.answers.try_iter() {
            let Some((event, deferral)) = self.waiting.borrow_mut().remove(&number) else { continue };
            unsafe {
                // Without an answer the original is loaded.
                if let Some(a) = answer {
                    if let Ok(r) = self.response(a.mime, &a.body) {
                        let _ = event.SetResponse(&r);
                    }
                }
                let _ = deferral.Complete();
            }
        }
    }
    fn response(&self, mime: &str, body: &[u8]) -> windows::core::Result<ICoreWebView2WebResourceResponse> {
        let headers = format!("Content-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store");
        unsafe { self.environment.CreateWebResourceResponse(SHCreateMemStream(Some(body)).as_ref(), 200, w!("OK"), &HSTRING::from(headers)) }
    }
    /// The page fills the window. While it is covered it lies below the visible part, where it still
    /// starts like one that is seen.
    fn fit(&self) {
        let mut r = RECT::default();
        unsafe {
            if GetClientRect(self.hwnd, &mut r).is_ok() && r.right > 0 && r.bottom > 0 {
                let down = if COVER.get() == Cover::None { 0 } else { r.bottom };
                let _ = self.controller.SetBounds(RECT { top: down, bottom: r.bottom + down, ..r });
            }
        }
    }
    fn cover(&self, with: Cover) {
        if COVER.replace(with) == with {
            return;
        }
        unsafe {
            if with == Cover::Loading {
                // Should the page never say that it is ready, one sees how far it got.
                SetTimer(Some(self.hwnd), PATIENCE, 20000, None);
            }
            self.fit();
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            if with == Cover::None && GetForegroundWindow() == self.hwnd {
                let _ = self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    }
    /// Nothing is drawn while nobody sees it, and the browser may put memory aside. The music goes on.
    fn seen(&self, yes: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(yes);
            if let Ok(v) = self.view.cast::<ICoreWebView2_19>() {
                let _ = v.SetMemoryUsageTargetLevel(if yes { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW });
            }
        }
    }
    fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, if IsIconic(self.hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.seen(true);
    }
    fn hide(&self) {
        self.remember();
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        self.seen(false);
        // Once, as not everyone expects it.
        let told = self.folder.join("tray.txt");
        if !told.exists() {
            let _ = fs::write(told, "1");
            self.icon(NIM_MODIFY, Some("Mystify is still running. Right-click its icon here to quit."));
        }
    }
    fn remember(&self) {
        if unsafe { IsWindowVisible(self.hwnd) }.as_bool() {
            remember(self.hwnd, &self.folder.join("window.txt"));
        }
    }
    fn icon(&self, what: NOTIFY_ICON_MESSAGE, say: Option<&str>) -> bool {
        // Ends with a zero in any case.
        fn put<const N: usize>(text: &str, to: &mut [u16; N]) {
            for (to, c) in to[..N - 1].iter_mut().zip(text.encode_utf16()) {
                *to = c;
            }
        }
        let mut data = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.hwnd, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: TRAY, ..Default::default() };
        unsafe {
            if let Ok(module) = GetModuleHandleW(None) {
                data.hIcon = LoadIconW(Some(module.into()), PCWSTR(1 as _)).unwrap_or_default();
            }
            put(&text(|s| self.view.DocumentTitle(s)).split(" - Web Player").next().filter(|t| !t.is_empty()).unwrap_or("Mystify").replace("Spotify", "Mystify"), &mut data.szTip);
            if let Some(say) = say {
                data.uFlags |= NIF_INFO;
                put("Mystify", &mut data.szInfoTitle);
                put(say, &mut data.szInfo);
            }
            Shell_NotifyIconW(what, &data).as_bool()
        }
    }
    fn menu(&self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for (id, name) in [(OPEN, w!("Open Mystify")), (0, PCWSTR::null()), (PLAY, w!("Play / Pause")), (NEXT, w!("Next")), (PREVIOUS, w!("Previous")), (0, PCWSTR::null()), (QUIT, w!("Quit"))] {
                let _ = AppendMenuW(menu, if id == 0 { MF_SEPARATOR } else { MF_STRING }, id, name);
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Otherwise it would stay open when one clicks elsewhere.
            let _ = SetForegroundWindow(self.hwnd);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, self.hwnd, None);
            let _ = DestroyMenu(menu);
            self.command(chosen.0 as usize);
        }
    }
    fn command(&self, id: usize) {
        let player = |call| unsafe {
            let _ = self.view.ExecuteScript(call, &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(()))));
        };
        match id {
            OPEN => self.show(),
            PLAY => player(w!("Spicetify.Player.togglePlay()")),
            NEXT => player(w!("Spicetify.Player.next()")),
            PREVIOUS => player(w!("Spicetify.Player.back()")),
            QUIT => {
                self.remember();
                unsafe { PostQuitMessage(0) }
            }
            _ => {}
        }
    }
    /// What `page/native.js` says.
    fn told(&self, what: &str) {
        unsafe {
            match what {
                "hello" => {
                    let _ = self.view.PostWebMessageAsString(if IsZoomed(self.hwnd).as_bool() { w!("maximized") } else { w!("restored") });
                }
                "ready" => {
                    if COVER.get() == Cover::Loading {
                        self.source.say(&format!("ready after {} ms", self.started.elapsed().as_millis()));
                        self.cover(Cover::None);
                    }
                }
                "minimize" => {
                    let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                "maximize" => {
                    let _ = ShowWindow(self.hwnd, if IsZoomed(self.hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
                "close" => {
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                // The edge above is under the page, so it starts the change of size.
                "edge" => {
                    let mut at = POINT::default();
                    let _ = GetCursorPos(&mut at);
                    let _ = ReleaseCapture();
                    let _ = PostMessageW(Some(self.hwnd), WM_NCLBUTTONDOWN, WPARAM(HTTOP as usize), LPARAM(((at.y as i16 as isize) << 16) | (at.x as u16 as isize)));
                }
                _ => {}
            }
        }
    }
}

fn listen(app: &Rc<App>, answers: mpsc::Sender<Answered>) -> windows::core::Result<()> {
    let (view, source) = (&app.view, &app.source);
    let mut token = 0;
    let window = app.hwnd.0 as isize;
    unsafe {
        view.AddWebResourceRequestedFilter(w!("https://open.spotifycdn.com/cdn/build/web-player/*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        view.AddWebResourceRequestedFilter(w!("https://open.spotify.com/*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        for url in serve::UNWANTED {
            view.AddWebResourceRequestedFilter(&HSTRING::from(url), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        }
        view.AddScriptToExecuteOnDocumentCreated(w_native(), &AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(|_, _| Ok(()))))?;
        view.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new({
                let app = app.clone();
                move |_, event| {
                    if let Some(event) = event {
                        app.told(&text(|s| event.TryGetWebMessageAsString(s)));
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        // The menu of the browser is only of use where one writes.
        if let Ok(view) = view.cast::<ICoreWebView2_11>() {
            view.add_ContextMenuRequested(
                &ContextMenuRequestedEventHandler::create(Box::new(|_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let mut writes = Default::default();
                    event.ContextMenuTarget()?.IsEditable(&mut writes)?;
                    event.SetHandled(!writes.as_bool())
                })),
                &mut token,
            )?;
        }
        view.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new({
                let app = app.clone();
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let (mut number, mut good, mut why) = (0, Default::default(), Default::default());
                    event.NavigationId(&mut number)?;
                    event.IsSuccess(&mut good)?;
                    event.WebErrorStatus(&mut why)?;
                    if number != app.navigation.get() || good.as_bool() {
                        return Ok(());
                    }
                    if why == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        app.cover(Cover::None);
                    } else if why != COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN {
                        app.source.say(&format!("the page could not be opened: {}", why.0));
                        app.cover(Cover::Offline);
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new({
                let (app, source) = (app.clone(), source.clone());
                let mut last = 0u64;
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let request = event.Request()?;
                    let url = text(|s| request.Uri(s));
                    if serve::unwanted(&url) {
                        return event.SetResponse(&app.response("text/javascript", b"")?);
                    }
                    if !serve::wants(&url) {
                        return Ok(());
                    }
                    last += 1;
                    let number = last;
                    let deferral = event.GetDeferral()?;
                    app.waiting.borrow_mut().insert(number, (event, deferral));
                    let (source, answers) = (source.clone(), answers.clone());
                    std::thread::spawn(move || {
                        // Should a patch panic, the page gets the original.
                        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| source.get(&url))).unwrap_or(None);
                        let _ = answers.send((number, answer));
                        let _ = PostMessageW(Some(HWND(window as _)), ANSWERED, WPARAM(0), LPARAM(0));
                    });
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new({
                let app = app.clone();
                move |view, event| {
                    let (Some(view), Some(event)) = (view, event) else { return Ok(()) };
                    let url = text(|s| event.Uri(s));
                    match serve::way(&url) {
                        Way::Here => {
                            let mut number = 0;
                            event.NavigationId(&mut number)?;
                            app.navigation.set(number);
                            // Only the site: the rest can hold secrets while one signs in.
                            app.source.say(&format!("opens {}", url.split('/').nth(2).unwrap_or("nothing")));
                            app.cover(Cover::Loading);
                        }
                        Way::App => {
                            event.SetCancel(true)?;
                            view.Navigate(&HSTRING::from(serve::HOME))?;
                        }
                        Way::Browser => {
                            event.SetCancel(true)?;
                            let mut asked = Default::default();
                            event.IsUserInitiated(&mut asked)?;
                            if asked.as_bool() {
                                browser(&url)
                            }
                        }
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, event| {
                let Some(event) = event else { return Ok(()) };
                let url = text(|s| event.Uri(s));
                // Signing in with another account opens a window that has to know this one.
                if serve::way(&url) == Way::Here && !url.starts_with(serve::HOME) && !url.starts_with("https://www.spotify.com/") {
                    return Ok(());
                }
                event.SetHandled(true)?;
                let mut asked = Default::default();
                event.IsUserInitiated(&mut asked)?;
                if asked.as_bool() {
                    browser(&url)
                }
                Ok(())
            })),
            &mut token,
        )?;
        view.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new({
                let app = app.clone();
                move |view, _| {
                    if app.tray.get() {
                        app.icon(NIM_MODIFY, None);
                    }
                    let title = view.map(|v| text(|s| v.DocumentTitle(s))).unwrap_or_default();
                    let title = if title.is_empty() || title.starts_with("Spotify") { "Mystify".into() } else { title };
                    SetWindowTextW(HWND(window as _), &HSTRING::from(title))
                }
            })),
            &mut token,
        )?;
        view.add_ContainsFullScreenElementChanged(
            &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |view, _| {
                let mut on = Default::default();
                if let Some(view) = view {
                    view.ContainsFullScreenElement(&mut on)?;
                }
                fill_screen(HWND(window as _), on.as_bool());
                Ok(())
            })),
            &mut token,
        )?;
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new({
                let (source, mut last) = (source.clone(), None::<Instant>);
                move |view, event| {
                    let mut kind = Default::default();
                    if let Some(event) = event {
                        event.ProcessFailedKind(&mut kind)?;
                    }
                    source.say(&format!("a part of the browser stopped: {}", kind.0));
                    // Not over and over, should an add-on be the reason.
                    let again = last.is_none_or(|l| l.elapsed() > Duration::from_secs(20));
                    if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED && again {
                        last = Some(Instant::now());
                        view.map(|v| v.Reload()).transpose()?;
                    } else if kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED {
                        PostQuitMessage(2)
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
    }
    Ok(())
}

fn w_native() -> &'static HSTRING {
    static CODE: std::sync::OnceLock<HSTRING> = std::sync::OnceLock::new();
    CODE.get_or_init(|| HSTRING::from(include_str!("../page/native.js")))
}

/// Writes errors of the page into the log. The page itself is not told about those in Spotify's files,
/// as they come from another address.
fn overhear(view: &ICoreWebView2, source: &Arc<Source>) -> windows::core::Result<()> {
    let mut token = 0;
    unsafe {
        view.GetDevToolsProtocolEventReceiver(w!("Runtime.exceptionThrown"))?.add_DevToolsProtocolEventReceived(
            &DevToolsProtocolEventReceivedEventHandler::create(Box::new({
                let source = source.clone();
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let json = text(|s| event.ParameterObjectAsJson(s));
                    let what = serde_json::from_str::<serde_json::Value>(&json).unwrap_or_default();
                    let error = &what["exceptionDetails"];
                    let said = error["exception"]["description"].as_str().or(error["text"].as_str()).unwrap_or("?");
                    source.say(&format!("error in the page: {}", said.replace('\n', " ").chars().take(900).collect::<String>()));
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.CallDevToolsProtocolMethod(w!("Runtime.enable"), w!("{}"), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(()))))
    }
}

/// Tries what the app is there for and writes what came of it into a folder. Returns true at the end.
struct Check {
    folder: PathBuf,
    since: Instant,
    state: Rc<RefCell<String>>,
    ending: Option<Instant>,
    ok: bool,
}
impl Check {
    const LOOK: &'static str = include_str!("../page/check.js");
    fn look(&mut self, view: &ICoreWebView2) -> bool {
        if let Some(end) = self.ending {
            return end.elapsed() > Duration::from_secs(4);
        }
        let state = self.state.borrow().clone();
        self.ok = state.contains("\"done\":true");
        if self.ok || self.since.elapsed() > Duration::from_secs(90) {
            self.ending = Some(Instant::now());
            let _ = fs::write(self.folder.join("check.json"), &state);
            unsafe {
                if let Ok(file) = SHCreateStreamOnFileEx(&HSTRING::from(self.folder.join("check.png").as_path()), 0x1001, 0, true, None) {
                    let _ = view.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &file.clone(), &CapturePreviewCompletedHandler::create(Box::new(move |_| {
                        let _ = file.Commit(STGC_DEFAULT);
                        Ok(())
                    })));
                }
            }
        } else {
            let state = self.state.clone();
            let _ = unsafe {
                view.ExecuteScript(&HSTRING::from(Self::LOOK), &ExecuteScriptCompletedHandler::create(Box::new(move |_, json| {
                    *state.borrow_mut() = json;
                    Ok(())
                })))
            };
        }
        false
    }
}

pub fn run(check: Option<PathBuf>) -> i32 {
    let started = Instant::now();
    let folder = match &check {
        Some(f) => f.clone(),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("Mystify Client"),
    };
    let _ = fs::create_dir_all(&folder);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Mystify.Client"));
        // A second start only brings the first one to the front.
        let one = CreateMutexW(None, false, w!("MystifyClientRuns"));
        if check.is_none() && one.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(first) = FindWindowW(CLASS, None) {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = PostMessageW(Some(first), SHOW, WPARAM(0), LPARAM(0));
            }
            return 0;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let hwnd = match create(placement(&folder.join("window.txt"))) {
        Ok(w) => w,
        Err(e) => {
            complain(&format!("The window could not be opened: {e}"));
            return 1;
        }
    };
    let source = Arc::new(Source::new(folder.clone()));
    let (environment, controller, view) = match open(hwnd, &folder) {
        Ok(v) => v,
        Err(e) => {
            source.say(&format!("the browser did not start: {e}"));
            if check.is_none() {
                complain("Mystify needs the WebView2 Runtime from Microsoft. It comes with Windows 11; for older versions you get it at https://developer.microsoft.com/microsoft-edge/webview2");
            }
            return 1;
        }
    };
    let (tx, answers) = mpsc::channel();
    let app = Rc::new(App {
        hwnd,
        environment,
        controller,
        view,
        source,
        folder,
        started,
        answers,
        waiting: Default::default(),
        navigation: Default::default(),
        tray: Default::default(),
    });
    APP.set(Some(app.clone()));
    app.fit();
    unsafe { SetTimer(Some(hwnd), PATIENCE, 20000, None) };
    if check.is_none() {
        app.tray.set(app.icon(NIM_ADD, None));
    } else if let Err(e) = overhear(&app.view, &app.source) {
        app.source.say(&format!("errors of the page stay unheard: {e}"));
    }
    let begun = listen(&app, tx).and_then(|_| unsafe {
        // Spotify's page allows only its own scripts. Those of add-ons come from elsewhere.
        app.view.CallDevToolsProtocolMethod(w!("Page.setBypassCSP"), w!("{\"enabled\":true}"), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new({
            let app = app.clone();
            move |code, _| {
                if let Err(e) = code {
                    app.source.say(&format!("add-ons from the internet will not load: {e}"));
                }
                app.view.Navigate(&HSTRING::from(serve::HOME))
            }
        })))
    });
    if let Err(e) = begun {
        complain(&format!("Spotify could not be opened: {e}"));
        return 1;
    }
    let mut check = check.map(|folder| Check { folder, since: Instant::now(), state: Rc::default(), ending: None, ok: false });
    if check.is_some() {
        unsafe { SetTimer(Some(hwnd), CHECK, 1000, None) };
    }
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if message.message == WM_TIMER && message.wParam.0 == CHECK {
            if let Some(check) = &mut check {
                if check.look(&app.view) {
                    break;
                }
            }
        }
    }
    app.remember();
    if app.tray.replace(false) {
        app.icon(NIM_DELETE, None);
    }
    APP.take();
    let _ = unsafe { app.controller.Close() };
    match check {
        Some(check) => !check.ok as i32,
        None => message.wParam.0 as i32,
    }
}
