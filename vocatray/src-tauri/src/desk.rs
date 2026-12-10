//! 바탕화면 단어 창 — 옵션에서 켜면 화면 한쪽에 늘 떠 있는 작은 단어 창 (설계: docs/superpowers/specs/2026-12-09-desk-word-window-design.md).
//!
//! 트레이 카드와 같은 현재 단어(`AppState.current`)를 보여 준다. 현재 단어가 바뀌는 곳마다 `sync`가
//! 그 단어를 `settings.json`에 적고(다시 켜도 이어 보이게) 창에 `desk` 이벤트로 보낸다.
//! 창은 포커스를 받지 않는다 — 클릭해도 쓰던 프로그램의 포커스가 그대로다.
//! 위치는 왼쪽 아래 모서리(기준점)로 기억한다. 펼치면 위로 늘어나고 접으면 아래로 줄어든다.

use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use tauri::menu::{CheckMenuItem, CheckMenuItemBuilder, Submenu, SubmenuBuilder};
use tauri::{
    AppHandle, Emitter, Manager, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Wry,
};

use super::{AppState, Card, lock, present, progress_changed};
use crate::placement::{Area, area_index, clamp_desk_anchor, default_desk_anchor, place_desk};
use crate::store;
use crate::wordbook::Word;

const LABEL: &str = "desk";
/// 기본 위치에서 화면 가장자리와의 여백 (논리 픽셀, 카드와 같다)
const GAP: f64 = 6.0;
/// 옵션 › 바탕화면 창 내용 — (설정 값, 메뉴 이름)
const MODES: [(&str, &str); 3] = [("word", "단어만"), ("meaning", "단어와 뜻"), ("all", "단어, 뜻, 예문")];

#[derive(Clone, Serialize)]
pub struct DeskPayload {
    /// `None`이면 단어장을 다 외운 것
    word: Option<Word>,
    /// "word", "meaning", "all" — 접힌 상태에 보일 내용
    mode: String,
}

/// 옵션 메뉴의 바탕화면 창 항목 (`BookItems`와 같은 이유로 `AppState` 밖에 둔다)
pub struct DeskMenu {
    toggle: CheckMenuItem<Wry>,
    modes: Vec<CheckMenuItem<Wry>>,
}

/// 끄는 중이면 시작할 때의 창 위치와 커서 위치 (물리 픽셀)
#[derive(Default)]
pub struct DeskDrag(Mutex<Option<(PhysicalPosition<i32>, PhysicalPosition<f64>)>>);

fn drag_state(window: &WebviewWindow) -> MutexGuard<'_, Option<(PhysicalPosition<i32>, PhysicalPosition<f64>)>> {
    window.state::<DeskDrag>().inner().0.lock().unwrap_or_else(|e| e.into_inner())
}

fn save_settings(s: &AppState) {
    if let Err(e) = store::save_settings(&s.data_dir, &s.settings) {
        eprintln!("설정 저장 실패: {e}");
    }
}

/// 옵션 메뉴의 "바탕화면 단어 창"과 "바탕화면 창 내용" 하위 메뉴를 만든다.
pub fn menu_items(app: &AppHandle, on: bool, mode: &str) -> tauri::Result<(CheckMenuItem<Wry>, Submenu<Wry>)> {
    let toggle = CheckMenuItemBuilder::with_id("desk", "바탕화면 단어 창").checked(on).build(app)?;
    let mut submenu = SubmenuBuilder::new(app, "바탕화면 창 내용");
    let mut modes = Vec::new();
    for (id, label) in MODES {
        let item = CheckMenuItemBuilder::with_id(format!("desk-mode:{id}"), label)
            .checked(id == mode)
            .build(app)?;
        submenu = submenu.item(&item);
        modes.push(item);
    }
    app.manage(DeskMenu { toggle: toggle.clone(), modes });
    Ok((toggle, submenu.build()?))
}

