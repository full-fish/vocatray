//! 사용자 데이터: 기기 ID와 이 기기의 학습 기록 파일 (PLAN.md §6.3).
//!
//! 형식은 처음부터 동기화할 수 있게 기기별 파일(`progress.<기기ID>.json`)이다.
//! 다른 기기 기록은 `Progress::merge`로 내 기록에 합친다 (§6.4).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// `device.json` — 로컬 전용, 절대 동기화하지 않는다 (두 기기가 같은 ID를 쓰게 되므로).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub device_id: String,
    /// 구글 드라이브에 올린 내 기록 파일의 ID — 드라이브는 같은 이름 파일을 여러 개 허용하므로 기억해 둔다.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive_file_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stamped<T> {
    pub value: T,
    pub at: String,
}

/// 되돌리기도 지우지 않고 `memorized: false`로 남긴다 — 동기화 때 옛 "외웠음"이 되살아나지 않게.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordRecord {
    pub memorized: bool,
    pub at: String,
    /// 퀴즈 기록 — 시각을 따로 둬서 퀴즈를 풀어도 `at`(외운 날짜)이 바뀌지 않는다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiz: Option<Stamped<QuizStats>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct QuizStats {
    /// 나온 횟수 · 맞힌 횟수 — 틀려도 줄지 않는다
    pub asked: u32,
    pub correct: u32,
    /// 마지막으로 틀린 뒤 맞힌 횟수 — 퀴즈에 나올 가중치가 0.5^streak (picker::pick_weighted)
    pub streak: u32,
}

/// 퀴즈를 이만큼 연속으로 맞히면 "진짜 외운 단어" — 더는 퀴즈에 내지 않는다
pub const MASTERED_STREAK: u32 = 5;

impl QuizStats {
    pub fn mastered(&self) -> bool {
        self.streak >= MASTERED_STREAK
    }
}

/// 퀴즈에 나온 횟수 · 맞힌 횟수 (하루치 또는 기간 합계)
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct QuizCount {
    pub asked: u32,
    pub correct: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_book: Option<Stamped<String>>,
    #[serde(default)]
    pub words: BTreeMap<String, WordRecord>,
    /// 기간별 정답률용 — 기기 ID → 날짜(그 컴퓨터 날짜, `local_day`) → 그날 퀴즈 횟수.
    /// 더하는 값이라 기기마다 따로 세고 읽을 때 더한다 — 하나로 세면 합칠 때 최근 것만 남거나 두 번 세진다.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quiz_days: BTreeMap<String, BTreeMap<String, QuizCount>>,
}

impl Progress {
    pub fn new(device: &str) -> Self {
        Self { device: device.to_string(), ..Self::default() }
    }

