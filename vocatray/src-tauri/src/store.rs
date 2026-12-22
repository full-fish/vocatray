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

/// 퀴즈 방향. 방향마다 외운 기록과 퀴즈 기록을 따로 둔다.
/// 뜻 → 영어 쓰기는 뜻 → 영어와 같은 기록을 쓴다 (둘 다 뜻을 보고 영어를 떠올린다).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// 영어 → 뜻
    En,
    /// 뜻 → 영어, 뜻 → 영어 쓰기
    Ko,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::En, Mode::Ko];
}

/// 한 방향의 기록. 되돌리기도 지우지 않고 `memorized: false`로 남긴다. 동기화 때 옛 "외웠음"이 되살아나지 않게.
/// 손대지 않은 방향은 `at`이 빈 문자열이라 다른 기기의 어떤 기록과 합쳐도 진다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModeRecord {
    pub memorized: bool,
    pub at: String,
    /// 퀴즈 기록 — 시각을 따로 둬서 퀴즈를 풀어도 `at`(외운 날짜)이 바뀌지 않는다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiz: Option<Stamped<QuizStats>>,
}

impl ModeRecord {
    fn is_blank(&self) -> bool {
        *self == Self::default()
    }

    /// 다른 기기의 같은 방향 기록을 합친다. `at`이 더 최근인 쪽이 이기고, 시각이 같으면 "외웠음"이 이긴다.
    /// 퀴즈 기록은 따로 최근 것이 이긴다. 바뀌었으면 true
    fn merge(&mut self, theirs: &ModeRecord) -> bool {
        let mut changed = false;
        if theirs.at > self.at || (theirs.at == self.at && theirs.memorized && !self.memorized) {
            self.memorized = theirs.memorized;
            self.at = theirs.at.clone();
            changed = true;
        }
        if let Some(tq) = &theirs.quiz {
            // 시각이 같으면 횟수가 큰 쪽, 기기마다 다른 쪽을 고르지 않게
            let rank = |q: &Stamped<QuizStats>| (q.at.clone(), q.value.asked, q.value.correct, q.value.streak);
            if self.quiz.as_ref().is_none_or(|mq| rank(tq) > rank(mq)) {
                self.quiz = Some(tq.clone());
                changed = true;
            }
        }
        changed
    }
}

/// 단어 하나의 기록. 0.1.19까지 방향 없이 하나로 쓰던 칸(`memorized`, `at`, `quiz`)이 그대로 뜻 → 영어가 되고,
/// 영어 → 뜻은 `en` 안에 따로 둔다. 파일 형식이 그대로라 옮기는 작업 없이 읽히고,
/// 옛 버전 앱과도 동기화된다 (옛 앱은 `en`을 모르고 건너뛴다).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WordRecord {
    #[serde(flatten)]
    pub ko: ModeRecord,
    #[serde(default, skip_serializing_if = "ModeRecord::is_blank")]
    pub en: ModeRecord,
}

impl WordRecord {
    pub fn mode(&self, mode: Mode) -> &ModeRecord {
        match mode {
            Mode::En => &self.en,
            Mode::Ko => &self.ko,
        }
    }

    fn mode_mut(&mut self, mode: Mode) -> &mut ModeRecord {
        match mode {
            Mode::En => &mut self.en,
            Mode::Ko => &mut self.ko,
        }
    }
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

/// 기간별 정답률용: 기기 ID → 날짜(그 컴퓨터 날짜, `local_day`) → 그날 퀴즈 횟수.
/// 더하는 값이라 기기마다 따로 세고 읽을 때 더한다. 하나로 세면 합칠 때 최근 것만 남거나 두 번 세진다.
pub type QuizDays = BTreeMap<String, BTreeMap<String, QuizCount>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_book: Option<Stamped<String>>,
    #[serde(default)]
    pub words: BTreeMap<String, WordRecord>,
    /// 뜻 → 영어 퀴즈 횟수 (0.1.19까지 방향 없이 세던 것도 여기)
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub quiz_days: QuizDays,
    /// 영어 → 뜻 퀴즈 횟수
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub en_quiz_days: QuizDays,
    /// 그전에 외운 단어를 영어 → 뜻에도 외운 단어로 옮겼다 (`copy_memorized_to_en`). 이 기기 파일에만 두고 합치지 않는다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub en_copied: bool,
}

impl Progress {
    pub fn new(device: &str) -> Self {
        Self { device: device.to_string(), ..Self::default() }
    }