/// 창을 만든다. 이미 있으면 그대로.
/// 숨겨 두었다가 `show()`로 보이면 그때 창이 활성화돼 쓰던 프로그램의 포커스를 가져간다 (tao가 만든 뒤의 show는 SW_SHOW).
/// 그래서 처음부터 보이는 채로, 포커스 없이 만든다 (SW_SHOWNOACTIVATE). 다만 내용을 그리기 전의 빈 창이 비치지 않게
/// 화면 밖에 만들어 두고, 화면이 내용을 그린 뒤 `fit_desk`가 제자리로 옮긴다.
pub fn open(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some() {
        return;
    }
    #[cfg(windows)]
    raise::watch(app);
    // 메뉴 이벤트(메인 스레드)에서 창을 만들면 Windows에서 멈출 수 있다 (WebView2) → 다른 스레드에서 만든다.
    let app = app.clone();
    std::thread::spawn(move || {
        let builder = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("desk.html".into()))
            .title("VocaTray · 바탕화면 단어")
            .inner_size(120.0, 30.0)
            .position(-32000.0, -32000.0)
            .decorations(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focusable(false)
            .focused(false)
            .shadow(true)
            .visible(true);
        if let Err(e) = builder.build() {
            eprintln!("바탕화면 단어 창을 열 수 없음: {e}");
        }
    });
}

/// 옵션 "바탕화면 단어 창" — 이 컴퓨터 설정이다. 끄면 창을 없앤다.
pub fn toggle(app: &AppHandle) {
    let on = {
        let mut s = lock(app);
        s.settings.desk = !s.settings.desk;
        save_settings(&s);
        s.settings.desk
    };
    // 체크 메뉴는 누르면 스스로 뒤집힌다 — 실제 값으로 다시 맞춘다
    if let Some(menu) = app.try_state::<DeskMenu>() {
        let _ = menu.toggle.set_checked(on);
    }
    if on {
        open(app);
    } else if let Some(window) = app.get_webview_window(LABEL) {
        // close()는 on_window_event가 막아 두었다 (사용자는 닫을 수 없다) → 이벤트 없이 없앤다
        let _ = window.destroy();
    }
}

/// 옵션 › 바탕화면 창 내용
pub fn set_mode(app: &AppHandle, mode: &str) {
    let mode = {
        let mut s = lock(app);
        s.settings.desk_mode = mode.to_string();
        save_settings(&s);
        s.settings.desk_mode().to_string()
    };
    // 체크 메뉴는 누를 때마다 스스로 뒤집히므로 고른 것만 체크되게 다시 맞춘다
    if let Some(menu) = app.try_state::<DeskMenu>() {
        let id = format!("desk-mode:{mode}");
        for item in &menu.modes {
            let _ = item.set_checked(item.id().as_ref() == id);
        }
    }
    sync(app);
}

/// 잠금 안에서 할 일: 창이 켜져 있는데 단어가 없으면 하나 고르고, 현재 단어가 바뀌었으면 적어 둔 뒤 창에 보낼 내용을 만든다.
pub(super) fn prepare(s: &mut AppState) -> DeskPayload {
    if s.settings.desk && s.current.is_none() {
        s.advance();
    }
    if s.settings.current_word != s.current {
        s.settings.current_word = s.current.clone();
        save_settings(s);
    }
    DeskPayload { word: s.current_entry(), mode: s.settings.desk_mode().to_string() }
}

/// 현재 단어나 표시 내용이 바뀌었다 — 현재 단어를 적어 두고, 창이 켜져 있으면 새 내용을 보낸다.
/// 바탕화면 창이 꺼져 있어도 부른다 (트레이 카드도 다시 켜면 같은 단어로 이어지게).
pub fn sync(app: &AppHandle) {
    let payload = {
        let mut s = lock(app);
        let payload = prepare(&mut s);
        if !s.settings.desk {
            return;
        }
        payload
    };
    let _ = app.emit_to(LABEL, "desk", payload);
}

/// 창이 처음 그릴 내용 — 창이 이벤트를 듣기 전에 나간 내용을 놓치지 않게 명령으로 한 번 읽는다.
#[tauri::command]
pub fn desk_word(app: AppHandle) -> DeskPayload {
    prepare(&mut lock(&app))
}

/// 창을 클릭했다 — 외웠어요 + 다음 단어
#[tauri::command]
pub fn desk_memorize(app: AppHandle) {
    {
        let mut s = lock(&app);
        // 다 외웠으면 할 일이 없다 (넘어가면 [◀ 이전]으로 돌아갈 단어를 잃는다)
        if s.current.is_none() {
            return;
        }
        if s.memorize_current() {
            s.save();
        }
    }
    progress_changed(&app);
    // 바탕화면 창은 포커스를 뺏지 않으니 클릭 카드가 떠 있는 채일 수 있다 → 그 카드도 새 단어로 다시 그린다.
    // click_visible로 가리지 않는다: 작은 창이 떠 있을 때도 참이라 숨은 클릭 카드를 띄워 버린다.
    let click_shown = app
        .get_webview_window(Card::Click.label())
        .is_some_and(|w| w.is_visible().unwrap_or(false));
    if click_shown {
        present(&app, Card::Click); // present가 sync까지 부른다
    } else {
        sync(&app);
    }
}