    /// 아무 기록도 없다 (새로 시작했거나 파일이 지워지거나 깨졌다)
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.selected_book.is_none()
    }

    pub fn is_memorized(&self, key: &str) -> bool {
        self.words.get(key).is_some_and(|r| r.memorized)
    }

    /// 못 외웠어요로 되돌리면 연속으로 맞힌 횟수도 처음부터 — 다시 외우자마자 진짜 외운 단어가 되지 않게
    pub fn set_memorized(&mut self, key: &str, memorized: bool, at: String) {
        let mut quiz = self.words.get(key).and_then(|r| r.quiz.clone());
        if let Some(q) = quiz.as_mut().filter(|q| !memorized && q.value.streak > 0) {
            q.value.streak = 0;
            q.at = at.clone();
        }
        self.words.insert(key.to_string(), WordRecord { memorized, at, quiz });
    }

    /// 외운 단어를 모두 "못 외웠어요"로 되돌린다. 진짜 외운 단어도 처음부터 (`set_memorized`), 퀴즈에 나온 횟수와 맞힌 횟수는 남는다.
    /// 지우지 않고 하나씩 되돌려 두어서 동기화 때 다른 기기의 옛 "외웠음"을 이긴다. 되돌린 단어 수
    pub fn forget_all(&mut self, at: &str) -> usize {
        let keys: Vec<String> = self.words.iter().filter(|(_, r)| r.memorized).map(|(key, _)| key.clone()).collect();
        for key in &keys {
            self.set_memorized(key, false, at.to_string());
        }
        keys.len()
    }

    pub fn quiz_stats(&self, key: &str) -> QuizStats {
        self.words.get(key).and_then(|r| r.quiz.as_ref()).map(|q| q.value).unwrap_or_default()
    }

    /// 퀴즈 채점 — 맞히면 가중치가 반으로, 틀리면 처음(1)으로 돌아간다. 나온·맞힌 횟수는 쌓이기만 한다.
    /// `day`(이 컴퓨터 날짜)의 이 기기 횟수에도 더한다. 처음 보는 단어(모든 단어에서 낸 문제)면 못 외운 단어로 기록을 만든다.
    pub fn record_quiz(&mut self, key: &str, correct: bool, at: String, day: &str) {
        let record = self.words.entry(key.to_string()).or_insert_with(|| WordRecord {
            memorized: false,
            at: at.clone(),
            quiz: None,
        });
        let mut stats = record.quiz.as_ref().map(|q| q.value).unwrap_or_default();
        stats.asked += 1;
        if correct {
            stats.correct += 1;
            stats.streak += 1;
        } else {
            stats.streak = 0;
        }
        record.quiz = Some(Stamped { value: stats, at });
        let count = self.quiz_days.entry(self.device.clone()).or_default().entry(day.to_string()).or_default();
        count.asked += 1;
        count.correct += u32::from(correct);
    }

    /// `first_day`(그날 포함)부터 모든 기기에서 푼 퀴즈 횟수
    pub fn quiz_since(&self, first_day: &str) -> QuizCount {
        let mut sum = QuizCount::default();
        let days = self.quiz_days.values().flat_map(|days| days.iter());
        for (_, count) in days.filter(|(day, _)| day.as_str() >= first_day) {
            sum.asked += count.asked;
            sum.correct += count.correct;
        }
        sum
    }

    pub fn selected_book(&self) -> Option<&str> {
        self.selected_book.as_ref().map(|s| s.value.as_str())
    }

    pub fn select_book(&mut self, id: &str, at: String) {
        self.selected_book = Some(Stamped { value: id.to_string(), at });
    }

    /// 다른 기기 기록을 합친다 — 단어마다 `at`이 더 최근인 기록이 이기고, 시각이 같으면 "외웠음"이 이긴다.
    /// 퀴즈 기록과 단어장 선택도 따로 최근 것이 이긴다. 합친 결과가 달라졌으면 true.
    /// 어느 기기에서 어떤 순서로 합쳐도 결과가 같다 → 기기마다 합친 기록이 결국 같아진다.
    pub fn merge(&mut self, other: &Progress) -> bool {
        let mut changed = false;
        for (key, theirs) in &other.words {
            let Some(mine) = self.words.get_mut(key) else {
                self.words.insert(key.clone(), theirs.clone());
                changed = true;
                continue;
            };
            if theirs.at > mine.at || (theirs.at == mine.at && theirs.memorized && !mine.memorized) {
                mine.memorized = theirs.memorized;
                mine.at = theirs.at.clone();
                changed = true;
            }
            if let Some(tq) = &theirs.quiz {
                // 시각이 같으면 횟수가 큰 쪽 — 기기마다 다른 쪽을 고르지 않게
                let rank = |q: &Stamped<QuizStats>| (q.at.clone(), q.value.asked, q.value.correct, q.value.streak);
                if mine.quiz.as_ref().is_none_or(|mq| rank(tq) > rank(mq)) {
                    mine.quiz = Some(tq.clone());
                    changed = true;
                }
            }
        }
        if let Some(theirs) = &other.selected_book {
            // 시각이 같으면 값이 큰 쪽 — 기기마다 다른 쪽을 고르지 않게 아무 기준이나 하나로 정한다.
            let take = self.selected_book.as_ref().is_none_or(|mine| {
                (theirs.at.as_str(), theirs.value.as_str()) > (mine.at.as_str(), mine.value.as_str())
            });
            if take {
                self.selected_book = Some(theirs.clone());
                changed = true;
            }
        }
        // 기기마다 하루 횟수는 늘기만 한다 → 칸마다 큰 쪽이 그 기기의 최신 값 (더하지 않으니 두 번 세지 않는다)
        for (device, days) in &other.quiz_days {
            let mine = self.quiz_days.entry(device.clone()).or_default();
            for (day, theirs) in days {
                let count = mine.entry(day.clone()).or_default();
                if (theirs.asked, theirs.correct) > (count.asked, count.correct) {
                    *count = *theirs;
                    changed = true;
                }
            }
        }
        changed
    }
}

