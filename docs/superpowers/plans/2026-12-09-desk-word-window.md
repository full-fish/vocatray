# 바탕화면 단어 창 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 트레이 메뉴 옵션으로 켜고 끄는, 항상 위에 떠 있는 작은 단어 창을 만든다. 클릭하면 외웠어요, 마우스를 올리면 숨긴 내용이 펼쳐진다.

**Architecture:** 새 페이지 `desk.html` + `desk.ts`가 화면과 마우스 동작(클릭, 끌기, 펼치기)을 맡고, 새 Rust 모듈 `desk.rs`가 창 만들기,
위치, 메뉴, 명령을 맡는다. 현재 단어는 기존 `AppState.current`를 트레이 카드와 같이 쓰고, 바뀔 때마다 `desk::sync`가
`settings.json`에 저장하고 창에 `desk` 이벤트를 보낸다. 위치 계산은 `placement.rs`의 순수 함수로 둔다.

**Tech Stack:** Tauri 2.12 (Rust, edition 2024), TypeScript + Vite, WebView2 (Windows)

**Spec:** `docs/superpowers/specs/2026-12-09-desk-word-window-design.md` (함께 읽는다)

작업 폴더: `C:\Users\pho01\Documents\manseon\mosquitto_test\config\vocatray-desk` (브랜치 `feat/desk-window`). 앱은 그 안의 `vocatray/`.
아래 경로는 `vocatray/` 기준이다. Rust 명령은 `vocatray/src-tauri`, npm 명령은 `vocatray`에서 실행한다.

## Global Constraints

- 창 크기는 내용에 맞추고 폭은 최대 200 논리 픽셀 (사용자 요청 "훨씬 작게"), 펼치기는 0.3초 머문 뒤, 외웠어요 뒤 클릭 무시 0.5초, 끌기 시작 4px, 기본 위치 여백 6 논리 픽셀
- 메뉴 문구: 옵션 › "바탕화면 단어 창" (체크), 옵션 › "바탕화면 창 내용" ▸ "단어만", "단어와 뜻", "단어, 뜻, 예문"
- 다 외웠을 때 문구: "이 단어장을 다 외웠어요 🎉"
- 설정과 현재 단어는 `settings.json`(이 컴퓨터)에만 둔다. 동기화하는 `progress.*.json`에는 아무것도 더하지 않는다
- 카드의 `seq`를 올리거나 읽지 않는다 (`card_ready`가 최신 seq가 아니면 무시하므로)
- 바탕화면 창은 `focusable(false)`: 클릭해도 쓰던 프로그램의 포커스를 가져가지 않는다
- 주석과 문구는 지금 코드처럼 한국어로 쓴다. 기존 코드는 필요한 곳만 고친다
- 커밋: 직접 고친 파일만 `git add`, 메시지는 `feat:`/`fix:`/`test:` 접두어 + 한국어, 끝에 `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`
- 실제 앱 시험은 격리 복사본으로 한다 (identifier 변경, `sync::start` 제거). 사용자의 학습 기록과 구글 드라이브를 건드리지 않는다.
  실제 마우스를 움직이기 전에는 사용자에게 알리고, 클릭 좌표의 창이 대상인지 확인한다

## Review Focus

1. 마우스가 바탕화면 창 위에 있는 채로 단어가 바뀐다 (클릭, 또는 트레이 카드 [다음]). 새 단어는 접힌 채로 나오고, 창을 떠났다가 다시 들어와야 펼쳐져야 한다 → Task 7 확인 2
2. 단어장을 바꿔 `current`가 비었다. 바탕화면 창이 빈 화면이 아니라 새 단어를 보여 줘야 한다 → Task 7 확인 6
3. 단어장을 다 외웠다. "다 외웠어요"가 보이고 클릭해도 아무 일이 없어야 하며, 트레이 카드 ◀로 돌아오면 다시 단어가 보여야 한다 → Task 7 확인 7
4. 펼치기, 접기만 했고 끌지는 않았다. 저장된 위치가 바뀌면 안 된다 (다시 켜도 같은 자리) → Task 7 확인 4
5. 클릭 카드가 떠 있는 채로 바탕화면 창을 클릭했다. 클릭 카드도 새 단어로 바뀌어야 한다 → Task 7 확인 5

---

### Task 1: 확인 — 포커스를 받지 않는 창의 클릭과 끌기 (버리는 시험, 커밋 없음)

설계 문서의 "위험과 첫 확인 단계"다. **여기서 하나라도 실패하면 Task 2로 가지 말고 멈춰서 결과와 대안을 사용자에게 가져간다.**