/// 커서가 정말 창 안에 있는가 — 화면이 받은 mouseleave가 진짜인지 가린다 (desk.ts).
/// 펼치면 `fit_desk`가 창을 위로 옮긴 뒤 키우고, 그다음 WebView2가 늘어난다. 그 사이 몇 ms 동안 커서가 뒤의 창이나
/// 아직 화면이 덮지 않은 자리에 걸려 mouseleave가 날 수 있다. 이 명령은 메인 스레드에서 `fit_desk`가 끝난 뒤에 돌아서
/// 창은 이미 제자리, 제 크기다.
#[tauri::command]
pub fn desk_cursor_inside(window: WebviewWindow) -> bool {
    let (Ok(cursor), Ok(pos), Ok(size)) = (window.cursor_position(), window.inner_position(), window.inner_size()) else {
        return false;
    };
    Area { x: pos.x as f64, y: pos.y as f64, w: size.width as f64, h: size.height as f64 }.contains(cursor.x, cursor.y)
}

/// 끌기 시작 — 화면이 마우스를 붙잡고 있는 동안 `desk_drag_to`로 따라 옮긴다.
/// Windows의 창 끌기(start_dragging)를 쓰지 않는 이유: 손을 뗀 것을 화면이 알 수 없어서 클릭과 끝을 가리기 어렵다.
#[tauri::command]
pub fn desk_drag_start(window: WebviewWindow) {
    if let (Ok(pos), Ok(cursor)) = (window.outer_position(), window.cursor_position()) {
        *drag_state(&window) = Some((pos, cursor));
    }
}

