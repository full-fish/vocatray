// 통계 창: 단어장별 진도, 최근 7일 외운 단어 수, 퀴즈 정답률 (전체, 최근 한 달, 일주일, 오늘).
// 모두 위 탭에서 고른 퀴즈 방향(영어 → 뜻 / 뜻 → 영어)의 기록
import { invoke } from "@tauri-apps/api/core";
import "./theme";
import { listen } from "@tauri-apps/api/event";
import { fitPopup } from "./popup";
import { $, el } from "./word";

type QuizCount = { asked: number; correct: number };
type Stats = {
  books: { title: string; total: number; memorized: number; mastered: number }[];
  memorizedAt: string[];
  quizAsked: number;
  quizCorrect: number;
  quizMonth: QuizCount;
  quizWeek: QuizCount;
  quizToday: QuizCount;
};

const modeTabs = [...$("modes").querySelectorAll<HTMLButtonElement>("[data-mode]")];
// 작은 창은 포커스를 잃을 때마다 닫히므로 고른 방향을 기억해 둔다
let mode = localStorage.getItem("stats-mode") === "ko" ? "ko" : "en";

const percent = (part: number, whole: number) => (whole === 0 ? 0 : Math.round((part / whole) * 100));
// 내 컴퓨터 시간대의 날짜 키 — 기록 시각은 UTC라 문자열을 그대로 자르면 아침 9시 전이 전날로 잡힌다
const localDay = (d: Date) => `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;

function render(s: Stats) {
  for (const button of modeTabs) button.setAttribute("aria-selected", String(button.dataset.mode === mode));
  $("books").replaceChildren(
    ...s.books.map((b) => {
      const bar = el("div", "bar-track", "");
      const fill = el("div", "bar-fill", "");
      fill.style.width = `${percent(b.memorized, b.total)}%`;
      bar.append(fill);
      const head = el("div", "progress-head", "");
      // 작은 창에서도 한 줄에 들어가게 "진짜"로 줄여 쓴다
      const count = el("span", "hint", `${b.memorized} / ${b.total} (${percent(b.memorized, b.total)}%) · 진짜 ${b.mastered}`);
      count.title = "외운 단어 / 전체 · 진짜 외운 단어 (이 방향 퀴즈를 5번 연속 맞힌 단어)";
      head.append(el("span", "", b.title), count);
      const li = el("li", "", "");
      li.append(head, bar);
      return li;
    }),
  );

  const counts = new Map<string, number>();
  for (const at of s.memorizedAt) {
    const day = localDay(new Date(at));
    counts.set(day, (counts.get(day) ?? 0) + 1);
  }
  const days = Array.from({ length: 7 }, (_, i) => {
    const d = new Date();
    d.setDate(d.getDate() - (6 - i));
    return { label: i === 6 ? "오늘" : `${d.getMonth() + 1}/${d.getDate()}`, count: counts.get(localDay(d)) ?? 0 };
  });
  const max = Math.max(1, ...days.map((d) => d.count));
  $("days").replaceChildren(
    ...days.map((d) => {
      const col = el("div", "day", "");
      const bar = el("div", "day-bar", "");
      bar.style.height = `${(d.count / max) * 100}%`;
      const track = el("div", "day-track", "");
      track.append(bar);
      col.append(el("span", "day-count", String(d.count)), track, el("span", "day-label", d.label));
      return col;
    }),
  );
  const week = days.reduce((sum, d) => sum + d.count, 0);
  $("days-note").textContent = `이번 7일 ${week}개 · 지금까지 외운 단어 ${s.memorizedAt.length}개`;

  const periods: [string, QuizCount][] = [
    ["전체", { asked: s.quizAsked, correct: s.quizCorrect }],
    ["최근 한 달", s.quizMonth],
    ["최근 일주일", s.quizWeek],
    ["오늘", s.quizToday],
  ];
  $("quiz-empty").hidden = s.quizAsked > 0;
  $("quiz").replaceChildren(
    ...(s.quizAsked === 0 ? [] : periods).map(([label, c]) => {
      const li = el("li", "", "");
      const text = c.asked === 0 ? "푼 문제 없음" : `${c.correct} / ${c.asked} 맞힘 (${percent(c.correct, c.asked)}%)`;
      li.append(el("span", "", label), el("span", "hint", text));
      return li;
    }),
  );
  fitPopup();
}

async function load() {
  render(await invoke<Stats>("stats", { mode }));
}

for (const button of modeTabs) {
  button.addEventListener("click", () => {
    mode = button.dataset.mode === "ko" ? "ko" : "en";
    localStorage.setItem("stats-mode", mode);
    load();
  });
}

// 카드·퀴즈·다른 컴퓨터에서 기록이 바뀌면 다시 읽는다
listen("progress", load);
load();