    /// 0.1.20은 그때까지 외운 단어를 뜻 → 영어에만 두어서 영어 → 뜻 퀴즈에 외운 단어가 하나도 없었다.
    /// 카드의 [외웠어요]처럼 두 방향 모두 외운 단어로 친다: 영어 → 뜻으로 정한 적 없는 단어만, 외운 날짜는 그대로,
    /// 퀴즈 기록은 옮기지 않는다 (영어 → 뜻의 진짜 외운 단어는 처음부터). 기기마다 켤 때 한 번. 처음 옮겼으면 true
    pub fn copy_memorized_to_en(&mut self) -> bool {
        if self.en_copied {
            return false;
        }
        for record in self.words.values_mut().filter(|r| r.ko.memorized && r.en.at.is_empty()) {
            record.en.memorized = true;
            record.en.at = record.ko.at.clone();
        }
        self.en_copied = true;
        true
    }

    /// 아무 기록도 없다 (새로 시작했거나 파일이 지워지거나 깨졌다)
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && self.selected_book.is_none()
    }

    pub fn is_memorized(&self, key: &str, mode: Mode) -> bool {
        self.words.get(key).is_some_and(|r| r.mode(mode).memorized)
    }

    /// 어느 방향으로든 외웠다. 카드는 이런 단어를 건너뛴다
    pub fn is_memorized_any(&self, key: &str) -> bool {
        Mode::ALL.iter().any(|&mode| self.is_memorized(key, mode))
    }

    /// 못 외웠어요로 되돌리면 연속으로 맞힌 횟수도 처음부터 — 다시 외우자마자 진짜 외운 단어가 되지 않게
    pub fn set_memorized(&mut self, key: &str, mode: Mode, memorized: bool, at: String) {
        let record = self.words.entry(key.to_string()).or_default().mode_mut(mode);
        if let Some(q) = record.quiz.as_mut().filter(|q| !memorized && q.value.streak > 0) {
            q.value.streak = 0;
            q.at = at.clone();
        }
        record.memorized = memorized;
        record.at = at;
    }

    pub fn quiz_stats(&self, key: &str, mode: Mode) -> QuizStats {
        self.words.get(key).and_then(|r| r.mode(mode).quiz.as_ref()).map(|q| q.value).unwrap_or_default()
    }

    pub fn quiz_days(&self, mode: Mode) -> &QuizDays {
        match mode {
            Mode::En => &self.en_quiz_days,
            Mode::Ko => &self.quiz_days,
        }
    }

    /// 퀴즈 채점 — 맞히면 가중치가 반으로, 틀리면 처음(1)으로 돌아간다. 나온·맞힌 횟수는 쌓이기만 한다.
    /// `day`(이 컴퓨터 날짜)의 이 기기 횟수에도 더한다. 처음 보는 단어(모든 단어에서 낸 문제)면 못 외운 단어로 기록을 만든다.
    pub fn record_quiz(&mut self, key: &str, mode: Mode, correct: bool, at: String, day: &str) {
        let record = self.words.entry(key.to_string()).or_default().mode_mut(mode);
        let mut stats = record.quiz.as_ref().map(|q| q.value).unwrap_or_default();
        stats.asked += 1;
        if correct {
            stats.correct += 1;
            stats.streak += 1;
        } else {
            stats.streak = 0;
        }
        record.quiz = Some(Stamped { value: stats, at });
        let device = self.device.clone();
        let days = match mode {
            Mode::En => &mut self.en_quiz_days,
            Mode::Ko => &mut self.quiz_days,
        };
        let count = days.entry(device).or_default().entry(day.to_string()).or_default();
        count.asked += 1;
        count.correct += u32::from(correct);
    }

    /// `first_day`(그날 포함)부터 모든 기기에서 그 방향으로 푼 퀴즈 횟수
    pub fn quiz_since(&self, first_day: &str, mode: Mode) -> QuizCount {
        let mut sum = QuizCount::default();
        let days = self.quiz_days(mode).values().flat_map(|days| days.iter());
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

    /// 다른 기기 기록을 합친다. 단어의 방향마다 `at`이 더 최근인 기록이 이기고, 시각이 같으면 "외웠음"이 이긴다.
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
            for mode in Mode::ALL {
                changed |= mine.mode_mut(mode).merge(theirs.mode(mode));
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
        changed |= merge_quiz_days(&mut self.quiz_days, &other.quiz_days);
        changed |= merge_quiz_days(&mut self.en_quiz_days, &other.en_quiz_days);
        changed
    }
}

