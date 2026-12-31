//! The page itself: a window of the extension with the browser engine of Windows in it. It stays
//! hidden until the extension has something to show. Everything here is on one thread, and what the
//! browser reports waits in `INBOX` until the loop gets to it, so no callback ever meets another.
use super::*;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{w, Interface, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, LibraryLoader::GetModuleHandleW, Threading::GetCurrentProcessId},
        UI::{HiDpi::*, Shell::SHCreateMemStream, WindowsAndMessaging::*},
    },
};

/// Something waits in the queue of the app.
const NEWS: u32 = WM_APP + 1;
const LOOK: usize = 1;

enum Inbox {
    /// Sent by the page.
    Said(String),
    /// A link that belongs into the browser of the listener.
    Link(String),
    /// The page wants to load itself again.
    Again,
    /// The listener closed the window.
    Closed,
    Broken(&'static str),
}
thread_local! {
    static INBOX: RefCell<VecDeque<Inbox>> = const { RefCell::new(VecDeque::new()) };
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
}
fn put(what: Inbox) {
    INBOX.with_borrow_mut(|i| i.push_back(what))
}

/// A string of the browser, which has to be given back.
fn text(read: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>) -> String {
    let mut s = PWSTR::null();
    match read(&mut s) {
        Ok(()) => CoTaskMemPWSTR::from(s).to_string(),
        Err(_) => String::new(),
    }
}
/// How the browser starts. All extensions share one, and it accepts only one way, so the first counts.
fn arguments() -> &'static str {
    static ARGUMENTS: OnceLock<String> = OnceLock::new();
    ARGUMENTS.get_or_init(|| {
        use mystify_core::proxy::{current, ProxyMode};
        let mut all = "--disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows \
                       --disable-features=CalculateNativeWinOcclusion --autoplay-policy=no-user-gesture-required"
            .to_owned();
        let proxy = current();
        match proxy.mode {
            ProxyMode::Auto => {}
            ProxyMode::Off => all += " --no-proxy-server",
            // Without a usable address nothing may go around the proxy that was asked for.
            _ => {
                let url = proxy.url().and_then(|u| reqwest::Url::parse(&u).ok());
                let server = url.and_then(|u| Some(format!("{}://{}:{}", u.scheme().trim_end_matches('h'), u.host_str()?, u.port_or_known_default()?)));
                all += &format!(" --proxy-server={}", server.as_deref().unwrap_or("http://127.0.0.1:9"));
            }
        }
        all
    })
}

