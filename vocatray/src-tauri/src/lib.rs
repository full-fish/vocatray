//! VocaTray — 트레이 아이콘에 마우스를 올리면 영단어 카드가 뜬다 (PLAN.md §5).
//!
//! 창은 두 개다. `hover`(마우스를 올리면 뜨는 읽기 전용 카드)와 `click`(아이콘을 클릭하면 뜨는,
//! 버튼 있는 카드). 둘 다 처음부터 숨겨 둔 채 만들어 두고 보였다 숨겼다만 한다.
//! 카드를 띄우는 순서: Rust가 `card` 이벤트로 단어를 보냄 → 화면이 그리고 높이를 재서
//! `card_ready` 호출 → Rust가 창 크기·위치를 맞추고 보여 줌. 내용을 다 그린 뒤에 보여 주므로
//! 이전 단어가 잠깐 비치지 않는다.
//!
//! 외운 단어 창(`words`)과 퀴즈 창(`quiz`)은 트레이 메뉴에서 열 때 만들고 닫으면 없앤다.
//! 옵션을 켜면 이 창들이 카드처럼 트레이 위에 작게 뜨고, 포커스를 잃으면 닫힌다.

mod desk;
mod gdrive;
mod picker;
mod placement;
mod store;
mod sync;
mod update;
mod wordbook;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::menu::{
    CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuEvent, MenuItem, MenuItemBuilder, SubmenuBuilder,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::webview::PageLoadEvent;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, Rect, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, Window, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

use picker::Picker;
use placement::{Area, place_card};
use store::{Mode, Progress, QuizCount, QuizStats, Settings};
use wordbook::{Word, WordBook};

/// 마우스가 아이콘 위에 이만큼 머물러야 카드를 띄운다 — 지나가기만 해서는 카드가 뜨지 않게.
const HOVER_DELAY: Duration = Duration::from_millis(300);
/// 호버 중 커서가 아직 아이콘 위에 있는지 확인하는 간격.
const HOVER_POLL: Duration = Duration::from_millis(100);
/// 클릭 카드가 포커스를 잃고 닫힌 직후의 아이콘 클릭은 "닫기"로 본다 (다시 열지 않음).
const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// 카드 너비와 아이콘과의 간격 (논리 픽셀) — 너비는 tauri.conf.json의 창 너비와 같게.
const CARD_WIDTH: f64 = 240.0;
const CARD_GAP: f64 = 6.0;
/// 단어장을 고른 적이 없을 때 쓰는 단어장.
const DEFAULT_BOOK: &str = "middle";
/// [몰라요]를 누른 단어는 이만큼 다른 단어를 본 뒤에 한 번 더 나온다.
const AGAIN_GAP: usize = 10;
/// 트레이 메뉴에서 여는 창 — 옵션을 켜면 작은 창으로 뜬다.
const MENU_WINDOWS: [&str; 3] = ["words", "quiz", "stats"];
/// 옵션 › 테마 — (styles.css의 `data-theme` 값, 메뉴 이름). 빈 값은 기본 (시스템 밝기를 따라감)
const THEMES: [(&str, &str); 5] = [("", "기본"), ("cream", "크림"), ("mono", "흑백"), ("sage", "세이지"), ("night", "밤하늘")];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Card {
    Hover,
    Click,
}

impl Card {
    fn label(self) -> &'static str {
        match self {
            Card::Hover => "hover",
            Card::Click => "click",
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CardPayload {
    card: Card,
    seq: u64,
    /// `None`이면 단어장을 다 외운 것
    word: Option<Word>,
    /// [◀ 이전]으로 돌아온 단어는 이미 외웠을 수 있다 → [외웠어요] 자리에 [못 외웠어요]
    memorized: bool,
    has_previous: bool,
    book_title: String,
    remaining: usize,
    total: usize,
}

struct AppState {
    books: Vec<WordBook>,
    data_dir: PathBuf,
    settings: Settings,
    progress: Progress,
    picker: Picker,
    /// 호버 카드에 마지막으로 뜬 단어 — 클릭 카드는 이 단어를 대상으로 한다 (§5.3).
    current: Option<String>,
    /// 바로 전 단어 — [◀ 이전]으로 한 번 돌아갈 수 있다 ([외웠어요]를 잘못 눌렀을 때).
    previous: Option<String>,
    /// [◀ 이전]으로 돌아가기 전에 보던 단어 — [다음]을 누르면 이 단어로 돌아온다.
    upcoming: Option<String>,
    tray_rect: Option<Rect>,
    hovering: bool,
    /// 호버를 시작할 때마다 1씩 — 감시 스레드가 그사이 새로 시작된 호버의 것인지 가린다.
    hover_generation: u64,
    /// 우클릭 메뉴를 열었다 — 커서가 아이콘을 떠날 때까지 호버 카드를 띄우지 않는다.
    /// 안 그러면 0.3초 뒤에 뜬 호버 카드가 막 뜬 메뉴를 닫아 버린다.
    hover_muted: bool,
    /// 카드 내용 번호 — 더 새 내용이 나간 뒤 늦게 온 `card_ready`는 무시한다.
    seq: u64,
    /// 클릭 카드나 작은 창이 떠 있다 — 그동안 호버 카드를 띄우지 않는다.
    click_visible: bool,
    click_hidden_at: Option<Instant>,
}

impl AppState {
    fn book(&self) -> &WordBook {
        let selected = self.progress.selected_book().unwrap_or(DEFAULT_BOOK);
        self.books
            .iter()
            .find(|b| b.id == selected)
            .unwrap_or(&self.books[0])
    }

    /// 선택한 단어장 − 외운 단어 (어느 방향으로든 외운 단어는 카드에 내지 않는다)
    fn candidates(&self) -> Vec<String> {
        self.book()
            .words
            .iter()
            .map(Word::key)
            .filter(|key| !self.progress.is_memorized_any(key))
            .collect()
    }

    /// 퀴즈에 낼 단어: `book` 단어장(`None`이면 모든 단어장)에서 `all`이면 외웠든 안 외웠든 모두, 아니면 `mode` 방향으로 외운 단어만.
    /// 그 방향의 진짜 외운 단어는 뺀다. 같은 단어가 여러 단어장에 있으면 지금 단어장의 뜻.
    fn quiz_candidates(&self, book: Option<&str>, all: bool, mode: Mode) -> Vec<(String, &Word)> {
        let books: Vec<&WordBook> = match book.and_then(|id| self.books.iter().find(|b| b.id == id)) {
            Some(b) => vec![b],
            None => std::iter::once(self.book()).chain(&self.books).collect(),
        };
        let mut seen = HashSet::new();
        books
            .into_iter()
            .flat_map(|b| &b.words)
            .map(|w| (w.key(), w))
            .filter(|(key, _)| seen.insert(key.clone()))
            .filter(|(key, _)| all || self.progress.is_memorized(key, mode))
            .filter(|(key, _)| !self.progress.quiz_stats(key, mode).mastered())
            .collect()
    }

    fn advance(&mut self) {
        let candidates = self.candidates();
        // 다 외워서 보여 줄 단어가 없으면 그대로 둔다 — [◀ 이전]으로 돌아갈 마지막 단어를 지우지 않게
        if self.current.is_none() && candidates.is_empty() {
            return;
        }
        self.previous = self.current.take();
        self.current = match self.upcoming.take() {
            Some(key) if candidates.contains(&key) => Some(key),
            _ => self.picker.next(&candidates),
        };
    }

    fn back(&mut self) {
        if let Some(previous) = self.previous.take() {
            self.upcoming = self.current.take();
            self.current = Some(previous);
        }
    }

    /// 단어장이 바뀌었을 때 — 처음부터 새로 고른다.
    fn reset_words(&mut self) {
        self.picker.reset();
        self.current = None;
        self.previous = None;
        self.upcoming = None;
    }

    /// [외웠어요]: 지금 단어를 두 방향 모두 외움으로 기록하고 다음 단어로. 기록했으면 `true` (저장은 부르는 쪽이 한다).
    /// [◀ 이전]으로 돌아온 이미 외운 단어는 기록을 다시 쓰지 않고 넘어가기만 한다.
    fn memorize_current(&mut self) -> bool {
        let recorded = match self.current.clone() {
            Some(key) if !self.progress.is_memorized_any(&key) => {
                let at = store::now();
                for mode in Mode::ALL {
                    self.progress.set_memorized(&key, mode, true, at.clone());
                }
                true
            }
            _ => false,
        };
        self.advance();
        recorded
    }

    /// 다시 켰을 때 — 저장된 현재 단어가 지금 단어장의 안 외운 단어면 그 단어로 시작한다.
    fn restore_current(&mut self, key: Option<String>) {
        if let Some(key) = key.filter(|key| self.candidates().contains(key)) {
            self.current = Some(key);
        }
    }

    /// 현재 단어 (지금 단어장에서 찾은 것)
    fn current_entry(&self) -> Option<Word> {
        let key = self.current.as_ref()?;
        self.book().words.iter().find(|w| &w.key() == key).cloned()
    }

    fn payload(&mut self, card: Card) -> CardPayload {
        self.seq += 1;
        let word = self.current_entry();
        let book = self.book();
        CardPayload {
            card,
            seq: self.seq,
            word,
            memorized: self.current.as_ref().is_some_and(|key| self.progress.is_memorized_any(key)),
            has_previous: self.previous.is_some(),
            book_title: book.title.clone(),
            remaining: self.candidates().len(),
            total: book.words.len(),
        }
    }

    fn save(&self) {
        if let Err(e) = store::save_progress(&self.data_dir, &self.progress) {
            eprintln!("학습 기록 저장 실패: {e}");
        }
    }
}

/// 트레이 메뉴의 단어장 체크 항목. `AppState` 밖에 두는 이유: 메뉴 항목이 들어 있으면 `AppState`를 쓰는
/// 단위 테스트가 Windows 공용 컨트롤 v6을 찾다가 실행조차 안 된다 (테스트 실행 파일엔 그 매니페스트가 없다).
struct BookItems(Vec<CheckMenuItem<tauri::Wry>>);

/// 트레이 메뉴의 테마 체크 항목 (`BookItems`와 같은 이유로 `AppState` 밖에 둔다)
struct ThemeItems(Vec<CheckMenuItem<tauri::Wry>>);

/// 트레이 메뉴의 동기화 줄 — 동기화 스레드가 글자를 바꾼다.
struct SyncMenu {
    status: MenuItem<tauri::Wry>,
    sync_now: MenuItem<tauri::Wry>,
    account: MenuItem<tauri::Wry>,
}

/// 상태 잠금. 잠근 채로 창 API를 부르지 않는다 — 창 API는 메인 스레드를 기다릴 수 있다.
fn lock(app: &AppHandle) -> MutexGuard<'_, AppState> {
    app.state::<Mutex<AppState>>()
        .inner()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn present(app: &AppHandle, card: Card) {
    let payload = lock(app).payload(card);
    if let Err(e) = app.emit("card", payload) {
        eprintln!("카드 이벤트 전송 실패: {e}");
    }
    // 카드 명령과 호버, 클릭이 모두 여기를 지난다 — 현재 단어가 바뀌었으면 바탕화면 창도 바꾼다
    desk::sync(app);
}

fn hide(app: &AppHandle, card: Card) {
    if let Some(window) = app.get_webview_window(card.label()) {
        let _ = window.hide();
    }
}

fn on_tray_event(app: &AppHandle, event: TrayIconEvent) {
    match event {
        // tray-icon이 Leave를 놓쳤다면 다음 진입은 Enter가 아니라 Move로 온다 — 둘 다 호버 시작으로 본다.
        TrayIconEvent::Enter { rect, .. } | TrayIconEvent::Move { rect, .. } => {
            let generation = {
                let mut s = lock(app);
                s.tray_rect = Some(rect);
                if s.hovering || s.click_visible {
                    return;
                }
                s.hovering = true;
                s.hover_generation += 1;
                s.hover_generation
            };
            let app = app.clone();
            std::thread::spawn(move || watch_hover(app, generation));
        }
        TrayIconEvent::Leave { .. } => leave_hover(app),
        TrayIconEvent::Click {
            rect,
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => {
            {
                let mut s = lock(app);
                s.tray_rect = Some(rect);
                s.hovering = false;
                // 클릭 카드가 방금 포커스를 잃고 닫혔다면 이번 클릭은 "닫기"였다.
                if s.click_hidden_at.is_some_and(|t| t.elapsed() < REOPEN_GUARD) {
                    return;
                }
                if s.current.is_none() {
                    s.advance();
                }
            }
            hide(app, Card::Hover);
            present(app, Card::Click);
        }
        // 우클릭은 메뉴만 — 호버 감시는 그대로 두어 커서가 떠나는 것을 알아채게 하고 카드만 막는다.
        // 우클릭 메뉴로 여는 작은 창도 아이콘 옆에 뜨게 위치를 기억한다.
        TrayIconEvent::Click {
            rect,
            button: MouseButton::Right,
            ..
        } => {
            {
                let mut s = lock(app);
                s.tray_rect = Some(rect);
                s.hover_muted = true;
            }
            hide(app, Card::Hover);
        }
        TrayIconEvent::Click { rect, .. } => lock(app).tray_rect = Some(rect),
        _ => {}
    }
}

/// 호버 한 번을 지켜본다: 커서가 아이콘 위에 0.3초 머물면 카드를 띄우고, 떠나면 닫는다.
/// Leave 이벤트만 믿지 않는 이유: tray-icon은 아이콘 위에 멈췄다가 빠르게 빠져나가면
/// Leave를 보내지 않을 때가 있다.
fn watch_hover(app: AppHandle, generation: u64) {
    let started = Instant::now();
    let mut shown = false;
    loop {
        std::thread::sleep(HOVER_POLL);
        let rect = {
            let s = lock(&app);
            if !s.hovering || s.hover_generation != generation {
                return;
            }
            s.tray_rect
        };
        let inside = match (rect, app.cursor_position()) {
            (Some(rect), Ok(cursor)) => icon_area(rect).contains(cursor.x, cursor.y),
            _ => false,
        };
        if !inside {
            leave_hover(&app);
            return;
        }
        if !shown && started.elapsed() >= HOVER_DELAY {
            shown = true;
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || show_hover(&handle, generation));
        }
    }
}

fn leave_hover(app: &AppHandle) {
    {
        let mut s = lock(app);
        s.hovering = false;
        s.hover_muted = false;
    }
    hide(app, Card::Hover);
}

fn show_hover(app: &AppHandle, generation: u64) {
    {
        let mut s = lock(app);
        if !s.hovering || s.hover_generation != generation || s.click_visible || s.hover_muted {
            return;
        }
        // 호버는 현재 단어를 다시 보여 주기만 한다 — 다음 단어는 [외웠어요]·[다음]을 눌러야 나온다.
        if s.current.is_none() {
            s.advance();
        }
    }
    present(app, Card::Hover);
}

fn icon_area(rect: Rect) -> Area {
    // 트레이 이벤트의 위치·크기는 물리 픽셀이라 배율 값은 쓰이지 않는다.
    let pos = rect.position.to_physical::<f64>(1.0);
    let size = rect.size.to_physical::<f64>(1.0);
    Area { x: pos.x, y: pos.y, w: size.width, h: size.height }
}

fn position_near_tray(app: &AppHandle, window: &WebviewWindow, rect: Rect, width: f64, height: f64) {
    let icon = icon_area(rect);
    let Ok(Some(monitor)) = app.monitor_from_point(icon.x + icon.w / 2.0, icon.y + icon.h / 2.0)
    else {
        return;
    };
    let scale = monitor.scale_factor();
    let work = monitor.work_area();
    let work = Area {
        x: work.position.x as f64,
        y: work.position.y as f64,
        w: work.size.width as f64,
        h: work.size.height as f64,
    };
    let (w, h) = (width * scale, height * scale);
    let (x, y) = place_card(icon, w, h, work, CARD_GAP * scale);
    // 위치를 먼저 옮긴다 — 배율이 다른 모니터로 가면 창 크기가 다시 계산되므로 크기는 그다음에.
    let _ = window.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
    let _ = window.set_size(PhysicalSize::new(w.round() as u32, h.round() as u32));
}

/// 화면이 새 내용을 다 그린 뒤 부른다 — 그 높이로 창 크기·위치를 맞추고 보여 준다.
#[tauri::command]
fn card_ready(app: AppHandle, card: Card, seq: u64, height: f64) {
    let rect = {
        let s = lock(&app);
        // 그사이 더 새 내용이 나갔거나, 마우스가 이미 아이콘을 떠났으면 보여 주지 않는다.
        if seq != s.seq
            || (card == Card::Hover && (!s.hovering || s.click_visible || s.hover_muted))
        {
            return;
        }
        s.tray_rect
    };
    let Some(window) = app.get_webview_window(card.label()) else {
        return;
    };
    if let Some(rect) = rect {
        position_near_tray(&app, &window, rect, CARD_WIDTH, height);
    }
    let _ = window.show();
    if card == Card::Click {
        let _ = window.set_focus();
        lock(&app).click_visible = true;
    }
}

#[tauri::command]
fn memorize(app: AppHandle) {
    {
        let mut s = lock(&app);
        if s.memorize_current() {
            s.save();
        }
    }
    progress_changed(&app);
    present(&app, Card::Click);
}

/// [외웠어요] 자리의 [못 외웠어요]: [◀ 이전]으로 돌아온 단어를 두 방향 모두 되돌리고 그 단어에 머문다.
#[tauri::command]
fn unmemorize(app: AppHandle) {
    let key = lock(&app).current.clone();
    if let Some(key) = key {
        forget(&app, &key, &Mode::ALL);
    }
    present(&app, Card::Click);
}

#[tauri::command]
fn next_word(app: AppHandle) {
    lock(&app).advance();
    present(&app, Card::Click);
}

/// [몰라요] — 다음 단어로 넘어가되, 이 단어를 `AGAIN_GAP`개 뒤에 한 번 더 보여 준다.
#[tauri::command]
fn dont_know(app: AppHandle) {
    {
        let mut s = lock(&app);
        if let Some(key) = s.current.clone() {
            s.picker.again(&key, AGAIN_GAP);
        }
        s.advance();
    }
    present(&app, Card::Click);
}

#[tauri::command]
fn previous_word(app: AppHandle) {
    lock(&app).back();
    present(&app, Card::Click);
}

#[derive(Serialize)]
struct MemorizedWord {
    key: String,
    at: String,
    word: Word,
    quiz: QuizStats,
    /// 퀴즈를 연속으로 `store::MASTERED_STREAK`번 맞힌 "진짜 외운 단어"
    mastered: bool,
}

/// `mode` 방향으로 외운 단어: 최근에 외운 것부터. 외운 기록은 단어장과 상관없이 단어마다 하나라
/// 모든 단어장에서 찾는다 (같은 단어가 여러 단어장에 있으면 지금 단어장의 뜻).
#[tauri::command]
fn memorized_words(app: AppHandle, mode: Mode) -> Vec<MemorizedWord> {
    memorized(&lock(&app), mode)
}

/// 퀴즈 한 문제 — `AppState::quiz_candidates`에서 가중치대로 뽑는다 (picker::pick_weighted). 낼 단어가 없으면 `None`.
#[tauri::command]
fn quiz_word(app: AppHandle, book: Option<String>, all: bool, mode: Mode) -> Option<MemorizedWord> {
    let s = lock(&app);
    let candidates = s.quiz_candidates(book.as_deref(), all, mode);
    let quiz: Vec<QuizStats> = candidates.iter().map(|(key, _)| s.progress.quiz_stats(key, mode)).collect();
    let streaks: Vec<u32> = quiz.iter().map(|q| q.streak).collect();
    let i = picker::pick_weighted(&streaks, fastrand::f64())?;
    let (key, word) = &candidates[i];
    let at = s.progress.words.get(key).map(|r| r.mode(mode).at.clone()).unwrap_or_default();
    Some(MemorizedWord { key: key.clone(), at, word: (*word).clone(), quiz: quiz[i], mastered: false })
}

#[derive(Serialize)]
struct BookInfo {
    id: String,
    title: String,
}

/// 퀴즈 창의 단어장 고르기 목록
#[tauri::command]
fn book_list(app: AppHandle) -> Vec<BookInfo> {
    lock(&app).books.iter().map(|b| BookInfo { id: b.id.clone(), title: b.title.clone() }).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BookStat {
    title: String,
    total: usize,
    memorized: usize,
    /// 외운 단어 중 진짜 외운 단어
    mastered: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Stats {
    books: Vec<BookStat>,
    /// 지금 외운 단어마다 외운 시각 — 날짜별로 묶는 건 화면이 한다 (내 컴퓨터 시간대 기준)
    memorized_at: Vec<String>,
    quiz_asked: u32,
    quiz_correct: u32,
    /// 최근 30일 · 7일 · 오늘 (오늘 포함, 내 컴퓨터 날짜) — 날짜별 횟수는 0.1.7부터 센다
    quiz_month: QuizCount,
    quiz_week: QuizCount,
    quiz_today: QuizCount,
}

/// 통계 창: 모두 `mode` 방향의 기록
#[tauri::command]
fn stats(app: AppHandle, mode: Mode) -> Stats {
    let s = lock(&app);
    let books = s
        .books
        .iter()
        .map(|b| {
            let memorized: Vec<String> =
                b.words.iter().map(Word::key).filter(|key| s.progress.is_memorized(key, mode)).collect();
            BookStat {
                title: b.title.clone(),
                total: b.words.len(),
                mastered: memorized.iter().filter(|key| s.progress.quiz_stats(key, mode).mastered()).count(),
                memorized: memorized.len(),
            }
        })
        .collect();
    let records = s.progress.words.values().map(|r| r.mode(mode));
    Stats {
        books,
        memorized_at: records.clone().filter(|r| r.memorized).map(|r| r.at.clone()).collect(),
        quiz_asked: records.clone().filter_map(|r| r.quiz.as_ref()).map(|q| q.value.asked).sum(),
        quiz_correct: records.filter_map(|r| r.quiz.as_ref()).map(|q| q.value.correct).sum(),
        quiz_month: s.progress.quiz_since(&store::local_day(29), mode),
        quiz_week: s.progress.quiz_since(&store::local_day(6), mode),
        quiz_today: s.progress.quiz_since(&store::local_day(0), mode),
    }
}

/// 퀴즈 채점: `mode` 방향의 기록만 바꾼다. 틀리면 그 단어의 가중치를 처음으로 되돌리고 그 방향에서 "못 외웠어요"로 바꾼다
/// (두 방향 모두 못 외운 단어가 되면 카드에 다시 나온다).
/// 모든 단어에서 낸 문제를 맞히면 외운 단어로 친다 (처음 깐 사람이 아는 단어를 퀴즈로 걸러 내게).
#[tauri::command]
fn quiz_answer(app: AppHandle, key: String, correct: bool, mode: Mode) {
    {
        let mut s = lock(&app);
        let at = store::now();
        s.progress.record_quiz(&key, mode, correct, at.clone(), &store::local_day(0));
        if !correct {
            s.progress.set_memorized(&key, mode, false, at);
        } else if !s.progress.is_memorized(&key, mode) {
            s.progress.set_memorized(&key, mode, true, at);
        }
        s.save();
    }
    progress_changed(&app);
}

fn memorized(s: &AppState, mode: Mode) -> Vec<MemorizedWord> {
    let mut index: HashMap<String, &Word> = HashMap::new();
    for word in std::iter::once(s.book()).chain(&s.books).flat_map(|b| &b.words) {
        index.entry(word.key()).or_insert(word);
    }
    let mut words: Vec<MemorizedWord> = s
        .progress
        .words
        .iter()
        .map(|(key, record)| (key, record.mode(mode)))
        .filter(|(_, record)| record.memorized)
        .filter_map(|(key, record)| {
            let word = (*index.get(key)?).clone();
            let quiz = record.quiz.as_ref().map(|q| q.value).unwrap_or_default();
            Some(MemorizedWord { key: key.clone(), at: record.at.clone(), word, quiz, mastered: quiz.mastered() })
        })
        .collect();
    words.sort_by(|a, b| b.at.cmp(&a.at));
    words
}

/// 외운 단어 창의 [못 외웠어요]: 보고 있는 방향만 되돌린다.
#[tauri::command]
fn forget_word(app: AppHandle, key: String, mode: Mode) {
    forget(&app, &key, &[mode]);
}

/// `modes` 방향 중 외운 방향을 "못 외웠어요"로 되돌린다. 외우지 않은 방향의 기록은 건드리지 않는다.
fn forget(app: &AppHandle, key: &str, modes: &[Mode]) {
    {
        let mut s = lock(app);
        let memorized: Vec<Mode> = modes.iter().copied().filter(|&mode| s.progress.is_memorized(key, mode)).collect();
        if memorized.is_empty() {
            return;
        }
        let at = store::now();
        for mode in memorized {
            s.progress.set_memorized(key, mode, false, at.clone());
        }
        s.save();
    }
    progress_changed(app);
}

/// 내 기록이 바뀌었다 — 동기화 스레드에 알리고, 열려 있는 외운 단어 창이 다시 읽게 한다.
fn progress_changed(app: &AppHandle) {
    sync::notify(app, sync::Command::Changed);
    let _ = app.emit("progress", ());
}

#[tauri::command]
fn hide_click(app: AppHandle) {
    hide(&app, Card::Click);
}

/// 작은 창의 Esc — 숨기면 포커스를 잃으므로 `on_window_event`가 닫는다.
#[tauri::command]
fn close_popup(window: WebviewWindow) {
    let _ = window.hide();
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    let id = event.id().as_ref();
    match id {
        "quit" => return app.exit(0),
        "account" => return sync::notify(app, sync::Command::ToggleAccount),
        "sync-now" => return sync::notify(app, sync::Command::SyncNow),
        "words" => return open_window(app, "words", "외운 단어", (380.0, 520.0)),
        "quiz" => return open_window(app, "quiz", "퀴즈", (340.0, 400.0)),
        "stats" => return open_window(app, "stats", "통계", (340.0, 420.0)),
        "popup-windows" => return toggle_popup_windows(app),
        "desk" => return desk::toggle(app),
        "autostart" => return toggle_autostart(app),
        "update" => return update::check_now(app),
        _ => {}
    }
    if let Some(theme) = id.strip_prefix("theme:") {
        return set_theme(app, theme);
    }
    if let Some(mode) = id.strip_prefix("desk-mode:") {
        return desk::set_mode(app, mode);
    }
    let Some(book_id) = id.strip_prefix("book:") else {
        return;
    };
    {
        let mut s = lock(app);
        s.progress.select_book(book_id, store::now());
        s.save();
        s.reset_words();
    }
    check_book(app, book_id);
    desk::sync(app);
    sync::notify(app, sync::Command::Changed);
}

/// 외운 단어 창·퀴즈 창 — 열 때 만들고 닫으면 없앤다 (늘 켜 두는 앱이라 안 쓰는 창을 메모리에 두지 않는다).
fn open_window(
    app: &AppHandle,
    label: &'static str,
    title: &'static str,
    (width, height): (f64, f64),
) {
    if let Some(window) = app.get_webview_window(label) {
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let popup = lock(app).settings.popup_windows;
    let (popup_width, popup_height) = popup_size(label);
    // 메뉴 이벤트(메인 스레드)에서 창을 만들면 Windows에서 멈출 수 있다 (WebView2) → 다른 스레드에서 만든다.
    let app = app.clone();
    std::thread::spawn(move || {
        // 화면은 주소의 #popup으로 작은 창인지 안다 (popup.ts)
        let url = WebviewUrl::App(format!("{label}.html{}", if popup { "#popup" } else { "" }).into());
        let builder = WebviewWindowBuilder::new(&app, label, url).title(format!("VocaTray · {title}"));
        let builder = if popup {
            builder
                .inner_size(popup_width, popup_height)
                .decorations(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .resizable(false)
                .shadow(true)
                .visible(false)
                .on_page_load(move |window, load| {
                    // 퀴즈, 통계는 화면이 내용을 다 그린 뒤 fit_popup으로 보여 준다
                    if label == "words" && load.event() == PageLoadEvent::Finished {
                        show_popup(&window, popup_width, popup_height);
                    }
                })
        } else {
            builder.inner_size(width, height).center()
        };
        if let Err(e) = builder.build() {
            eprintln!("{title} 창을 열 수 없음: {e}");
        }
    });
}

/// 작은 창 크기 (폭, 높이). 퀴즈, 통계는 이 높이가 상한이고 내용이 짧으면 그만큼 줄인다 (`fit_popup`).
/// 외운 단어는 검색할 때마다 창이 줄었다 늘었다 하지 않게 이 크기 그대로 둔다.
fn popup_size(label: &str) -> (f64, f64) {
    match label {
        "words" => (300.0, 360.0),
        "quiz" => (280.0, 340.0),
        _ => (280.0, 350.0),
    }
}

/// 퀴즈, 통계 작은 창 — 화면이 내용을 다 그릴 때마다 그 높이를 알려 준다. 그 높이로 맞춰 보여 준다 (아래가 비지 않게).
/// 상한보다 긴 내용은 창 안에서 스크롤한다.
#[tauri::command]
fn fit_popup(window: WebviewWindow, height: f64) {
    let (width, max_height) = popup_size(window.label());
    show_popup(&window, width, height.min(max_height));
}

/// 작은 창 — 화면을 다 읽은 뒤에 아이콘 옆으로 옮겨 보여 준다 (카드처럼 빈 창이 비치지 않게).
fn show_popup(window: &WebviewWindow, width: f64, height: f64) {
    let app = window.app_handle();
    let rect = {
        let mut s = lock(app);
        s.click_visible = true;
        s.tray_rect
    };
    if let Some(rect) = rect {
        position_near_tray(app, window, rect, width, height);
    }
    let _ = window.show();
    let _ = window.set_focus();
}

/// 옵션 "창을 트레이 위에 작게 열기" — 이 컴퓨터 설정이다. 열려 있는 창은 닫아서 다음에 열 때 바뀐 모양으로 뜨게 한다.
fn toggle_popup_windows(app: &AppHandle) {
    {
        let mut s = lock(app);
        s.settings.popup_windows = !s.settings.popup_windows;
        if let Err(e) = store::save_settings(&s.data_dir, &s.settings) {
            eprintln!("설정 저장 실패: {e}");
        }
    }
    for label in MENU_WINDOWS {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.close();
        }
    }
}

/// 옵션 › 테마 — 이 컴퓨터 설정이다. 떠 있는 창도 바로 바뀐다 (theme.ts가 "theme" 이벤트를 받는다).
fn set_theme(app: &AppHandle, theme: &str) {
    {
        let mut s = lock(app);
        s.settings.theme = theme.to_string();
        if let Err(e) = store::save_settings(&s.data_dir, &s.settings) {
            eprintln!("설정 저장 실패: {e}");
        }
    }
    // 체크 메뉴는 누를 때마다 스스로 뒤집히므로 고른 테마만 체크되게 다시 맞춘다
    if let Some(items) = app.try_state::<ThemeItems>() {
        let id = format!("theme:{theme}");
        for item in &items.0 {
            let _ = item.set_checked(item.id().as_ref() == id);
        }
    }
    let _ = app.emit("theme", theme);
}

/// 화면이 처음 뜰 때 테마를 묻는다 (theme.ts)
#[tauri::command]
fn theme(app: AppHandle) -> String {
    lock(&app).settings.theme.clone()
}

/// 트레이 메뉴의 "시작 시 자동 실행" 체크
struct AutostartItem(CheckMenuItem<tauri::Wry>);

/// 이 컴퓨터 설정이라 (Windows는 레지스트리 Run 키) 동기화하지 않는다.
/// 지금 실행 중인 프로그램 경로를 등록한다 → 설치한 앱에서 켜야 한다.
fn toggle_autostart(app: &AppHandle) {
    let autolaunch = app.autolaunch();
    let result = if autolaunch.is_enabled().unwrap_or(false) { autolaunch.disable() } else { autolaunch.enable() };
    if let Err(e) = result {
        eprintln!("자동 실행 설정 실패: {e}");
    }
    // 체크 메뉴는 누르면 스스로 뒤집힌다 — 실패했을 수도 있으니 실제 상태로 다시 맞춘다.
    if let Some(item) = app.try_state::<AutostartItem>() {
        let _ = item.0.set_checked(autolaunch.is_enabled().unwrap_or(false));
    }
}

/// 체크 메뉴는 누를 때마다 스스로 뒤집히므로, 고른 단어장만 체크되게 다시 맞춘다.
fn check_book(app: &AppHandle, book_id: &str) {
    let Some(items) = app.try_state::<BookItems>() else {
        return;
    };
    let id = format!("book:{book_id}");
    for item in &items.0 {
        let _ = item.set_checked(item.id().as_ref() == id);
    }
}

/// 동기화 스레드가 올릴 내 기록
fn progress_snapshot(app: &AppHandle) -> Progress {
    lock(app).progress.clone()
}

/// 다른 기기 기록을 내 기록에 합친다 (동기화 스레드에서 부름). 단어장이 바뀌었으면 메뉴 체크와 다음 단어도 맞춘다.
fn merge_remote(app: &AppHandle, remote: &[Progress]) {
    let book_changed = {
        let mut s = lock(app);
        let before = s.book().id.clone();
        let mut changed = false;
        for progress in remote {
            changed |= s.progress.merge(progress);
        }
        if !changed {
            return;
        }
        s.save();
        let after = s.book().id.clone();
        (after != before).then(|| {
            s.reset_words();
            after
        })
    };
    // 열려 있는 외운 단어 창이 다시 읽게 (동기화 스레드가 곧 올리므로 Changed는 보내지 않는다)
    let _ = app.emit("progress", ());
    if let Some(book) = book_changed {
        check_book(app, &book);
        desk::sync(app);
    }
}

fn show_sync_status(app: &AppHandle, status: &str, connected: bool, busy: bool) {
    let Some(menu) = app.try_state::<SyncMenu>() else {
        return;
    };
    let _ = menu.status.set_text(status);
    let _ = menu.sync_now.set_enabled(connected && !busy);
    let _ = menu.account.set_text(if connected { "구글 계정 연결 끊기" } else { "구글 계정 연결…" });
    let _ = menu.account.set_enabled(!busy);
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    match event {
        // 카드 창은 닫지 않고 숨기기만 한다 (Alt+F4 등) — 닫히면 다시 띄울 창이 없다.
        // 바탕화면 창도 사용자가 닫을 수 없다 (끄기는 옵션에서만, desk::toggle은 destroy로 없앤다).
        // 외운 단어 창·퀴즈 창은 그냥 닫힌다.
        WindowEvent::CloseRequested { api, .. } if matches!(window.label(), "hover" | "click" | "desk") => {
            api.prevent_close();
            let _ = window.hide();
        }
        WindowEvent::Focused(false) => {
            // 작은 창은 보여 준 뒤에만 닫는다 — WebView2는 숨긴 창을 만드는 동안에도 포커스가 들어왔다 나간다.
            let popup = MENU_WINDOWS.contains(&window.label()) && {
                let s = lock(window.app_handle());
                s.settings.popup_windows && s.click_visible
            };
            if !popup && window.label() != Card::Click.label() {
                return;
            }
            let _ = window.hide();
            {
                let mut s = lock(window.app_handle());
                s.click_visible = false;
                s.click_hidden_at = Some(Instant::now());
            }
            if popup {
                // 포커스 이벤트를 처리하는 도중에 창을 없애지 않는다 — 다른 스레드에서 부르면 처리가 끝난 뒤에 닫힌다.
                let window = window.clone();
                std::thread::spawn(move || {
                    let _ = window.close();
                });
            }
        }
        // 어떻게 닫혔든(Alt+F4·옵션 끄기) 호버 카드가 다시 뜨고, 다음 작은 창이 만들어지다 닫히지 않게.
        WindowEvent::Destroyed if MENU_WINDOWS.contains(&window.label()) => {
            lock(window.app_handle()).click_visible = false;
        }
        _ => {}
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let (books, selected, popup_windows, theme, desk_on, desk_mode) = {
        let s = lock(app);
        let books: Vec<(String, String)> = s
            .books
            .iter()
            .map(|b| (b.id.clone(), format!("{} ({}단어)", b.title, b.words.len())))
            .collect();
        (
            books,
            s.book().id.clone(),
            s.settings.popup_windows,
            s.settings.theme.clone(),
            s.settings.desk,
            s.settings.desk_mode().to_string(),
        )
    };
    let mut submenu = SubmenuBuilder::new(app, "단어장");
    let mut book_items = Vec::new();
    for (id, label) in books {
        let item = CheckMenuItemBuilder::with_id(format!("book:{id}"), label)
            .checked(id == selected)
            .build(app)?;
        submenu = submenu.item(&item);
        book_items.push(item);
    }
    let status = MenuItemBuilder::with_id("sync-status", "동기화 확인 중…").enabled(false).build(app)?;
    let sync_now = MenuItemBuilder::with_id("sync-now", "지금 동기화").enabled(false).build(app)?;
    let account = MenuItemBuilder::with_id("account", "구글 계정 연결…").enabled(false).build(app)?;
    let autostart = CheckMenuItemBuilder::with_id("autostart", "시작 시 자동 실행")
        .checked(app.autolaunch().is_enabled().unwrap_or(false))
        .build(app)?;
    let popup_item = CheckMenuItemBuilder::with_id("popup-windows", "창을 트레이 위에 작게 열기")
        .checked(popup_windows)
        .build(app)?;
    let mut themes = SubmenuBuilder::new(app, "테마");
    let mut theme_items = Vec::new();
    for (id, label) in THEMES {
        let item = CheckMenuItemBuilder::with_id(format!("theme:{id}"), label)
            .checked(id == theme)
            .build(app)?;
        themes = themes.item(&item);
        theme_items.push(item);
    }
    let (desk_item, desk_modes) = desk::menu_items(app, desk_on, &desk_mode)?;
    let options = SubmenuBuilder::new(app, "옵션")
        .item(&autostart)
        .item(&popup_item)
        .item(&desk_item)
        .item(&desk_modes)
        .item(&themes.build()?)
        .text("update", "업데이트 확인…")
        .build()?;
    let menu = MenuBuilder::new(app)
        .item(&submenu.build()?)
        .text("words", "외운 단어…")
        .text("quiz", "퀴즈…")
        .text("stats", "통계…")
        .separator()
        .item(&status)
        .item(&sync_now)
        .item(&account)
        .separator()
        .item(&options)
        .text("quit", "종료")
        .build()?;
    app.manage(BookItems(book_items));
    app.manage(ThemeItems(theme_items));
    app.manage(SyncMenu { status, sync_now, account });
    app.manage(AutostartItem(autostart));

    // 툴팁은 넣지 않는다 — Windows 기본 툴팁이 호버 카드와 겹쳐 뜬다.
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().cloned().expect("번들 아이콘 없음"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(|tray, event| on_tray_event(tray.app_handle(), event))
        .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // 두 번째로 실행하면 아무것도 하지 않고 끝난다 — 트레이 아이콘은 항상 하나.
        .plugin(tauri_plugin_single_instance::init(|_app, _args, _cwd| {}))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            card_ready,
            memorize,
            unmemorize,
            next_word,
            previous_word,
            hide_click,
            close_popup,
            fit_popup,
            memorized_words,
            forget_word,
            quiz_word,
            quiz_answer,
            book_list,
            dont_know,
            stats,
            theme,
            desk::desk_word,
            desk::desk_memorize,
            desk::desk_cursor_inside,
            desk::desk_drag_start,
            desk::desk_drag_to,
            desk::desk_drag_end,
            desk::fit_desk
        ])
        .on_window_event(on_window_event)
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let device = store::load_or_create_device(&data_dir)?;
            let mut progress = store::load_progress(&data_dir, &device.device_id)?;
            if progress.copy_memorized_to_en()
                && let Err(e) = store::save_progress(&data_dir, &progress)
            {
                eprintln!("학습 기록 저장 실패: {e}");
            }
            let settings = store::load_settings(&data_dir);
            let saved_word = settings.current_word.clone();
            let mut state = AppState {
                books: wordbook::bundled()?,
                data_dir: data_dir.clone(),
                settings,
                progress,
                picker: Picker::new(),
                current: None,
                previous: None,
                upcoming: None,
                tray_rect: None,
                hovering: false,
                hover_generation: 0,
                hover_muted: false,
                seq: 0,
                click_visible: false,
                click_hidden_at: None,
            };
            state.restore_current(saved_word);
            let desk_on = state.settings.desk;
            app.manage(Mutex::new(state));
            app.manage(desk::DeskDrag::default());
            // 카드 창(hover, click)은 AppState를 넣은 뒤에 만든다 (tauri.conf.json에서 create: false).
            // 먼저 만들면 페이지의 theme 호출이나 창 이벤트가 setup보다 먼저 와서 lock()이 패닉한다 — 켜자마자 꺼졌다.
            for config in &app.config().app.windows {
                WebviewWindowBuilder::from_config(app.handle(), config)?.build()?;
            }
            if desk_on {
                desk::open(app.handle());
            }
            // 자동 실행 등록은 이름만 보고 "켜짐"으로 판단한다 → 설치판은 켤 때마다 지금 exe 경로로 다시 등록한다
            // (개발판에서 켰거나 다른 위치에 다시 설치했으면 옛 경로가 실행되므로).
            #[cfg(not(debug_assertions))]
            if app.autolaunch().is_enabled().unwrap_or(false) {
                let _ = app.autolaunch().enable();
            }
            build_tray(app.handle())?;
            sync::start(app.handle().clone(), data_dir, device);
            update::start(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(words: &[&str]) -> AppState {
        let words = words
            .iter()
            .map(|w| Word { word: w.to_string(), phonetic: String::new(), senses: Vec::new(), examples: Vec::new() })
            .collect();
        AppState {
            books: vec![WordBook { id: DEFAULT_BOOK.into(), title: "테스트".into(), source: String::new(), words }],
            data_dir: PathBuf::new(),
            settings: Settings::default(),
            progress: Progress::new("pc"),
            picker: Picker::with_rng(fastrand::Rng::with_seed(1)),
            current: None,
            previous: None,
            upcoming: None,
            tray_rect: None,
            hovering: false,
            hover_generation: 0,
            hover_muted: false,
            seq: 0,
            click_visible: false,
            click_hidden_at: None,
        }
    }

    /// [외웠어요] — 지금 단어를 외우고 다음 단어로
    fn memorize(s: &mut AppState) -> String {
        let key = s.current.clone().unwrap();
        s.memorize_current();
        key
    }

    /// 카드의 [못 외웠어요]: 두 방향 모두 되돌린다 (`forget`과 같다)
    fn forget_all(s: &mut AppState, key: &str) {
        for mode in Mode::ALL {
            s.progress.set_memorized(key, mode, false, store::now());
        }
    }

    #[test]
    fn back_returns_to_mistakenly_memorized_word_then_next_resumes() {
        let mut s = state(&["a", "b", "c", "d"]);
        s.advance();
        let first = memorize(&mut s);
        let second = s.current.clone();

        s.back();
        assert_eq!(s.current.as_deref(), Some(first.as_str()));
        let card = s.payload(Card::Click);
        assert!(card.memorized, "[못 외웠어요]가 떠야 한다");
        assert!(!card.has_previous, "한 번만 돌아간다");

        forget_all(&mut s, &first); // [못 외웠어요]
        assert!(!s.payload(Card::Click).memorized);
        s.advance(); // [다음]
        assert_eq!(s.current, second, "돌아가기 전에 보던 단어로 온다");
        assert_eq!(s.previous.as_deref(), Some(first.as_str()));
    }

    #[test]
    fn back_works_after_memorizing_the_last_word() {
        let mut s = state(&["a"]);
        s.advance();
        memorize(&mut s);
        assert_eq!(s.current, None, "다 외웠다");
        assert!(s.payload(Card::Click).has_previous);

        s.back();
        assert_eq!(s.current.as_deref(), Some("a"));
        assert_eq!(s.candidates().len(), 0);
        forget_all(&mut s, "a");
        assert_eq!(s.candidates(), ["a"]);
    }

    #[test]
    fn quiz_skips_mastered_words_and_can_include_unmemorized_ones() {
        let mut s = state(&["a", "b", "c"]);
        let now = store::now();
        for key in ["a", "b"] {
            s.progress.set_memorized(key, Mode::Ko, true, now.clone());
        }
        for _ in 0..store::MASTERED_STREAK {
            s.progress.record_quiz("b", Mode::Ko, true, now.clone(), "2026-11-05");
        }
        let keys = |all| s.quiz_candidates(None, all, Mode::Ko).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert_eq!(keys(false), ["a"], "외운 단어 중 진짜 외운 b는 빠진다");
        assert_eq!(keys(true), ["a", "c"], "안 외운 c도 나온다");
        assert!(s.quiz_candidates(Some("없는 단어장"), false, Mode::Ko).len() == 1, "없는 단어장이면 모든 단어장");
        // 영어 → 뜻은 기록이 따로라서 뜻 → 영어로 외운 단어도, 진짜 외운 b도 아직 아니다
        let en = |all| s.quiz_candidates(None, all, Mode::En).into_iter().map(|(k, _)| k).collect::<Vec<_>>();
        assert!(en(false).is_empty());
        assert_eq!(en(true), ["a", "b", "c"]);
    }

    #[test]
    fn memorize_current_moves_on_like_the_card_and_keeps_back_working() {
        let mut s = state(&["a", "b", "c"]);
        s.advance();
        let first = s.current.clone().unwrap();
        assert!(s.memorize_current());
        assert!(Mode::ALL.iter().all(|&mode| s.progress.is_memorized(&first, mode)), "카드의 [외웠어요]는 두 방향 모두");
        assert_eq!(s.previous.as_deref(), Some(first.as_str()));
        assert_ne!(s.current.as_deref(), Some(first.as_str()));

        s.back(); // 트레이 카드 ◀ — 이미 외운 단어로 돌아왔다
        let at = s.progress.words[&first].ko.at.clone();
        assert!(!s.memorize_current(), "이미 외운 단어는 기록을 다시 쓰지 않는다");
        assert_eq!(s.progress.words[&first].ko.at, at);
        assert_ne!(s.current.as_deref(), Some(first.as_str()), "다음 단어로 넘어간다");
    }

    #[test]
    fn restores_saved_word_only_while_it_is_still_a_candidate() {
        let mut s = state(&["a", "b"]);
        s.restore_current(Some("b".into()));
        assert_eq!(s.current.as_deref(), Some("b"));

        let mut s = state(&["a", "b"]);
        s.progress.set_memorized("b", Mode::En, true, store::now()); // 한 방향만 외워도 카드에서 빠진다
        s.restore_current(Some("b".into()));
        assert_eq!(s.current, None, "그사이 외운 단어면 새로 고른다");
        s.restore_current(Some("zzz".into()));
        assert_eq!(s.current, None, "다른 단어장 단어면 새로 고른다");
    }

    #[test]
    fn advancing_a_finished_book_keeps_back_to_the_last_word() {
        let mut s = state(&["a"]);
        s.advance();
        s.memorize_current(); // 바탕화면 창에서 마지막 단어를 외웠다
        assert_eq!(s.previous.as_deref(), Some("a"));
        s.advance(); // 트레이 호버, 클릭은 단어가 없으면 advance부터 한다
        assert_eq!(s.current, None);
        assert_eq!(s.previous.as_deref(), Some("a"), "[◀ 이전]으로 돌아갈 단어가 남아 있어야 한다");
        assert!(s.payload(Card::Click).has_previous);
    }

    #[test]
    fn desk_does_not_skip_past_a_finished_book() {
        let dir = std::env::temp_dir().join(format!("vocatray-test-{:016x}", fastrand::u64(..)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut s = state(&["a"]);
        s.data_dir = dir.clone(); // prepare가 현재 단어를 settings.json에 적는다
        s.settings.desk = true;
        desk::prepare(&mut s);
        assert_eq!(s.current.as_deref(), Some("a"), "창이 켜져 있으면 단어를 고른다");
        s.memorize_current(); // 마지막 단어를 외웠다
        desk::prepare(&mut s);
        assert_eq!(s.current, None);
        assert_eq!(s.previous.as_deref(), Some("a"), "[◀ 이전]으로 돌아갈 단어가 남아 있어야 한다");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn changing_book_forgets_previous_word() {
        let mut s = state(&["a", "b"]);
        s.advance();
        s.advance();
        s.reset_words();
        s.back();
        assert_eq!(s.current, None);
    }
}