/// 기기마다 하루 횟수는 늘기만 한다 → 칸마다 큰 쪽이 그 기기의 최신 값 (더하지 않으니 두 번 세지 않는다)
fn merge_quiz_days(mine: &mut QuizDays, theirs: &QuizDays) -> bool {
    let mut changed = false;
    for (device, days) in theirs {
        let mine = mine.entry(device.clone()).or_default();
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
    use Mode::{En, Ko};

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
        progress.set_memorized("change", Ko, true, now());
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
        progress.set_memorized("apple", Ko, true, now());
        progress.set_memorized("apple", Ko, false, now());
        assert!(!progress.is_memorized("apple", Ko));
        assert!(progress.words.contains_key("apple"));
    }

    const T1: &str = "2026-10-27T10:00:00.000Z";
    const T2: &str = "2026-10-27T11:00:00.000Z";

    #[test]
    fn merge_keeps_words_memorized_on_either_device() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", Ko, true, T1.into());
        let mut mac = Progress::new("mac");
        mac.set_memorized("banana", Ko, true, T2.into());

        assert!(pc.merge(&mac));
        assert!(pc.is_memorized("apple", Ko) && pc.is_memorized("banana", Ko));
        assert_eq!(pc.device, "pc");
    }

    #[test]
    fn merge_newer_undo_wins_and_older_memorized_does_not_come_back() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", Ko, true, T1.into());
        let mut mac = pc.clone();
        mac.set_memorized("apple", Ko, false, T2.into()); // 맥에서 되돌림

        assert!(pc.merge(&mac));
        assert!(!pc.is_memorized("apple", Ko));
        // 반대로 맥이 PC의 옛 기록을 합쳐도 되돌린 상태가 유지된다
        assert!(!mac.merge(&pc));
        assert!(!mac.is_memorized("apple", Ko));
    }

    #[test]
    fn merge_same_time_prefers_memorized() {
        let mut a = Progress::new("a");
        a.set_memorized("apple", Ko, false, T1.into());
        let mut b = Progress::new("b");
        b.set_memorized("apple", Ko, true, T1.into());

        let mut a2 = a.clone();
        a2.merge(&b);
        let mut b2 = b.clone();
        b2.merge(&a);
        assert!(a2.is_memorized("apple", Ko) && b2.is_memorized("apple", Ko));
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
        pc.set_memorized("apple", Ko, true, T2.into());
        pc.select_book("middle", T2.into());
        let mut old = Progress::new("mac");
        old.set_memorized("apple", Ko, true, T1.into());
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
        pc.set_memorized("apple", Ko, true, T1.into());
        pc.record_quiz("apple", Ko, true, T1.into(), D1);
        pc.record_quiz("apple", Ko, false, T1.into(), D2);
        pc.record_quiz("apple", Ko, true, T2.into(), D2);
        let mut mac = Progress::new("mac");
        mac.set_memorized("apple", Ko, true, T1.into());
        mac.record_quiz("apple", Ko, true, T2.into(), D2);
        pc.merge(&mac);

        assert_eq!(pc.quiz_days["pc"][D2], QuizCount { asked: 2, correct: 1 });
        assert_eq!(pc.quiz_since(D2, Ko), QuizCount { asked: 3, correct: 2 }); // 두 기기 합
        assert_eq!(pc.quiz_since(D1, Ko), QuizCount { asked: 4, correct: 3 });
        assert_eq!(pc.quiz_since("2026-11-04", Ko), QuizCount::default());
    }

    #[test]
    fn merge_quiz_days_takes_larger_count_without_double_counting() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", Ko, true, T1.into());
        pc.record_quiz("apple", Ko, true, T1.into(), D1);
        let mut mac = Progress::new("mac");
        mac.merge(&pc); // 맥 파일에 PC의 1문제가 실려 있다
        pc.record_quiz("apple", Ko, true, T2.into(), D1); // 그 뒤 PC에서 한 문제 더

        assert!(!pc.merge(&mac)); // 옛 값이 실려 와도 그대로
        assert_eq!(pc.quiz_since(D1, Ko).asked, 2);
        assert!(mac.merge(&pc));
        assert!(!mac.merge(&pc)); // 같은 걸 또 합쳐도 늘지 않는다
        assert_eq!(mac.quiz_since(D1, Ko).asked, 2);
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
        p.set_memorized("apple", Ko, true, T1.into());
        p.record_quiz("apple", Ko, true, T1.into(), D1);
        p.record_quiz("apple", Ko, true, T1.into(), D1);
        assert_eq!(p.quiz_stats("apple", Ko), QuizStats { asked: 2, correct: 2, streak: 2 });
        p.record_quiz("apple", Ko, false, T2.into(), D1);
        assert_eq!(p.quiz_stats("apple", Ko), QuizStats { asked: 3, correct: 2, streak: 0 });
        // 못 외웠어요로 되돌리고 다시 외워도 퀴즈 기록은 남는다
        p.set_memorized("apple", Ko, false, T2.into());
        p.set_memorized("apple", Ko, true, T2.into());
        assert_eq!(p.quiz_stats("apple", Ko).asked, 3);
    }

    #[test]
    fn five_in_a_row_is_mastered_and_forgetting_starts_over() {
        let mut p = Progress::new("pc");
        p.set_memorized("apple", Ko, true, T1.into());
        for _ in 0..MASTERED_STREAK - 1 {
            p.record_quiz("apple", Ko, true, T1.into(), D1);
        }
        assert!(!p.quiz_stats("apple", Ko).mastered());
        p.record_quiz("apple", Ko, true, T1.into(), D1);
        assert!(p.quiz_stats("apple", Ko).mastered());

        // [못 외웠어요] → 연속 횟수만 처음부터, 나온·맞힌 횟수는 남는다. 다른 기기에도 이기게 시각을 바꾼다
        p.set_memorized("apple", Ko, false, T2.into());
        p.set_memorized("apple", Ko, true, T2.into());
        assert_eq!(p.quiz_stats("apple", Ko), QuizStats { asked: 5, correct: 5, streak: 0 });
        assert_eq!(p.words["apple"].ko.quiz.as_ref().unwrap().at, T2);
    }

    #[test]
    fn quiz_on_a_new_word_creates_a_not_memorized_record() {
        let mut p = Progress::new("pc");
        p.record_quiz("apple", Ko, true, T1.into(), D1);
        assert!(!p.is_memorized("apple", Ko));
        assert_eq!(p.quiz_stats("apple", Ko).asked, 1);
        assert_eq!(p.quiz_since(D1, Ko).asked, 1);
    }

    #[test]
    fn merge_quiz_newest_wins_without_touching_memorized_date() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("apple", Ko, true, T1.into());
        let mut mac = pc.clone();
        mac.record_quiz("apple", Ko, true, T2.into(), D1);

        assert!(pc.merge(&mac));
        assert_eq!(pc.quiz_stats("apple", Ko).correct, 1);
        assert_eq!(pc.words["apple"].ko.at, T1);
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
        progress.set_memorized("change", Ko, true, "2026-10-27T12:03:00.000Z".into());
        let json: serde_json::Value = serde_json::to_value(&progress).unwrap();
        assert_eq!(json["device"], "pc-1");
        assert_eq!(json["selectedBook"]["value"], "middle");
        assert_eq!(json["words"]["change"]["memorized"], true);
        assert!(json["words"]["change"].get("en").is_none(), "손대지 않은 영어 → 뜻은 파일에 쓰지 않는다");

        progress.set_memorized("change", En, true, "2026-12-21T09:00:00.000Z".into());
        let json: serde_json::Value = serde_json::to_value(&progress).unwrap();
        assert_eq!(json["words"]["change"]["en"]["memorized"], true);
        assert_eq!(json["words"]["change"]["memorized"], true, "뜻 → 영어 칸은 그대로");
    }

    /// 0.1.19까지의 파일: 외운 기록, 퀴즈 기록, 퀴즈 횟수가 모두 뜻 → 영어로 읽히고 영어 → 뜻은 비어 있다
    #[test]
    fn old_file_reads_as_meaning_to_english() {
        let old = r#"{
            "device": "pc-1",
            "words": {
                "rat": { "memorized": true, "at": "2026-12-01T00:00:00.000Z",
                         "quiz": { "value": { "asked": 6, "correct": 5, "streak": 5 }, "at": "2026-12-02T00:00:00.000Z" } },
                "mouse": { "memorized": false, "at": "2026-12-03T00:00:00.000Z" }
            },
            "quizDays": { "pc-1": { "2026-12-02": { "asked": 6, "correct": 5 } } }
        }"#;
        let p: Progress = serde_json::from_str(old).unwrap();
        assert!(p.is_memorized("rat", Ko) && !p.is_memorized("rat", En));
        assert!(p.quiz_stats("rat", Ko).mastered());
        assert_eq!(p.quiz_stats("rat", En), QuizStats::default());
        assert!(!p.is_memorized("mouse", Ko));
        assert_eq!(p.quiz_since("2026-12-01", Ko).asked, 6);
        assert_eq!(p.quiz_since("2026-12-01", En), QuizCount::default());
        // 다시 써도 옛 형식 그대로라서 옛 버전 앱이 그대로 읽는다
        let saved = serde_json::to_value(&p).unwrap();
        assert_eq!(saved, serde_json::from_str::<serde_json::Value>(old).unwrap());
    }

    /// 켤 때 한 번: 뜻 → 영어로 외운 단어가 영어 → 뜻에도 외운 단어가 된다. 퀴즈 기록은 옮기지 않는다
    #[test]
    fn memorized_words_are_copied_to_english_to_meaning_once() {
        let mut p = Progress::new("pc");
        p.set_memorized("rat", Ko, true, T1.into());
        for _ in 0..MASTERED_STREAK {
            p.record_quiz("rat", Ko, true, T2.into(), D1);
        }
        p.set_memorized("mouse", Ko, false, T1.into());
        p.set_memorized("cat", Ko, true, T1.into());
        p.set_memorized("cat", En, false, T2.into()); // 영어 → 뜻으로 이미 정한 단어는 그대로

        assert!(p.copy_memorized_to_en());
        assert!(p.is_memorized("rat", En));
        assert_eq!(p.words["rat"].en.at, T1, "외운 날짜는 그대로");
        assert_eq!(p.quiz_stats("rat", En), QuizStats::default(), "진짜 외운 단어는 처음부터");
        assert!(p.quiz_stats("rat", Ko).mastered(), "뜻 → 영어 기록은 그대로");
        assert!(!p.is_memorized("mouse", En));
        assert!(!p.is_memorized("cat", En));
        assert_eq!(serde_json::to_value(&p).unwrap()["enCopied"], true);

        // 한 번 옮긴 뒤로는 다시 옮기지 않는다: 영어 → 뜻에서 되돌린 단어가 다시 켤 때 살아나지 않게
        p.set_memorized("rat", En, false, T2.into());
        p.set_memorized("dog", Ko, true, T2.into());
        assert!(!p.copy_memorized_to_en());
        assert!(!p.is_memorized("rat", En) && !p.is_memorized("dog", En));

        // 표시는 이 기기 파일에만: 다른 기기 기록을 합쳐도 따라오지 않는다
        let mut other = Progress::new("mac");
        other.merge(&p);
        assert!(!other.en_copied);
    }

    #[test]
    fn directions_keep_separate_records() {
        let mut p = Progress::new("pc");
        p.set_memorized("rat", Ko, true, T1.into());
        for _ in 0..MASTERED_STREAK {
            p.record_quiz("rat", En, true, T2.into(), D1);
        }
        assert!(p.quiz_stats("rat", En).mastered());
        assert_eq!(p.quiz_stats("rat", Ko), QuizStats::default(), "영어 → 뜻을 풀어도 뜻 → 영어 기록은 그대로");
        assert_eq!(p.quiz_since(D1, En).asked, MASTERED_STREAK);
        assert_eq!(p.quiz_since(D1, Ko), QuizCount::default());
        assert!(!p.is_memorized("rat", En), "퀴즈 기록만으로는 외운 단어가 아니다");

        p.set_memorized("rat", Ko, false, T2.into());
        assert!(!p.is_memorized_any("rat"));
        p.set_memorized("rat", En, true, T2.into());
        assert!(p.is_memorized_any("rat") && !p.is_memorized("rat", Ko));
        assert!(p.quiz_stats("rat", En).mastered(), "외웠어요는 연속 횟수를 건드리지 않는다");
    }

    #[test]
    fn merge_each_direction_separately() {
        let mut pc = Progress::new("pc");
        pc.set_memorized("rat", Ko, true, T2.into());
        let mut mac = Progress::new("mac");
        mac.set_memorized("rat", Ko, false, T1.into()); // 더 옛날 기록이라 진다
        mac.set_memorized("rat", En, true, T1.into());
        mac.record_quiz("rat", En, true, T1.into(), D1);

        assert!(pc.merge(&mac));
        assert!(pc.is_memorized("rat", Ko) && pc.is_memorized("rat", En));
        assert_eq!(pc.quiz_stats("rat", En).correct, 1);
        assert_eq!(pc.quiz_since(D1, En).asked, 1);
        assert!(!pc.merge(&mac), "같은 걸 또 합치면 그대로");

        // 영어 → 뜻만 건드린 단어: 빈 뜻 → 영어 칸이 다른 기기의 외운 기록을 이기지 않는다
        let mut a = Progress::new("a");
        a.record_quiz("mouse", En, true, T2.into(), D1);
        let mut b = Progress::new("b");
        b.set_memorized("mouse", Ko, true, T1.into());
        a.merge(&b);
        assert!(a.is_memorized("mouse", Ko));
    }
}