**Files (모두 저장소 밖 복사본에서만):**
- 복사본: `C:\Users\pho01\AppData\Local\Temp\claude\s\988752418749\scratchpad\desk-spike\` (워크트리의 `vocatray/`를 `node_modules`, `src-tauri/target` 빼고 복사)

- [ ] **Step 1: 복사본 만들기**

복사본에서 `tauri.conf.json`의 `identifier`를 `com.vocatray.deskspike`로 바꾸고, `lib.rs`의 `sync::start(...)` 줄을 지운다.
`npm install`. 빌드 시간을 줄이려고 `CARGO_TARGET_DIR`을 scratchpad의 `desk-target`으로 둔다 (Task 7에서도 같이 쓴다).

- [ ] **Step 2: 시험 창 넣기**

- `tauri.conf.json`의 `app.windows`에 창 하나를 더한다: `label: "desk"`, `create: false`, `url: "spike.html"`, `width: 240`, `height: 80`,
  `x: 800`, `y: 400`, `visible: true`, `decorations: false`, `alwaysOnTop: true`, `skipTaskbar: true`, `resizable: false`, `focusable: false`, `shadow: true`.
  (setup의 `for config in &app.config().app.windows` 반복이 이 창도 만든다)
- `capabilities/default.json`의 `windows`에 `"desk"`를 더한다.
- `lib.rs`에 명령 `spike_drag(window: WebviewWindow)` → `window.start_dragging()`을 더하고 `generate_handler!`에 넣는다.
- `public/spike.html` (Vite가 그대로 복사): 큰 글자 하나. 스크립트는 `window.__TAURI_INTERNALS__.invoke`를 쓴다.
  왼쪽 버튼을 누른 자리를 기억하고, 누른 채 4px 넘게 움직이면 `invoke("spike_drag")`, 움직이지 않고 떼면 `document.title`의 클릭 횟수를 1 올린다.

- [ ] **Step 3: 빌드하고 띄우기**

Run: `npx tauri build --debug --no-bundle` (복사본의 `vocatray/`에서)
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333`을 주고 `src-tauri/<target>/debug/vocatray.exe`를 띄운다.
Expected: 화면 (800, 400) 근처에 테두리 없는 작은 창이 보이고, `http://127.0.0.1:9333/json`에 `spike.html` 대상이 있다.

- [ ] **Step 4: 클릭과 포커스 확인 (실제 마우스)**

먼저 사용자에게 "몇 초 동안 마우스가 움직입니다"라고 알린다. PowerShell + `Add-Type` Win32로:
1. `GetForegroundWindow()`를 적어 둔다.
2. 창 가운데 좌표에서 `WindowFromPoint`로 얻은 창의 프로세스가 복사본 exe인지 확인한다. 아니면 멈춘다.
3. `SendInput`으로 왼쪽 클릭한다.
4. 다시 `GetForegroundWindow()`를 읽고, 커서를 원래 자리로 돌린다.

Expected: 전경 창이 그대로다. CDP로 읽은 `document.title`의 클릭 횟수가 1이다.

- [ ] **Step 5: 끌기 확인 (실제 마우스)**

같은 확인 뒤 `SendInput`으로 누르기 → 0.5초 동안 10번에 나눠 오른쪽으로 150px 이동 → 떼기. 이동 중간(5번째 뒤)에 `GetWindowRect`를 읽는다.
Expected: 중간에 이미 창이 따라와 있다 (x가 처음보다 50px 넘게 커짐). 끝나면 x가 약 150px 커져 있다. 클릭 횟수는 그대로 1이다. 전경 창도 그대로다.

- [ ] **Step 6: 판단**

네 가지(클릭 받음, 포커스 유지, 끌기 따라옴, 끌기가 클릭으로 안 잡힘)가 모두 되면 복사본의 앱을 끄고 Task 2로 간다. 복사본은 Task 7에서 다시 쓴다.
하나라도 안 되면 멈춘다. 무엇이 어떻게 안 됐는지 사용자에게 알리고 대안을 고르게 한다
(예: 클릭 직후 원래 창에 포커스 돌려주기, 클릭과 끌기를 Rust의 창 메시지 처리로 옮기기).

---

### Task 2: 설정 필드

**Files:**
- Modify: `src-tauri/src/store.rs` (`Settings` 구조체, 그 아래 시험)

**Interfaces:**
- Produces: `Settings`에 필드 `desk: bool`, `desk_mode: String`, `desk_anchor: Option<[i32; 2]>`, `current_word: Option<String>`,
  메서드 `Settings::desk_mode(&self) -> &str` (`"word"`, `"all"`은 그대로, 그 밖의 값과 빈 값은 `"meaning"`)

- [ ] **Step 1: 실패하는 시험 쓰기** (`store.rs`의 `mod tests`)