struct Window {
    hwnd: HWND,
    shown: bool,
    /// Where it was before it filled the screen.
    before: Option<WINDOWPLACEMENT>,
}
impl Window {
    fn create(name: &str) -> windows::core::Result<Self> {
        const CLASS: PCWSTR = w!("MystifyExtension");
        unsafe {
            let module: HINSTANCE = GetModuleHandleW(None)?.into();
            // Fails for all but the first, which is fine.
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(on_message),
                hInstance: module,
                hIcon: LoadIconW(Some(module), PCWSTR(1 as _)).unwrap_or_default(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: CreateSolidBrush(COLORREF(0x121212)),
                lpszClassName: CLASS,
                ..Default::default()
            });
            let scale = GetDpiForSystem().max(96) as i32;
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0), CLASS, &HSTRING::from(name), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT, CW_USEDEFAULT, 760 * scale / 96, 620 * scale / 96, None, None, Some(module), None,
            )?;
            let dark = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const _ as _, size_of_val(&dark) as u32);
            Ok(Self { hwnd, shown: false, before: None })
        }
    }
    fn show(&mut self, on: bool) {
        unsafe {
            if !on {
                self.fill_screen(false);
                self.shown = false;
                let _ = ShowWindow(self.hwnd, SW_HIDE);
                return;
            }
            // Only take the keyboard when the listener is in the app.
            let mut process = 0;
            GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut process));
            let here = process == GetCurrentProcessId();
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            } else if !self.shown {
                let _ = ShowWindow(self.hwnd, if here { SW_SHOW } else { SW_SHOWNOACTIVATE });
            }
            self.shown = true;
            if here {
                let _ = SetForegroundWindow(self.hwnd);
                CONTROLLER.with_borrow(|c| c.as_ref().map(|c| c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)));
            }
        }
    }
    fn grow(&self) {
        unsafe {
            let scale = GetDpiForWindow(self.hwnd).max(96) as i32;
            let _ = SetWindowPos(self.hwnd, None, 0, 0, 1080 * scale / 96, 760 * scale / 96, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    fn fill_screen(&mut self, on: bool) {
        unsafe {
            if on && self.before.is_none() {
                let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                if GetWindowPlacement(self.hwnd, &mut place).is_err() || !GetMonitorInfoW(monitor, &mut screen).as_bool() {
                    return;
                }
                self.before = Some(place);
                let r = screen.rcMonitor;
                self.style(WS_POPUP | WS_CLIPCHILDREN);
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
            } else if let (false, Some(place)) = (on, self.before.take()) {
                self.style(WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN);
                let _ = SetWindowPlacement(self.hwnd, &place);
                let _ = SetWindowPos(self.hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
            }
        }
    }
    unsafe fn style(&self, style: WINDOW_STYLE) {
        let seen = if self.shown { WS_VISIBLE } else { WINDOW_STYLE(0) };
        unsafe { SetWindowLongPtrW(self.hwnd, GWL_STYLE, (style | seen).0 as isize) };
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        if let Some(c) = CONTROLLER.take() {
            let _ = unsafe { c.Close() };
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let browser = |f: &dyn Fn(&ICoreWebView2Controller)| {
        // The browser can call back into this window, so nothing is borrowed meanwhile.
        if let Some(c) = CONTROLLER.with(|c| c.try_borrow().ok().and_then(|c| c.clone())) {
            f(&c)
        }
    };
    match message {
        WM_SIZE => browser(&|c| unsafe { fit(hwnd, c) }),
        WM_MOVE => browser(&|c| unsafe {
            let _ = c.NotifyParentWindowPositionChanged();
        }),
        WM_SETFOCUS => browser(&|c| unsafe {
            let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }),
        // The extension goes on, only the window goes.
        WM_CLOSE => put(Inbox::Closed),
        _ => return unsafe { DefWindowProcW(hwnd, message, a, b) },
    }
    LRESULT(0)
}
unsafe fn fit(hwnd: HWND, controller: &ICoreWebView2Controller) {
    let mut r = RECT::default();
    unsafe {
        // While it is minimized the page keeps its size.
        if GetClientRect(hwnd, &mut r).is_ok() && r.right > 0 && r.bottom > 0 {
            let _ = controller.SetBounds(r);
        }
    }
}

/// Waits for something the browser does in the background.
fn made<T: 'static>(rx: mpsc::Receiver<T>, waited: webview2_com::Result<()>) -> std::result::Result<T, String> {
    waited.map_err(|e| format!("{e:?}"))?;
    rx.try_recv().map_err(|_| "no answer".to_owned())
}
fn open_browser(start: &Start, hwnd: HWND, storage: &Storage) -> std::result::Result<ICoreWebView2, String> {
    let fail = |e: windows::core::Error| e.to_string();
    let folder = start.storage.parent().unwrap_or(&start.storage).join("browser");
    let environment = {
        let options = CoreWebView2EnvironmentOptions::default();
        unsafe {
            options.set_additional_browser_arguments(arguments().to_owned());
            options.set_are_browser_extensions_enabled(false);
        }
        let options: ICoreWebView2EnvironmentOptions = options.into();
        let (tx, rx) = mpsc::channel();
        // Two that start at once can be in the way of each other.
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        made(rx, CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |done| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &HSTRING::from(folder.as_path()), &options, &done).map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |code, environment| {
                code?;
                let _ = environment.map(|e| tx.send(e));
                Ok(())
            }),
        ))?
    };
    let controller = {
        let (tx, rx) = mpsc::channel();
        let environment = environment.clone();
        made(rx, CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |done| unsafe { environment.CreateCoreWebView2Controller(hwnd, &done).map_err(webview2_com::Error::WindowsError) }),
            Box::new(move |code, controller| {
                code?;
                let _ = controller.map(|c| tx.send(c));
                Ok(())
            }),
        ))?
    };
    unsafe {
        fit(hwnd, &controller);
        if let Ok(c) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = c.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR { A: 255, R: 18, G: 18, B: 18 });
        }
        // Hidden for the listener only: a page the browser thinks is hidden would stand still.
        controller.SetIsVisible(true).map_err(fail)?;
        let view = controller.CoreWebView2().map_err(fail)?;
        CONTROLLER.set(Some(controller));
        let settings = view.Settings().map_err(fail)?;
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetAreDevToolsEnabled(cfg!(debug_assertions));
        if let Ok(s) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s.SetIsPasswordAutosaveEnabled(false);
            let _ = s.SetIsGeneralAutofillEnabled(false);
        }
        listen(&view, &environment, start, storage).map_err(fail)?;
        view.Navigate(&HSTRING::from(origin(&start.file))).map_err(fail)?;
        Ok(view)
    }
}
unsafe fn listen(view: &ICoreWebView2, environment: &ICoreWebView2Environment, start: &Start, storage: &Storage) -> windows::core::Result<()> {
    let home = origin(&start.file);
    let mut token = 0;
    unsafe {
        // The page comes from here, and what it loads has to be allowed.
        view.AddWebResourceRequestedFilter(w!("*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new({
                let (home, environment, network) = (home.clone(), environment.clone(), start.network);
                let page = page(start, storage);
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let request = event.Request()?;
                    let url = text(|s| request.Uri(s));
                    let answer = if url == home {
                        let headers = format!(
                            "Content-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: {}",
                            policy(network)
                        );
                        let body = SHCreateMemStream(Some(page.as_bytes()));
                        environment.CreateWebResourceResponse(body.as_ref(), 200, w!("OK"), &HSTRING::from(headers))?
                    } else if url.starts_with("data:") || url.starts_with("blob:") || reqwest::Url::parse(&url).is_ok_and(|u| !url.starts_with(&home) && super::super::allowed(&u).is_ok()) {
                        return Ok(());
                    } else {
                        environment.CreateWebResourceResponse(None, 403, w!("Forbidden"), w!(""))?
                    };
                    event.SetResponse(&answer)
                }
            })),
            &mut token,
        )?;
        view.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new({
                let home = home.clone();
                move |_, event| {
                    if let Some(event) = event.filter(|e| text(|s| e.Source(s)).starts_with(&home)) {
                        put(Inbox::Said(text(|s| event.TryGetWebMessageAsString(s))))
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new({
                let mut first = true;
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let url = text(|s| event.Uri(s));
                    if std::mem::take(&mut first) {
                        return Ok(());
                    }
                    event.SetCancel(true)?;
                    let mut asked = Default::default();
                    event.IsUserInitiated(&mut asked)?;
                    if url.starts_with(&home) {
                        put(Inbox::Again)
                    } else if asked.as_bool() {
                        put(Inbox::Link(url))
                    }
                    Ok(())
                }
            })),
            &mut token,
        )?;
        view.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, event| {
                let Some(event) = event else { return Ok(()) };
                event.SetHandled(true)?;
                let mut asked = Default::default();
                event.IsUserInitiated(&mut asked)?;
                if asked.as_bool() {
                    put(Inbox::Link(text(|s| event.Uri(s))))
                }
                Ok(())
            })),
            &mut token,
        )?;
        // Camera, microphone, place and the like are nothing an extension of a music player needs.
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, event| {
                let Some(event) = event else { return Ok(()) };
                event.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)
            })),
            &mut token,
        )?;
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(|_, event| {
                let mut kind = Default::default();
                if let Some(event) = event {
                    event.ProcessFailedKind(&mut kind)?;
                }
                match kind {
                    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED | COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => {
                        put(Inbox::Broken("The page of this extension crashed"))
                    }
                    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => put(Inbox::Broken("The extension took too long and was stopped")),
                    // Others start again by themselves.
                    _ => {}
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

/// Ends COM on this thread, after everything that uses it.
struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub(super) fn run(start: &Start, events: Receiver<String>, desk: &mut Desk, stop: &Arc<AtomicBool>) -> Option<String> {
    use std::sync::atomic::Ordering::Relaxed;
    if let Err(e) = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok() {
        return Some(format!("The browser did not start: {e}"));
    }
    let _com = Com;
    let name = start.info["name"].as_str().unwrap_or(&start.file).to_owned();
    let mut window = match Window::create(&name) {
        Ok(w) => w,
        Err(e) => return Some(format!("The window of this extension could not be opened: {e}")),
    };
    let view = match open_browser(start, window.hwnd, &desk.storage) {
        Ok(v) => v,
        Err(e) => {
            desk.log.line(&format!("error {e}"));
            return Some("This extension needs the WebView2 Runtime from Microsoft. It comes with Windows 11; for older versions you get it at https://developer.microsoft.com/microsoft-edge/webview2".into());
        }
    };
    let born = Instant::now();

    // Another thread waits for the app, since this one waits for the window.
    let (tx, news) = mpsc::channel();
    let to = window.hwnd.0 as isize;
    std::thread::spawn(move || {
        for e in events {
            if tx.send(e).is_err() || unsafe { PostMessageW(Some(HWND(to as _)), NEWS, WPARAM(0), LPARAM(0)) }.is_err() {
                return;
            }
        }
    });
    unsafe { SetTimer(Some(window.hwnd), LOOK, 100, None) };
    let mut early = Some(Vec::new());
    let mut message = MSG::default();
    let tell = |early: &mut Option<Vec<String>>, event: String| match early {
        Some(early) => early.push(event),
        None => {
            let _ = unsafe { view.PostWebMessageAsString(&HSTRING::from(event)) };
        }
    };
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if stop.load(Relaxed) {
            return None;
        }
        if desk.storage.due() {
            desk.storage.write()
        }
        for event in news.try_iter() {
            if event == r#"{"type":"panel_open"}"# {
                window.show(true);
                tell(&mut early, r#"{"type":"panel_opened"}"#.into());
            } else {
                tell(&mut early, event)
            }
        }
        while let Some(what) = INBOX.with_borrow_mut(|i| i.pop_front()) {
            match what {
                Inbox::Said(json) => match desk.take(&json) {
                    Some(Aside::Ready) => {
                        for event in early.take().unwrap_or_default() {
                            tell(&mut None, event)
                        }
                    }
                    Some(Aside::Panel { show, title, large, fullscreen }) => {
                        if let Some(title) = title {
                            let _ = unsafe { SetWindowTextW(window.hwnd, &HSTRING::from(format!("{title} — {name}"))) };
                        }
                        if large && !window.shown {
                            window.grow()
                        }
                        if let Some(on) = show {
                            window.show(on)
                        }
                        if let Some(on) = fullscreen {
                            window.fill_screen(on)
                        }
                    }
                    _ => {}
                },
                Inbox::Link(url) => {
                    desk.out.send(Call::OpenUrl { url });
                }
                // Not over and over, should it do this at every start.
                Inbox::Again if born.elapsed() > Duration::from_secs(5) => {
                    desk.out.send(Call::Again);
                }
                Inbox::Again => desk.log.line("warn The page wanted to load again right after it started"),
                Inbox::Closed => {
                    window.show(false);
                    tell(&mut early, r#"{"type":"panel_closed"}"#.into());
                }
                Inbox::Broken(why) => return Some(why.into()),
            }
        }
    }
    None
}