/// 이 컴퓨터 날짜로 `days_ago`일 전 (`0`이면 오늘, 예: `2026-11-05`).
/// 자릿수가 늘 같아서 문자열 비교가 곧 날짜 비교다 (`quiz_since`가 이것에 기댄다).
pub fn local_day(days_ago: u64) -> String {
    (chrono::Local::now().date_naive() - chrono::Days::new(days_ago)).format("%Y-%m-%d").to_string()
}

/// 기록 시각 — UTC, 밀리초까지 (예: `2026-10-27T12:03:00.123Z`).
/// 자릿수가 늘 같아서 문자열 비교가 곧 시각 비교다 (`merge`가 이것에 기댄다).
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// 기기 ID를 읽고, 없거나 깨져 있으면 새로 만든다.
pub fn load_or_create_device(dir: &Path) -> io::Result<Device> {
    let path = dir.join("device.json");
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(device) = serde_json::from_str::<Device>(&text) {
            return Ok(device);
        }
        fs::rename(&path, path.with_extension("json.bak"))?;
    }
    let device = Device { device_id: new_device_id(), drive_file_id: None };
    save_device(dir, &device)?;
    Ok(device)
}

pub fn save_device(dir: &Path, device: &Device) -> io::Result<()> {
    write_atomic(&dir.join("device.json"), &serde_json::to_vec_pretty(device)?)
}

/// `settings.json` — 이 컴퓨터 설정이라 동기화하지 않는다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// 외운 단어·퀴즈·통계를 따로 된 창 대신 트레이 위에 작게 연다
    pub popup_windows: bool,
    /// 화면 테마 — styles.css의 `data-theme` 값. 빈 문자열은 기본 (시스템 밝기를 따라감)
    pub theme: String,
    /// 바탕화면 단어 창을 띄운다
    pub desk: bool,
    /// 바탕화면 창의 접힌 모습 — "word", "meaning", "all". 읽을 때는 `desk_mode()`를 쓴다.
    /// enum이 아니라 문자열인 이유: 모르는 값 하나 때문에 파일 전체를 못 읽으면 테마까지 기본값이 된다 (`theme`과 같다).
    pub desk_mode: String,
    /// 바탕화면 창의 왼쪽 아래 모서리 (물리 픽셀). 없으면 기본 위치
    pub desk_anchor: Option<[i32; 2]>,
    /// 현재 단어의 키 — 다시 켜도 같은 단어로 이어 보이게 (이 컴퓨터만, 동기화하지 않는다)
    pub current_word: Option<String>,
}

impl Settings {
    /// 바탕화면 창의 접힌 모습. 비었거나 모르는 값은 "meaning" (단어와 뜻)
    pub fn desk_mode(&self) -> &str {
        match self.desk_mode.as_str() {
            mode @ ("word" | "all") => mode,
            _ => "meaning",
        }
    }
}

/// 없거나 깨져 있으면 기본값 (설정 파일 하나 때문에 앱이 안 켜지면 안 되므로).
pub fn load_settings(dir: &Path) -> Settings {
    fs::read_to_string(dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save_settings(dir: &Path, settings: &Settings) -> io::Result<()> {
    write_atomic(&dir.join("settings.json"), &serde_json::to_vec_pretty(settings)?)
}

pub fn progress_path(dir: &Path, device_id: &str) -> PathBuf {
    dir.join(format!("progress.{device_id}.json"))
}

/// 이 기기의 기록. 없으면 빈 기록, 깨져 있으면 `.bak`으로 옮기고 빈 기록으로 시작한다
/// (파일 하나가 깨졌다고 앱이 아예 안 켜지면 안 되므로).
pub fn load_progress(dir: &Path, device_id: &str) -> io::Result<Progress> {
    let path = progress_path(dir, device_id);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Progress::new(device_id)),
        Err(e) => return Err(e),
    };
    match serde_json::from_str::<Progress>(&text) {
        Ok(progress) => Ok(progress),
        Err(_) => {
            fs::rename(&path, path.with_extension("json.bak"))?;
            Ok(Progress::new(device_id))
        }
    }
}