```rust
#[test]
fn desk_settings_default_for_old_file_and_round_trip() {
    let dir = TempDir::new();
    fs::write(dir.0.join("settings.json"), r#"{ "popupWindows": true, "theme": "night" }"#).unwrap();
    let old = load_settings(&dir.0);
    assert!(!old.desk);
    assert_eq!(old.desk_mode(), "meaning");
    assert_eq!(old.desk_anchor, None);
    assert_eq!(old.current_word, None);
    let s = Settings {
        desk: true,
        desk_mode: "word".into(),
        desk_anchor: Some([100, 900]),
        current_word: Some("apple".into()),
        ..old
    };
    save_settings(&dir.0, &s).unwrap();
    assert_eq!(load_settings(&dir.0), s);
}

#[test]
fn unknown_desk_mode_reads_as_meaning_and_keeps_other_settings() {
    let dir = TempDir::new();
    fs::write(dir.0.join("settings.json"), r#"{ "theme": "cream", "deskMode": "huge" }"#).unwrap();
    let s = load_settings(&dir.0);
    assert_eq!(s.theme, "cream");
    assert_eq!(s.desk_mode(), "meaning");
}
```

기존 시험의 `Settings { popup_windows: true, theme: "cream".into() }` 두 곳은 `..Default::default()`를 붙여 컴파일되게 고친다.

- [ ] **Step 2: 실패 확인**

Run: `cargo test --lib store::` → 컴파일 오류 (필드 없음)

- [ ] **Step 3: 필드와 `desk_mode()` 더하기**

`desk_mode`를 enum이 아니라 `String`으로 두는 이유를 주석에 적는다: 모르는 값 하나 때문에 파일 전체를 못 읽으면 테마까지 기본값이 된다 (`theme`과 같은 방식).
JSON 이름은 구조체의 `rename_all = "camelCase"`를 따른다 (`desk`, `deskMode`, `deskAnchor`, `currentWord`).

- [ ] **Step 4: 통과 확인**

Run: `cargo test --lib store::` → 모두 PASS

- [ ] **Step 5: 커밋**

```bash
git add vocatray/src-tauri/src/store.rs
git commit -m "feat: 바탕화면 단어 창 설정과 현재 단어 저장 칸 추가"
```

---

### Task 3: 바탕화면 창 위치 계산

**Files:**
- Modify: `src-tauri/src/placement.rs`

**Interfaces:**
- Consumes: 기존 `Area`, `clamp`
- Produces:
  - `pub fn place_desk(anchor: (f64, f64), w: f64, h: f64, work: Area) -> (f64, f64)` — 기준점(왼쪽 아래 모서리)에서 위로 `h`만큼 놓은 창의 왼쪽 위.
    작업 영역을 넘으면 안으로 민다. 위아래 둘 다 넘치면 위쪽 맞춤 우선 (`place_card`의 `clamp`와 같다)
  - `pub fn default_desk_anchor(work: Area, w: f64, gap: f64) -> (f64, f64)` — 작업 영역 오른쪽 아래에서 `gap`만큼 안쪽 (`w`는 창 폭)
  - `pub fn area_at(areas: &[Area], x: f64, y: f64) -> Option<Area>` — 점을 담은 첫 영역

- [ ] **Step 1: 실패하는 시험 쓰기** (`placement.rs`의 `mod tests`, 기존 `WORK` = 1920x1032 사용)

```rust
#[test]
fn desk_grows_upward_from_its_bottom_left_corner() {
    assert_eq!(place_desk((1600.0, 1000.0), 240.0, 100.0, WORK), (1600.0, 900.0));
    assert_eq!(place_desk((1600.0, 1000.0), 240.0, 300.0, WORK), (1600.0, 700.0), "바닥선은 그대로");
}

#[test]
fn desk_is_pushed_inside_the_work_area() {
    assert_eq!(place_desk((100.0, 150.0), 240.0, 300.0, WORK), (100.0, 0.0), "위로 넘치면 내려 그린다");
    assert_eq!(place_desk((1800.0, 1000.0), 240.0, 100.0, WORK).0, 1920.0 - 240.0, "오른쪽으로 넘치면 왼쪽으로");
}

#[test]
fn default_desk_anchor_is_bottom_right_with_gap() {
    assert_eq!(default_desk_anchor(WORK, 240.0, 6.0), (1920.0 - 240.0 - 6.0, 1032.0 - 6.0));
}

#[test]
fn area_at_finds_monitor_or_none_when_unplugged() {
    let second = Area { x: 1920.0, y: 0.0, w: 1280.0, h: 984.0 };
    assert_eq!(area_at(&[WORK, second], 2000.0, 500.0), Some(second));
    assert_eq!(area_at(&[WORK], 2000.0, 500.0), None, "모니터를 빼서 어느 화면에도 없다");
}
```