/// 끄는 중 — 시작 위치 + 커서가 움직인 만큼. 커서는 Rust가 읽는다 (화면 배율을 따질 필요가 없다).
#[tauri::command]
pub fn desk_drag_to(window: WebviewWindow) {
    let Some((pos, start)) = *drag_state(&window) else {
        return;
    };
    if let Ok(cursor) = window.cursor_position() {
        let x = pos.x + (cursor.x - start.x).round() as i32;
        let y = pos.y + (cursor.y - start.y).round() as i32;
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

/// 끌기 끝 — 놓은 자리를 기준점(왼쪽 아래 모서리)으로 저장한다. 프로그램이 옮긴 것은 저장하지 않는다.
#[tauri::command]
pub fn desk_drag_end(window: WebviewWindow) {
    *drag_state(&window) = None;
    // 기준점은 보이는 내용의 왼쪽 아래 모서리 (`frame_offset` 참고). 작업 표시줄 위나 화면 밖으로 조금 넘겨 놓았으면
    // 그 화면의 작업 영역 안으로 당겨서 저장한다 — 바로 다음 맞춤이 그 자리로 옮긴다.
    let (Ok(pos), Ok(size), Ok(Some(monitor))) = (window.inner_position(), window.inner_size(), window.current_monitor())
    else {
        return;
    };
    let anchor = (pos.x as f64, (pos.y + size.height as i32) as f64);
    let (x, y) = clamp_desk_anchor(anchor, size.width as f64, size.height as f64, work_area(&monitor));
    let mut s = lock(window.app_handle());
    s.settings.desk_anchor = Some([x.round() as i32, y.round() as i32]);
    save_settings(&s);
}

/// 보이는 내용이 창 바깥 위치에서 떨어진 만큼 (물리 픽셀). 테두리 없는 창도 그림자를 위한 보이지 않는 테두리가 있어서
/// Windows에서는 왼쪽 8, 위 1픽셀쯤 된다. 자리 계산은 보이는 내용 기준으로 하고, 옮길 때만 이 차이를 뺀다
/// (안 그러면 기본 위치에서 화면 오른쪽 끝을 넘는다).
fn frame_offset(window: &WebviewWindow) -> (i32, i32) {
    match (window.outer_position(), window.inner_position()) {
        (Ok(outer), Ok(inner)) => (inner.x - outer.x, inner.y - outer.y),
        _ => (0, 0),
    }
}

fn screen_area(monitor: &Monitor) -> Area {
    let (pos, size) = (monitor.position(), monitor.size());
    Area { x: pos.x as f64, y: pos.y as f64, w: size.width as f64, h: size.height as f64 }
}

fn work_area(monitor: &Monitor) -> Area {
    let work = monitor.work_area();
    Area {
        x: work.position.x as f64,
        y: work.position.y as f64,
        w: work.size.width as f64,
        h: work.size.height as f64,
    }
}

/// 화면이 내용을 그릴 때마다 그 크기(논리 픽셀)를 알려 준다 — 기준점에서 위로 놓는다 (처음엔 화면 밖에서 제자리로).
#[tauri::command]
pub fn fit_desk(window: WebviewWindow, width: f64, height: f64) {
    // 끄는 도중 펼치기, 접기로 옛 기준점에 튀지 않게 (끌기가 끝나면 화면이 다시 부른다)
    if drag_state(&window).is_some() {
        return;
    }
    let app = window.app_handle();
    let anchor = lock(app).settings.desk_anchor;
    let Ok(monitors) = app.available_monitors() else {
        return;
    };
    // 저장된 기준점이 어느 화면 안에 있으면 그 화면, 아니면(처음이거나 모니터를 뺐으면) 주 모니터의 기본 위치.
    // 작업 영역이 아니라 화면 전체로 찾는다 — 작업 표시줄을 옮기거나 키워도 기본 위치로 튀지 않고 안으로 밀리게.
    // 아래 끝은 영역 밖이라 1픽셀 위를 본다.
    let screens: Vec<Area> = monitors.iter().map(screen_area).collect();
    let saved = anchor.and_then(|[x, y]| {
        let (x, y) = (x as f64, y as f64);
        let i = area_index(&screens, x, y - 1.0)?;
        Some((monitors[i].clone(), (x, y)))
    });
    let (monitor, anchor) = match saved {
        Some((monitor, anchor)) => (monitor, Some(anchor)),
        None => {
            let Some(monitor) = app.primary_monitor().ok().flatten().or_else(|| monitors.first().cloned()) else {
                return;
            };
            (monitor, None)
        }
    };
    let area = work_area(&monitor);
    let scale = monitor.scale_factor();
    let (w, h) = (width * scale, height * scale);
    let anchor = anchor.unwrap_or_else(|| default_desk_anchor(area, w, GAP * scale));
    let (x, y) = place_desk(anchor, w, h, area);
    // 위치를 먼저 옮긴다 — 배율이 다른 모니터로 가면 창 크기가 다시 계산되므로 크기는 그다음에.
    // set_position은 바깥 위치라서 보이는 내용과 테두리 차이만큼 빼고 옮긴다 (`frame_offset`).
    let (dx, dy) = frame_offset(&window);
    let _ = window.set_position(PhysicalPosition::new(x.round() as i32 - dx, y.round() as i32 - dy));
    let _ = window.set_size(PhysicalSize::new(w.round() as u32, h.round() as u32));
}

/// 다른 창으로 옮겨 갈 때마다 바탕화면 창을 '항상 위' 창들의 맨 위로 다시 올린다 (포커스는 가져가지 않는다).
///
/// '항상 위' 창끼리는 나중에 올라온 창이 위다. 이 창은 포커스를 받지 않아서 Windows가 올려 줄 일이 클릭밖에 없다.
/// 그래서 다른 앱의 '항상 위' 창(트레이 팝업 등)이 한 번 위로 오면 클릭할 때까지 그 밑에 깔려 있었다.
/// 새로 앞에 온 창이 '항상 위' 창이면 사용자가 지금 그 창을 쓰는 것이니 그대로 두고, 일반 창으로 옮겨 갈 때 올린다.
/// 우리 앱의 창(카드, 작은 창)으로 옮겨 갈 때는 알림이 오지 않는다 (`WINEVENT_SKIPOWNPROCESS`) — 카드가 위에 보여야 한다.
#[cfg(windows)]
mod raise {
    use std::sync::{Once, OnceLock};

    use tauri::{AppHandle, Manager};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use windows::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, GWL_EXSTYLE, GetWindowLongW, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetWindowPos, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WS_EX_TOPMOST,
    };

    static APP: OnceLock<AppHandle> = OnceLock::new();

    /// 한 번만 건다. 메인 스레드에서 불러야 한다 — 알림이 훅을 건 스레드의 메시지 루프로 온다.
    pub fn watch(app: &AppHandle) {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let _ = APP.set(app.clone());
            unsafe {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(on_foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
            }
        });
    }

    unsafe extern "system" fn on_foreground(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
        let Some(Ok(desk)) = APP.get().and_then(|app| app.get_webview_window(super::LABEL)).map(|w| w.hwnd()) else {
            return;
        };
        unsafe {
            if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
                return;
            }
            let _ = SetWindowPos(desk, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}