pub fn save_progress(dir: &Path, progress: &Progress) -> io::Result<()> {
    let path = progress_path(dir, &progress.device);
    write_atomic(&path, &serde_json::to_vec_pretty(progress)?)
}

/// 임시 파일에 다 쓴 뒤 바꿔 끼운다 → 저장 중에 강제 종료돼도 원래 파일은 멀쩡하다.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// 컴퓨터 이름 + 임의 4글자 (예: `desktop-ab12cd-3f2a`) — 사람이 알아보기 쉽게.
fn new_device_id() -> String {
    let host: String = gethostname::gethostname()
        .to_string_lossy()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let host = host.trim_matches('-');
    let host = if host.is_empty() { "device" } else { host };
    format!("{host}-{:04x}", fastrand::u16(..))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 테스트마다 비어 있는 임시 폴더 — 끝나면 지운다.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("vocatray-test-{:016x}", fastrand::u64(..)));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn device_id_is_created_once_and_reused() {
        let dir = TempDir::new();
        let first = load_or_create_device(&dir.0).unwrap();
        let second = load_or_create_device(&dir.0).unwrap();
        assert_eq!(first, second);
        assert!(first.device_id.len() > 5);
    }

    #[test]
    fn settings_are_saved_and_broken_file_falls_back_to_default() {
        let dir = TempDir::new();
        assert_eq!(load_settings(&dir.0), Settings::default());
        let settings = Settings { popup_windows: true, theme: "cream".into(), ..Default::default() };
        save_settings(&dir.0, &settings).unwrap();
        assert_eq!(load_settings(&dir.0), settings);
        fs::write(dir.0.join("settings.json"), "{ 깨짐").unwrap();
        assert_eq!(load_settings(&dir.0), Settings::default());
        // 테마가 없던 0.1.14 이전 파일 — 작은 창 설정은 그대로, 테마는 기본
        fs::write(dir.0.join("settings.json"), r#"{ "popupWindows": true }"#).unwrap();
        assert_eq!(load_settings(&dir.0), Settings { popup_windows: true, theme: String::new(), ..Default::default() });
    }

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

    #[test]
    fn missing_progress_starts_empty() {
        let dir = TempDir::new();
        let progress = load_progress(&dir.0, "pc-1").unwrap();
        assert_eq!(progress, Progress::new("pc-1"));
    }

    #[test]
    fn progress_round_trips_and_leaves_no_temp_file() {
        let dir = TempDir::new();
        let mut progress = Progress::new("pc-1");
        progress.set_memorized("change", true, now());
        progress.select_book("middle", now());
        save_progress(&dir.0, &progress).unwrap();

        assert_eq!(load_progress(&dir.0, "pc-1").unwrap(), progress);
        assert!(!progress_path(&dir.0, "pc-1").with_extension("json.tmp").exists());
    }

    #[test]
    fn corrupt_progress_is_moved_to_bak() {
        let dir = TempDir::new();
        let path = progress_path(&dir.0, "pc-1");
        fs::write(&path, "{ not json").unwrap();

        let progress = load_progress(&dir.0, "pc-1").unwrap();
        assert_eq!(progress, Progress::new("pc-1"));
        assert!(path.with_extension("json.bak").exists());
    }

    #[test]
    fn unmemorize_keeps_a_record_instead_of_deleting() {
        let mut progress = Progress::new("pc-1");
        progress.set_memorized("apple", true, now());
        progress.set_memorized("apple", false, now());
        assert!(!progress.is_memorized("apple"));
        assert!(progress.words.contains_key("apple"));
    }

    const T1: &str = "2026-10-27T10:00:00.000Z";
    const T2: &str = "2026-10-27T11:00:00.000Z";

    #[test]
    fn merge_keeps_words_memorized_on_either_device() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        let mut mac = Progress::new("mac");
        mac.set_memorized("banana", true, T2.into());

        assert!(pc.merge(&mac));
        assert!(pc.is_memorized("apple") && pc.is_memorized("banana"));
        assert_eq!(pc.device, "pc");
    }

    #[test]
    fn forget_all_starts_over_but_keeps_quiz_counts() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        for _ in 0..MASTERED_STREAK {
            pc.record_quiz("apple", true, T1.into(), "2026-10-27");
        }
        pc.set_memorized("banana", false, T1.into());
        let mac = pc.clone(); // 아직 초기화를 모르는 다른 기기

        assert_eq!(pc.forget_all(T2), 1);
        assert!(!pc.is_memorized("apple"));
        let stats = pc.quiz_stats("apple");
        assert_eq!((stats.asked, stats.correct, stats.streak), (MASTERED_STREAK, MASTERED_STREAK, 0), "진짜 외운 단어도 처음부터");
        assert_eq!(pc.words["banana"].at, T1, "못 외운 단어는 그대로");
        assert_eq!(pc.forget_all(T2), 0);

        pc.merge(&mac);
        assert!(!pc.is_memorized("apple"), "다른 기기의 옛 외운 기록이 되살아나지 않는다");
        assert_eq!(pc.quiz_stats("apple").streak, 0);
    }

    #[test]
    fn merge_newer_undo_wins_and_older_memorized_does_not_come_back() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        let mut mac = pc.clone();
        mac.set_memorized("apple", false, T2.into()); // 맥에서 되돌림

        assert!(pc.merge(&mac));
        assert!(!pc.is_memorized("apple"));
        // 반대로 맥이 PC의 옛 기록을 합쳐도 되돌린 상태가 유지된다
        assert!(!mac.merge(&pc));
        assert!(!mac.is_memorized("apple"));
    }

    #[test]
    fn merge_same_time_prefers_memorized() {
        let mut a = Progress::new("a");
        a.set_memorized("apple", false, T1.into());
        let mut b = Progress::new("b");
        b.set_memorized("apple", true, T1.into());

        let mut a2 = a.clone();
        a2.merge(&b);
        let mut b2 = b.clone();
        b2.merge(&a);
        assert!(a2.is_memorized("apple") && b2.is_memorized("apple"));
    }

    #[test]
    fn merge_selected_book_newest_wins_and_is_order_independent() {
        let mut a = Progress::new("a");
        a.select_book("middle", T1.into());
        let mut b = Progress::new("b");
        b.select_book("high", T2.into());
        let mut c = Progress::new("c");
        c.select_book("elementary", T2.into()); // b와 같은 시각

        let mut x = a.clone();
        x.merge(&b);
        x.merge(&c);
        let mut y = c.clone();
        y.merge(&a);
        y.merge(&b);
        assert_eq!(x.selected_book, y.selected_book);
        assert_eq!(x.selected_book(), Some("high"));
    }

    #[test]
    fn merge_reports_no_change_when_nothing_new() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T2.into());
        pc.select_book("middle", T2.into());
        let mut old = Progress::new("mac");
        old.set_memorized("apple", true, T1.into());
        old.select_book("high", T1.into());

        let before = pc.clone();
        assert!(!pc.merge(&old));
        assert_eq!(pc, before);
    }

    const D1: &str = "2026-10-27";
    const D2: &str = "2026-11-03";

    #[test]
    fn quiz_days_are_counted_per_device_and_summed_since_a_day() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        pc.record_quiz("apple", true, T1.into(), D1);
        pc.record_quiz("apple", false, T1.into(), D2);
        pc.record_quiz("apple", true, T2.into(), D2);
        let mut mac = Progress::new("mac");
        mac.set_memorized("apple", true, T1.into());
        mac.record_quiz("apple", true, T2.into(), D2);
        pc.merge(&mac);

        assert_eq!(pc.quiz_days["pc"][D2], QuizCount { asked: 2, correct: 1 });
        assert_eq!(pc.quiz_since(D2), QuizCount { asked: 3, correct: 2 }); // 두 기기 합
        assert_eq!(pc.quiz_since(D1), QuizCount { asked: 4, correct: 3 });
        assert_eq!(pc.quiz_since("2026-11-04"), QuizCount::default());
    }

    #[test]
    fn merge_quiz_days_takes_larger_count_without_double_counting() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        pc.record_quiz("apple", true, T1.into(), D1);
        let mut mac = Progress::new("mac");
        mac.merge(&pc); // 맥 파일에 PC의 1문제가 실려 있다
        pc.record_quiz("apple", true, T2.into(), D1); // 그 뒤 PC에서 한 문제 더

        assert!(!pc.merge(&mac)); // 옛 값이 실려 와도 그대로
        assert_eq!(pc.quiz_since(D1).asked, 2);
        assert!(mac.merge(&pc));
        assert!(!mac.merge(&pc)); // 같은 걸 또 합쳐도 늘지 않는다
        assert_eq!(mac.quiz_since(D1).asked, 2);
    }

    #[test]
    fn local_day_is_zero_padded_and_counts_back() {
        let today = local_day(0);
        assert_eq!(today.len(), 10);
        assert!(local_day(6) < today && local_day(29) < local_day(6));
    }

    #[test]
    fn quiz_wrong_resets_streak_but_keeps_counts() {
        let mut p = Progress::new("pc");
        p.set_memorized("apple", true, T1.into());
        p.record_quiz("apple", true, T1.into(), D1);
        p.record_quiz("apple", true, T1.into(), D1);
        assert_eq!(p.quiz_stats("apple"), QuizStats { asked: 2, correct: 2, streak: 2 });
        p.record_quiz("apple", false, T2.into(), D1);
        assert_eq!(p.quiz_stats("apple"), QuizStats { asked: 3, correct: 2, streak: 0 });
        // 못 외웠어요로 되돌리고 다시 외워도 퀴즈 기록은 남는다
        p.set_memorized("apple", false, T2.into());
        p.set_memorized("apple", true, T2.into());
        assert_eq!(p.quiz_stats("apple").asked, 3);
    }

    #[test]
    fn five_in_a_row_is_mastered_and_forgetting_starts_over() {
        let mut p = Progress::new("pc");
        p.set_memorized("apple", true, T1.into());
        for _ in 0..MASTERED_STREAK - 1 {
            p.record_quiz("apple", true, T1.into(), D1);
        }
        assert!(!p.quiz_stats("apple").mastered());
        p.record_quiz("apple", true, T1.into(), D1);
        assert!(p.quiz_stats("apple").mastered());

        // [못 외웠어요] → 연속 횟수만 처음부터, 나온·맞힌 횟수는 남는다. 다른 기기에도 이기게 시각을 바꾼다
        p.set_memorized("apple", false, T2.into());
        p.set_memorized("apple", true, T2.into());
        assert_eq!(p.quiz_stats("apple"), QuizStats { asked: 5, correct: 5, streak: 0 });
        assert_eq!(p.words["apple"].quiz.as_ref().unwrap().at, T2);
    }

    #[test]
    fn quiz_on_a_new_word_creates_a_not_memorized_record() {
        let mut p = Progress::new("pc");
        p.record_quiz("apple", true, T1.into(), D1);
        assert!(!p.is_memorized("apple"));
        assert_eq!(p.quiz_stats("apple").asked, 1);
        assert_eq!(p.quiz_since(D1).asked, 1);
    }

    #[test]
    fn merge_quiz_newest_wins_without_touching_memorized_date() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", true, T1.into());
        let mut mac = pc.clone();
        mac.record_quiz("apple", true, T2.into(), D1);

        assert!(pc.merge(&mac));
        assert_eq!(pc.quiz_stats("apple").correct, 1);
        assert_eq!(pc.words["apple"].at, T1);
        assert!(!mac.merge(&pc));
    }

    #[test]
    fn device_json_without_drive_file_id_still_loads() {
        let dir = TempDir::new();
        fs::write(dir.0.join("device.json"), r#"{ "deviceId": "pc-1" }"#).unwrap();
        let device = load_or_create_device(&dir.0).unwrap();
        assert_eq!(device, Device { device_id: "pc-1".into(), drive_file_id: None });
    }

    #[test]
    fn file_format_matches_plan() {
        let mut progress = Progress::new("pc-1");
        progress.select_book("middle", "2026-10-27T11:00:00.000Z".into());
        progress.set_memorized("change", true, "2026-10-27T12:03:00.000Z".into());
        let json: serde_json::Value = serde_json::to_value(&progress).unwrap();
        assert_eq!(json["device"], "pc-1");
        assert_eq!(json["selectedBook"]["value"], "middle");
        assert_eq!(json["words"]["change"]["memorized"], true);
    }
}