- [ ] **Step 2: 실패 확인**

Run: `cargo test --lib placement::` → 컴파일 오류 (함수 없음)

- [ ] **Step 3: 세 함수 구현** (기존 `clamp` 재사용)

- [ ] **Step 4: 통과 확인**

Run: `cargo test --lib placement::` → 모두 PASS

- [ ] **Step 5: 커밋**

```bash
git add vocatray/src-tauri/src/placement.rs
git commit -m "feat: 바탕화면 단어 창 위치 계산 (바닥선 기준, 화면 안으로 밀기)"
```

---

### Task 4: 현재 단어 — 외웠어요 공통화와 다시 켤 때 이어 보기

**Files:**
- Modify: `src-tauri/src/lib.rs` (`impl AppState`, `memorize` 명령, `setup`, `mod tests`)

**Interfaces:**
- Consumes: Task 2의 `Settings::current_word`
- Produces:
  - `AppState::memorize_current(&mut self) -> bool` — 지금 단어가 아직 안 외운 단어면 외움으로 기록하고 `true`. 이미 외운 단어(◀로 돌아온)면 기록을 건드리지 않는다.
    어느 쪽이든 `advance()`한다. 학습 기록 파일 저장(`save`)은 하지 않는다 (부르는 쪽이 `true`일 때 저장)
  - `AppState::restore_current(&mut self, key: Option<String>)` — 키가 `candidates()`에 있으면 `current`로 둔다. 아니면 그대로
  - `AppState::current_entry(&self) -> Option<Word>` — 지금 단어장에서 `current`를 찾은 복사본 (`payload()`도 이걸 쓰게 바꾼다)

- [ ] **Step 1: 실패하는 시험 쓰기** (`lib.rs`의 `mod tests`)

```rust
#[test]
fn memorize_current_moves_on_like_the_card_and_keeps_back_working() {
    let mut s = state(&["a", "b", "c"]);
    s.advance();
    let first = s.current.clone().unwrap();
    assert!(s.memorize_current());
    assert!(s.progress.is_memorized(&first));
    assert_eq!(s.previous.as_deref(), Some(first.as_str()));
    assert_ne!(s.current.as_deref(), Some(first.as_str()));

    s.back(); // 트레이 카드 ◀ — 이미 외운 단어로 돌아왔다
    let at = s.progress.words[&first].at.clone();
    assert!(!s.memorize_current(), "이미 외운 단어는 기록을 다시 쓰지 않는다");
    assert_eq!(s.progress.words[&first].at, at);
    assert_ne!(s.current.as_deref(), Some(first.as_str()), "다음 단어로 넘어간다");
}

#[test]
fn restores_saved_word_only_while_it_is_still_a_candidate() {
    let mut s = state(&["a", "b"]);
    s.restore_current(Some("b".into()));
    assert_eq!(s.current.as_deref(), Some("b"));

    let mut s = state(&["a", "b"]);
    s.progress.set_memorized("b", true, store::now());
    s.restore_current(Some("b".into()));
    assert_eq!(s.current, None, "그사이 외운 단어면 새로 고른다");
    s.restore_current(Some("zzz".into()));
    assert_eq!(s.current, None, "다른 단어장 단어면 새로 고른다");
}
```

시험 도우미 `fn memorize(s: &mut AppState)`는 `memorize_current`를 부르도록 바꾼다.

- [ ] **Step 2: 실패 확인**

Run: `cargo test --lib tests::` → 컴파일 오류 (메서드 없음)

- [ ] **Step 3: 구현**

- 세 메서드를 더한다.
- `memorize` 명령은 `memorize_current()`가 `true`면 `s.save()`하도록 바꾼다. 클릭 카드에서는 외운 단어에 [외웠어요]가 숨겨져 있어 동작은 같다.
- `setup`에서 `AppState`를 만든 뒤 `manage` 전에 `restore_current(settings.current_word.clone())`을 부른다. `settings`를 먼저 변수로 읽어 둔다.

- [ ] **Step 4: 통과 확인**

Run: `cargo test --lib` → 모두 PASS

- [ ] **Step 5: 커밋**

```bash
git add vocatray/src-tauri/src/lib.rs
git commit -m "feat: 외웠어요 처리를 AppState로 모으고, 저장된 현재 단어로 시작하기"
```

---

### Task 5: 바탕화면 창 — Rust (창, 메뉴, 명령, 위치 기억)

