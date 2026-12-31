//! The window: the browser engine of Windows with Spotify's page in it. All of it is on one thread; what
//! has to be loaded and patched is on others, which leave their answers in a channel and wake this one.
use mystify::serve::{self, Answer, Source, Way};
use std::{
    cell::RefCell,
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
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
};

const CLASS: PCWSTR = w!("MystifyWindow");
/// An answer waits in the channel.
const ANSWERED: u32 = WM_APP + 1;
const CHECK: usize = 1;

type Waiting = (ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral);
thread_local! {
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
    /// Where the window was before it filled the screen.
    static BEFORE: RefCell<Option<WINDOWPLACEMENT>> = const { RefCell::new(None) };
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

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    // The browser can call back into this window, so nothing stays borrowed meanwhile.
    let controller = || CONTROLLER.with(|c| c.try_borrow().ok().and_then(|c| c.clone()));
    unsafe {
        match message {
            WM_SIZE => {
                if let Some(c) = controller() {
                    let _ = c.SetIsVisible(a.0 != SIZE_MINIMIZED as usize);
                    fit(hwnd, &c)
                }
            }
            WM_MOVE => {
                if let Some(c) = controller() {
                    let _ = c.NotifyParentWindowPositionChanged();
                }
            }
            WM_SETFOCUS => {
                if let Some(c) = controller() {
                    let _ = c.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
                }
            }
            WM_GETMINMAXINFO => {
                let scale = GetDpiForWindow(hwnd).max(96) as i32;
                (*(b.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 480 * scale / 96, y: 360 * scale / 96 };
            }
            WM_DPICHANGED => {
                let r = *(b.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            WM_CLOSE => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, message, a, b),
        }
    }
    LRESULT(0)
}
fn fit(hwnd: HWND, controller: &ICoreWebView2Controller) {
    let mut r = RECT::default();
    unsafe {
        if GetClientRect(hwnd, &mut r).is_ok() && r.right > 0 && r.bottom > 0 {
            let _ = controller.SetBounds(r);
        }
    }
}

/// Waits for something the browser does in the background.
fn made<T>(rx: mpsc::Receiver<T>, waited: webview2_com::Result<()>) -> std::result::Result<T, String> {
    waited.map_err(|e| format!("{e:?}"))?;
    rx.try_recv().map_err(|_| "no answer".to_owned())
}
fn open(hwnd: HWND, folder: &Path) -> std::result::Result<(ICoreWebView2Environment, ICoreWebView2), String> {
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
        fit(hwnd, &controller);
        let view = controller.CoreWebView2().map_err(|e| e.to_string())?;
        if let Ok(settings) = view.Settings() {
            let _ = settings.SetIsStatusBarEnabled(false);
            let _ = settings.SetAreHostObjectsAllowed(false);
            let _ = settings.SetIsWebMessageEnabled(false);
        }
        view
    };
    CONTROLLER.set(Some(controller));
    Ok((environment, view))
}

/// What the page asks for and is still being made, by number.
#[derive(Default)]
struct Desk {
    waiting: RefCell<HashMap<u64, Waiting>>,
}
impl Desk {
    fn hand_over(&self, environment: &ICoreWebView2Environment, number: u64, answer: Option<Answer>) {
        let Some((event, deferral)) = self.waiting.borrow_mut().remove(&number) else { return };
        unsafe {
            // Without an answer the original is loaded.
            if let Some(a) = answer {
                let headers = format!("Content-Type: {}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store", a.mime);
                let body = SHCreateMemStream(Some(&a.body));
                if let Ok(r) = environment.CreateWebResourceResponse(body.as_ref(), 200, w!("OK"), &HSTRING::from(headers)) {
                    let _ = event.SetResponse(&r);
                }
            }
            let _ = deferral.Complete();
        }
    }
}

fn listen(hwnd: HWND, view: &ICoreWebView2, desk: &Rc<Desk>, source: &Arc<Source>, answers: mpsc::Sender<(u64, Option<Answer>)>) -> windows::core::Result<()> {
    let mut token = 0;
    let window = hwnd.0 as isize;
    unsafe {
        view.AddWebResourceRequestedFilter(w!("https://open.spotifycdn.com/cdn/build/web-player/*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        view.AddWebResourceRequestedFilter(w!("https://open.spotify.com/*"), COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?;
        view.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new({
                let (desk, source) = (desk.clone(), source.clone());
                let mut last = 0u64;
                move |_, event| {
                    let Some(event) = event else { return Ok(()) };
                    let request = event.Request()?;
                    let url = text(|s| request.Uri(s));
                    if !serve::wants(&url) {
                        return Ok(());
                    }
                    last += 1;
                    let number = last;
                    let deferral = event.GetDeferral()?;
                    desk.waiting.borrow_mut().insert(number, (event, deferral));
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
            &NavigationStartingEventHandler::create(Box::new(|view, event| {
                let (Some(view), Some(event)) = (view, event) else { return Ok(()) };
                let url = text(|s| event.Uri(s));
                match serve::way(&url) {
                    Way::Here => {}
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
            &DocumentTitleChangedEventHandler::create(Box::new(move |view, _| {
                let title = view.map(|v| text(|s| v.DocumentTitle(s))).unwrap_or_default();
                let title = if title.is_empty() || title.starts_with("Spotify") { "Mystify".into() } else { title };
                SetWindowTextW(HWND(window as _), &HSTRING::from(title))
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
    let folder = match &check {
        Some(f) => f.clone(),
        None => PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| ".".into())).join("Mystify Client"),
    };
    let _ = fs::create_dir_all(&folder);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // A second start only brings the first one to the front.
        let one = CreateMutexW(None, false, w!("MystifyClientRuns"));
        if check.is_none() && one.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(first) = FindWindowW(CLASS, None) {
                if IsIconic(first).as_bool() {
                    let _ = ShowWindow(first, SW_RESTORE);
                }
                let _ = SetForegroundWindow(first);
            }
            return 0;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let place = folder.join("window.txt");
    let hwnd = match create(placement(&place)) {
        Ok(w) => w,
        Err(e) => {
            complain(&format!("The window could not be opened: {e}"));
            return 1;
        }
    };
    let source = Arc::new(Source::new(folder.clone()));
    let (environment, view) = match open(hwnd, &folder) {
        Ok(v) => v,
        Err(e) => {
            source.say(&format!("the browser did not start: {e}"));
            if check.is_none() {
                complain("Mystify needs the WebView2 Runtime from Microsoft. It comes with Windows 11; for older versions you get it at https://developer.microsoft.com/microsoft-edge/webview2");
            }
            return 1;
        }
    };
    let desk = Rc::new(Desk::default());
    let (tx, answers) = mpsc::channel();
    if check.is_some() {
        if let Err(e) = overhear(&view, &source) {
            source.say(&format!("errors of the page stay unheard: {e}"));
        }
    }
    let started = listen(hwnd, &view, &desk, &source, tx).and_then(|_| unsafe {
        // Spotify's page allows only its own scripts. Those of add-ons come from elsewhere.
        view.CallDevToolsProtocolMethod(w!("Page.setBypassCSP"), w!("{\"enabled\":true}"), &CallDevToolsProtocolMethodCompletedHandler::create(Box::new({
            let (view, source) = (view.clone(), source.clone());
            move |code, _| {
                if let Err(e) = code {
                    source.say(&format!("add-ons from the internet will not load: {e}"));
                }
                view.Navigate(&HSTRING::from(serve::HOME))
            }
        })))
    });
    if let Err(e) = started {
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
        for (number, answer) in answers.try_iter() {
            desk.hand_over(&environment, number, answer)
        }
        if message.message == WM_TIMER && message.wParam.0 == CHECK {
            if let Some(check) = &mut check {
                if check.look(&view) {
                    break;
                }
            }
        }
    }
    remember(hwnd, &place);
    if let Some(c) = CONTROLLER.take() {
        let _ = unsafe { c.Close() };
    }
    match check {
        Some(check) => !check.ok as i32,
        None => message.wParam.0 as i32,
    }
}