**Files:**
- Create: `src-tauri/src/desk.rs`
- Modify: `src-tauri/src/lib.rs` (`mod desk;`, `present`, `on_menu_event`, `merge_remote`, `on_window_event`, `build_tray`, `run`의 `generate_handler!`와 `setup`)
- Modify: `src-tauri/capabilities/default.json` (`windows`에 `"desk"`. 끌기는 Rust 명령으로 하므로 창 권한은 더하지 않는다)

**Interfaces:**
- Consumes: Task 2의 설정 필드, Task 3의 `place_desk`, `default_desk_anchor`, `area_at`, Task 4의 `memorize_current`, `current_entry`.
  `lib.rs`의 비공개 항목(`lock`, `present`, `progress_changed`, `Card`)은 자식 모듈이라 `super::`로 쓴다
- Produces (Task 6이 쓰는 이름):
  - 이벤트 `"desk"` (창 `desk`에만, `emit_to`), 내용 `DeskPayload { word: Option<Word>, mode: String }` — `mode`는 `Settings::desk_mode()` 값
  - 명령 `desk_word() -> DeskPayload` (창이 처음 읽을 때. `current`가 비면 고른다)
  - 명령 `desk_memorize()` — 외웠어요 + 다음 단어
  - 명령 `desk_drag_start()`, `desk_drag_to()`, `desk_drag_end()` — 끌기 시작, 이동, 끝 (Task 1에서 확인한 방식)
  - 명령 `fit_desk(width: f64, height: f64)` — 논리 픽셀 크기로 창 크기와 위치를 맞추고, 숨겨져 있으면 보인다. 끄는 중에는 무시한다
  - `generate_handler!`에는 `desk::desk_word` 식으로 모듈 경로를 붙여 넣는다

- [ ] **Step 1: `desk.rs`의 상수와 창 열고 닫기**

- `const LABEL: &str = "desk"`, `const GAP: f64 = 6.0`
- `const MODES: [(&str, &str); 3] = [("word", "단어만"), ("meaning", "단어와 뜻"), ("all", "단어, 뜻, 예문")]`
- `pub fn open(app: &AppHandle)` — 다른 스레드에서 `WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("desk.html".into()))`.
  `.inner_size(120.0, 30.0)`, `.decorations(false)`, `.always_on_top(true)`, `.skip_taskbar(true)`, `.resizable(false)`, `.focusable(false)`,
  `.shadow(true)`, `.visible(false)`. 이미 있으면 아무것도 안 한다. (이유 주석: 메뉴 이벤트에서 바로 만들면 WebView2가 멈출 수 있다, `open_window`와 같음)
- `pub fn toggle(app)` — `settings.desk`를 뒤집어 저장한다. 메뉴 체크를 실제 값으로 다시 맞춘다. 켜면 `open`, 끄면 창을 `destroy()`한다
  (`close()`는 `CloseRequested`를 막아 둬서 안 닫힌다).
- `pub fn set_mode(app, mode: &str)` — `settings.desk_mode`를 저장한다. 고른 항목만 체크하고(`set_theme`과 같은 방식) `sync(app)`를 부른다.
- 메뉴 항목은 `pub struct DeskMenu { toggle: CheckMenuItem<Wry>, modes: Vec<CheckMenuItem<Wry>> }`로 `manage`한다
  (`AppState` 밖에 두는 이유는 `BookItems` 주석과 같다).

- [ ] **Step 2: 현재 단어 알리기 `pub fn sync(app: &AppHandle)`**

```rust
// 순서가 중요하다: 잠금 안에서 고르고 저장하고 내용을 만든 뒤, 잠금을 풀고 보낸다 (잠근 채 창 API를 부르지 않는다)
let payload = {
    let mut s = lock(app);
    if s.settings.desk && s.current.is_none() {
        s.advance();
    }
    if s.settings.current_word != s.current {
        s.settings.current_word = s.current.clone();
        // save_settings 실패는 eprintln만 (다른 설정 저장과 같다)
    }
    if !s.settings.desk {
        return;
    }
    DeskPayload { word: s.current_entry(), mode: s.settings.desk_mode().to_string() }
};
let _ = app.emit_to(LABEL, "desk", payload);
```

부르는 곳 (현재 단어나 표시 내용이 바뀌는 모든 곳):
- `lib.rs`의 `present()` 끝. 카드 명령(`memorize`, `unmemorize`, `next_word`, `dont_know`, `previous_word`)과 호버, 클릭 카드가 처음 단어를 고를 때가 모두 여기를 지난다
- `on_menu_event`의 단어장 바꾸기 끝 (`reset_words` 뒤)
- `merge_remote`에서 단어장이 바뀌었을 때
- `set_mode`

- [ ] **Step 3: 명령**

- `desk_word(app) -> DeskPayload`: `sync`와 같은 잠금 안 처리를 하고 내용을 돌려준다. 공통 부분은 `sync`와 함께 쓰는 비공개 함수로 뺀다.
- `desk_memorize(app)`:
  1. 잠금 안에서 `memorize_current()`. `true`면 `save()`한다.
  2. 잠금을 푼 뒤 `progress_changed(&app)`.
  3. 클릭 카드 창(`"click"`)이 `is_visible()`이면 `present(&app, Card::Click)`로 다시 그린다 (`present`가 `sync`까지 부른다). 아니면 `sync(&app)`만 부른다.

  `click_visible`로 판단하지 않는 이유를 주석에 적는다: 작은 창이 떠 있을 때도 참이라, 숨은 클릭 카드를 띄워 버린다.
- `fit_desk(window: WebviewWindow, width: f64, height: f64)`:
  0. 끄는 중(`DeskDrag`가 `Some`)이면 아무것도 안 한다 (끄는 도중 펼치기, 접기로 옛 기준점으로 튀지 않게).
  1. 모니터 작업 영역들을 `Area`로 모은다 (`app.available_monitors()`, 각 `work_area()`).
  2. `settings.desk_anchor`가 `area_at(&areas, x, y - 1.0)`에 걸리면 그 모니터와 기준점을 쓴다. 아니면 주 모니터와 `default_desk_anchor(work, width * scale, GAP * scale)`를 쓴다.
     `y - 1.0`인 이유: 영역의 아래 끝은 바깥이다.
  3. `place_desk(anchor, width * scale, height * scale, work)`로 자리를 구한다.
  4. `set_position`, `set_size`를 부르고, 안 보이면 `show()`한다.

- [ ] **Step 4: 끌기와 옮긴 자리 기억하기**

`struct DeskDrag(Mutex<Option<(PhysicalPosition<i32>, PhysicalPosition<f64>)>>)`를 `manage`한다 (끌기 시작 때 창 위치와 커서 위치).
- `desk_drag_start(window)`: `outer_position()`과 `cursor_position()`을 적는다.
- `desk_drag_to(window)`: 적어 둔 창 위치 + (지금 커서 − 적어 둔 커서)로 `set_position`. 커서는 화면이 보낸 값 대신 Rust가 읽는다 (배율 변환이 필요 없다).
- `desk_drag_end(window)`: 기준점을 `[x, y + inner_size().height]`로 정해 `settings.desk_anchor`에 넣고 `save_settings`한다. `DeskDrag`를 비운다.
- 이 방식이라 `WindowEvent::Moved`는 보지 않는다. 프로그램이 옮긴 것과 사용자가 옮긴 것을 가릴 필요가 없다.

- [ ] **Step 5: `lib.rs`에 잇기**

- `on_window_event`:
  - `CloseRequested`를 막는 창 목록에 `"desk"`를 더한다.
- `on_menu_event`:
  - `"desk" => return desk::toggle(app)`
  - `if let Some(mode) = id.strip_prefix("desk-mode:") { return desk::set_mode(app, mode); }`
- `build_tray`: 옵션 하위 메뉴의 "창을 트레이 위에 작게 열기" 다음에 "바탕화면 단어 창"(id `desk`)과
  "바탕화면 창 내용" 하위 메뉴(id `desk-mode:word|meaning|all`)를 넣는다. 체크는 `settings.desk`, `settings.desk_mode()`를 따른다.
- `setup`: 카드 창을 만든 뒤 `if settings.desk { desk::open(app.handle()) }`. `DeskDrag`도 `manage`한다.

- [ ] **Step 6: 빌드와 시험**

Run: `cargo test --lib` → 모두 PASS. `cargo build` → 경고 없이 성공.

- [ ] **Step 7: 커밋**

```bash
git add vocatray/src-tauri/src/desk.rs vocatray/src-tauri/src/lib.rs vocatray/src-tauri/capabilities/default.json
git commit -m "feat: 바탕화면 단어 창 — 창, 옵션 메뉴, 외웠어요, 위치 기억"
```

---

### Task 6: 바탕화면 창 화면

**Files:**
- Create: `desk.html`, `src/desk.ts`
- Modify: `src/styles.css` (끝에 바탕화면 창 부분), `vite.config.ts` (`input`에 `"desk.html"`, 주석의 "페이지가 넷" → "다섯")

**Interfaces:**
- Consumes: Task 5의 이벤트 `desk`와 명령 `desk_word`, `desk_memorize`, `desk_drag_start`, `desk_drag_to`, `desk_drag_end`, `fit_desk`. `word.ts`의 `$`, `renderWord`, `Word`
- Produces: 없음 (마지막 화면)

- [ ] **Step 1: `desk.html`**

- `index.html`처럼 `styles.css`와 `src/desk.ts`를 불러온다.
- 본문은 `<article id="desk">` 안에 `#entry`(`header` 안 `#word`, `#phonetic` / `#senses` / `#examples`)와
  `<p id="done" hidden>이 단어장을 다 외웠어요 🎉</p>`.
- 🔊 버튼은 넣지 않는다. `renderWord`는 `#speak`를 건드리지 않는다.

- [ ] **Step 2: CSS** (`styles.css` 끝)

- `#desk`는 카드보다 훨씬 작게: `width: max-content; max-width: 200px`, 여백 4px 8px, 단어 14px, 뜻 11.5px, 예문 11px.
  `max-content`라서 창이 지금 좁아도 내용 본래 폭을 잰다.
- 접힌 상태 숨기기:
  - `body[data-show="word"]:not([data-expanded]) :is(#senses, #examples)` → `display: none`
  - `body[data-show="meaning"]:not([data-expanded]) #examples` → `display: none`
- 카드의 `data-mode`와 헷갈리지 않게 바탕화면 창은 `data-show`를 쓴다.

- [ ] **Step 3: `src/desk.ts` — 그리기와 크기 맞추기**

- `import "./theme";`
- `type DeskPayload = { word: Word | null; mode: "word" | "meaning" | "all" }`
- `render(p)`:
  - `body.dataset.show = p.mode`
  - `#entry`, `#done`의 `hidden`을 맞추고, 단어가 있으면 `renderWord`
  - 단어(`p.word?.word ?? null`)가 지난번과 다르면 새 단어로 본다: 접고, 펼치기 타이머를 끄고, `armed = !inside`
- 내용이나 펼침이 바뀔 때마다 `fit()`: `#desk`의 폭과 높이를 재서(올림) `invoke("fit_desk", { width, height })`. 숨긴 창이라 프레임을 기다리지 않고 바로 잰다 (`main.ts`와 같다).
- 시작: `invoke<DeskPayload>("desk_word").then(render)`, `listen<DeskPayload>("desk", e => render(e.payload))`.
  이벤트보다 먼저 만들어진 창도 첫 내용을 받게 하려고 명령으로 한 번 읽는다.

- [ ] **Step 4: `src/desk.ts` — 펼치기 상태**

스펙의 "클릭한 뒤 다음 단어는 접힌 채, 나갔다 들어와야 펼침"을 이 세 값으로 지킨다.

```ts
let inside = false;   // 마우스가 창 위에 있다
let armed = true;     // 이번에 들어온 뒤로 새 단어가 오지 않았다 — 펼쳐도 된다
let timer = 0;
// mouseenter: inside = true; armed = true; timer = setTimeout(() => inside && armed && expand(), 300)
// mouseleave: inside = false; armed = true; clearTimeout(timer); collapse()
// 새 단어 (render): collapse(); clearTimeout(timer); armed = !inside
```

`expand`, `collapse`는 `body.dataset.expanded`를 켜고 끈 뒤 `fit()`한다. `all` 모드는 펼쳐도 모습이 같다.

- [ ] **Step 5: `src/desk.ts` — 클릭과 끌기**

Task 1에서 확인한 방식 (scratchpad의 `desk-spike/public/spike.html`과 같다).
- `pointerdown`(왼쪽 버튼): `document.body.setPointerCapture(e.pointerId)`, 누른 자리(`screenX`, `screenY`)를 `press`에 두고 `dragging = false`. 펼치기 타이머를 끈다.
- `pointermove`: `press`가 있고 4px 넘게 움직였으면 `dragging = true`, `invoke("desk_drag_start")`. `dragging`이면 움직일 때마다 `invoke("desk_drag_to")`.
- `pointerup`(왼쪽 버튼): `dragging`이었으면 `invoke("desk_drag_end")` 뒤 `fit()`하고 끝 (클릭으로 치지 않는다).
  아니면 클릭이다. 아래 경우는 무시한다.
  - 지금 단어가 없다 (다 외움)
  - 지난 외웠어요에서 500ms가 안 지났다

  아니면 시각을 적고 `invoke("desk_memorize")`.
- `contextmenu`는 막지 않는다 (카드와 같게 둔다).

- [ ] **Step 6: 빌드 확인**

Run: `npm run build` → tsc 오류 없음. `dist/desk.html`이 생긴다.

- [ ] **Step 7: 커밋**

```bash
git add vocatray/desk.html vocatray/src/desk.ts vocatray/src/styles.css vocatray/vite.config.ts
git commit -m "feat: 바탕화면 단어 창 화면 — 표시 내용, 펼치기, 클릭과 끌기"
```

---

### Task 7: 실제 앱 시험 (격리 복사본)

**Files:**
- 복사본: Task 1의 scratchpad `desk-spike`를 지우고 워크트리의 `vocatray/`를 다시 복사한다. identifier `com.vocatray.deskspike`, `sync::start` 제거.
  시험 장치로 데이터 폴더의 `menu.txt`를 0.2초마다 읽는 스레드를 넣는다. 안에 메뉴 id가 있으면 지우고 `on_menu_event`가 하는 일을 부른다
  (메모리의 VocaTray 시험 방법과 같다). 저장소에는 아무것도 커밋하지 않는다.

- [ ] **Step 1: 빌드하고 띄우기**

`%APPDATA%\com.vocatray.deskspike\settings.json`에 `{ "desk": true }`를 써 두고, CDP 포트를 주고 띄운다.
Expected: 오른쪽 아래 작업 표시줄 위에 단어 창이 뜬다. 모드는 "단어와 뜻"이라 단어와 뜻만 보이고 예문은 안 보인다.

- [ ] **Step 2: 확인 목록**

CDP는 `desk.html` 대상에 붙는다. 마우스 이벤트는 `Input.dispatchMouseEvent`, 화면은 DOM과 `window.outerHeight`로 읽는다.
"실제 마우스"라고 적은 것만 Task 1처럼 알리고 확인한 뒤 `SendInput`을 쓴다.
1. 세 모드(`menu.txt`에 `desk-mode:word`, `desk-mode:all`, `desk-mode:meaning`)의 접힌 모습. 0.3초 머문 뒤 펼친 모습과 창 높이 변화. 떠나면 접힘. 펼칠 때 창 아래쪽 y가 그대로다
2. 펼친 채 클릭하면 외웠어요가 되고, 다음 단어가 접힌 채 나온다. 창 위에서 다시 0.3초 머물러도 안 펼쳐지고, 나갔다 들어오면 펼쳐진다
3. 0.5초 안에 두 번 클릭하면 한 단어만 외운 것으로 처리된다 (`progress.*.json` 확인)
4. 펼치기와 접기만 하고 앱을 다시 켜면 같은 자리다. 실제 마우스로 끌어 옮긴 뒤 다시 켜면 옮긴 자리다. 끌기가 외웠어요로 처리되지 않는다. 다시 켜도 같은 단어다
5. 클릭 카드 페이지에서 `__TAURI_INTERNALS__.invoke("next_word")`를 부르면 바탕화면 창도 같은 단어로 바뀐다 (이때 클릭 카드가 잠깐 뜬다는 걸 미리 알린다). 클릭 카드가 떠 있는 채로 바탕화면 창을 클릭하면 클릭 카드도 새 단어로 바뀐다.
   기본 위치에서 트레이 카드와 겹치면 트레이 카드가 위에 보인다
6. `menu.txt`에 다른 단어장 `book:high`를 넣으면 바탕화면 창에 그 단어장의 단어가 뜬다 (빈 화면이 아님)
7. 단어가 몇 개뿐인 상태를 만들어 다 외운다 (복사본의 `progress` 파일을 미리 채워 둔다). "이 단어장을 다 외웠어요 🎉"가 보이고 클릭해도 그대로다. 클릭 카드 `previous_word`를 부르면 다시 단어가 보인다
8. `menu.txt`에 `theme:night`를 넣으면 바탕화면 창 색이 바뀐다
9. `menu.txt`에 `desk`를 넣으면 창이 사라지고, `settings.json`의 `desk`가 `false`다. 다시 넣으면 다시 뜬다

- [ ] **Step 3: 고치기**

실패한 항목은 워크트리에서 고치고 해당 Task의 검사(`cargo test --lib`, `npm run build`)를 다시 돌린다.
커밋은 `fix: ...`로 하고, 그 항목을 다시 확인한다.

- [ ] **Step 4: 정리**

복사본의 앱을 끄고, `%APPDATA%\com.vocatray.deskspike`와 scratchpad 복사본을 지운다.

---

### Task 8: 마무리 (사용자 CLAUDE.md의 Git 규칙)

- [ ] **Step 1:** 워크트리에서 `git rebase main`. 충돌이 나면 풀고 `cargo test --lib`, `npm run build`를 다시 돌린다
- [ ] **Step 2:** 메인 작업 폴더에서 `git merge --no-ff -m "merge: 바탕화면 단어 창" feat/desk-window`
- [ ] **Step 3:** `git worktree remove ../vocatray-desk`. `git branch --merged main`에서 main을 뺀 브랜치를 `git branch -d`로 지운다
- [ ] **Step 4:** 바뀐 점을 사용자에게 요약한다. push와 버전 올리기는 요청이 있을 때만 한다
